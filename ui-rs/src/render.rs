use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight, Wrap};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Stroke, Transform,
};

use crate::assets::AssetCache;
use crate::proto::{parse_hex_rgb, UiFrame, UiPalette, UiPopout};

pub const PANEL_W: u32 = 608;
pub const PANEL_H: u32 = 624;
pub const POPOUT_W: u32 = 468;
pub const POPOUT_H: u32 = 458;

const SHADOW_X: f32 = 26.0;
const SHADOW_TOP: f32 = 20.0;
const SHADOW_BLUR_MAX_SPREAD: f32 = 16.0;
const SHADOW_SIGMA: f32 = 6.2;
const SHADOW_DY: f32 = 6.0;
const SHADOW_PASSES: usize = 14;

const CARD_RADIUS: f32 = 24.0;
const POPOUT_WELL_RADIUS: f32 = 16.0;
const SHELL_PAD_X: f32 = 8.0;
const SHELL_PAD_TOP: f32 = 5.0;
const SHELL_PAD_BOT_CLOSED: f32 = 5.0;
const SHELL_PAD_BOT_OPEN: f32 = 8.0;
const SHELL_GAP: f32 = 4.0;

const BAR_H: f32 = 38.0;
const BAR_PAD_LEFT: f32 = 10.0;
const BAR_PAD_RIGHT: f32 = 12.0;
const BAR_GAP: f32 = 11.0;
const FIELD_H: f32 = 26.0;

const ICON_BOX: f32 = 22.0;
const FAV_SIZE: f32 = 18.0;
const FAV_RADIUS: f32 = 5.0;
const APP_ICON_SIZE: f32 = 20.0;

const ROW_H: f32 = 36.0;
const LIST_GAP: f32 = 2.0;
const EMPTY_H: f32 = 42.0;
const VISIBLE_ROWS: usize = 8;

const HDR_TEXT_H: f32 = 15.0;
const HDR_PAD_X: f32 = 12.0;
const HDR_PAD_TOP_FIRST: f32 = 2.0;
const HDR_PAD_TOP_NEXT: f32 = 4.0;
const HDR_PAD_BOT: f32 = 2.0;

const POPOUT_PAD_X: f32 = 26.0;
const POPOUT_GAP: f32 = 12.0;
const POPOUT_IMG_MAX_W: u32 = 396;
const POPOUT_IMG_MAX_H: u32 = 360;
const POPOUT_IMG_MIN_W: f32 = 196.0;
const POPOUT_TEXT_W: f32 = 388.0;
const POPOUT_TEXT_PAD_X: f32 = 12.0;
const POPOUT_TEXT_PAD_Y: f32 = 10.0;
const POPOUT_TEXT_LINE_H: f32 = 16.0;
const POPOUT_TEXT_LINE_GAP: f32 = 3.0;
const POPOUT_TEXT_MAX_LINES: usize = 17;
const POPOUT_META_H: f32 = 18.0;
const POPOUT_META_PAD_X: f32 = 8.0;
const POPOUT_META_PAD_BOT: f32 = 2.0;
const POPOUT_CARD_PAD: f32 = 8.0;
const POPOUT_CARD_GAP: f32 = 8.0;

const FONT_FAMILY: &str = "Maple Mono NL NF";
const FONT_PT_ICON: f32 = 14.0;
const FONT_LH_ICON: f32 = 18.0;
const FONT_PT_BODY: f32 = 13.0;
const FONT_LH_BODY: f32 = 17.0;
const FONT_PT_META: f32 = 11.0;
const FONT_LH_META: f32 = 15.0;

const SEARCH_GLYPH: &str = "\u{f422}";
const PIN_GLYPH: &str = "★";
const HINT_LABELS: [&str; 8] = ["a", "s", "d", "f", "j", "k", "l", ";"];

const KAPPA: f32 = 0.552_284_8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MainHitMap {
    pub card_rect: Rect,
    pub row_rects: Vec<(u64, Rect)>,
}

impl MainHitMap {
    fn empty() -> Self {
        Self {
            card_rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            },
            row_rects: Vec::new(),
        }
    }
}

