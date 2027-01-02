use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;

use calloop::channel::{self, Event as ChannelEvent, Sender};
use calloop::generic::Generic;
use calloop::{Dispatcher, EventLoop, Interest, LoopHandle, Mode, PostAction};
use smithay_client_toolkit::compositor::{
    CompositorHandler, CompositorState, FrameCallbackData, Region,
};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::backend::WaylandError;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::pointer::{
    PointerEvent, PointerEventKind, PointerHandler, BTN_LEFT,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};

use crate::assets::AssetCache;
use crate::input::{
    apply_paste, map_key_to_event, read_clipboard_text, should_apply_paste, sync_frame_query,
    InputOutcome, TextInput,
};
use crate::proto::{encode_ui_event, parse_daemon_msg, DaemonMsg, UiEvent, UiFrame, UiPopout};
use crate::render::{compute_popout_origin, MainHitMap, Renderer, PANEL_H, PANEL_W, POPOUT_H, POPOUT_W};

const MAX_INBOX_BYTES: usize = 1024 * 1024;
const MAX_OUTBOX_BYTES: usize = 256 * 1024;
const DEFAULT_DISP_W: f32 = 1920.0;
const DEFAULT_DISP_H: f32 = 1080.0;
const DEFAULT_SCALE: u32 = 1;

/// Non-blocking NDJSON line buffer for the daemon Unix socket.
#[derive(Debug, Default)]
pub struct LineBuffer {
    inbox: Vec<u8>,
    outbox: Vec<u8>,
}

