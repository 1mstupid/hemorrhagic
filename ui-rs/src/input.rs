use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use smithay_client_toolkit::seat::keyboard::{Keysym, Modifiers};

use crate::proto::{UiEvent, UiFrame};

pub const MAX_PASTE_BYTES: usize = 64 * 1024;
pub const PASTE_TIMEOUT: Duration = Duration::from_millis(750);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    text: String,
    caret_byte: usize,
}

impl TextInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret_byte(&self) -> usize {
        self.caret_byte
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret_byte = 0;
    }

    pub fn replace_all(&mut self, s: &str) {
        self.text.clear();
        self.text.push_str(s);
        self.caret_byte = self.text.len();
    }

    pub fn insert_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let pos = floor_char_boundary(&self.text, self.caret_byte);
        self.text.insert_str(pos, s);
        self.caret_byte = pos + s.len();
    }

    pub fn backspace(&mut self) -> bool {
        let pos = floor_char_boundary(&self.text, self.caret_byte);
        if pos == 0 {
            return false;
        }
        let Some((prev, _)) = self.text[..pos].char_indices().next_back() else {
            return false;
        };
        self.text.drain(prev..pos);
        self.caret_byte = prev;
        true
    }

    pub fn delete(&mut self) -> bool {
        let pos = floor_char_boundary(&self.text, self.caret_byte);
        if pos >= self.text.len() {
            return false;
        }
        let Some(ch) = self.text[pos..].chars().next() else {
            return false;
        };
        self.text.drain(pos..pos + ch.len_utf8());
        self.caret_byte = pos;
        true
    }

    pub fn move_left(&mut self) -> bool {
        let pos = floor_char_boundary(&self.text, self.caret_byte);
        if pos == 0 {
            return false;
        }
        let Some((prev, _)) = self.text[..pos].char_indices().next_back() else {
            return false;
        };
        self.caret_byte = prev;
        true
    }

    pub fn move_right(&mut self) -> bool {
        let pos = floor_char_boundary(&self.text, self.caret_byte);
        if pos >= self.text.len() {
            return false;
        }
        let Some(ch) = self.text[pos..].chars().next() else {
            return false;
        };
        self.caret_byte = pos + ch.len_utf8();
        true
    }

    pub fn move_home(&mut self) -> bool {
        if self.caret_byte == 0 {
            return false;
        }
        self.caret_byte = 0;
        true
    }

    pub fn move_end(&mut self) -> bool {
        let end = self.text.len();
        if self.caret_byte == end {
            return false;
        }
        self.caret_byte = end;
        true
    }

    pub fn delete_word_backward(&mut self) -> bool {
        let pos = floor_char_boundary(&self.text, self.caret_byte);
        if pos == 0 {
            return false;
        }
        let mut cut = pos;
        for (idx, ch) in self.text[..pos].char_indices().rev() {
            if ch.is_whitespace() {
                cut = idx;
            } else {
                break;
            }
        }
        for (idx, ch) in self.text[..cut].char_indices().rev() {
            if !ch.is_whitespace() {
                cut = idx;
            } else {
                break;
            }
        }
        if cut == pos {
            return false;
        }
        self.text.drain(cut..pos);
        self.caret_byte = cut;
        true
    }

    pub fn with_inserted(&self, s: &str) -> String {
        let mut out = self.text.clone();
        let pos = floor_char_boundary(&out, self.caret_byte);
        out.insert_str(pos, s);
        out
    }

    pub fn with_backspace(&self) -> Option<String> {
        let mut copy = self.clone();
        copy.backspace().then_some(copy.text)
    }

    pub fn with_delete(&self) -> Option<String> {
        let mut copy = self.clone();
        copy.delete().then_some(copy.text)
    }

    pub fn with_word_deleted_backward(&self) -> Option<String> {
        let mut copy = self.clone();
        copy.delete_word_backward().then_some(copy.text)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputOutcome {
    None,
    Redraw,
    Event(UiEvent),
    PasteClipboard,
}

/// Applies daemon query sync semantics: only overwrites local text/caret when `frame.set_query` is true.
pub fn sync_frame_query(input: &mut TextInput, frame: &UiFrame) -> bool {
    if frame.set_query {
        let changed = input.text() != frame.query || input.caret_byte() != frame.query.len();
        input.replace_all(&frame.query);
        changed
    } else {
        false
    }
}

pub fn should_apply_paste(
    paste_session_gen: u64,
    current_session_gen: u64,
    paste_seq: u64,
    latest_paste_seq: u64,
    is_visible: bool,
) -> bool {
    is_visible && paste_session_gen == current_session_gen && paste_seq == latest_paste_seq
}

pub fn map_key_to_event(
    input: &mut TextInput,
    frame: Option<&UiFrame>,
    keysym: Keysym,
    utf8: Option<&str>,
    mods: Modifiers,
    is_repeat: bool,
) -> InputOutcome {
    let panel_open = frame.is_some_and(|f| f.panel_open);
    let hint_mode = frame.is_some_and(|f| f.hint_mode);
    let right_accepts = frame.is_some_and(|f| f.right_accepts);
    let ctrl = mods.ctrl;
    let shift = mods.shift;

    if mods.alt || mods.logo {
        return InputOutcome::None;
    }

    if keysym == Keysym::Escape {
        return if is_repeat {
            InputOutcome::None
        } else {
            InputOutcome::Event(UiEvent::Quit)
        };
    }
    if keysym == Keysym::Return || keysym == Keysym::KP_Enter {
        return if is_repeat {
            InputOutcome::None
        } else {
            InputOutcome::Event(UiEvent::Activate { shift, ctrl })
        };
    }

    if !ctrl {
        match keysym {
            Keysym::Down => return InputOutcome::Event(UiEvent::Move { delta: 1, wrap: true }),
            Keysym::Up => return InputOutcome::Event(UiEvent::Move { delta: -1, wrap: true }),
            Keysym::Page_Down => {
                return InputOutcome::Event(UiEvent::Move {
                    delta: 6,
                    wrap: false,
                })
            }
            Keysym::Page_Up => {
                return InputOutcome::Event(UiEvent::Move {
                    delta: -6,
                    wrap: false,
                })
            }
            Keysym::Tab => {
                return InputOutcome::Event(UiEvent::Move {
                    delta: if shift { -1 } else { 1 },
                    wrap: true,
                })
            }
            Keysym::ISO_Left_Tab => {
                return InputOutcome::Event(UiEvent::Move {
                    delta: -1,
                    wrap: true,
                })
            }
            Keysym::Home => {
                return if input.move_home() {
                    InputOutcome::Redraw
                } else {
                    InputOutcome::None
                }
            }
            Keysym::End => {
                return if input.move_end() {
                    InputOutcome::Redraw
                } else {
                    InputOutcome::None
                }
            }
            Keysym::Right => {
                if !shift && (right_accepts || (input.is_empty() && panel_open)) {
                    return if is_repeat {
                        InputOutcome::None
                    } else {
                        InputOutcome::Event(UiEvent::DrillIn)
                    };
                }
                return if input.move_right() {
                    InputOutcome::Redraw
                } else {
                    InputOutcome::None
                };
            }
            Keysym::Left => {
                if !shift && input.is_empty() && panel_open {
                    return if is_repeat {
                        InputOutcome::None
                    } else {
                        InputOutcome::Event(UiEvent::StepUp)
                    };
                }
                return if input.move_left() {
                    InputOutcome::Redraw
                } else {
                    InputOutcome::None
                };
            }
            Keysym::BackSpace => {
                if input.is_empty() && panel_open {
                    return if is_repeat {
                        InputOutcome::None
                    } else {
                        InputOutcome::Event(UiEvent::BackspaceEmpty)
                    };
                }
                if hint_mode {
                    if is_repeat {
                        return InputOutcome::None;
                    }
                    return match input.with_backspace() {
                        Some(value) => InputOutcome::Event(UiEvent::Query { value }),
                        None => InputOutcome::None,
                    };
                }
                return if input.backspace() {
                    InputOutcome::Event(UiEvent::Query {
                        value: input.text().to_owned(),
                    })
                } else {
                    InputOutcome::None
                };
            }
            Keysym::Delete => {
                if hint_mode {
                    if is_repeat {
                        return InputOutcome::None;
                    }
                    return match input.with_delete() {
                        Some(value) => InputOutcome::Event(UiEvent::Query { value }),
                        None => InputOutcome::None,
                    };
                }
                return if input.delete() {
                    InputOutcome::Event(UiEvent::Query {
                        value: input.text().to_owned(),
                    })
                } else {
                    InputOutcome::None
                };
            }
            _ => {}
        }

        if let Some(txt) = printable_text(utf8, keysym) {
            if hint_mode && is_repeat {
                return InputOutcome::None;
            }
            let value = if hint_mode {
                input.with_inserted(&txt)
            } else {
                input.insert_str(&txt);
                input.text().to_owned()
            };
            return InputOutcome::Event(UiEvent::Query { value });
        }

        return InputOutcome::None;
    }

    // Ctrl shortcuts (preserving legacy Ctrl+v scope / Ctrl+Shift+v paste swap)
    if keysym == Keysym::BackSpace {
        if hint_mode {
            if is_repeat {
                return InputOutcome::None;
            }
            return match input.with_word_deleted_backward() {
                Some(value) => InputOutcome::Event(UiEvent::Query { value }),
                None => InputOutcome::None,
            };
        }
        return if input.delete_word_backward() {
            InputOutcome::Event(UiEvent::Query {
                value: input.text().to_owned(),
            })
        } else {
            InputOutcome::None
        };
    }

    let Some(ch) = ascii_lower_keysym(keysym) else {
        return InputOutcome::None;
    };

    if is_repeat {
        return match ch {
            b'j' if !shift => InputOutcome::Event(UiEvent::Move {
                delta: 1,
                wrap: true,
            }),
            b'k' if !shift => InputOutcome::Event(UiEvent::Move {
                delta: -1,
                wrap: true,
            }),
            _ => InputOutcome::None,
        };
    }

    let scope = |name: &str| {
        InputOutcome::Event(UiEvent::SetScope {
            scope: name.to_owned(),
            toggle: true,
        })
    };

    match ch {
        b'j' if !shift => InputOutcome::Event(UiEvent::Move {
            delta: 1,
            wrap: true,
        }),
        b'k' if !shift => InputOutcome::Event(UiEvent::Move {
            delta: -1,
            wrap: true,
        }),
        d @ b'1'..=b'8' if !shift => InputOutcome::Event(UiEvent::ActivateSlot {
            slot: (d - b'1') as u64,
        }),
        b'w' if !shift => scope("windows"),
        b't' if !shift => scope("tabs"),
        b'f' if !shift => scope("files"),
        b'b' if !shift => scope("bookmarks"),
        b'd' if !shift => scope("apps"),
        b'm' if !shift => scope("music"),
        b';' if !shift => scope("actions"),
        b'v' if !shift => scope("clipboard"),
        b'v' if shift => InputOutcome::PasteClipboard,
        b'p' if !shift => scope("processes"),
        b'p' if shift => InputOutcome::Event(UiEvent::TogglePin),
        b'.' if !shift => scope("emoji"),
        b's' if !shift => scope("shell"),
        b'i' if !shift => InputOutcome::Event(UiEvent::ToggleHint),
        b'l' if !shift => InputOutcome::Event(UiEvent::DrillIn),
        b'h' if !shift => InputOutcome::Event(UiEvent::StepUp),
        b'u' if !shift => InputOutcome::Event(UiEvent::ClearQuery),
        b'x' if !shift => InputOutcome::Event(UiEvent::CloseSelected),
        b'e' if !shift => InputOutcome::Event(UiEvent::OpenEditor),
        b'o' if !shift => InputOutcome::Event(UiEvent::OpenTerminal),
        b'c' | b'y' => InputOutcome::Event(UiEvent::CopySelected { path_only: shift }),
        b'r' if !shift => InputOutcome::Event(UiEvent::ReloadIndex),
        _ => InputOutcome::None,
    }
}

pub fn apply_paste(input: &mut TextInput, frame: Option<&UiFrame>, pasted: &str) -> InputOutcome {
    let clean = sanitize_paste(pasted);
    if clean.is_empty() {
        return InputOutcome::None;
    }
    let hint_mode = frame.is_some_and(|f| f.hint_mode);
    let value = if hint_mode {
        input.with_inserted(&clean)
    } else {
        input.insert_str(&clean);
        input.text().to_owned()
    };
    InputOutcome::Event(UiEvent::Query { value })
}

/// Reads at most `max_bytes` from `reader`, returning valid UTF-8 (trimming only a
/// split trailing codepoint on truncation and rejecting binary/non-UTF-8 content).
pub fn read_capped_utf8<R: Read>(reader: R, max_bytes: usize) -> Option<(String, bool)> {
    let mut buf = Vec::new();
    reader
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    let text = match std::str::from_utf8(&buf) {
        Ok(s) => s.to_owned(),
        Err(err) if truncated && err.error_len().is_none() => {
            std::str::from_utf8(&buf[..err.valid_up_to()])
                .ok()?
                .to_owned()
        }
        Err(_) => return None,
    };
    Some((text, truncated))
}

/// Runs a clipboard helper command off the main loop with a stdout byte cap and hard timeout,
/// killing and reaping the child process if it stalls or overflows `max_bytes`.
pub fn run_capped_command_with_timeout(
    cmd: &mut Command,
    max_bytes: usize,
    timeout: Duration,
) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel::<Option<(String, bool)>>(1);
    thread::spawn(move || {
        let _ = tx.send(read_capped_utf8(stdout, max_bytes));
    });

    let deadline = Instant::now() + timeout;
    let mut reader_result: Option<Option<(String, bool)>> = None;
    loop {
        if reader_result.is_none() {
            if let Ok(res) = rx.try_recv() {
                let truncated = res.as_ref().is_some_and(|(_, t)| *t);
                reader_result = Some(res);
                if truncated {
                    let _ = child.kill();
                    let _ = child.wait();
                    return reader_result.flatten().map(|(text, _)| text);
                }
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if reader_result.is_none() {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    reader_result = rx.recv_timeout(rem.min(Duration::from_millis(50))).ok();
                }
                if !status.success() {
                    return None;
                }
                return reader_result.flatten().map(|(text, _)| text);
            }
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep((deadline - now).min(Duration::from_millis(10)));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

pub fn read_clipboard_text() -> Option<String> {
    let mut cmd = Command::new("wl-paste");
    cmd.args(["-n", "--type", "text"]);
    run_capped_command_with_timeout(&mut cmd, MAX_PASTE_BYTES, PASTE_TIMEOUT)
}

fn sanitize_paste(raw: &str) -> String {
    let trimmed = raw.strip_suffix("\r\n").or_else(|| raw.strip_suffix('\n')).unwrap_or(raw);
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            out.push(' ');
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

fn ascii_lower_keysym(keysym: Keysym) -> Option<u8> {
    let raw = keysym.raw();
    if (0x20..=0x7e).contains(&raw) {
        Some((raw as u8).to_ascii_lowercase())
    } else {
        None
    }
}

fn printable_text(utf8: Option<&str>, keysym: Keysym) -> Option<String> {
    if let Some(s) = utf8 {
        if !s.is_empty() && s.chars().all(|c| !c.is_control()) {
            return Some(s.to_owned());
        }
        return None;
    }
    let raw = keysym.raw();
    if (0x20..=0x7e).contains(&raw) {
        Some((raw as u8 as char).to_string())
    } else {
        None
    }
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{UiPalette, UiPopout};
    use smithay_client_toolkit::seat::keyboard::{Keysym, Modifiers};

    fn sample_palette() -> UiPalette {
        UiPalette {
            light: false,
            bg: "#11111b".to_string(),
            bar_bg: "#181825".to_string(),
            surface: "#1e1e2e".to_string(),
            row_sel: "#313244".to_string(),
            fg: "#cdd6f4".to_string(),
            muted: "#a6adc8".to_string(),
            faint: "#6c7086".to_string(),
            border: "#45475a".to_string(),
            border_hi: "#89b4fa".to_string(),
            accent: "#89b4fa".to_string(),
            secondary: "#a6e3a1".to_string(),
            warm: "#fab387".to_string(),
            alert: "#f38ba8".to_string(),
        }
    }

    fn frame(
        panel_open: bool,
        hint_mode: bool,
        right_accepts: bool,
        query: &str,
        set_query: bool,
    ) -> UiFrame {
        UiFrame {
            visible: true,
            panel_open,
            query: query.to_string(),
            set_query,
            hint_mode,
            right_accepts,
            status_msg: String::new(),
            sec_lbl: String::new(),
            palette: sample_palette(),
            rows: Vec::new(),
            headers: Vec::new(),
            selected: 0,
            scroll_off: 0,
            popout: UiPopout::None,
        }
    }

    fn no_mods() -> Modifiers {
        Modifiers::default()
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    }

    fn ctrl_shift() -> Modifiers {
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        }
    }

    fn key(ch: char) -> Keysym {
        Keysym::from(ch as u32)
    }

    fn map_press(
        input: &mut TextInput,
        frame: Option<&UiFrame>,
        keysym: Keysym,
        utf8: Option<&str>,
        mods: Modifiers,
    ) -> InputOutcome {
        map_key_to_event(input, frame, keysym, utf8, mods, false)
    }

    #[test]
    fn utf8_text_input_caret_editing_and_word_delete() {
        let mut input = TextInput::new();
        assert!(input.is_empty());
        assert_eq!(input.caret_byte(), 0);

        let f = frame(true, false, false, "", false);
        assert_eq!(
            map_press(
                &mut input,
                Some(&f),
                Keysym::from(0x0100_00e9),
                Some("é"),
                no_mods()
            ),
            InputOutcome::Event(UiEvent::Query {
                value: "é".to_string()
            })
        );
        assert_eq!(input.text(), "é");
        assert_eq!(input.caret_byte(), "é".len());

        assert_eq!(
            map_press(
                &mut input,
                Some(&f),
                Keysym::from(0x0101_f680),
                Some("🚀"),
                no_mods()
            ),
            InputOutcome::Event(UiEvent::Query {
                value: "é🚀".to_string()
            })
        );
        assert_eq!(input.caret_byte(), "é🚀".len());

        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::Left, None, no_mods()),
            InputOutcome::Redraw
        );
        assert_eq!(input.caret_byte(), "é".len());

        assert_eq!(
            map_press(&mut input, Some(&f), key('中'), Some("中"), no_mods()),
            InputOutcome::Event(UiEvent::Query {
                value: "é中🚀".to_string()
            })
        );
        assert_eq!(input.caret_byte(), "é中".len());

        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::Home, None, no_mods()),
            InputOutcome::Redraw
        );
        assert_eq!(input.caret_byte(), 0);
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::Delete, None, no_mods()),
            InputOutcome::Event(UiEvent::Query {
                value: "中🚀".to_string()
            })
        );
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::End, None, no_mods()),
            InputOutcome::Redraw
        );
        assert_eq!(input.caret_byte(), "中🚀".len());
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::BackSpace, None, no_mods()),
            InputOutcome::Event(UiEvent::Query {
                value: "中".to_string()
            })
        );

        input.replace_all("hello   café  world");
        for _ in 0..5 {
            input.move_left();
        }
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::BackSpace, None, ctrl()),
            InputOutcome::Event(UiEvent::Query {
                value: "hello   world".to_string()
            })
        );
        assert_eq!(input.caret_byte(), "hello   ".len());

        input.move_home();
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::Left, None, no_mods()),
            InputOutcome::None
        );
        input.move_end();
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::Right, None, no_mods()),
            InputOutcome::None
        );
    }

    #[test]
    fn ctrl_v_opens_clipboard_scope_while_ctrl_shift_v_pastes_at_caret() {
        let mut input = TextInput::new();
        input.replace_all("ab");
        input.move_left();
        let f = frame(true, false, false, "ab", false);

        assert_eq!(
            map_press(&mut input, Some(&f), key('v'), None, ctrl()),
            InputOutcome::Event(UiEvent::SetScope {
                scope: "clipboard".to_string(),
                toggle: true,
            })
        );
        assert_eq!(input.text(), "ab");

        assert_eq!(
            map_press(&mut input, Some(&f), key('V'), None, ctrl_shift()),
            InputOutcome::PasteClipboard
        );
        assert_eq!(
            map_press(&mut input, Some(&f), key('v'), None, ctrl_shift()),
            InputOutcome::PasteClipboard
        );

        assert_eq!(
            apply_paste(&mut input, Some(&f), "héllo\r\n"),
            InputOutcome::Event(UiEvent::Query {
                value: "ahéllob".to_string(),
            })
        );
        assert_eq!(input.caret_byte(), "ahéllo".len());

        assert_eq!(
            apply_paste(&mut input, Some(&f), "x\ny\n"),
            InputOutcome::Event(UiEvent::Query {
                value: "ahéllox yb".to_string(),
            })
        );

        assert_eq!(apply_paste(&mut input, Some(&f), "\r"), InputOutcome::None);
    }

    #[test]
    fn maps_all_shortcuts_matching_main_blood_parity() {
        let mut input = TextInput::new();
        let closed = frame(false, false, false, "", false);
        let open = frame(true, false, false, "", false);

        let cases: Vec<(Keysym, Modifiers, UiEvent)> = vec![
            (Keysym::Escape, no_mods(), UiEvent::Quit),
            (
                Keysym::Return,
                no_mods(),
                UiEvent::Activate {
                    shift: false,
                    ctrl: false,
                },
            ),
            (
                Keysym::KP_Enter,
                no_mods(),
                UiEvent::Activate {
                    shift: false,
                    ctrl: false,
                },
            ),
            (
                Keysym::Return,
                shift(),
                UiEvent::Activate {
                    shift: true,
                    ctrl: false,
                },
            ),
            (
                Keysym::Return,
                ctrl(),
                UiEvent::Activate {
                    shift: false,
                    ctrl: true,
                },
            ),
            (
                Keysym::Down,
                no_mods(),
                UiEvent::Move {
                    delta: 1,
                    wrap: true,
                },
            ),
            (
                Keysym::Up,
                no_mods(),
                UiEvent::Move {
                    delta: -1,
                    wrap: true,
                },
            ),
            (
                Keysym::Page_Down,
                no_mods(),
                UiEvent::Move {
                    delta: 6,
                    wrap: false,
                },
            ),
            (
                Keysym::Page_Up,
                no_mods(),
                UiEvent::Move {
                    delta: -6,
                    wrap: false,
                },
            ),
            (
                key('j'),
                ctrl(),
                UiEvent::Move {
                    delta: 1,
                    wrap: true,
                },
            ),
            (
                key('k'),
                ctrl(),
                UiEvent::Move {
                    delta: -1,
                    wrap: true,
                },
            ),
            (
                Keysym::Tab,
                no_mods(),
                UiEvent::Move {
                    delta: 1,
                    wrap: true,
                },
            ),
            (
                Keysym::Tab,
                shift(),
                UiEvent::Move {
                    delta: -1,
                    wrap: true,
                },
            ),
            (
                Keysym::ISO_Left_Tab,
                shift(),
                UiEvent::Move {
                    delta: -1,
                    wrap: true,
                },
            ),
            (
                Keysym::ISO_Left_Tab,
                no_mods(),
                UiEvent::Move {
                    delta: -1,
                    wrap: true,
                },
            ),
            (key('1'), ctrl(), UiEvent::ActivateSlot { slot: 0 }),
            (key('2'), ctrl(), UiEvent::ActivateSlot { slot: 1 }),
            (key('3'), ctrl(), UiEvent::ActivateSlot { slot: 2 }),
            (key('4'), ctrl(), UiEvent::ActivateSlot { slot: 3 }),
            (key('5'), ctrl(), UiEvent::ActivateSlot { slot: 4 }),
            (key('6'), ctrl(), UiEvent::ActivateSlot { slot: 5 }),
            (key('7'), ctrl(), UiEvent::ActivateSlot { slot: 6 }),
            (key('8'), ctrl(), UiEvent::ActivateSlot { slot: 7 }),
            (
                key('w'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "windows".to_string(),
                    toggle: true,
                },
            ),
            (
                key('t'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "tabs".to_string(),
                    toggle: true,
                },
            ),
            (
                key('f'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "files".to_string(),
                    toggle: true,
                },
            ),
            (
                key('b'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "bookmarks".to_string(),
                    toggle: true,
                },
            ),
            (
                key('d'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "apps".to_string(),
                    toggle: true,
                },
            ),
            (
                key('m'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "music".to_string(),
                    toggle: true,
                },
            ),
            (
                key(';'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "actions".to_string(),
                    toggle: true,
                },
            ),
            (
                key('v'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "clipboard".to_string(),
                    toggle: true,
                },
            ),
            (
                key('p'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "processes".to_string(),
                    toggle: true,
                },
            ),
            (
                key('.'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "emoji".to_string(),
                    toggle: true,
                },
            ),
            (
                key('s'),
                ctrl(),
                UiEvent::SetScope {
                    scope: "shell".to_string(),
                    toggle: true,
                },
            ),
            (key('i'), ctrl(), UiEvent::ToggleHint),
            (key('P'), ctrl_shift(), UiEvent::TogglePin),
            (key('p'), ctrl_shift(), UiEvent::TogglePin),
            (key('l'), ctrl(), UiEvent::DrillIn),
            (key('h'), ctrl(), UiEvent::StepUp),
            (key('u'), ctrl(), UiEvent::ClearQuery),
            (key('x'), ctrl(), UiEvent::CloseSelected),
            (key('e'), ctrl(), UiEvent::OpenEditor),
            (key('o'), ctrl(), UiEvent::OpenTerminal),
            (
                key('c'),
                ctrl(),
                UiEvent::CopySelected { path_only: false },
            ),
            (
                key('C'),
                ctrl_shift(),
                UiEvent::CopySelected { path_only: true },
            ),
            (
                key('y'),
                ctrl(),
                UiEvent::CopySelected { path_only: false },
            ),
            (
                key('Y'),
                ctrl_shift(),
                UiEvent::CopySelected { path_only: true },
            ),
            (key('r'), ctrl(), UiEvent::ReloadIndex),
        ];

        for (ks, mods, expected) in cases {
            assert_eq!(
                map_press(&mut input, Some(&open), ks, None, mods),
                InputOutcome::Event(expected),
                "keysym={ks:?} mods={mods:?}"
            );
        }

        assert_eq!(
            map_press(&mut input, Some(&open), Keysym::BackSpace, None, no_mods()),
            InputOutcome::Event(UiEvent::BackspaceEmpty)
        );
        assert_eq!(
            map_press(&mut input, Some(&open), Keysym::Right, None, no_mods()),
            InputOutcome::Event(UiEvent::DrillIn)
        );
        assert_eq!(
            map_press(&mut input, Some(&open), Keysym::Left, None, no_mods()),
            InputOutcome::Event(UiEvent::StepUp)
        );
        assert_eq!(
            map_press(&mut input, Some(&closed), Keysym::BackSpace, None, no_mods()),
            InputOutcome::None
        );
        assert_eq!(
            map_press(&mut input, Some(&closed), Keysym::Right, None, no_mods()),
            InputOutcome::None
        );
        assert_eq!(
            map_press(&mut input, Some(&closed), Keysym::Left, None, no_mods()),
            InputOutcome::None
        );

        input.replace_all("ec");
        let shell_accept = frame(true, false, true, "ec", false);
        assert_eq!(
            map_press(&mut input, Some(&shell_accept), Keysym::Right, None, no_mods()),
            InputOutcome::Event(UiEvent::DrillIn)
        );
        assert_eq!(input.text(), "ec");

        input.move_home();
        let shell_no_accept = frame(true, false, false, "ec", false);
        assert_eq!(
            map_press(
                &mut input,
                Some(&shell_no_accept),
                Keysym::Right,
                None,
                no_mods()
            ),
            InputOutcome::Redraw
        );
        assert_eq!(input.caret_byte(), 1);
    }

    #[test]
    fn hint_mode_emits_query_without_mutating_local_text_input() {
        let mut input = TextInput::new();
        input.replace_all("foo");
        let hinted = frame(true, true, false, "foo", false);

        assert_eq!(
            map_press(&mut input, Some(&hinted), key('a'), Some("a"), no_mods()),
            InputOutcome::Event(UiEvent::Query {
                value: "fooa".to_string(),
            })
        );
        assert_eq!(input.text(), "foo");

        assert_eq!(
            map_press(&mut input, Some(&hinted), key(':'), Some(":"), shift()),
            InputOutcome::Event(UiEvent::Query {
                value: "foo:".to_string(),
            })
        );
        assert_eq!(input.text(), "foo");

        assert_eq!(
            map_press(&mut input, Some(&hinted), Keysym::BackSpace, None, no_mods()),
            InputOutcome::Event(UiEvent::Query {
                value: "fo".to_string(),
            })
        );
        assert_eq!(input.text(), "foo");

        assert_eq!(
            apply_paste(&mut input, Some(&hinted), "s"),
            InputOutcome::Event(UiEvent::Query {
                value: "foos".to_string(),
            })
        );
        assert_eq!(input.text(), "foo");
    }

    #[test]
    fn set_query_false_preserves_local_input_and_caret_while_true_replaces() {
        let mut input = TextInput::new();
        input.replace_all("hello world");
        input.move_left();
        input.move_left();
        input.move_left();
        let saved_caret = input.caret_byte();

        let echo = frame(true, false, false, "hel", false);
        assert!(!sync_frame_query(&mut input, &echo));
        assert_eq!(input.text(), "hello world");
        assert_eq!(input.caret_byte(), saved_caret);

        let replaced = frame(true, false, false, "> echo hi", true);
        assert!(sync_frame_query(&mut input, &replaced));
        assert_eq!(input.text(), "> echo hi");
        assert_eq!(input.caret_byte(), "> echo hi".len());
    }

    #[test]
    fn ignores_alt_logo_and_control_characters() {
        let mut input = TextInput::new();
        let f = frame(true, false, false, "", false);
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let logo = Modifiers {
            logo: true,
            ..Modifiers::default()
        };

        assert_eq!(
            map_press(&mut input, Some(&f), key('a'), Some("a"), alt),
            InputOutcome::None
        );
        assert_eq!(
            map_press(&mut input, Some(&f), key('a'), Some("a"), logo),
            InputOutcome::None
        );
        assert_eq!(
            map_press(&mut input, Some(&f), key('z'), Some("\x01"), no_mods()),
            InputOutcome::None
        );
        assert_eq!(
            map_press(&mut input, Some(&f), Keysym::from(0xffe1), None, shift()),
            InputOutcome::None
        );
        assert!(input.is_empty());
    }

    #[test]
    fn key_repeat_allows_nav_and_editing_but_blocks_actions_toggles_and_hints() {
        let mut input = TextInput::new();
        let open = frame(true, false, false, "", false);

        // Repeatable navigation
        for (ks, mods, expected) in [
            (Keysym::Down, no_mods(), UiEvent::Move { delta: 1, wrap: true }),
            (Keysym::Up, no_mods(), UiEvent::Move { delta: -1, wrap: true }),
            (Keysym::Page_Down, no_mods(), UiEvent::Move { delta: 6, wrap: false }),
            (Keysym::Page_Up, no_mods(), UiEvent::Move { delta: -6, wrap: false }),
            (Keysym::Tab, no_mods(), UiEvent::Move { delta: 1, wrap: true }),
            (Keysym::Tab, shift(), UiEvent::Move { delta: -1, wrap: true }),
            (Keysym::ISO_Left_Tab, shift(), UiEvent::Move { delta: -1, wrap: true }),
            (key('j'), ctrl(), UiEvent::Move { delta: 1, wrap: true }),
            (key('k'), ctrl(), UiEvent::Move { delta: -1, wrap: true }),
        ] {
            assert_eq!(
                map_key_to_event(&mut input, Some(&open), ks, None, mods, true),
                InputOutcome::Event(expected),
                "expected repeat allowed for keysym={ks:?} mods={mods:?}"
            );
        }

        // Empty-bar Backspace/Left/Right actions must NOT repeat
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::BackSpace, None, no_mods(), true),
            InputOutcome::None
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::Right, None, no_mods(), true),
            InputOutcome::None
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::Left, None, no_mods(), true),
            InputOutcome::None
        );

        // Non-repeatable actions & toggles must be ignored on repeat
        for (ks, mods) in [
            (Keysym::Escape, no_mods()),
            (Keysym::Return, no_mods()),
            (Keysym::KP_Enter, no_mods()),
            (key('1'), ctrl()),
            (key('w'), ctrl()),
            (key('t'), ctrl()),
            (key('f'), ctrl()),
            (key('b'), ctrl()),
            (key('d'), ctrl()),
            (key('m'), ctrl()),
            (key(';'), ctrl()),
            (key('v'), ctrl()),
            (key('V'), ctrl_shift()),
            (key('p'), ctrl()),
            (key('P'), ctrl_shift()),
            (key('.'), ctrl()),
            (key('s'), ctrl()),
            (key('i'), ctrl()),
            (key('l'), ctrl()),
            (key('h'), ctrl()),
            (key('u'), ctrl()),
            (key('x'), ctrl()),
            (key('e'), ctrl()),
            (key('o'), ctrl()),
            (key('c'), ctrl()),
            (key('y'), ctrl()),
            (key('r'), ctrl()),
        ] {
            assert_eq!(
                map_key_to_event(&mut input, Some(&open), ks, None, mods, true),
                InputOutcome::None,
                "expected repeat blocked for keysym={ks:?} mods={mods:?}"
            );
        }

        // Repeatable caret movement and text editing
        input.replace_all("ab cd");
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::Left, None, no_mods(), true),
            InputOutcome::Redraw
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::Right, None, no_mods(), true),
            InputOutcome::Redraw
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::Home, None, no_mods(), true),
            InputOutcome::Redraw
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::End, None, no_mods(), true),
            InputOutcome::Redraw
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), key('x'), Some("x"), no_mods(), true),
            InputOutcome::Event(UiEvent::Query {
                value: "ab cdx".to_string(),
            })
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::BackSpace, None, no_mods(), true),
            InputOutcome::Event(UiEvent::Query {
                value: "ab cd".to_string(),
            })
        );
        input.move_home();
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::Delete, None, no_mods(), true),
            InputOutcome::Event(UiEvent::Query {
                value: "b cd".to_string(),
            })
        );
        input.move_end();
        assert_eq!(
            map_key_to_event(&mut input, Some(&open), Keysym::BackSpace, None, ctrl(), true),
            InputOutcome::Event(UiEvent::Query {
                value: "b ".to_string(),
            })
        );

        // Shell completion accept (right_accepts) must NOT repeat
        input.replace_all("ec");
        let shell_accept = frame(true, false, true, "ec", false);
        assert_eq!(
            map_key_to_event(&mut input, Some(&shell_accept), Keysym::Right, None, no_mods(), true),
            InputOutcome::None
        );

        // Hint mode homerow keys and edits must NOT repeat
        let hinted = frame(true, true, false, "ec", false);
        assert_eq!(
            map_key_to_event(&mut input, Some(&hinted), key('a'), Some("a"), no_mods(), true),
            InputOutcome::None
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&hinted), Keysym::BackSpace, None, no_mods(), true),
            InputOutcome::None
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&hinted), Keysym::Delete, None, no_mods(), true),
            InputOutcome::None
        );
        assert_eq!(
            map_key_to_event(&mut input, Some(&hinted), Keysym::BackSpace, None, ctrl(), true),
            InputOutcome::None
        );
    }

    #[test]
    fn capped_utf8_reader_and_command_timeout_and_stale_paste_guard() {
        // Under cap returns full text, truncated = false
        let (txt, trunc) = read_capped_utf8("café".as_bytes(), 16).unwrap();
        assert_eq!(txt, "café");
        assert!(!trunc);

        // Truncating mid-UTF-8 codepoint trims only the split tail
        let (txt, trunc) = read_capped_utf8("aé".as_bytes(), 2).unwrap();
        assert_eq!(txt, "a");
        assert!(trunc);

        // Invalid binary data is rejected cleanly without panicking
        assert!(read_capped_utf8([0xffu8, 0xfe, 0x00, 0x01].as_slice(), 16).is_none());

        // Capped command returns bounded prefix even on huge output
        let mut big = Command::new("sh");
        big.args(["-c", "printf 'abcdefghij'"]);
        assert_eq!(
            run_capped_command_with_timeout(&mut big, 4, Duration::from_secs(1)),
            Some("abcd".to_string())
        );

        // Stalled command times out cleanly without hanging
        let mut slow = Command::new("sh");
        slow.args(["-c", "sleep 5; printf 'late'"]);
        let started = Instant::now();
        assert_eq!(
            run_capped_command_with_timeout(&mut slow, 64, Duration::from_millis(80)),
            None
        );
        assert!(started.elapsed() < Duration::from_secs(1));

        // Stale paste guard rejects pastes across hide/reopen, superseded seqs, or while hidden
        assert!(should_apply_paste(3, 3, 7, 7, true));
        assert!(!should_apply_paste(2, 3, 7, 7, true));
        assert!(!should_apply_paste(3, 3, 6, 7, true));
        assert!(!should_apply_paste(3, 3, 7, 7, false));
    }
}