pub struct Renderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
    main_pixmap: Option<Pixmap>,
    popout_pixmap: Option<Pixmap>,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            font_system: FontSystem::new(),
            swash_cache: SwashCache::new(),
            main_pixmap: None,
            popout_pixmap: None,
        }
    }

    /// Drops all retained pixel buffers and cached glyph bitmaps while keeping `FontSystem` warm.
    pub fn drop_buffers(&mut self) {
        self.main_pixmap = None;
        self.popout_pixmap = None;
        self.swash_cache = SwashCache::new();
    }

    pub fn has_buffers(&self) -> bool {
        self.main_pixmap.is_some() || self.popout_pixmap.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_main(
        &mut self,
        frame: &UiFrame,
        local_query: &str,
        caret_byte: usize,
        hover_row: Option<u64>,
        scale: u32,
        assets: &mut AssetCache,
        dst: &mut [u8],
    ) -> MainHitMap {
        let Some((phys_w, phys_h, byte_len)) = checked_buffer_dims(PANEL_W, PANEL_H, scale, dst.len())
        else {
            return MainHitMap::empty();
        };
        let Some(mut pm) = self.main_pixmap.take().filter(|p| p.width() == phys_w && p.height() == phys_h).or_else(|| Pixmap::new(phys_w, phys_h)) else {
            return MainHitMap::empty();
        };
        pm.data_mut().fill(0);

        let pal = &frame.palette;
        let card_x = SHADOW_X;
        let card_y = SHADOW_TOP;
        let card_w = PANEL_W as f32 - 2.0 * SHADOW_X;
        let inner_x = card_x + SHELL_PAD_X;
        let inner_w = card_w - 2.0 * SHELL_PAD_X;

        // Precompute exact card height and row/header positions so shadow and card paint first.
        let visible_rows: Vec<_> = frame.rows.iter().take(VISIBLE_ROWS).collect();
        let mut cursor_y = card_y + SHELL_PAD_TOP + BAR_H;
        let mut sec_lbl_rect: Option<Rect> = None;
        let mut empty_rect: Option<Rect> = None;
        let mut header_items: Vec<(Rect, &str)> = Vec::new();
        let mut row_items: Vec<(usize, &crate::proto::UiRow, Rect)> = Vec::new();

        if frame.panel_open {
            cursor_y += SHELL_GAP;
            if !frame.sec_lbl.is_empty() {
                let sec_h = HDR_PAD_TOP_FIRST + HDR_TEXT_H + HDR_PAD_BOT;
                sec_lbl_rect = Some(Rect {
                    x: inner_x + HDR_PAD_X,
                    y: cursor_y + HDR_PAD_TOP_FIRST,
                    w: (inner_w - 2.0 * HDR_PAD_X).max(0.0),
                    h: HDR_TEXT_H,
                });
                cursor_y += sec_h + SHELL_GAP;
            }
            if visible_rows.is_empty() {
                empty_rect = Some(Rect {
                    x: inner_x,
                    y: cursor_y,
                    w: inner_w,
                    h: EMPTY_H,
                });
                cursor_y += EMPTY_H;
            } else {
                let mut first_item = true;
                for (vis_i, row) in visible_rows.iter().enumerate() {
                    if let Some(hdr) = frame.headers.iter().find(|h| h.row == row.index) {
                        if !hdr.label.is_empty() {
                            if !first_item {
                                cursor_y += LIST_GAP;
                            }
                            let top_pad = if vis_i == 0 {
                                HDR_PAD_TOP_FIRST
                            } else {
                                HDR_PAD_TOP_NEXT
                            };
                            header_items.push((
                                Rect {
                                    x: inner_x + HDR_PAD_X,
                                    y: cursor_y + top_pad,
                                    w: (inner_w - 2.0 * HDR_PAD_X).max(0.0),
                                    h: HDR_TEXT_H,
                                },
                                hdr.label.as_str(),
                            ));
                            cursor_y += top_pad + HDR_TEXT_H + HDR_PAD_BOT;
                            first_item = false;
                        }
                    }
                    if !first_item {
                        cursor_y += LIST_GAP;
                    }
                    row_items.push((
                        vis_i,
                        *row,
                        Rect {
                            x: inner_x,
                            y: cursor_y,
                            w: inner_w,
                            h: ROW_H,
                        },
                    ));
                    cursor_y += ROW_H;
                    first_item = false;
                }
            }
            cursor_y += SHELL_PAD_BOT_OPEN;
        } else {
            cursor_y += SHELL_PAD_BOT_CLOSED;
        }

        let card_rect = Rect {
            x: card_x,
            y: card_y,
            w: card_w,
            h: cursor_y - card_y,
        };
        let card_radius = if frame.panel_open {
            CARD_RADIUS
        } else {
            card_rect.h * 0.5
        };

        // 1. Soft multi-pass drop shadow + opaque matte card + 1px border.
        draw_drop_shadow(&mut pm, card_rect, card_radius, pal.light, scale);
        fill_rounded_rect(&mut pm, card_rect, card_radius, hex_color(&pal.bg), scale);
        stroke_rounded_rect(
            &mut pm,
            card_rect,
            card_radius,
            hex_color(&pal.border),
            1.0,
            scale,
        );

        // 2. Search bar (icon, text + caret, right-aligned hint/status pill).
        let bar_y = card_y + SHELL_PAD_TOP;
        let bar_inner_x = inner_x + BAR_PAD_LEFT;
        let bar_inner_right = inner_x + inner_w - BAR_PAD_RIGHT;

        let search_box = Rect {
            x: bar_inner_x,
            y: bar_y + (BAR_H - ICON_BOX) * 0.5,
            w: ICON_BOX,
            h: ICON_BOX,
        };
        self.draw_text_centered_in_box(
            &mut pm,
            SEARCH_GLYPH,
            FONT_PT_ICON,
            FONT_LH_ICON,
            Weight::NORMAL,
            parse_hex_rgb(&pal.faint),
            search_box,
            scale,
        );

        let (pill_text, pill_rgb) = if frame.hint_mode {
            ("hint", parse_hex_rgb(&pal.accent))
        } else if !frame.status_msg.is_empty() {
            (frame.status_msg.as_str(), parse_hex_rgb(&pal.secondary))
        } else {
            ("", [0, 0, 0])
        };

        let mut field_right = bar_inner_right;
        if !pill_text.is_empty() {
            let pill_buf = shape_single_line(
                &mut self.font_system,
                pill_text,
                FONT_PT_META,
                FONT_LH_META,
                Weight::MEDIUM,
            );
            let pill_w = measure_buffer_width(&pill_buf);
            let pill_x = (bar_inner_right - pill_w).max(bar_inner_x + ICON_BOX + BAR_GAP);
            let pill_clip = Rect {
                x: pill_x,
                y: bar_y,
                w: (bar_inner_right - pill_x).max(0.0),
                h: BAR_H,
            };
            let pill_y = bar_y + (BAR_H - FONT_LH_META) * 0.5;
            draw_buffer_clipped(
                &mut self.font_system,
                &mut self.swash_cache,
                &mut pm,
                &pill_buf,
                pill_x,
                pill_y,
                pill_rgb,
                scale,
                pill_clip,
            );
            field_right = (pill_x - BAR_GAP).max(bar_inner_x + ICON_BOX + BAR_GAP);
        }

        let field_x = bar_inner_x + ICON_BOX + BAR_GAP;
        let field_y = bar_y + (BAR_H - FIELD_H) * 0.5;
        let field_rect = Rect {
            x: field_x,
            y: field_y,
            w: (field_right - field_x).max(0.0),
            h: FIELD_H,
        };
        let query_buf = shape_single_line(
            &mut self.font_system,
            local_query,
            FONT_PT_BODY,
            FONT_LH_BODY,
            Weight::MEDIUM,
        );
        let caret_rel_x = caret_offset_in_buffer(&query_buf, local_query, caret_byte);
        let caret_w = 1.75_f32;
        let caret_max_rel = (field_rect.w - caret_w - 1.0).max(0.0);
        let scroll_x = (caret_rel_x - caret_max_rel).max(0.0);
        let query_y = field_rect.y + (field_rect.h - FONT_LH_BODY) * 0.5;
        if !local_query.is_empty() && field_rect.w > 0.0 {
            draw_buffer_clipped(
                &mut self.font_system,
                &mut self.swash_cache,
                &mut pm,
                &query_buf,
                field_rect.x - scroll_x,
                query_y,
                parse_hex_rgb(&pal.fg),
                scale,
                field_rect,
            );
        }
        if field_rect.w >= caret_w {
            let caret_h = 18.0_f32;
            let caret_max_x = (field_rect.right() - caret_w).max(field_rect.x);
            let caret_x = (field_rect.x + caret_rel_x - scroll_x).clamp(field_rect.x, caret_max_x);
            let caret_rect = Rect {
                x: caret_x,
                y: field_rect.y + (field_rect.h - caret_h) * 0.5,
                w: caret_w,
                h: caret_h,
            };
            fill_rounded_rect(&mut pm, caret_rect, caret_w * 0.5, hex_color(&pal.accent), scale);
        }

        // 3. Optional section label, empty state, inline headers, and result rows.
        if let Some(sec_rect) = sec_lbl_rect {
            self.draw_text_left_clipped(
                &mut pm,
                &frame.sec_lbl,
                FONT_PT_META,
                FONT_LH_META,
                Weight::MEDIUM,
                parse_hex_rgb(&pal.muted),
                sec_rect,
                scale,
            );
        }

        if let Some(er) = empty_rect {
            self.draw_text_centered_in_box(
                &mut pm,
                "No results",
                FONT_PT_META,
                FONT_LH_META,
                Weight::NORMAL,
                parse_hex_rgb(&pal.faint),
                er,
                scale,
            );
        }

        for (hr, label) in header_items {
            self.draw_text_left_clipped(
                &mut pm,
                label,
                FONT_PT_META,
                FONT_LH_META,
                Weight::MEDIUM,
                parse_hex_rgb(&pal.muted),
                hr,
                scale,
            );
        }

        let mut row_rects = Vec::with_capacity(row_items.len());
        let row_fg = parse_hex_rgb(&pal.fg);
        let row_muted = parse_hex_rgb(&pal.muted);
        let row_faint = parse_hex_rgb(&pal.faint);
        let row_accent = parse_hex_rgb(&pal.accent);
        let col_row_sel = hex_color(&pal.row_sel);
        let col_hover = hex_color(&pal.surface);
        let col_hint_bg = hex_color(&pal.bar_bg);

        for (vis_i, row, rr) in row_items {
            row_rects.push((row.index, rr));
            let is_sel = row.index == frame.selected;
            let is_hover = !is_sel && hover_row == Some(row.index);
            if is_sel {
                fill_rounded_rect(&mut pm, rr, rr.h * 0.5, col_row_sel, scale);
            } else if is_hover {
                fill_rounded_rect(&mut pm, rr, rr.h * 0.5, col_hover, scale);
            }

            let icon_slot = Rect {
                x: rr.x + BAR_PAD_LEFT,
                y: rr.y + (rr.h - ICON_BOX) * 0.5,
                w: ICON_BOX,
                h: ICON_BOX,
            };

            if frame.hint_mode && vis_i < HINT_LABELS.len() {
                fill_rounded_rect(&mut pm, icon_slot, icon_slot.h * 0.5, col_hint_bg, scale);
                self.draw_text_centered_in_box(
                    &mut pm,
                    HINT_LABELS[vis_i],
                    FONT_PT_META,
                    FONT_LH_META,
                    Weight::MEDIUM,
                    row_accent,
                    icon_slot,
                    scale,
                );
            } else if let Some(icon_pm) = (!row.icon_path.is_empty())
                .then(|| assets.load_icon(&row.icon_path, row.is_premultiplied))
                .flatten()
            {
                if row.is_favicon {
                    let fav_rect = Rect {
                        x: icon_slot.x + (ICON_BOX - FAV_SIZE) * 0.5,
                        y: icon_slot.y + (ICON_BOX - FAV_SIZE) * 0.5,
                        w: FAV_SIZE,
                        h: FAV_SIZE,
                    };
                    draw_pixmap_fit(&mut pm, icon_pm, fav_rect, FAV_RADIUS, scale);
                } else {
                    let ic_rect = Rect {
                        x: icon_slot.x + (ICON_BOX - APP_ICON_SIZE) * 0.5,
                        y: icon_slot.y + (ICON_BOX - APP_ICON_SIZE) * 0.5,
                        w: APP_ICON_SIZE,
                        h: APP_ICON_SIZE,
                    };
                    draw_pixmap_fit(&mut pm, icon_pm, ic_rect, 0.0, scale);
                }
            } else if !row.glyph.is_empty() {
                self.draw_text_centered_in_box(
                    &mut pm,
                    &row.glyph,
                    FONT_PT_ICON,
                    FONT_LH_ICON,
                    Weight::NORMAL,
                    if is_sel { row_fg } else { row_muted },
                    icon_slot,
                    scale,
                );
            }

            let title_x = icon_slot.right() + BAR_GAP;
            let mut cursor_right = rr.right() - BAR_PAD_RIGHT;

            if !row.subtitle.is_empty() {
                let sub_buf = shape_single_line(
                    &mut self.font_system,
                    &row.subtitle,
                    FONT_PT_META,
                    FONT_LH_META,
                    Weight::NORMAL,
                );
                let max_sub_w = inner_w * 0.42;
                let sub_w = measure_buffer_width(&sub_buf).min(max_sub_w);
                let sub_x = (cursor_right - sub_w).max(title_x + 24.0);
                let sub_clip = Rect {
                    x: sub_x,
                    y: rr.y,
                    w: (cursor_right - sub_x).max(0.0),
                    h: rr.h,
                };
                draw_buffer_clipped(
                    &mut self.font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &sub_buf,
                    sub_x,
                    rr.y + (rr.h - FONT_LH_META) * 0.5,
                    if is_sel { row_muted } else { row_faint },
                    scale,
                    sub_clip,
                );
                cursor_right = (sub_x - BAR_GAP).max(title_x);
            }

            if row.pinned {
                let pin_buf = shape_single_line(
                    &mut self.font_system,
                    PIN_GLYPH,
                    FONT_PT_META,
                    FONT_LH_META,
                    Weight::MEDIUM,
                );
                let pin_w = measure_buffer_width(&pin_buf);
                let pin_x = (cursor_right - pin_w).max(title_x);
                let pin_clip = Rect {
                    x: pin_x,
                    y: rr.y,
                    w: (cursor_right - pin_x).max(0.0),
                    h: rr.h,
                };
                draw_buffer_clipped(
                    &mut self.font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &pin_buf,
                    pin_x,
                    rr.y + (rr.h - FONT_LH_META) * 0.5,
                    row_accent,
                    scale,
                    pin_clip,
                );
                cursor_right = (pin_x - BAR_GAP).max(title_x);
            }

            if !row.title.is_empty() && cursor_right > title_x {
                let title_rect = Rect {
                    x: title_x,
                    y: rr.y,
                    w: cursor_right - title_x,
                    h: rr.h,
                };
                self.draw_text_left_clipped(
                    &mut pm,
                    &row.title,
                    FONT_PT_BODY,
                    FONT_LH_BODY,
                    if is_sel {
                        Weight::MEDIUM
                    } else {
                        Weight::NORMAL
                    },
                    row_fg,
                    title_rect,
                    scale,
                );
            }
        }

        swizzle_rgba_to_argb8888(pm.data(), &mut dst[..byte_len]);
        self.main_pixmap = Some(pm);

        MainHitMap {
            card_rect,
            row_rects,
        }
    }

    pub fn render_popout(
        &mut self,
        pop: &UiPopout,
        pal: &UiPalette,
        scale: u32,
        assets: &mut AssetCache,
        dst: &mut [u8],
    ) -> bool {
        if matches!(pop, UiPopout::None) {
            return false;
        }
        let Some((phys_w, phys_h, byte_len)) = checked_buffer_dims(POPOUT_W, POPOUT_H, scale, dst.len())
        else {
            return false;
        };

        let card_x = POPOUT_PAD_X;
        let card_y = SHADOW_TOP;

        let mut pm = match self
            .popout_pixmap
            .take()
            .filter(|p| p.width() == phys_w && p.height() == phys_h)
            .or_else(|| Pixmap::new(phys_w, phys_h))
        {
            Some(p) => p,
            None => return false,
        };
        pm.data_mut().fill(0);

        let rendered = match pop {
            UiPopout::None => false,
            UiPopout::Text { lines, title, dims } => {
                if lines.is_empty() {
                    false
                } else {
                    let count = lines.len().min(POPOUT_TEXT_MAX_LINES);
                    let well_h = POPOUT_TEXT_PAD_Y * 2.0
                        + (count as f32) * POPOUT_TEXT_LINE_H
                        + (count.saturating_sub(1) as f32) * POPOUT_TEXT_LINE_GAP;
                    let card_w = POPOUT_TEXT_W + POPOUT_CARD_PAD * 2.0;
                    let card_h = POPOUT_CARD_PAD
                        + well_h
                        + POPOUT_CARD_GAP
                        + POPOUT_META_H
                        + POPOUT_META_PAD_BOT
                        + POPOUT_CARD_PAD;
                    let card_rect = Rect {
                        x: card_x,
                        y: card_y,
                        w: card_w,
                        h: card_h,
                    };
                    let well_rect = Rect {
                        x: card_x + POPOUT_CARD_PAD,
                        y: card_y + POPOUT_CARD_PAD,
                        w: POPOUT_TEXT_W,
                        h: well_h,
                    };

                    draw_drop_shadow(&mut pm, card_rect, CARD_RADIUS, pal.light, scale);
                    fill_rounded_rect(&mut pm, card_rect, CARD_RADIUS, hex_color(&pal.bg), scale);
                    stroke_rounded_rect(
                        &mut pm,
                        card_rect,
                        CARD_RADIUS,
                        hex_color(&pal.border),
                        1.0,
                        scale,
                    );
                    fill_rounded_rect(
                        &mut pm,
                        well_rect,
                        POPOUT_WELL_RADIUS,
                        hex_color(&pal.bar_bg),
                        scale,
                    );

                    let body_rgb = parse_hex_rgb(&pal.fg);
                    let text_w = (POPOUT_TEXT_W - POPOUT_TEXT_PAD_X * 2.0).max(0.0);
                    for (i, line) in lines.iter().take(count).enumerate() {
                        if line.is_empty() {
                            continue;
                        }
                        let lr = Rect {
                            x: well_rect.x + POPOUT_TEXT_PAD_X,
                            y: well_rect.y
                                + POPOUT_TEXT_PAD_Y
                                + (i as f32) * (POPOUT_TEXT_LINE_H + POPOUT_TEXT_LINE_GAP),
                            w: text_w,
                            h: POPOUT_TEXT_LINE_H,
                        };
                        self.draw_text_left_clipped(
                            &mut pm,
                            line,
                            FONT_PT_META,
                            FONT_LH_META,
                            Weight::NORMAL,
                            body_rgb,
                            lr,
                            scale,
                        );
                    }

                    let meta_rect = Rect {
                        x: well_rect.x,
                        y: well_rect.bottom() + POPOUT_CARD_GAP,
                        w: POPOUT_TEXT_W,
                        h: POPOUT_META_H,
                    };
                    self.draw_popout_meta(&mut pm, meta_rect, title, 28, dims, pal, scale);
                    true
                }
            }
            UiPopout::Image {
                path,
                title,
                dims,
                ..
            } => {
                let Some(thumb) = assets.load_thumb(path, POPOUT_IMG_MAX_W, POPOUT_IMG_MAX_H) else {
                    self.popout_pixmap = Some(pm);
                    return false;
                };
                let (disp_w, disp_h) = fit_aspect(
                    thumb.width() as f32,
                    thumb.height() as f32,
                    POPOUT_IMG_MAX_W as f32,
                    POPOUT_IMG_MAX_H as f32,
                );
                let content_w = disp_w.max(POPOUT_IMG_MIN_W);
                let card_w = content_w + POPOUT_CARD_PAD * 2.0;
                let card_h = POPOUT_CARD_PAD
                    + disp_h
                    + POPOUT_CARD_GAP
                    + POPOUT_META_H
                    + POPOUT_META_PAD_BOT
                    + POPOUT_CARD_PAD;
                let card_rect = Rect {
                    x: card_x,
                    y: card_y,
                    w: card_w,
                    h: card_h,
                };
                let well_rect = Rect {
                    x: card_x + POPOUT_CARD_PAD,
                    y: card_y + POPOUT_CARD_PAD,
                    w: content_w,
                    h: disp_h,
                };
                let img_rect = Rect {
                    x: well_rect.x + (content_w - disp_w) * 0.5,
                    y: well_rect.y,
                    w: disp_w,
                    h: disp_h,
                };

                draw_drop_shadow(&mut pm, card_rect, CARD_RADIUS, pal.light, scale);
                fill_rounded_rect(&mut pm, card_rect, CARD_RADIUS, hex_color(&pal.bg), scale);
                stroke_rounded_rect(
                    &mut pm,
                    card_rect,
                    CARD_RADIUS,
                    hex_color(&pal.border),
                    1.0,
                    scale,
                );
                fill_rounded_rect(
                    &mut pm,
                    well_rect,
                    POPOUT_WELL_RADIUS,
                    hex_color(&pal.bar_bg),
                    scale,
                );
                draw_pixmap_clipped_in_well(
                    &mut pm,
                    thumb,
                    img_rect,
                    well_rect,
                    POPOUT_WELL_RADIUS,
                    scale,
                );

                let meta_rect = Rect {
                    x: well_rect.x,
                    y: well_rect.bottom() + POPOUT_CARD_GAP,
                    w: content_w,
                    h: POPOUT_META_H,
                };
                self.draw_popout_meta(&mut pm, meta_rect, title, 26, dims, pal, scale);
                true
            }
        };

        if rendered {
            swizzle_rgba_to_argb8888(pm.data(), &mut dst[..byte_len]);
        }
        self.popout_pixmap = Some(pm);
        rendered
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_popout_meta(
        &mut self,
        pm: &mut Pixmap,
        meta_rect: Rect,
        title: &str,
        max_title_chars: usize,
        dims: &str,
        pal: &UiPalette,
        scale: u32,
    ) {
        let left_x = meta_rect.x + POPOUT_META_PAD_X;
        let mut right_x = meta_rect.right() - POPOUT_META_PAD_X;

        if !dims.is_empty() {
            let dims_buf = shape_single_line(
                &mut self.font_system,
                dims,
                FONT_PT_META,
                FONT_LH_META,
                Weight::NORMAL,
            );
            let dims_w = measure_buffer_width(&dims_buf);
            let dims_x = (right_x - dims_w).max(left_x + 24.0);
            let dims_clip = Rect {
                x: dims_x,
                y: meta_rect.y,
                w: (right_x - dims_x).max(0.0),
                h: meta_rect.h,
            };
            draw_buffer_clipped(
                &mut self.font_system,
                &mut self.swash_cache,
                pm,
                &dims_buf,
                dims_x,
                meta_rect.y + (meta_rect.h - FONT_LH_META) * 0.5,
                parse_hex_rgb(&pal.muted),
                scale,
                dims_clip,
            );
            right_x = (dims_x - 8.0).max(left_x);
        }

        if right_x > left_x {
            let truncated = truncate_text(title, max_title_chars);
            if !truncated.is_empty() {
                self.draw_text_left_clipped(
                    pm,
                    &truncated,
                    FONT_PT_META,
                    FONT_LH_META,
                    Weight::MEDIUM,
                    parse_hex_rgb(&pal.fg),
                    Rect {
                        x: left_x,
                        y: meta_rect.y,
                        w: right_x - left_x,
                        h: meta_rect.h,
                    },
                    scale,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_left_clipped(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        font_pt: f32,
        line_h: f32,
        weight: Weight,
        rgb: [u8; 3],
        rect: Rect,
        scale: u32,
    ) {
        if text.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let buf = shape_single_line(&mut self.font_system, text, font_pt, line_h, weight);
        draw_buffer_clipped(
            &mut self.font_system,
            &mut self.swash_cache,
            pm,
            &buf,
            rect.x,
            rect.y + (rect.h - line_h) * 0.5,
            rgb,
            scale,
            rect,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_centered_in_box(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        font_pt: f32,
        line_h: f32,
        weight: Weight,
        rgb: [u8; 3],
        rect: Rect,
        scale: u32,
    ) {
        if text.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let buf = shape_single_line(&mut self.font_system, text, font_pt, line_h, weight);
        let tw = measure_buffer_width(&buf);
        let tx = rect.x + (rect.w - tw) * 0.5;
        let ty = rect.y + (rect.h - line_h) * 0.5;
        draw_buffer_clipped(
            &mut self.font_system,
            &mut self.swash_cache,
            pm,
            &buf,
            tx,
            ty,
            rgb,
            scale,
            rect,
        );
    }
}

pub fn compute_popout_origin(disp_w: f32, disp_h: f32) -> (i32, i32) {
    let card_half_w = (PANEL_W as f32 / 2.0) - SHADOW_X;
    let main_card_right = (disp_w / 2.0) + card_half_w;
    let main_card_left = (disp_w / 2.0) - card_half_w;
    let main_top = (disp_h - PANEL_H as f32) / 2.0;
    let right_x = main_card_right + POPOUT_GAP - POPOUT_PAD_X;
    let left_f = if right_x + POPOUT_W as f32 <= disp_w {
        right_x
    } else {
        let alt = main_card_left - POPOUT_GAP - (POPOUT_W as f32 - POPOUT_PAD_X);
        if alt < 0.0 {
            0.0
        } else {
            alt
        }
    };
    let top_f = if main_top < 0.0 { 0.0 } else { main_top };
    (left_f as i32, top_f as i32)
}

/// Swizzles premultiplied `[R, G, B, A]` pixels from `tiny-skia` into little-endian
/// Wayland `wl_shm::Format::Argb8888` (`[B, G, R, A]` premultiplied).
pub(crate) fn swizzle_rgba_to_argb8888(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

fn checked_buffer_dims(log_w: u32, log_h: u32, scale: u32, dst_len: usize) -> Option<(u32, u32, usize)> {
    if scale == 0 {
        return None;
    }
    let phys_w = log_w.checked_mul(scale)?;
    let phys_h = log_h.checked_mul(scale)?;
    let byte_len = (phys_w as usize)
        .checked_mul(phys_h as usize)?
        .checked_mul(4)?;
    if dst_len < byte_len {
        return None;
    }
    Some((phys_w, phys_h, byte_len))
}

#[inline]
fn hex_color(s: &str) -> Color {
    let [r, g, b] = parse_hex_rgb(s);
    Color::from_rgba8(r, g, b, 255)
}

fn fit_aspect(w: f32, h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0);
    }
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let s = (max_w / w).min(max_h / h);
    ((w * s).max(1.0), (h * s).max(1.0))
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn truncate_text(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = s.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match chars.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

fn rounded_rect_path(rect: Rect, radius: f32) -> Option<Path> {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let r = radius.max(0.0).min(rect.w * 0.5).min(rect.h * 0.5);
    if r <= 0.0 {
        let tr = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.w, rect.h)?;
        return Some(PathBuilder::from_rect(tr));
    }
    let x = rect.x;
    let y = rect.y;
    let w = rect.w;
    let h = rect.h;
    let k = r * KAPPA;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_rounded_rect(pm: &mut Pixmap, rect: Rect, radius: f32, color: Color, scale: u32) {
    let Some(path) = rounded_rect_path(rect, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let sf = scale as f32;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_scale(sf, sf), None);
}

fn stroke_rounded_rect(
    pm: &mut Pixmap,
    rect: Rect,
    radius: f32,
    color: Color,
    width: f32,
    scale: u32,
) {
    let hw = width * 0.5;
    let inset = Rect {
        x: rect.x + hw,
        y: rect.y + hw,
        w: (rect.w - width).max(0.0),
        h: (rect.h - width).max(0.0),
    };
    let Some(path) = rounded_rect_path(inset, (radius - hw).max(0.0)) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    let sf = scale as f32;
    pm.stroke_path(&path, &paint, &stroke, Transform::from_scale(sf, sf), None);
}

fn draw_drop_shadow(pm: &mut Pixmap, card: Rect, radius: f32, light: bool, scale: u32) {
    let max_alpha = if light { 0.14_f32 } else { 0.42_f32 };
    let denom = 2.0 * SHADOW_SIGMA * SHADOW_SIGMA;
    let edge = (-(SHADOW_BLUR_MAX_SPREAD * SHADOW_BLUR_MAX_SPREAD) / denom).exp();
    let norm = (1.0 - edge).max(1e-6);
    let mut accum = 0.0_f32;

    for i in 0..SHADOW_PASSES {
        let t = 1.0 - (i as f32 / (SHADOW_PASSES - 1) as f32);
        let spread = t * SHADOW_BLUR_MAX_SPREAD;
        let gauss = ((-(spread * spread) / denom).exp() - edge).max(0.0) / norm;
        let target = max_alpha * gauss;
        let step_a = ((target - accum) / (1.0 - accum)).clamp(0.0, 1.0);
        let a_u8 = (step_a * 255.0).round() as u8;
        if a_u8 == 0 {
            continue;
        }
        let srect = Rect {
            x: card.x - spread,
            y: card.y + SHADOW_DY - spread,
            w: card.w + spread * 2.0,
            h: card.h + spread * 2.0,
        };
        fill_rounded_rect(
            pm,
            srect,
            radius + spread,
            Color::from_rgba8(0, 0, 0, a_u8),
            scale,
        );
        let q = a_u8 as f32 / 255.0;
        accum += q * (1.0 - accum);
    }
}

fn draw_pixmap_fit(pm: &mut Pixmap, src: &Pixmap, dst_rect: Rect, corner_radius: f32, scale: u32) {
    if dst_rect.w <= 0.0 || dst_rect.h <= 0.0 || src.width() == 0 || src.height() == 0 {
        return;
    }
    let sf = scale as f32;
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    if corner_radius <= 0.0 {
        let tf = Transform::from_scale(
            dst_rect.w * sf / src.width() as f32,
            dst_rect.h * sf / src.height() as f32,
        )
        .post_translate(dst_rect.x * sf, dst_rect.y * sf);
        pm.draw_pixmap(0, 0, src.as_ref(), &paint, tf, None);
        return;
    }

    draw_pixmap_clipped_in_well(pm, src, dst_rect, dst_rect, corner_radius, scale);
}

fn draw_pixmap_clipped_in_well(
    pm: &mut Pixmap,
    src: &Pixmap,
    img_rect: Rect,
    well_rect: Rect,
    well_radius: f32,
    scale: u32,
) {
    if img_rect.w <= 0.0 || img_rect.h <= 0.0 || well_rect.w <= 0.0 || well_rect.h <= 0.0 {
        return;
    }
    let sf = scale as f32;
    let ww_px = (well_rect.w * sf).round().max(1.0) as u32;
    let wh_px = (well_rect.h * sf).round().max(1.0) as u32;
    let Some(mut tmp) = Pixmap::new(ww_px, wh_px) else {
        return;
    };
    let Some(mut mask) = Mask::new(ww_px, wh_px) else {
        return;
    };
    let local_well = Rect {
        x: 0.0,
        y: 0.0,
        w: well_rect.w,
        h: well_rect.h,
    };
    if let Some(path) = rounded_rect_path(local_well, well_radius) {
        mask.fill_path(&path, FillRule::Winding, true, Transform::from_scale(sf, sf));
    }

    let tf = Transform::from_scale(
        img_rect.w * sf / src.width() as f32,
        img_rect.h * sf / src.height() as f32,
    )
    .post_translate((img_rect.x - well_rect.x) * sf, (img_rect.y - well_rect.y) * sf);
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    tmp.draw_pixmap(0, 0, src.as_ref(), &paint, tf, Some(&mask));

    let dx_px = (well_rect.x * sf).round() as i32;
    let dy_px = (well_rect.y * sf).round() as i32;
    pm.draw_pixmap(
        dx_px,
        dy_px,
        tmp.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

fn shape_single_line(
    font_system: &mut FontSystem,
    text: &str,
    font_pt: f32,
    line_h: f32,
    weight: Weight,
) -> Buffer {
    let mut buf = Buffer::new(font_system, Metrics::new(font_pt, line_h));
    buf.set_wrap(Wrap::None);
    buf.set_size(None, Some(line_h * 2.0));
    let attrs = Attrs::new()
        .family(Family::Name(FONT_FAMILY))
        .weight(weight);
    buf.set_text(text, &attrs, Shaping::Advanced, None);
    buf.shape_until_scroll(font_system, false);
    buf
}

fn measure_buffer_width(buf: &Buffer) -> f32 {
    let mut w = 0.0_f32;
    for run in buf.layout_runs() {
        w = w.max(run.line_w);
        if let Some(last) = run.glyphs.last() {
            w = w.max(last.x + last.w);
        }
    }
    w
}

fn caret_offset_in_buffer(buf: &Buffer, text: &str, caret_byte: usize) -> f32 {
    let safe = floor_char_boundary(text, caret_byte);
    if safe == 0 {
        return 0.0;
    }
    let Some(run) = buf.layout_runs().next() else {
        return 0.0;
    };
    let mut x = 0.0_f32;
    for glyph in run.glyphs {
        if glyph.end <= safe {
            x = x.max(glyph.x + glyph.w);
        } else if glyph.start < safe {
            let span = (glyph.end - glyph.start).max(1) as f32;
            let frac = (safe - glyph.start) as f32 / span;
            x = x.max(glyph.x + glyph.w * frac);
        }
    }
    if safe == text.len() {
        x = x.max(measure_buffer_width(buf));
    }
    x
}

#[allow(clippy::too_many_arguments)]
fn draw_buffer_clipped(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    pm: &mut Pixmap,
    buf: &Buffer,
    origin_x: f32,
    origin_y: f32,
    rgb: [u8; 3],
    scale: u32,
    clip_log: Rect,
) {
    let sf = scale as f32;
    let pm_w = pm.width() as i32;
    let pm_h = pm.height() as i32;
    let cx0 = (clip_log.x * sf).floor().max(0.0) as i32;
    let cy0 = (clip_log.y * sf).floor().max(0.0) as i32;
    let cx1 = (clip_log.right() * sf).ceil().min(pm_w as f32) as i32;
    let cy1 = (clip_log.bottom() * sf).ceil().min(pm_h as f32) as i32;
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }

    let data = pm.data_mut();
    for run in buf.layout_runs() {
        let base_y = (origin_y + run.line_y) * sf;
        for glyph in run.glyphs {
            let phys = glyph.physical((origin_x * sf, base_y), sf);
            let Some(img) = swash_cache.get_image(font_system, phys.cache_key) else {
                continue;
            };
            let gw = img.placement.width as i32;
            let gh = img.placement.height as i32;
            if gw <= 0 || gh <= 0 {
                continue;
            }
            let gx = phys.x + img.placement.left;
            let gy = phys.y - img.placement.top;

            let [cr, cg, cb] = match glyph.color_opt {
                Some(c) => [c.r(), c.g(), c.b()],
                None => rgb,
            };

            let y_start = 0.max(cy0 - gy);
            let y_end = gh.min(cy1 - gy);
            let x_start = 0.max(cx0 - gx);
            let x_end = gw.min(cx1 - gx);
            if x_start >= x_end || y_start >= y_end {
                continue;
            }

            match img.content {
                SwashContent::Mask => {
                    for oy in y_start..y_end {
                        let dy = (gy + oy) as usize;
                        let src_row = (oy * gw) as usize;
                        for ox in x_start..x_end {
                            let sa = img.data[src_row + ox as usize] as u16;
                            if sa == 0 {
                                continue;
                            }
                            let dx = (gx + ox) as usize;
                            let di = (dy * pm_w as usize + dx) * 4;
                            blend_premul_pixel(
                                &mut data[di..di + 4],
                                ((cr as u16 * sa + 127) / 255) as u8,
                                ((cg as u16 * sa + 127) / 255) as u8,
                                ((cb as u16 * sa + 127) / 255) as u8,
                                sa as u8,
                            );
                        }
                    }
                }
                SwashContent::Color => {
                    for oy in y_start..y_end {
                        let dy = (gy + oy) as usize;
                        let src_row = (oy * gw * 4) as usize;
                        for ox in x_start..x_end {
                            let si = src_row + (ox * 4) as usize;
                            let sa = img.data[si + 3] as u16;
                            if sa == 0 {
                                continue;
                            }
                            let dx = (gx + ox) as usize;
                            let di = (dy * pm_w as usize + dx) * 4;
                            blend_premul_pixel(
                                &mut data[di..di + 4],
                                ((img.data[si] as u16 * sa + 127) / 255) as u8,
                                ((img.data[si + 1] as u16 * sa + 127) / 255) as u8,
                                ((img.data[si + 2] as u16 * sa + 127) / 255) as u8,
                                sa as u8,
                            );
                        }
                    }
                }
                SwashContent::SubpixelMask => {}
            }
        }
    }
}

#[inline]
fn blend_premul_pixel(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 255 {
        dst[0] = sr;
        dst[1] = sg;
        dst[2] = sb;
        dst[3] = 255;
        return;
    }
    let inv = 255u16 - sa as u16;
    dst[0] = sr.saturating_add(((dst[0] as u16 * inv + 127) / 255) as u8);
    dst[1] = sg.saturating_add(((dst[1] as u16 * inv + 127) / 255) as u8);
    dst[2] = sb.saturating_add(((dst[2] as u16 * inv + 127) / 255) as u8);
    dst[3] = sa.saturating_add(((dst[3] as u16 * inv + 127) / 255) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{ICON_PX, THUMB_HDR_BYTES, THUMB_MAGIC};
    use crate::proto::{UiHeader, UiRow};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hemorrhagic-ui-render-{}-{}-{}",
            std::process::id(),
            label,
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dark_palette() -> UiPalette {
        UiPalette {
            light: false,
            bg: "#112233".to_string(),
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

    fn base_frame(panel_open: bool) -> UiFrame {
        UiFrame {
            visible: true,
            panel_open,
            query: String::new(),
            set_query: false,
            hint_mode: false,
            right_accepts: false,
            status_msg: String::new(),
            sec_lbl: String::new(),
            palette: dark_palette(),
            rows: Vec::new(),
            headers: Vec::new(),
            selected: 0,
            scroll_off: 0,
            popout: UiPopout::None,
        }
    }

    fn pixel_at(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * w + x) * 4) as usize;
        [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
    }

    fn write_htm1(path: &PathBuf, w: u32, h: u32, rgba: [u8; 4]) {
        let mut bytes = Vec::with_capacity(THUMB_HDR_BYTES + (w * h * 4) as usize);
        bytes.extend_from_slice(&THUMB_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&w.to_le_bytes());
        bytes.extend_from_slice(&h.to_le_bytes());
        bytes.extend_from_slice(&w.to_le_bytes());
        bytes.extend_from_slice(&h.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        for _ in 0..(w * h) {
            bytes.extend_from_slice(&rgba);
        }
        fs::write(path, &bytes).unwrap();
    }

    fn write_icon(path: &PathBuf, rgba: [u8; 4]) {
        let mut bytes = Vec::with_capacity((ICON_PX * ICON_PX * 4) as usize);
        for _ in 0..(ICON_PX * ICON_PX) {
            bytes.extend_from_slice(&rgba);
        }
        fs::write(path, &bytes).unwrap();
    }

    #[test]
    fn collapsed_pill_draws_opaque_card_and_transparent_backdrop() {
        let mut renderer = Renderer::new();
        let mut assets = AssetCache::new();
        let scale = 1u32;
        let mut dst = vec![0xAAu8; (PANEL_W * PANEL_H * 4) as usize];
        let frame = base_frame(false);

        let hit = renderer.render_main(&frame, "", 0, None, scale, &mut assets, &mut dst);
        assert!(
            (hit.card_rect.h - 48.0).abs() <= 1.0,
            "collapsed pill height should be ~48pt, got {}",
            hit.card_rect.h
        );
        assert!(hit.row_rects.is_empty());

        let cx = (hit.card_rect.x + hit.card_rect.w * 0.5) as u32;
        let cy = (hit.card_rect.y + 4.0) as u32;
        let card_px = pixel_at(&dst, PANEL_W * scale, cx, cy);
        // Wayland Argb8888 LE is [B, G, R, A]: #112233 -> [0x33, 0x22, 0x11, 0xff]
        assert_eq!(card_px, [0x33, 0x22, 0x11, 0xff]);

        let below_px = pixel_at(&dst, PANEL_W * scale, cx, PANEL_H - 10);
        assert_eq!(below_px[3], 0, "backdrop below pill must be transparent");
    }

    #[test]
    fn expanded_eight_section_frame_fits_headroom_with_monotonic_row_rects() {
        let mut renderer = Renderer::new();
        let mut assets = AssetCache::new();
        let scale = 2u32;
        let mut dst = vec![0u8; (PANEL_W * scale * PANEL_H * scale * 4) as usize];

        let section_names = [
            "Windows",
            "Apps",
            "Tabs",
            "Bookmarks",
            "Files",
            "Music",
            "Actions",
            "Web",
        ];
        let mut frame = base_frame(true);
        frame.query = "x".to_string();
        frame.selected = 3;
        frame.scroll_off = 2;
        for (vis_i, sec) in section_names.iter().enumerate() {
            let abs_idx = 2 + vis_i as u64;
            frame.headers.push(UiHeader {
                row: abs_idx,
                label: (*sec).to_string(),
            });
            frame.rows.push(UiRow {
                index: abs_idx,
                title: format!("Item {vis_i} — {sec}"),
                subtitle: format!("sub {vis_i}"),
                glyph: "󰈔".to_string(),
                icon_path: String::new(),
                is_favicon: false,
                is_premultiplied: false,
                pinned: vis_i == 1,
            });
        }

        let hit = renderer.render_main(&frame, "x", 1, Some(4), scale, &mut assets, &mut dst);
        assert_eq!(hit.row_rects.len(), 8);
        assert!(
            hit.card_rect.bottom() <= (PANEL_H - 34) as f32,
            "card bottom {} exceeds headroom {}",
            hit.card_rect.bottom(),
            PANEL_H - 34
        );

        let mut prev_y = hit.card_rect.y;
        for (vis_i, (idx, rect)) in hit.row_rects.iter().enumerate() {
            assert_eq!(*idx, 2 + vis_i as u64);
            assert!(
                rect.y > prev_y,
                "row {vis_i} y={} should be > prev_y={prev_y}",
                rect.y
            );
            assert!(rect.bottom() < hit.card_rect.bottom());
            assert!(rect.contains(rect.x + 10.0, rect.y + 10.0));
            assert!(!rect.contains(rect.x + 10.0, rect.bottom()));
            prev_y = rect.bottom();
        }
    }

    #[test]
    fn renders_popout_text_image_and_none_cleanly() {
        let dir = temp_dir("popout");
        let thumb_path = dir.join("preview.thmb");
        write_htm1(&thumb_path, 220, 140, [0xfe, 0x40, 0x20, 0xff]);

        let mut renderer = Renderer::new();
        let mut assets = AssetCache::new();
        let pal = dark_palette();
        let scale = 1u32;
        let mut dst = vec![0u8; (POPOUT_W * POPOUT_H * 4) as usize];

        assert!(!renderer.render_popout(&UiPopout::None, &pal, scale, &mut assets, &mut dst));

        let txt = UiPopout::Text {
            lines: (0..20).map(|i| format!("Line {i}: preview body")).collect(),
            title: "A very long clipboard text preview title that truncates".to_string(),
            dims: "20L · 420c".to_string(),
        };
        assert!(renderer.render_popout(&txt, &pal, scale, &mut assets, &mut dst));
        // Inside popout card top padding (bg #112233 -> BGRA [0x33, 0x22, 0x11, 0xff])
        assert_eq!(pixel_at(&dst, POPOUT_W, 120, 23), [0x33, 0x22, 0x11, 0xff]);
        // Backdrop outside popout card is transparent
        assert_eq!(pixel_at(&dst, POPOUT_W, POPOUT_W - 2, POPOUT_H - 2)[3], 0);

        let img = UiPopout::Image {
            path: thumb_path.to_str().unwrap().to_string(),
            w: 220,
            h: 140,
            title: "shot.png".to_string(),
            dims: "220×140".to_string(),
        };
        assert!(renderer.render_popout(&img, &pal, scale, &mut assets, &mut dst));
        // Center of image well should contain the swizzled thumb color [0x20, 0x40, 0xfe, 0xff]
        assert_eq!(
            pixel_at(&dst, POPOUT_W, 26 + 8 + 110, 20 + 8 + 70),
            [0x20, 0x40, 0xfe, 0xff]
        );

        let missing_img = UiPopout::Image {
            path: dir.join("missing.thmb").to_str().unwrap().to_string(),
            w: 100,
            h: 100,
            title: "missing.png".to_string(),
            dims: String::new(),
        };
        assert!(!renderer.render_popout(&missing_img, &pal, scale, &mut assets, &mut dst));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compute_popout_origin_matches_popout_blood() {
        assert_eq!(compute_popout_origin(1920.0, 1080.0), (1224, 228));
        assert_eq!(compute_popout_origin(1024.0, 768.0), (0, 72));
    }

    #[test]
    fn swizzles_rgba_to_wayland_argb8888_bgra() {
        let src = [255, 0, 0, 255, 0, 0, 255, 255, 10, 20, 30, 128];
        let mut dst = [0u8; 12];
        swizzle_rgba_to_argb8888(&src, &mut dst);
        assert_eq!(dst, [0, 0, 255, 255, 255, 0, 0, 255, 30, 20, 10, 128]);
    }

    #[test]
    fn drop_buffers_releases_retained_pixmaps_and_allows_rerender() {
        let mut renderer = Renderer::new();
        let mut assets = AssetCache::new();
        let pal = dark_palette();
        let mut main_dst = vec![0u8; (PANEL_W * PANEL_H * 4) as usize];
        let mut pop_dst = vec![0u8; (POPOUT_W * POPOUT_H * 4) as usize];

        let _ = renderer.render_main(&base_frame(false), "", 0, None, 1, &mut assets, &mut main_dst);
        let txt = UiPopout::Text {
            lines: vec!["hello".to_string()],
            title: "t".to_string(),
            dims: "5c".to_string(),
        };
        assert!(renderer.render_popout(&txt, &pal, 1, &mut assets, &mut pop_dst));
        assert!(renderer.has_buffers());

        renderer.drop_buffers();
        assert!(!renderer.has_buffers());

        let hit = renderer.render_main(&base_frame(false), "", 0, None, 1, &mut assets, &mut main_dst);
        assert!(hit.card_rect.h > 40.0);
        assert!(renderer.has_buffers());
    }

    #[test]
    fn handles_utf8_caret_boundaries_icons_hints_and_undersized_dst() {
        let dir = temp_dir("edges");
        let fav_path = dir.join("fav.rgba");
        let icon_path = dir.join("app.rgba");
        write_icon(&fav_path, [0x11, 0xaa, 0xee, 0xff]);
        write_icon(&icon_path, [0xdd, 0x55, 0x22, 0xff]);

        let mut renderer = Renderer::new();
        let mut assets = AssetCache::new();
        let mut frame = base_frame(true);
        frame.hint_mode = true;
        frame.status_msg = "saved".to_string();
        frame.rows.push(UiRow {
            index: 0,
            title: "Hinted".to_string(),
            subtitle: "sub".to_string(),
            glyph: "󰈔".to_string(),
            icon_path: String::new(),
            is_favicon: false,
            is_premultiplied: false,
            pinned: true,
        });
        frame.rows.push(UiRow {
            index: 1,
            title: "Favicon".to_string(),
            subtitle: "example.com".to_string(),
            glyph: "󰈔".to_string(),
            icon_path: fav_path.to_str().unwrap().to_string(),
            is_favicon: true,
            is_premultiplied: false,
            pinned: false,
        });
        frame.rows.push(UiRow {
            index: 2,
            title: "App".to_string(),
            subtitle: "app".to_string(),
            glyph: "󰈔".to_string(),
            icon_path: icon_path.to_str().unwrap().to_string(),
            is_favicon: false,
            is_premultiplied: false,
            pinned: false,
        });

        let mut dst = vec![0u8; (PANEL_W * PANEL_H * 4) as usize];
        // Mid-codepoint caret_byte inside multi-byte UTF-8 string must not panic
        let hit = renderer.render_main(&frame, "a🚀中b ", 2, None, 1, &mut assets, &mut dst);
        assert_eq!(hit.row_rects.len(), 3);

        frame.hint_mode = false;
        let hit2 = renderer.render_main(&frame, "a🚀中b ", 999, None, 1, &mut assets, &mut dst);
        assert_eq!(hit2.row_rects.len(), 3);

        // Favicon center pixel should reflect swizzled #11aaee -> [0xee, 0xaa, 0x11, 0xff]
        let r1 = hit2.row_rects[1].1;
        let fav_cx = (r1.x + 10.0 + 11.0) as u32;
        let fav_cy = (r1.y + 18.0) as u32;
        assert_eq!(
            pixel_at(&dst, PANEL_W, fav_cx, fav_cy),
            [0xee, 0xaa, 0x11, 0xff]
        );
        // Favicon rounded-square corner (radius 5px) must stay card bg (#112233), not favicon color
        let fav_corner = pixel_at(&dst, PANEL_W, (r1.x + 12.0) as u32, (r1.y + 9.0) as u32);
        assert_eq!(fav_corner, [0x33, 0x22, 0x11, 0xff]);

        // App icon center pixel should reflect swizzled #dd5522 -> [0x22, 0x55, 0xdd, 0xff]
        let r2 = hit2.row_rects[2].1;
        let app_cx = (r2.x + 10.0 + 11.0) as u32;
        let app_cy = (r2.y + 18.0) as u32;
        assert_eq!(
            pixel_at(&dst, PANEL_W, app_cx, app_cy),
            [0x22, 0x55, 0xdd, 0xff]
        );

        // Undersized dst buffer must fail gracefully without panicking
        let mut tiny = [0u8; 16];
        let hit_tiny = renderer.render_main(&frame, "x", 1, None, 1, &mut assets, &mut tiny);
        assert!(hit_tiny.row_rects.is_empty());
        assert!(!renderer.render_popout(
            &UiPopout::Text {
                lines: vec!["x".to_string()],
                title: "t".to_string(),
                dims: "1c".to_string(),
            },
            &dark_palette(),
            1,
            &mut assets,
            &mut tiny
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caret_offset_advances_across_trailing_space_and_utf8() {
        let mut fs_sys = FontSystem::new();
        let buf_no_sp = shape_single_line(&mut fs_sys, "abc", FONT_PT_BODY, FONT_LH_BODY, Weight::MEDIUM);
        let buf_sp = shape_single_line(&mut fs_sys, "abc ", FONT_PT_BODY, FONT_LH_BODY, Weight::MEDIUM);
        let x_end = caret_offset_in_buffer(&buf_no_sp, "abc", 3);
        let x_sp = caret_offset_in_buffer(&buf_sp, "abc ", 4);
        assert!(x_sp > x_end, "trailing space should advance caret: {x_sp} vs {x_end}");

        let s = "a中b";
        let buf_u = shape_single_line(&mut fs_sys, s, FONT_PT_BODY, FONT_LH_BODY, Weight::MEDIUM);
        let x_a = caret_offset_in_buffer(&buf_u, s, 1);
        let x_mid = caret_offset_in_buffer(&buf_u, s, 2);
        let x_after_cjk = caret_offset_in_buffer(&buf_u, s, 4);
        assert!((x_mid - x_a).abs() < 1e-3, "mid-UTF8 byte floors to char boundary");
        assert!(x_after_cjk > x_a, "caret after CJK char advances: {x_after_cjk} vs {x_a}");
    }

    #[test]
    fn long_status_msg_skips_caret_without_clamp_panic() {
        let mut renderer = Renderer::new();
        let mut assets = AssetCache::new();
        let mut dst = vec![0u8; (PANEL_W * PANEL_H * 4) as usize];

        let mut frame = base_frame(false);
        frame.status_msg = "status-message-overflow ".repeat(30);

        let hit_empty = renderer.render_main(&frame, "", 0, None, 1, &mut assets, &mut dst);
        assert!((hit_empty.card_rect.h - 48.0).abs() <= 1.0);

        // With field collapsed to width 0, no accent caret pixel (#89b4fa -> BGRA [0xfa, 0xb4, 0x89, 0xff]) should be drawn.
        let accent_bgra = [0xfa, 0xb4, 0x89, 0xff];
        let bar_y0 = (hit_empty.card_rect.y + SHELL_PAD_TOP) as u32;
        let bar_y1 = bar_y0 + BAR_H as u32;
        for y in bar_y0..bar_y1 {
            for x in (hit_empty.card_rect.x as u32)..(hit_empty.card_rect.right() as u32) {
                assert_ne!(
                    pixel_at(&dst, PANEL_W, x, y),
                    accent_bgra,
                    "unexpected caret pixel at ({x}, {y}) when field width is 0"
                );
            }
        }

        frame.panel_open = true;
        let hit_nonempty =
            renderer.render_main(&frame, "hello world", 11, None, 1, &mut assets, &mut dst);
        assert!(hit_nonempty.card_rect.h > 48.0);
    }
}