impl LineBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_inbox(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.inbox.len().saturating_add(bytes.len()) > MAX_INBOX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "daemon inbox exceeded 1 MiB limit",
            ));
        }
        self.inbox.extend_from_slice(bytes);
        Ok(())
    }

    pub fn drain_lines(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut start = 0usize;
        while let Some(rel) = self.inbox[start..].iter().position(|&b| b == b'\n') {
            let nl = start + rel;
            let end = if nl > start && self.inbox[nl - 1] == b'\r' {
                nl - 1
            } else {
                nl
            };
            if end > start {
                if let Ok(line) = std::str::from_utf8(&self.inbox[start..end]) {
                    lines.push(line.to_owned());
                }
            }
            start = nl + 1;
        }
        if start > 0 {
            self.inbox.drain(..start);
        }
        lines
    }

    pub fn push_event(&mut self, ev: &UiEvent) -> bool {
        let Ok(encoded) = encode_ui_event(ev) else {
            return false;
        };
        self.push_line(&encoded)
    }

    pub fn push_line(&mut self, line: &str) -> bool {
        let add = line.len().saturating_add(1);
        if self.outbox.len().saturating_add(add) > MAX_OUTBOX_BYTES {
            return false;
        }
        self.outbox.extend_from_slice(line.as_bytes());
        self.outbox.push(b'\n');
        true
    }

    pub fn has_pending_write(&self) -> bool {
        !self.outbox.is_empty()
    }

    pub fn pending_inbox_len(&self) -> usize {
        self.inbox.len()
    }

    pub fn pending_outbox_len(&self) -> usize {
        self.outbox.len()
    }

    /// Reads available bytes from a non-blocking `UnixStream`.
    /// Returns `Ok(false)` on clean EOF.
    pub fn read_from(&mut self, stream: &UnixStream) -> io::Result<bool> {
        let mut tmp = [0u8; 8192];
        loop {
            match (&*stream).read(&mut tmp) {
                Ok(0) => return Ok(false),
                Ok(n) => self.push_inbox(&tmp[..n])?,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Flushes queued bytes to a non-blocking `UnixStream`.
    /// Returns `Ok(true)` when the outbox is completely drained.
    pub fn flush_to(&mut self, stream: &UnixStream) -> io::Result<bool> {
        let mut writer = stream;
        self.flush_to_writer(&mut writer)
    }

    pub(crate) fn flush_to_writer<W: Write>(&mut self, writer: &mut W) -> io::Result<bool> {
        let mut written = 0usize;
        let res = loop {
            if written >= self.outbox.len() {
                break Ok(true);
            }
            match writer.write(&self.outbox[written..]) {
                Ok(0) => {
                    break Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "socket write returned 0 bytes",
                    ))
                }
                Ok(n) => written += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break Ok(false),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e),
            }
        };
        if written > 0 {
            self.outbox.drain(..written);
        }
        res
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FramePacer {
    configured: bool,
    dirty: bool,
    frame_pending: bool,
}

impl FramePacer {
    pub(crate) fn mark_configured(&mut self) {
        self.configured = true;
        self.dirty = true;
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn on_frame_done(&mut self) {
        self.frame_pending = false;
    }

    pub(crate) fn should_render(&self) -> bool {
        self.configured && self.dirty && !self.frame_pending
    }

    pub(crate) fn begin_commit(&mut self) {
        self.dirty = false;
        self.frame_pending = true;
    }

    pub(crate) fn cancel_commit(&mut self) {
        self.dirty = false;
        self.frame_pending = false;
    }
}

pub(crate) fn popout_needs_recreate<T: PartialEq>(
    popout_output: Option<&T>,
    active_output: Option<&T>,
) -> bool {
    popout_output != active_output
}

struct PasteResult {
    session_gen: u64,
    paste_seq: u64,
    text: Option<String>,
}

struct MainSurfaceState {
    layer: LayerSurface,
    pool: Option<SlotPool>,
    pool_scale: u32,
    pacer: FramePacer,
}

struct PopoutSurfaceState {
    layer: LayerSurface,
    pool: Option<SlotPool>,
    pool_scale: u32,
    pacer: FramePacer,
    origin: (i32, i32),
    output: Option<wl_output::WlOutput>,
}

struct App {
    registry_state: RegistryState,
    compositor: CompositorState,
    output_state: OutputState,
    seat_state: SeatState,
    layer_shell: LayerShell,
    shm: Shm,
    qh: QueueHandle<App>,
    loop_handle: LoopHandle<'static, App>,

    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    modifiers: Modifiers,

    active_output: Option<wl_output::WlOutput>,
    disp_w: f32,
    disp_h: f32,
    scale: u32,
    surface_scale: Option<u32>,
    last_sent_display: Option<(f32, f32, u32)>,

    renderer: Renderer,
    assets: AssetCache,
    sock_buf: LineBuffer,
    paste_tx: Sender<PasteResult>,
    session_gen: u64,
    latest_paste_seq: u64,
    paste_inflight: bool,

    main: Option<MainSurfaceState>,
    popout: Option<PopoutSurfaceState>,
    current_frame: Option<UiFrame>,
    text_input: TextInput,
    hover_row: Option<u64>,
    hit_map: Option<MainHitMap>,
    popout_suppressed: bool,
    should_quit: bool,
}

impl App {
    fn mark_main_dirty(&mut self) {
        if let Some(main) = self.main.as_mut() {
            main.pacer.mark_dirty();
        }
    }

    fn sync_display_metrics(&mut self, emit_event: bool) {
        let output = self
            .active_output
            .clone()
            .or_else(|| self.output_state.outputs().next());
        let mut next_w = self.disp_w;
        let mut next_h = self.disp_h;
        let mut next_scale = self.surface_scale.unwrap_or(self.scale).max(1);

        if let Some(ref out) = output {
            if let Some(info) = self.output_state.info(out) {
                if self.surface_scale.is_none() && info.scale_factor >= 1 {
                    next_scale = info.scale_factor as u32;
                }
                if let Some((lw, lh)) = info.logical_size {
                    if lw > 0 && lh > 0 {
                        next_w = lw as f32;
                        next_h = lh as f32;
                    }
                } else if let Some(mode) = info
                    .modes
                    .iter()
                    .find(|m| m.current)
                    .or_else(|| info.modes.iter().find(|m| m.preferred))
                {
                    if mode.dimensions.0 > 0 && mode.dimensions.1 > 0 {
                        let s = info.scale_factor.max(1) as f32;
                        next_w = mode.dimensions.0 as f32 / s;
                        next_h = mode.dimensions.1 as f32 / s;
                    }
                }
            }
        }

        if !next_w.is_finite() || next_w <= 0.0 {
            next_w = DEFAULT_DISP_W;
        }
        if !next_h.is_finite() || next_h <= 0.0 {
            next_h = DEFAULT_DISP_H;
        }
        next_scale = next_scale.max(1);

        let changed = (next_w - self.disp_w).abs() > f32::EPSILON
            || (next_h - self.disp_h).abs() > f32::EPSILON
            || next_scale != self.scale;
        self.disp_w = next_w;
        self.disp_h = next_h;
        self.scale = next_scale;

        if changed {
            if let Some(main) = self.main.as_mut() {
                main.pacer.mark_dirty();
            }
            if let Some(pop) = self.popout.as_mut() {
                pop.pacer.mark_dirty();
            }
        }

        let tuple = (self.disp_w, self.disp_h, self.scale);
        if emit_event && self.last_sent_display != Some(tuple) {
            self.last_sent_display = Some(tuple);
            let _ = self.sock_buf.push_event(&UiEvent::Display {
                disp_w: self.disp_w,
                disp_h: self.disp_h,
                scale: self.scale,
            });
        }
    }

    fn send_hello(&mut self) {
        self.sync_display_metrics(false);
        let tuple = (self.disp_w, self.disp_h, self.scale);
        self.last_sent_display = Some(tuple);
        let _ = self.sock_buf.push_event(&UiEvent::Hello {
            disp_w: self.disp_w,
            disp_h: self.disp_h,
            scale: self.scale,
        });
    }

    fn ensure_main_surface(&mut self) {
        if self.main.is_some() {
            return;
        }
        let wl_surface = self.compositor.create_surface(&self.qh);
        // Pass None so multi-monitor compositors map the overlay on the focused output.
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            wl_surface,
            Layer::Overlay,
            Some("hemorrhagic"),
            None,
        );
        layer.set_layer(Layer::Overlay);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(-1);
        layer.set_anchor(Anchor::empty());
        layer.set_size(PANEL_W, PANEL_H);
        layer.wl_surface().set_buffer_scale(self.scale as i32);
        layer.commit();

        self.main = Some(MainSurfaceState {
            layer,
            pool: None,
            pool_scale: 0,
            pacer: FramePacer::default(),
        });
    }

    fn ensure_popout_surface(&mut self) {
        let active = self.active_output.clone();
        let origin = compute_popout_origin(self.disp_w, self.disp_h);
        let needs_recreate = self
            .popout
            .as_ref()
            .is_some_and(|pop| popout_needs_recreate(pop.output.as_ref(), active.as_ref()));
        if needs_recreate {
            self.destroy_popout();
        }
        if let Some(pop) = self.popout.as_mut() {
            if pop.origin != origin {
                pop.layer.set_margin(origin.1, 0, 0, origin.0);
                pop.origin = origin;
                pop.pacer.mark_dirty();
            }
            return;
        }
        let wl_surface = self.compositor.create_surface(&self.qh);
        if let Ok(region) = Region::new(&self.compositor) {
            wl_surface.set_input_region(Some(region.wl_region()));
        }
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            wl_surface,
            Layer::Overlay,
            Some("hemorrhagic-popout"),
            active.as_ref(),
        );
        layer.set_layer(Layer::Overlay);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(-1);
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_margin(origin.1, 0, 0, origin.0);
        layer.set_size(POPOUT_W, POPOUT_H);
        layer.wl_surface().set_buffer_scale(self.scale as i32);
        layer.commit();

        self.popout = Some(PopoutSurfaceState {
            layer,
            pool: None,
            pool_scale: 0,
            pacer: FramePacer::default(),
            origin,
            output: active,
        });
    }

    fn destroy_popout(&mut self) {
        self.popout = None;
    }

    fn teardown_hidden(&mut self) {
        self.main = None;
        self.popout = None;
        self.renderer.drop_buffers();
        self.assets.clear();
        self.hover_row = None;
        self.hit_map = None;
        self.text_input = TextInput::new();
        self.current_frame = None;
        self.surface_scale = None;
        self.active_output = None;
        self.session_gen = self.session_gen.wrapping_add(1);
        self.popout_suppressed = false;
    }

    fn handle_daemon_line(&mut self, line: &str) {
        let Ok(msg) = parse_daemon_msg(line) else {
            return;
        };
        match msg {
            DaemonMsg::Frame(frame) => {
                if !frame.visible {
                    self.teardown_hidden();
                    return;
                }
                let popout_changed = self
                    .current_frame
                    .as_ref()
                    .is_none_or(|prev| prev.popout != frame.popout);
                if popout_changed {
                    self.popout_suppressed = false;
                }
                sync_frame_query(&mut self.text_input, &frame);
                let has_popout = !matches!(frame.popout, UiPopout::None);
                self.current_frame = Some(frame);
                self.ensure_main_surface();
                self.mark_main_dirty();

                if has_popout {
                    if !self.popout_suppressed {
                        self.ensure_popout_surface();
                        if let Some(pop) = self.popout.as_mut() {
                            pop.pacer.mark_dirty();
                        }
                    }
                } else {
                    self.destroy_popout();
                }
            }
            DaemonMsg::Hide => {
                self.teardown_hidden();
            }
            DaemonMsg::Quit => {
                self.teardown_hidden();
                self.should_quit = true;
            }
        }
    }

    fn handle_key_event(&mut self, event: KeyEvent, is_repeat: bool) {
        if self.main.is_none() || self.current_frame.as_ref().is_none_or(|f| !f.visible) {
            return;
        }
        match map_key_to_event(
            &mut self.text_input,
            self.current_frame.as_ref(),
            event.keysym,
            event.utf8.as_deref(),
            self.modifiers,
            is_repeat,
        ) {
            InputOutcome::None => {}
            InputOutcome::Redraw => {
                self.mark_main_dirty();
            }
            InputOutcome::Event(ev) => {
                let _ = self.sock_buf.push_event(&ev);
            }
            InputOutcome::PasteClipboard => {
                if self.paste_inflight {
                    return;
                }
                self.latest_paste_seq = self.latest_paste_seq.wrapping_add(1);
                let session_gen = self.session_gen;
                let paste_seq = self.latest_paste_seq;
                let tx = self.paste_tx.clone();
                self.paste_inflight = true;
                thread::spawn(move || {
                    let text = read_clipboard_text();
                    let _ = tx.send(PasteResult {
                        session_gen,
                        paste_seq,
                        text,
                    });
                });
            }
        }
    }

    fn handle_paste_result(&mut self, result: PasteResult) {
        if result.paste_seq == self.latest_paste_seq {
            self.paste_inflight = false;
        }
        let is_visible = self.main.is_some() && self.current_frame.as_ref().is_some_and(|f| f.visible);
        if !should_apply_paste(
            result.session_gen,
            self.session_gen,
            result.paste_seq,
            self.latest_paste_seq,
            is_visible,
        ) {
            return;
        }
        if let Some(pasted) = result.text {
            match apply_paste(&mut self.text_input, self.current_frame.as_ref(), &pasted) {
                InputOutcome::Event(ev) => {
                    let _ = self.sock_buf.push_event(&ev);
                }
                InputOutcome::Redraw => {
                    self.mark_main_dirty();
                }
                _ => {}
            }
        }
    }

    fn hit_test_row(&self, x: f32, y: f32) -> Option<u64> {
        let map = self.hit_map.as_ref()?;
        map.row_rects
            .iter()
            .find(|(_, rect)| rect.contains(x, y))
            .map(|(idx, _)| *idx)
    }

    fn render_dirty_surfaces(&mut self) {
        let Some(frame) = self.current_frame.as_ref() else {
            return;
        };
        if !frame.visible {
            return;
        }
        let scale = self.scale.max(1);

        if self.main.as_ref().is_some_and(|m| m.pacer.should_render()) {
            if let Some((phys_w, phys_h, byte_len)) = checked_shm_dims(PANEL_W, PANEL_H, scale) {
                if let Some(main) = self.main.as_mut() {
                    if main.pool_scale != scale || main.pool.is_none() {
                        match SlotPool::new(byte_len, &self.shm) {
                            Ok(pool) => {
                                main.pool = Some(pool);
                                main.pool_scale = scale;
                            }
                            Err(err) => {
                                eprintln!(
                                    "hemorrhagic-ui: failed to allocate main shm pool: {err}"
                                );
                                main.pacer.cancel_commit();
                            }
                        }
                    }
                    if let Some(pool) = main.pool.as_mut() {
                        let stride = (phys_w * 4) as i32;
                        match pool.create_buffer(
                            phys_w as i32,
                            phys_h as i32,
                            stride,
                            wl_shm::Format::Argb8888,
                        ) {
                            Ok((buffer, canvas)) => {
                                let hit = self.renderer.render_main(
                                    frame,
                                    self.text_input.text(),
                                    self.text_input.caret_byte(),
                                    self.hover_row,
                                    scale,
                                    &mut self.assets,
                                    canvas,
                                );
                                self.hit_map = Some(hit);
                                let wl_surface = main.layer.wl_surface();
                                wl_surface.set_buffer_scale(scale as i32);
                                if buffer.attach_to(wl_surface).is_ok() {
                                    wl_surface
                                        .frame(&self.qh, FrameCallbackData(wl_surface.clone()));
                                    wl_surface.damage_buffer(0, 0, phys_w as i32, phys_h as i32);
                                    main.layer.commit();
                                    main.pacer.begin_commit();
                                } else {
                                    main.pacer.cancel_commit();
                                }
                            }
                            Err(err) => {
                                eprintln!("hemorrhagic-ui: failed to create main shm buffer: {err}");
                                main.pacer.cancel_commit();
                            }
                        }
                    }
                }
            } else if let Some(main) = self.main.as_mut() {
                main.pacer.cancel_commit();
            }
        }

        if matches!(frame.popout, UiPopout::None) {
            self.destroy_popout();
            return;
        }
        if self.popout.as_ref().is_some_and(|p| p.pacer.should_render()) {
            let mut destroy_now = false;
            if let Some((phys_w, phys_h, byte_len)) = checked_shm_dims(POPOUT_W, POPOUT_H, scale) {
                let origin = compute_popout_origin(self.disp_w, self.disp_h);
                if let Some(pop) = self.popout.as_mut() {
                    if pop.origin != origin {
                        pop.layer.set_margin(origin.1, 0, 0, origin.0);
                        pop.origin = origin;
                    }
                    if pop.pool_scale != scale || pop.pool.is_none() {
                        match SlotPool::new(byte_len, &self.shm) {
                            Ok(pool) => {
                                pop.pool = Some(pool);
                                pop.pool_scale = scale;
                            }
                            Err(err) => {
                                eprintln!(
                                    "hemorrhagic-ui: failed to allocate popout shm pool: {err}"
                                );
                                destroy_now = true;
                            }
                        }
                    }
                    if !destroy_now {
                        if let Some(pool) = pop.pool.as_mut() {
                            let stride = (phys_w * 4) as i32;
                            match pool.create_buffer(
                                phys_w as i32,
                                phys_h as i32,
                                stride,
                                wl_shm::Format::Argb8888,
                            ) {
                                Ok((buffer, canvas)) => {
                                    let ok = self.renderer.render_popout(
                                        &frame.popout,
                                        &frame.palette,
                                        scale,
                                        &mut self.assets,
                                        canvas,
                                    );
                                    if ok {
                                        let wl_surface = pop.layer.wl_surface();
                                        wl_surface.set_buffer_scale(scale as i32);
                                        if buffer.attach_to(wl_surface).is_ok() {
                                            wl_surface.frame(
                                                &self.qh,
                                                FrameCallbackData(wl_surface.clone()),
                                            );
                                            wl_surface.damage_buffer(
                                                0,
                                                0,
                                                phys_w as i32,
                                                phys_h as i32,
                                            );
                                            pop.layer.commit();
                                            pop.pacer.begin_commit();
                                        } else {
                                            pop.pacer.cancel_commit();
                                        }
                                    } else {
                                        destroy_now = true;
                                    }
                                }
                                Err(err) => {
                                    eprintln!(
                                        "hemorrhagic-ui: failed to create popout shm buffer: {err}"
                                    );
                                    destroy_now = true;
                                }
                            }
                        }
                    }
                }
            } else {
                destroy_now = true;
            }
            if destroy_now {
                self.destroy_popout();
                self.popout_suppressed = true;
            }
        }
    }
}

