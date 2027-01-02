use serde::{Deserialize, Serialize};
use tiny_skia::Color;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPalette {
    pub light: bool,
    pub bg: String,
    pub bar_bg: String,
    pub surface: String,
    pub row_sel: String,
    pub fg: String,
    pub muted: String,
    pub faint: String,
    pub border: String,
    pub border_hi: String,
    pub accent: String,
    pub secondary: String,
    pub warm: String,
    pub alert: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiRow {
    pub index: u64,
    pub title: String,
    pub subtitle: String,
    pub glyph: String,
    pub icon_path: String,
    pub is_favicon: bool,
    pub is_premultiplied: bool,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHeader {
    pub row: u64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiPopout {
    None,
    Image {
        path: String,
        w: u64,
        h: u64,
        title: String,
        dims: String,
    },
    Text {
        lines: Vec<String>,
        title: String,
        dims: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFrame {
    pub visible: bool,
    pub panel_open: bool,
    pub query: String,
    pub set_query: bool,
    pub hint_mode: bool,
    pub right_accepts: bool,
    pub status_msg: String,
    pub sec_lbl: String,
    pub palette: UiPalette,
    pub rows: Vec<UiRow>,
    pub headers: Vec<UiHeader>,
    pub selected: u64,
    pub scroll_off: u64,
    pub popout: UiPopout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DaemonMsg {
    Frame(UiFrame),
    Hide,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum UiEvent {
    #[serde(rename = "ui_hello")]
    Hello {
        disp_w: f32,
        disp_h: f32,
        scale: u32,
    },
    Display {
        disp_w: f32,
        disp_h: f32,
        scale: u32,
    },
    Query {
        value: String,
    },
    Move {
        delta: i64,
        wrap: bool,
    },
    SetScope {
        scope: String,
        toggle: bool,
    },
    ActivateSlot {
        slot: u64,
    },
    ToggleHint,
    TogglePin,
    Activate {
        shift: bool,
        ctrl: bool,
    },
    ClickRow {
        index: u64,
    },
    ClickBackdrop,
    DrillIn,
    StepUp,
    BackspaceEmpty,
    ClearQuery,
    CloseSelected,
    OpenEditor,
    OpenTerminal,
    CopySelected {
        path_only: bool,
    },
    ReloadIndex,
    Quit,
}

pub fn parse_daemon_msg(line: &str) -> Result<DaemonMsg, serde_json::Error> {
    serde_json::from_str(line.trim())
}

pub fn encode_ui_event(ev: &UiEvent) -> Result<String, serde_json::Error> {
    serde_json::to_string(ev)
}

#[inline]
fn decode_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
fn decode_hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((decode_hex_nibble(hi)? << 4) | decode_hex_nibble(lo)?)
}

/// Parses `"#rrggbb"` or `"rrggbb"` into `[r, g, b]`, returning `[0, 0, 0]` on malformed input.
pub fn parse_hex_rgb(s: &str) -> [u8; 3] {
    let bytes = s.trim().as_bytes();
    let hex = bytes.strip_prefix(b"#").unwrap_or(bytes);
    if hex.len() != 6 {
        return [0, 0, 0];
    }
    let Some(r) = decode_hex_byte(hex[0], hex[1]) else {
        return [0, 0, 0];
    };
    let Some(g) = decode_hex_byte(hex[2], hex[3]) else {
        return [0, 0, 0];
    };
    let Some(b) = decode_hex_byte(hex[4], hex[5]) else {
        return [0, 0, 0];
    };
    [r, g, b]
}

pub fn parse_hex_color(s: &str) -> Color {
    parse_hex_color_alpha(s, 255)
}

pub fn parse_hex_color_alpha(s: &str, alpha: u8) -> Color {
    let [r, g, b] = parse_hex_rgb(s);
    Color::from_rgba8(r, g, b, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deserializes_full_frame_message() {
        let raw = r##"{
            "t": "frame",
            "visible": true,
            "panel_open": true,
            "query": "hello \"world\"\n",
            "set_query": true,
            "hint_mode": false,
            "right_accepts": true,
            "status_msg": "ok\t1",
            "sec_lbl": "Unified",
            "palette": {
                "light": false,
                "bg": "#11111b",
                "bar_bg": "#181825",
                "surface": "#1e1e2e",
                "row_sel": "#313244",
                "fg": "#cdd6f4",
                "muted": "#a6adc8",
                "faint": "#6c7086",
                "border": "#45475a",
                "border_hi": "#89b4fa",
                "accent": "#89b4fa",
                "secondary": "#a6e3a1",
                "warm": "#fab387",
                "alert": "#f38ba8"
            },
            "rows": [
                {
                    "index": 0,
                    "title": "Main.rs",
                    "subtitle": "~/src/main.rs",
                    "glyph": "󰈔",
                    "icon_path": "/tmp/icon.rgba",
                    "is_favicon": true,
                    "is_premultiplied": false,
                    "pinned": true
                }
            ],
            "headers": [
                { "row": 0, "label": "Files" }
            ],
            "selected": 0,
            "scroll_off": 0,
            "popout": {
                "kind": "text",
                "lines": ["first", "second"],
                "title": "Preview",
                "dims": "2 lines"
            }
        }"##;

        let msg = parse_daemon_msg(raw).expect("valid frame JSON");
        match msg {
            DaemonMsg::Frame(f) => {
                assert!(f.visible);
                assert!(f.panel_open);
                assert_eq!(f.query, "hello \"world\"\n");
                assert!(f.set_query);
                assert!(!f.hint_mode);
                assert!(f.right_accepts);
                assert_eq!(f.status_msg, "ok\t1");
                assert_eq!(f.sec_lbl, "Unified");
                assert!(!f.palette.light);
                assert_eq!(f.palette.bg, "#11111b");
                assert_eq!(f.palette.alert, "#f38ba8");
                assert_eq!(f.rows.len(), 1);
                assert_eq!(f.rows[0].index, 0);
                assert_eq!(f.rows[0].title, "Main.rs");
                assert_eq!(f.rows[0].subtitle, "~/src/main.rs");
                assert_eq!(f.rows[0].glyph, "󰈔");
                assert_eq!(f.rows[0].icon_path, "/tmp/icon.rgba");
                assert!(f.rows[0].is_favicon);
                assert!(!f.rows[0].is_premultiplied);
                assert!(f.rows[0].pinned);
                assert_eq!(f.headers.len(), 1);
                assert_eq!(f.headers[0].row, 0);
                assert_eq!(f.headers[0].label, "Files");
                assert_eq!(f.selected, 0);
                assert_eq!(f.scroll_off, 0);
                assert_eq!(
                    f.popout,
                    UiPopout::Text {
                        lines: vec!["first".to_string(), "second".to_string()],
                        title: "Preview".to_string(),
                        dims: "2 lines".to_string(),
                    }
                );
            }
            other => panic!("expected Frame, got {other:?}"),
        }
    }

    #[test]
    fn deserializes_popout_none_and_image_and_control_msgs() {
        let img_json = r##"{
            "t": "frame",
            "visible": true,
            "panel_open": true,
            "query": "",
            "set_query": false,
            "hint_mode": false,
            "right_accepts": false,
            "status_msg": "",
            "sec_lbl": "Files",
            "palette": {
                "light": true,
                "bg": "#eff1f5",
                "bar_bg": "#e6e9ef",
                "surface": "#ccd0da",
                "row_sel": "#bcc0cc",
                "fg": "#4c4f69",
                "muted": "#5c5f77",
                "faint": "#8c8fa1",
                "border": "#acb0be",
                "border_hi": "#1e66f5",
                "accent": "#1e66f5",
                "secondary": "#40a02b",
                "warm": "#fe640b",
                "alert": "#d20f39"
            },
            "rows": [],
            "headers": [],
            "selected": 0,
            "scroll_off": 0,
            "popout": {
                "kind": "image",
                "path": "/tmp/a.thmb",
                "w": 396,
                "h": 240,
                "title": "photo.png",
                "dims": "1920x1080"
            }
        }"##;
        match parse_daemon_msg(img_json).unwrap() {
            DaemonMsg::Frame(f) => {
                assert!(f.palette.light);
                assert_eq!(
                    f.popout,
                    UiPopout::Image {
                        path: "/tmp/a.thmb".to_string(),
                        w: 396,
                        h: 240,
                        title: "photo.png".to_string(),
                        dims: "1920x1080".to_string(),
                    }
                );
            }
            _ => panic!("expected Frame"),
        }

        let mut v: serde_json::Value = serde_json::from_str(img_json).unwrap();
        v["popout"] = json!({"kind": "none"});
        match parse_daemon_msg(&v.to_string()).unwrap() {
            DaemonMsg::Frame(f) => assert_eq!(f.popout, UiPopout::None),
            _ => panic!("expected Frame"),
        }

        assert_eq!(parse_daemon_msg(r#"{"t":"hide"}"#).unwrap(), DaemonMsg::Hide);
        assert_eq!(parse_daemon_msg(r#"{"t":"quit"}"#).unwrap(), DaemonMsg::Quit);
    }

    #[test]
    fn serializes_all_ui_event_variants_matching_proto_blood() {
        let cases: Vec<(UiEvent, serde_json::Value)> = vec![
            (
                UiEvent::Hello {
                    disp_w: 2560.0,
                    disp_h: 1440.0,
                    scale: 2,
                },
                json!({"t": "ui_hello", "disp_w": 2560.0, "disp_h": 1440.0, "scale": 2}),
            ),
            (
                UiEvent::Display {
                    disp_w: 3840.0,
                    disp_h: 2160.0,
                    scale: 2,
                },
                json!({"t": "display", "disp_w": 3840.0, "disp_h": 2160.0, "scale": 2}),
            ),
            (
                UiEvent::Query {
                    value: "hello \"world\"".to_string(),
                },
                json!({"t": "query", "value": "hello \"world\""}),
            ),
            (
                UiEvent::Move {
                    delta: -1,
                    wrap: true,
                },
                json!({"t": "move", "delta": -1, "wrap": true}),
            ),
            (
                UiEvent::SetScope {
                    scope: "windows".to_string(),
                    toggle: true,
                },
                json!({"t": "set_scope", "scope": "windows", "toggle": true}),
            ),
            (
                UiEvent::ActivateSlot { slot: 3 },
                json!({"t": "activate_slot", "slot": 3}),
            ),
            (UiEvent::ToggleHint, json!({"t": "toggle_hint"})),
            (UiEvent::TogglePin, json!({"t": "toggle_pin"})),
            (
                UiEvent::Activate {
                    shift: true,
                    ctrl: false,
                },
                json!({"t": "activate", "shift": true, "ctrl": false}),
            ),
            (
                UiEvent::ClickRow { index: 4 },
                json!({"t": "click_row", "index": 4}),
            ),
            (UiEvent::ClickBackdrop, json!({"t": "click_backdrop"})),
            (UiEvent::DrillIn, json!({"t": "drill_in"})),
            (UiEvent::StepUp, json!({"t": "step_up"})),
            (UiEvent::BackspaceEmpty, json!({"t": "backspace_empty"})),
            (UiEvent::ClearQuery, json!({"t": "clear_query"})),
            (UiEvent::CloseSelected, json!({"t": "close_selected"})),
            (UiEvent::OpenEditor, json!({"t": "open_editor"})),
            (UiEvent::OpenTerminal, json!({"t": "open_terminal"})),
            (
                UiEvent::CopySelected { path_only: true },
                json!({"t": "copy_selected", "path_only": true}),
            ),
            (UiEvent::ReloadIndex, json!({"t": "reload_index"})),
            (UiEvent::Quit, json!({"t": "quit"})),
        ];

        for (ev, expected) in cases {
            let line = encode_ui_event(&ev).expect("serialize UiEvent");
            assert!(
                !line.contains('\n'),
                "NDJSON line must not contain newline: {line}"
            );
            let parsed: serde_json::Value = serde_json::from_str(&line).expect("valid JSON");
            assert_eq!(parsed, expected);
        }
    }

    #[test]
    fn parses_hex_colors_safely() {
        assert_eq!(parse_hex_rgb("#1e1e2e"), [0x1e, 0x1e, 0x2e]);
        assert_eq!(parse_hex_rgb("#FF8000"), [0xff, 0x80, 0x00]);
        assert_eq!(parse_hex_rgb("89b4fa"), [0x89, 0xb4, 0xfa]);
        assert_eq!(parse_hex_rgb(""), [0, 0, 0]);
        assert_eq!(parse_hex_rgb("#12345"), [0, 0, 0]);
        assert_eq!(parse_hex_rgb("#zzzzzz"), [0, 0, 0]);
        assert_eq!(parse_hex_rgb("#éé"), [0, 0, 0]);

        let c = parse_hex_color("#ff8000");
        assert_eq!(c, Color::from_rgba8(255, 128, 0, 255));
        let ca = parse_hex_color_alpha("#ff8000", 128);
        assert_eq!(ca, Color::from_rgba8(255, 128, 0, 128));
    }
}