fn checked_shm_dims(log_w: u32, log_h: u32, scale: u32) -> Option<(u32, u32, usize)> {
    let phys_w = log_w.checked_mul(scale)?;
    let phys_h = log_h.checked_mul(scale)?;
    let bytes = (phys_w as usize)
        .checked_mul(phys_h as usize)?
        .checked_mul(4)?;
    Some((phys_w, phys_h, bytes))
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let is_main = self
            .main
            .as_ref()
            .is_some_and(|m| m.layer.wl_surface() == surface);
        if is_main && new_factor >= 1 {
            self.surface_scale = Some(new_factor as u32);
            self.sync_display_metrics(true);
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if let Some(main) = self
            .main
            .as_mut()
            .filter(|m| m.layer.wl_surface() == surface)
        {
            main.pacer.on_frame_done();
            return;
        }
        if let Some(pop) = self
            .popout
            .as_mut()
            .filter(|p| p.layer.wl_surface() == surface)
        {
            pop.pacer.on_frame_done();
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        let is_main = self
            .main
            .as_ref()
            .is_some_and(|m| m.layer.wl_surface() == surface);
        if is_main {
            let changed_output = self.active_output.as_ref() != Some(output);
            self.active_output = Some(output.clone());
            self.sync_display_metrics(true);
            if changed_output && self.popout.is_some() {
                self.ensure_popout_surface();
            }
        }
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
        self.sync_display_metrics(self.last_sent_display.is_some());
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if self.active_output.as_ref() == Some(&output) || self.active_output.is_none() {
            self.sync_display_metrics(self.last_sent_display.is_some());
        }
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if self.active_output.as_ref() == Some(&output) {
            self.active_output = None;
            self.sync_display_metrics(self.last_sent_display.is_some());
            if self.popout.is_some() {
                self.ensure_popout_surface();
            }
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        let is_main = self.main.as_ref().is_some_and(|m| &m.layer == layer);
        let is_pop = self.popout.as_ref().is_some_and(|p| &p.layer == layer);
        if is_main {
            self.teardown_hidden();
            let _ = self.sock_buf.push_event(&UiEvent::ClickBackdrop);
        } else if is_pop {
            self.destroy_popout();
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        _configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if let Some(main) = self.main.as_mut().filter(|m| &m.layer == layer) {
            main.pacer.mark_configured();
            return;
        }
        if let Some(pop) = self.popout.as_mut().filter(|p| &p.layer == layer) {
            pop.pacer.mark_configured();
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let kbd = self.seat_state.get_keyboard_with_repeat(
                qh,
                &seat,
                None,
                self.loop_handle.clone(),
                Box::new(|state, _kbd, event| {
                    state.handle_key_event(event, true);
                }),
            );
            match kbd {
                Ok(k) => self.keyboard = Some(k),
                Err(err) => eprintln!("hemorrhagic-ui: failed to get keyboard: {err}"),
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seat_state.get_pointer(qh, &seat) {
                Ok(p) => self.pointer = Some(p),
                Err(err) => eprintln!("hemorrhagic-ui: failed to get pointer: {err}"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
        self.modifiers = Modifiers::default();
    }

    fn press_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        self.handle_key_event(event, false);
    }

    fn repeat_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        self.handle_key_event(event, true);
    }

    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        _event: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let Some(main_surface) = self.main.as_ref().map(|m| m.layer.wl_surface().clone()) else {
            return;
        };
        for event in events {
            if event.surface != main_surface {
                continue;
            }
            let x = event.position.0 as f32;
            let y = event.position.1 as f32;
            match event.kind {
                PointerEventKind::Leave { .. } => {
                    if self.hover_row.take().is_some() {
                        self.mark_main_dirty();
                    }
                }
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    let hovered = self.hit_test_row(x, y);
                    if hovered != self.hover_row {
                        self.hover_row = hovered;
                        self.mark_main_dirty();
                    }
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    if let Some(index) = self.hit_test_row(x, y) {
                        let _ = self.sock_buf.push_event(&UiEvent::ClickRow { index });
                    } else if let Some(map) = self.hit_map.as_ref() {
                        if !map.card_rect.contains(x, y) {
                            let _ = self.sock_buf.push_event(&UiEvent::ClickBackdrop);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_dispatch2!(App);

pub fn run(socket_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let stream = UnixStream::connect(socket_path)?;
    stream.set_nonblocking(true)?;

    let conn = Connection::connect_to_env()?;
    let (globals, mut event_queue) = registry_queue_init::<App>(&conn)?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let output_state = OutputState::new(&globals, &qh);
    let seat_state = SeatState::new(&globals, &qh);
    let registry_state = RegistryState::new(&globals);

    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();
    let (paste_tx, paste_rx) = channel::channel::<PasteResult>();

    let mut app = App {
        registry_state,
        compositor,
        output_state,
        seat_state,
        layer_shell,
        shm,
        qh,
        loop_handle: loop_handle.clone(),
        keyboard: None,
        pointer: None,
        modifiers: Modifiers::default(),
        active_output: None,
        disp_w: DEFAULT_DISP_W,
        disp_h: DEFAULT_DISP_H,
        scale: DEFAULT_SCALE,
        surface_scale: None,
        last_sent_display: None,
        renderer: Renderer::new(),
        assets: AssetCache::new(),
        sock_buf: LineBuffer::new(),
        paste_tx,
        session_gen: 0,
        latest_paste_seq: 0,
        paste_inflight: false,
        main: None,
        popout: None,
        current_frame: None,
        text_input: TextInput::new(),
        hover_row: None,
        hit_map: None,
        popout_suppressed: false,
        should_quit: false,
    };

    // Perform initial Wayland roundtrips so wl_output / xdg_output metrics and seat capabilities arrive before Hello.
    event_queue.roundtrip(&mut app)?;
    event_queue.roundtrip(&mut app)?;

    WaylandSource::new(conn.clone(), event_queue).insert(loop_handle.clone())?;
    loop_handle.insert_source(paste_rx, |event, _, state: &mut App| {
        if let ChannelEvent::Msg(result) = event {
            state.handle_paste_result(result);
        }
    })?;

    app.send_hello();
    let _ = app.sock_buf.flush_to(&stream);
    let mut watching_write = app.sock_buf.has_pending_write();
    let init_interest = if watching_write {
        Interest::BOTH
    } else {
        Interest::READ
    };

    let sock_source = Generic::new(stream, init_interest, Mode::Level);
    let sock_dispatcher = Dispatcher::new(sock_source, |readiness, stream_wrap, state: &mut App| {
        if readiness.readable {
            match state.sock_buf.read_from(stream_wrap) {
                Ok(true) => {
                    for line in state.sock_buf.drain_lines() {
                        state.handle_daemon_line(&line);
                        if state.should_quit {
                            return Ok(PostAction::Remove);
                        }
                    }
                }
                Ok(false) => {
                    state.teardown_hidden();
                    state.should_quit = true;
                    return Ok(PostAction::Remove);
                }
                Err(_) => {
                    state.teardown_hidden();
                    state.should_quit = true;
                    return Ok(PostAction::Remove);
                }
            }
        }
        if readiness.writable && state.sock_buf.has_pending_write() {
            if state.sock_buf.flush_to(stream_wrap).is_err() {
                state.teardown_hidden();
                state.should_quit = true;
                return Ok(PostAction::Remove);
            }
        }
        if readiness.error && !readiness.readable {
            state.teardown_hidden();
            state.should_quit = true;
            return Ok(PostAction::Remove);
        }
        Ok(PostAction::Continue)
    });
    let sock_token = loop_handle.register_dispatcher(sock_dispatcher.clone())?;

    loop {
        if app.should_quit {
            break;
        }
        app.render_dirty_surfaces();
        if let Err(err) = conn.flush() {
            match err {
                WaylandError::Io(io_err) if io_err.kind() == io::ErrorKind::WouldBlock => {}
                _ => break,
            }
        }

        if app.sock_buf.has_pending_write() {
            let flush_res = {
                let source = sock_dispatcher.as_source_ref();
                app.sock_buf.flush_to(source.get_ref())
            };
            if flush_res.is_err() {
                app.teardown_hidden();
                break;
            }
        }

        let want_write = app.sock_buf.has_pending_write();
        if want_write != watching_write {
            sock_dispatcher.as_source_mut().interest = if want_write {
                Interest::BOTH
            } else {
                Interest::READ
            };
            loop_handle.update(&sock_token)?;
            watching_write = want_write;
        }

        match event_loop.dispatch(None, &mut app) {
            Ok(()) => {}
            Err(calloop::Error::IoError(err)) if err.kind() == io::ErrorKind::Interrupted => {
                continue
            }
            Err(err) => return Err(Box::new(err)),
        }
    }

    app.teardown_hidden();
    let _ = conn.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn line_buffer_reassembles_chunked_utf8_and_crlf() {
        let mut buf = LineBuffer::new();
        buf.push_inbox(b"{\"t\":\"query\",\"value\":\"ca").unwrap();
        assert!(buf.drain_lines().is_empty());
        assert!(buf.pending_inbox_len() > 0);

        let rest = "fé 🚀\"}\r\n{\"t\":\"hi".as_bytes();
        buf.push_inbox(&rest[..2]).unwrap();
        assert!(buf.drain_lines().is_empty());
        buf.push_inbox(&rest[2..]).unwrap();

        let l1 = buf.drain_lines();
        assert_eq!(l1, vec!["{\"t\":\"query\",\"value\":\"café 🚀\"}"]);

        buf.push_inbox(b"de\"}\n\n{\"t\":\"quit\"}\n").unwrap();
        let l2 = buf.drain_lines();
        assert_eq!(l2, vec!["{\"t\":\"hide\"}", "{\"t\":\"quit\"}"]);
        assert_eq!(buf.pending_inbox_len(), 0);
    }

    #[test]
    fn line_buffer_rejects_oversized_inbox_and_roundtrips_nonblocking_socket() {
        let mut buf = LineBuffer::new();
        assert!(buf.push_inbox(&vec![b'a'; MAX_INBOX_BYTES + 1]).is_err());

        let (tx, rx) = UnixStream::pair().unwrap();
        tx.set_nonblocking(true).unwrap();
        rx.set_nonblocking(true).unwrap();

        let mut writer = LineBuffer::new();
        assert!(writer.push_event(&UiEvent::Hello {
            disp_w: 1920.0,
            disp_h: 1080.0,
            scale: 2,
        }));
        assert!(writer.has_pending_write());
        assert!(writer.flush_to(&tx).unwrap());
        assert!(!writer.has_pending_write());

        let mut reader = LineBuffer::new();
        assert!(reader.read_from(&rx).unwrap());
        assert_eq!(
            reader.drain_lines(),
            vec!["{\"t\":\"ui_hello\",\"disp_w\":1920.0,\"disp_h\":1080.0,\"scale\":2}"]
        );

        drop(tx);
        assert!(!reader.read_from(&rx).unwrap());
    }

    #[test]
    fn line_buffer_flush_treats_write_zero_as_error() {
        struct ZeroWriter {
            first: bool,
        }
        impl Write for ZeroWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if self.first {
                    self.first = false;
                    Ok(buf.len().min(3))
                } else {
                    Ok(0)
                }
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut buf = LineBuffer::new();
        assert!(buf.push_line("{\"t\":\"quit\"}"));
        let orig_len = buf.pending_outbox_len();

        let mut zw = ZeroWriter { first: true };
        let err = buf.flush_to_writer(&mut zw).expect_err("Ok(0) must return WriteZero");
        assert_eq!(err.kind(), io::ErrorKind::WriteZero);
        assert_eq!(buf.pending_outbox_len(), orig_len - 3);
    }

    #[test]
    fn frame_pacer_coalesces_dirty_updates_until_frame_done() {
        let mut pacer = FramePacer::default();
        assert!(!pacer.should_render());

        pacer.mark_dirty();
        assert!(!pacer.should_render(), "must wait for initial configure");

        pacer.mark_configured();
        assert!(pacer.should_render(), "initial draw after configure runs immediately");

        pacer.begin_commit();
        assert!(!pacer.should_render());

        // Multiple rapid updates while callback is pending coalesce into one redraw
        pacer.mark_dirty();
        pacer.mark_dirty();
        assert!(!pacer.should_render(), "must wait for wl_surface.frame callback");

        pacer.on_frame_done();
        assert!(pacer.should_render(), "coalesced redraw runs once frame callback completes");

        pacer.begin_commit();
        pacer.on_frame_done();
        assert!(!pacer.should_render(), "clean surface does not redraw");

        // Failed commit does not wedge frame_pending
        pacer.mark_dirty();
        pacer.cancel_commit();
        assert!(!pacer.should_render());
        pacer.mark_dirty();
        assert!(pacer.should_render());
    }

    #[test]
    fn popout_needs_recreate_detects_output_transitions() {
        assert!(!popout_needs_recreate::<u32>(None, None));
        assert!(popout_needs_recreate(None, Some(&1)));
        assert!(popout_needs_recreate(Some(&1), None));
        assert!(popout_needs_recreate(Some(&1), Some(&2)));
        assert!(!popout_needs_recreate(Some(&2), Some(&2)));
    }
}
