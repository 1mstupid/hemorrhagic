# Thin Resident Rust `wl_shm` UI + Headless Blood Daemon Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Drop `pkg/ui` + `wgpu-native` + Mesa Vulkan from Hemorrhagic by splitting it into a headless Blood `std.sys.Poll` daemon (`hemorrhagic-daemon`) and a thin resident Rust `wl_shm` Wayland frontend (`hemorrhagic-ui`), cutting combined idle RSS from ~92 MB to ~15–20 MB with `<2–3 ms` reveal and full visual/functional parity.

**Architecture:** Blood (`package.blood` using only `fuzzy` + `walk`) retains all ~9,500 lines of indexing, ranking, Hyprland/CDP/MPD clients, async DNS, shell completion, frecency, pins, actions, and disk-cached icon/preview decoding, speaking newline-delimited JSON (NDJSON) over `$XDG_RUNTIME_DIR/hemorrhagic.sock` to `ui-rs/` (`hemorrhagic-ui`). The Rust client uses `smithay-client-toolkit` + `calloop` + `tiny-skia` + `cosmic-text` to draw the floating matte pill/card, dynamic inline sections, hints, and non-focusing side preview popout into `wl_shm` buffers, destroying all pixel buffers and image caches on hide.

**Tech Stack:** Blood `v0.0.30` (`std.sys.Poll`, `std.sys.Unix`, `std.sys.Net`, `std.sys.Dns`, `fuzzy`, `walk`), Rust stable (`smithay-client-toolkit`, `calloop`, `tiny-skia`, `cosmic-text`, `serde`, `serde_json`), Nix flake (`buildRustPackage`).

**Spec:** `docs/superpowers/specs/2027-01-01-rust-wl-shm-ui-design.md`

## Global Constraints

- Blood `v0.0.30`; `package.blood` must depend ONLY on `fuzzy` and `walk` (zero `ui`, `wgpu-native`, Vulkan, or C UI FFI).
- `rank_scoped_full` must stay pure synchronous for `--bench`; `hemorrhagic --bench` must remain sub-millisecond (~300–400 µs/query).
- Zero GPU/Vulkan/OpenGL/GTK/Qt dependencies in either `hemorrhagic-daemon` or `hemorrhagic-ui`.
- On `Hide`, `hemorrhagic-ui` must destroy both layer-shell surfaces, drop `wl_shm` `SlotPool` + `Pixmap` allocations, and clear its loaded icon/thumbnail cache.
- Existing CLI (`hemorrhagic daemon|toggle|show|hide|reload|quit|--bench`, `[scope]`, `[--hints]`) and NixOS module (`programs.hemorrhagic.enable`) must remain 100% backward-compatible.
- Always remove stale `./result` before running `blood`, and verify pure Nix builds with `nix build --out-link /tmp/hemorrhagic-result`.

## Review Focus

- **Straight vs premultiplied RGBA alpha for icons/thumbnails vs CBDT emojis:** `icons.blood` (`magick`) and `actions.blood` (`HTM1` `.thmb`) produce straight RGBA while `emoji.blood` produces premultiplied RGBA; `tiny-skia::Pixmap` requires premultiplied RGBA, so double-premultiplying emojis or skipping premultiplication on straight icons produces dark/corrupt halos (pinned in Task 1 and Task 5).
- **Partial/chunked NDJSON socket reads and backpressure (`EAGAIN`) on both Blood and Rust sides:** Large frames (8 rows + 17 wrapped popout lines) or rapid keystroke bursts can split across `recv` boundaries or fill socket buffers; both sides must buffer partial lines and drain `outbox` on `Writable` readiness without blocking or dropping frames (pinned in Task 2 and Task 4).
- **Stale/corrupt `.rgba` or `HTM1` `.thmb` files on disk:** `hemorrhagic-ui` reads disk paths supplied by the daemon; a truncated file, bad magic, or mismatched `w * h * 4` length must fall back cleanly to the Nerd Font glyph (or hide the popout image) without panicking or allocating huge buffers (pinned in Task 5).
- **Query desync between Rust local caret editing and Blood programmatic query replacements (`jk` strip, Shell completion accept, `Ctrl+u`, blank-bar `Up` recall, scope switch):** The UI must only overwrite its local input buffer (placing caret at end) when the daemon frame sets `set_query: true`, and must ignore stale echo frames so fast typing never loses characters or jumps the caret (pinned in Task 4 and Task 7).
- **UI crash / compositor restart / `Hide` cleanup while hidden:** If `hemorrhagic-ui` disconnects unexpectedly, `hemorrhagic-daemon` must clean up its dead client fd without spinning `epoll` at 100% CPU and respawn `hemorrhagic-ui` cleanly on the next `toggle`/`show`, while `Hide` releases all `wl_shm` buffers and `quit` terminates both processes cleanly (pinned in Task 4, Task 7, and Task 8).

---

### Task 1: Decouple `theme.blood`, `icons.blood`, and `emoji.blood` from `pkg/ui`

**Files:**
- Modify: `theme.blood`
- Modify: `icons.blood`
- Modify: `emoji.blood`

**Interfaces:**
- Consumes: existing `Rgb`, `parse_colors_ini`, `load_or_decode_icon_rgba`, `load_or_fetch_favicon_rgba`, `load_or_decode_emoji_rgba`
- Produces:
  - `Palette` using pure `Rgb` fields (zero `ui.Color` references) + `pub fn rgb_to_hex(c: Rgb) -> str`
  - `pub fn ensure_icon_rgba_path(src_path: str, home: str) -> str needs { std.sys.Fs, std.sys.Process }` in `icons.blood`
  - `pub fn ensure_favicon_rgba_path(key: str, fav_url: str, page_url: str, dom: str, home: str) -> str needs { std.sys.Fs, std.sys.Process, std.sys.Net }` in `icons.blood`
  - `pub fn ensure_emoji_rgba_path(ef: EmojiFontIndex, emoji: str, home: str) -> str needs { std.sys.Fs }` in `emoji.blood`

- [ ] **Step 1: Write failing tests in `theme.blood`, `icons.blood`, and `emoji.blood`**

1. In `theme.blood`: assert `rgb_to_hex(Rgb { r: 250u8, g: 189u8, b: 47u8 }) == "#fabd2f"`, `Palette` fields are pure `Rgb` (`dark.accent.r == 250u8`), and `theme.blood` compiles with zero `ui.` symbols.
2. In `icons.blood`: test `ensure_icon_rgba_path` returns the cached `~/.cache/hemorrhagic/icons/<hash>.rgba` path when a valid `7744`-byte cache file exists and `""` on empty input.
3. In `emoji.blood`: test `ensure_emoji_rgba_path` returns the cached `.rgba` path for a pre-populated cache file in `MemFs` (and document/verify that emoji cache files are premultiplied RGBA while icon/favicon cache files are straight RGBA).

- [ ] **Step 2: Run tests to verify they fail**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL (`rgb_to_hex`, `ensure_icon_rgba_path`, `ensure_emoji_rgba_path` undefined).

- [ ] **Step 3: Implement pure-`Rgb` `Palette` and disk-path icon/favicon/emoji helpers**

- Replace `ui.Color` with `Rgb` across `theme.blood` (remove `to_color`, add `rgb_to_hex(c: Rgb) -> str`). Temporarily add a 1-line `rgb_to_ui_color` bridge in `main.blood` so the repo stays green until Task 4 removes `ui` from `main.blood`.
- Add `ensure_icon_rgba_path` and `ensure_favicon_rgba_path` in `icons.blood` and `ensure_emoji_rgba_path` in `emoji.blood`: if the `7744`-byte cache file already exists, return its path immediately without reading pixels into Blood heap; otherwise decode/save it and return the cache path (or `""` on failure).

- [ ] **Step 4: Run tests to verify they pass**

Run: `rm -f ./result && nix develop --command sh -c 'blood check . && blood test .'`
Expected: `ok: check` and all tests passing (`0` failed).

- [ ] **Step 5: Commit**

```bash
git add -- theme.blood icons.blood emoji.blood main.blood
git commit -m "refactor(theme,icons,emoji): decouple palette from pkg/ui and expose cached RGBA file paths" -- theme.blood icons.blood emoji.blood main.blood
```

---

### Task 2: Blood NDJSON Wire Protocol (`proto.blood`)

**Files:**
- Create: `proto.blood`
- Modify: `ipc.blood` (recognize `ui-hello` / `{"t":"ui_hello",...}` handshake cleanly alongside CLI commands)

**Interfaces:**
- Consumes: `Palette`, `Rgb`, `rgb_to_hex`, `QueryMode`, `parse_ipc_scope`, `ipc_scope_token`
- Produces:
  - `pub struct UiRow { pub index: u64, pub title: str, pub subtitle: str, pub glyph: str, pub icon_path: str, pub is_favicon: bool, pub is_premultiplied: bool, pub pinned: bool }`
  - `pub struct UiHeader { pub row: u64, pub label: str }`
  - `pub enum UiPopout { None, Image { path: str, w: u64, h: u64, title: str, dims: str }, Text { lines: Vec<str>, title: str, dims: str } }`
  - `pub struct UiFrame { pub visible: bool, pub panel_open: bool, pub query: str, pub set_query: bool, pub hint_mode: bool, pub right_accepts: bool, pub status_msg: str, pub sec_lbl: str, pub pal: Palette, pub rows: Vec<UiRow>, pub headers: Vec<UiHeader>, pub selected: u64, pub scroll_off: u64, pub popout: UiPopout }`
  - `pub enum UiEvent { Hello { disp_w: f32, disp_h: f32, scale: u32 }, Display { disp_w: f32, disp_h: f32, scale: u32 }, Query { value: str }, Move { delta: i64, wrap: bool }, SetScope { scope: QueryMode, toggle: bool }, ActivateSlot { slot: u64 }, ToggleHint, TogglePin, Activate { shift: bool, ctrl: bool }, ClickRow { index: u64 }, ClickBackdrop, DrillIn, StepUp, BackspaceEmpty, ClearQuery, CloseSelected, OpenEditor, OpenTerminal, CopySelected { path_only: bool }, ReloadIndex, Quit }`
  - `pub fn serialize_ui_frame(frame: UiFrame) -> str`
  - `pub fn serialize_ui_cmd(cmd: str) -> str` (`"hide"`, `"quit"`)
  - `pub fn parse_ui_event_line(line: str) -> Option<UiEvent>`
  - `pub struct LineConn { pub inbox: std.bytes.Bytes, pub outbox: std.bytes.Bytes }` with `pub fn line_conn_take_lines(mut c: LineConn) -> Vec<str>` (handles arbitrary partial/chunked reads cleanly)

- [ ] **Step 1: Write failing tests in `proto.blood`**

Test:
1. `serialize_ui_frame` emits single-line valid JSON (no raw `\n` inside JSON values), escapes quotes/backslashes/control chars in titles, subtitles, paths, and popout text lines, and round-trips through `std.json.Cursor`.
2. `parse_ui_event_line` parses every `UiEvent` variant (`ui_hello`, `display`, `query`, `move`, `set_scope`, `activate_slot`, `activate`, `click_row`, `click_backdrop`, `copy_selected`, etc.) and returns `.None` on malformed JSON or unknown `"t"`.
3. `line_conn_take_lines` reassembles lines split across 3 partial byte pushes, strips `\r\n`, and retains trailing incomplete bytes in `inbox`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL (definitions missing).

- [ ] **Step 3: Implement `proto.blood` and `ipc.blood` handshake recognition**

Implement `UiFrame`, `UiEvent`, JSON serializer (`std.bytes.Bytes` + `proto_json_escape`), `std.json.Cursor` event parser, and `LineConn` line framing (following Blood's `kqueue_server.blood` `Conn` pattern).

- [ ] **Step 4: Run tests to verify they pass**

Run: `rm -f ./result && nix develop --command sh -c 'blood check . && blood test .'`
Expected: `ok: check` and all tests passing (`0` failed).

- [ ] **Step 5: Commit**

```bash
git add -- proto.blood ipc.blood
git commit -m "feat(proto): add NDJSON daemon-to-UI wire protocol and chunked LineConn framing" -- proto.blood ipc.blood
```

---

### Task 3: Headless Preview Popout Controller in `popout.blood`

**Files:**
- Modify: `popout.blood`

**Interfaces:**
- Consumes: `UiPopout` from `proto.blood`, `thumb_cache_path` / `save_thumb_cache` / `load_thumb_cache` from `actions.blood`
- Produces:
  - `pub struct HeadlessPopout` (no `ui.Window`, `ui.Scene`, or `ui.ImageId`)
  - `pub fn make_headless_popout() -> HeadlessPopout`
  - `pub fn clear_headless_popout(mut pop: HeadlessPopout)`
  - `pub fn sync_headless_popout(mut pop: HeadlessPopout, req_ch: std.sync.Channel<PreviewReq>, res_ch: std.sync.Channel<PreviewRes>, latest_gen: std.sync.Atomic<u64>, sel_opt: Option<Entry>, home: str) -> (UiPopout, bool)` (returns current `UiPopout` snapshot and `changed: bool`)

- [ ] **Step 1: Write failing tests in `popout.blood`**

Test `sync_headless_popout`:
1. Selecting a non-previewable entry returns `(UiPopout.None, _)`.
2. Selecting a long `.Clipboard` text entry returns `UiPopout.Text { lines, title, dims }` wrapped cleanly via `wrap_preview_text` with `changed == true`, and repeating the same selection returns `changed == false`.
3. Selecting an entry with an existing valid `HTM1` `.thmb` cache file returns `UiPopout.Image { path, w, h, title, dims }` immediately without dispatching a background job; receiving a `PreviewRes` from `res_ch` emits `UiPopout.Image` with the saved `.thmb` cache path and `changed == true`.
4. Keep `compute_popout_origin` and `wrap_preview_text` tests intact (pure geometry/text helpers).

- [ ] **Step 2: Run tests to verify they fail**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL (`HeadlessPopout` / `sync_headless_popout` undefined).

- [ ] **Step 3: Add `HeadlessPopout` and `sync_headless_popout` to `popout.blood`**

- Add `HeadlessPopout`, `make_headless_popout`, `clear_headless_popout`, and `sync_headless_popout` without touching legacy `ImagePopout` yet (Task 4 removes all legacy `ui.*` symbols from `popout.blood` and `main.blood` together when dropping `ui` from `package.blood`).
- Ensure `run_preview_job` always writes the decoded thumbnail via `save_thumb_cache` and returns `cache_path` + `(w, h, orig_w, orig_h)` in `PreviewRes` so `HeadlessPopout` never retains raw RGBA pixels in RAM once cached on disk.

- [ ] **Step 4: Run tests to verify they pass**

Run: `rm -f ./result && nix develop --command sh -c 'blood check . && blood test .'`
Expected: `ok: check` and all tests passing (`0` failed).

- [ ] **Step 5: Commit**

```bash
git add -- popout.blood
git commit -m "feat(popout): add headless UiPopout controller backed by HTM1 disk cache" -- popout.blood
```

---

### Task 4: Headless `std.sys.Poll` Blood Daemon & Drop `pkg/ui` Dependency

**Files:**
- Modify: `package.blood` (remove `Dep { name: "ui", ... }`)
- Modify: `package.lock` (update via `blood pkg lock` / remove `ui` entry)
- Modify: `main.blood` (replace `ui.Window`/`ui.Scene`/`draw_launcher` with `build_ui_frame`, `apply_ui_event`, and `std.sys.Poll` `epoll` server loop)
- Modify: `popout.blood` (remove legacy `ui.*` code left over from Task 3)

**Interfaces:**
- Consumes: `proto.blood` (`UiFrame`, `UiEvent`, `LineConn`, `serialize_ui_frame`, `parse_ui_event_line`), `popout.blood` (`HeadlessPopout`, `sync_headless_popout`), `icons.blood` (`ensure_icon_rgba_path`, `ensure_favicon_rgba_path`), `emoji.blood` (`ensure_emoji_rgba_path`)
- Produces:
  - Standalone headless `hemorrhagic-daemon` binary with **zero** `pkg/ui` or GPU linkage
  - `pub fn build_ui_frame(mut s: AppState, popout: UiPopout, set_query: bool) -> UiFrame`
  - `pub fn apply_ui_event(mut s: AppState, ev: UiEvent) -> (bool, bool)` (returns `(state_changed, set_query)`)
  - Full `std.sys.Poll` daemon loop handling concurrent CLI commands + persistent `ui_hello` client + non-blocking `outbox` flush + clean UI disconnect/respawn

- [ ] **Step 1: Write failing tests in `main.blood`**

Replace the 2 `ui.Scene` smoke tests with headless protocol tests and add 2 new tests:
1. `build_ui_frame` emits at most `VISIBLE_ROWS = 8` rows, exact `visible_inline_section_headers`, `set_query: true` when programmatic query replacement happens (`jk` strip, Shell completion accept, `Ctrl+u`, blank-bar `Up` recall) and `set_query: false` on normal `UiEvent.Query`, and populates `is_premultiplied: true` for `.Emoji` rows vs `false` for `.App`/`.Window`/`.Tab`/`.Bookmark`.
2. `apply_ui_event` handles `Query` (including whitespace-only `"   "` keeping `"Pinned"`/`"Recent"` and `headers.len() == 0`), `Move`, `ActivateSlot`, `SetScope`, `DrillIn`, `Quit`, and `ClickBackdrop`.
3. `finalize_panel_reveal` + `trim_idle_state` tests continue passing with zero `ui.Scene` dependency.

- [ ] **Step 2: Run tests to verify they fail**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL (`build_ui_frame`, `apply_ui_event` undefined).

- [ ] **Step 3: Strip `pkg/ui` from `package.blood`, `popout.blood`, and `main.blood`, and implement the `std.sys.Poll` daemon loop**

- Delete `draw_launcher`, `ui.Window`, `ui.Scene`, `register_fonts`, `step_and_present`, `remap_paste_chord`, and legacy `ImagePopout` UI functions.
- Implement `build_ui_frame` (populating visible rows' `icon_path` via `ensure_*_rgba_path` with `icon_failed` memoization) and `apply_ui_event` (routing `UiEvent` directly into existing `on_msg` logic, tracking `set_query` whenever `s.query` changed programmatically relative to the incoming `UiEvent.Query` value).
- Implement `run_headless_daemon` using `std.sys.Poll` (`epoll`, modeled on Blood's `kqueue_server.blood`):
  - Registers Unix listener fd (`LISTENER` token), transient CLI client fds (reads 1 line, answers `ok\n`, closes), and the active `ui_hello` client fd (persistent `LineConn`, `Readable` + `Writable` when `outbox.len() > 0`).
  - Uses `std.sys.Poll.wait(mut poll, mut ready, timeout)` with `16 ms` while visible (to drain `dns_res_ch`, `res_ch` preview worker, and debounce timers) and `5000 ms` when hidden (0% idle CPU + 5-minute `refresh_one_static_source`).
  - On UI client hangup/error: deregisters fd, closes quietly, clears `ui_client`, reverts any live preview, hides state, and marks UI for respawn on next `toggle`/`show` (no tight epoll spin!).
  - On `hemorrhagic daemon`: spawns `hemorrhagic-ui` (located via `HEMORRHAGIC_UI_BIN` env or sibling binary next to argv[0]) passing `--socket <sock_path>`.
  - On standalone fallback (no running daemon): creates `/tmp/hemorrhagic-standalone-<pid>.sock`, spawns `hemorrhagic-ui --socket ...`, reveals immediately, and exits once hidden/executed.
- Remove `Dep { name: "ui", ... }` from `package.blood` and update `package.lock`.

- [ ] **Step 4: Verify headless Blood compiles, passes all tests, and links ZERO Vulkan/Wayland/FreeType libs**

Run:
```bash
rm -f ./result && nix develop --command sh -c 'blood check . && blood test . && blood build --release -o /tmp/hemorrhagic-daemon && /tmp/hemorrhagic-daemon --bench && ldd /tmp/hemorrhagic-daemon'
```
Expected:
- `ok: check`
- All Blood tests (`55+`) pass (`0` failed)
- `--bench` remains ~300–400 µs/query
- `ldd /tmp/hemorrhagic-daemon` shows **zero** `libwgpu`, `libvulkan`, `libwayland`, `libfreetype`, `libharfbuzz`, or `libfontconfig`!

- [ ] **Step 5: Commit**

```bash
git add -- package.blood package.lock main.blood popout.blood
git commit -m "feat(daemon): replace pkg/ui loop with headless std.sys.Poll NDJSON daemon" -- package.blood package.lock main.blood popout.blood
```

---

### Task 5: Scaffold Rust `ui-rs/` Crate, NDJSON Protocol & Asset Loader

**Files:**
- Create: `ui-rs/Cargo.toml`
- Create: `ui-rs/Cargo.lock`
- Create: `ui-rs/src/proto.rs`
- Create: `ui-rs/src/assets.rs`
- Create: `ui-rs/src/lib.rs`

**Interfaces:**
- Consumes: exact JSON wire schema from `proto.blood`, `44×44` `.rgba` files from `icons.blood`/`emoji.blood`, `HTM1` `.thmb` files from `actions.blood`
- Produces:
  - `pub struct UiFrame`, `UiRow`, `UiHeader`, `UiPopout`, `UiPalette`, `DaemonMsg`, `UiEvent` (serde JSON matching `proto.blood` field-for-field)
  - `pub struct AssetCache` with `load_icon(&mut self, path: &str, premultiplied: bool) -> Option<&tiny_skia::Pixmap>`, `load_thumb(&mut self, path: &str, max_w: u32, max_h: u32) -> Option<&tiny_skia::Pixmap>`, and `clear(&mut self)`

- [ ] **Step 1: Write failing unit tests in `ui-rs/src/proto.rs` and `ui-rs/src/assets.rs`**

1. `proto.rs`: deserialize a full `DaemonMsg::Frame` JSON fixture (matching `proto.blood`'s exact field names), `DaemonMsg::Hide`, `DaemonMsg::Quit`, and serialize every `UiEvent` variant asserting exact `"t"` tags and field names.
2. `assets.rs`:
   - Valid `44×44×4` straight RGBA converts cleanly to premultiplied RGBA (`(255, 128, 0, 128)` → `(128, 64, 0, 128)`), while `premultiplied: true` preserves already-premultiplied emoji pixels without darkening them.
   - Valid `HTM1` `.thmb` (24-byte LE header + payload) loads exact `(w, h)` `Pixmap`.
   - Truncated `.rgba`, corrupt `HTM1` magic, zero/oversized dimensions (`w > max_w`), or wrong payload byte length return `None` without panicking.
   - `clear()` drops all cached `Pixmap`s (`cache.len() == 0`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path ui-rs/Cargo.toml`
Expected: FAIL (implementations stubbed / missing).

- [ ] **Step 3: Implement `ui-rs/Cargo.toml`, `src/proto.rs`, and `src/assets.rs`**

Dependencies in `ui-rs/Cargo.toml`: `smithay-client-toolkit`, `calloop`, `tiny-skia`, `cosmic-text`, `serde` (with `derive`), `serde_json`, `xkbcommon`. Implement strict bounds checks in `assets.rs` and bounded cache capacity (`<= 192` icons, `<= 1` active popout thumb).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --manifest-path ui-rs/Cargo.toml`
Expected: PASS (`0` failures).

- [ ] **Step 5: Commit**

```bash
git add -- ui-rs/Cargo.toml ui-rs/Cargo.lock ui-rs/src/lib.rs ui-rs/src/proto.rs ui-rs/src/assets.rs
git commit -m "feat(ui-rs): scaffold Rust wl_shm crate with NDJSON protocol and RGBA/HTM1 asset cache" -- ui-rs/Cargo.toml ui-rs/Cargo.lock ui-rs/src/lib.rs ui-rs/src/proto.rs ui-rs/src/assets.rs
```

---

### Task 6: CPU Software Renderer (`ui-rs/src/render.rs`)

**Files:**
- Create: `ui-rs/src/render.rs`
- Modify: `ui-rs/src/lib.rs`

**Interfaces:**
- Consumes: `UiFrame`, `UiPopout`, `UiPalette`, `AssetCache` from Task 5
- Produces:
  - `pub const PANEL_W: u32 = 608`, `PANEL_H: u32 = 624`, `POPOUT_W: u32 = 468`, `POPOUT_H: u32 = 458`
  - `pub struct Renderer` holding `cosmic_text::FontSystem` + `SwashCache` + reusable card shadow helper
  - `pub struct MainHitMap { pub card_rect: Rect, pub row_rects: Vec<(u64, Rect)> }` (returned by `render_main` so pointer clicks/hover hit-test exact drawn coordinates!)
  - `pub fn render_main(&mut self, frame: &UiFrame, local_query: &str, caret_byte: usize, hover_row: Option<u64>, scale: u32, assets: &mut AssetCache, dst: &mut [u8]) -> MainHitMap`
  - `pub fn render_popout(&mut self, pop: &UiPopout, pal: &UiPalette, scale: u32, assets: &mut AssetCache, dst: &mut [u8]) -> bool`
  - `pub fn compute_popout_origin(disp_w: f32, disp_h: f32) -> (i32, i32)`

- [ ] **Step 1: Write failing unit tests in `ui-rs/src/render.rs`**

1. Collapsed blank pill (`panel_open: false`) renders non-transparent card pixels inside `card_rect` (height `~48 * scale`) and transparent pixels (`alpha == 0`) in the backdrop region below it.
2. Expanded 8-section `.Unified` frame (`8` rows + `8` inline headers) renders all 8 rows inside `card_rect` with `card_rect.bottom <= (PANEL_H - 34) as f32` (zero clipping!) and returns `row_rects.len() == 8` with monotonically increasing Y coordinates.
3. `render_popout` renders both `UiPopout::Text` and `UiPopout::Image` into an ARGB8888/BGRA8888 buffer cleanly and returns `false` for `UiPopout::None`.
4. `compute_popout_origin(1920.0, 1080.0) == (1224, 228)` and `compute_popout_origin(1024.0, 768.0) == (0, 72)` (exact parity with `popout.blood`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path ui-rs/Cargo.toml`
Expected: FAIL (`render.rs` missing).

- [ ] **Step 3: Implement `ui-rs/src/render.rs`**

- Render into `tiny_skia::Pixmap` at physical pixel dimensions `(PANEL_W * scale, PANEL_H * scale)` with `Transform::from_scale(scale, scale)` so all coordinates stay in exact logical points (`608×624`), then swizzle RGBA → Wayland `Format::Argb8888` (`[B, G, R, A]` little-endian premultiplied) into the `wl_shm` slice!
- Paint in exact visual parity with current Hemorrhagic:
  - Soft concentric rounded-rect drop shadow (`shadow_dy: 6`, `shadow_blur: 10`), opaque matte pill (`Capsule` when closed, `24px` rounded card when open) with `1px` border.
  - Search bar (`38px`) with Nerd Font search icon, `Maple Mono NL NF` text + accent caret at `caret_byte`, right-aligned `"hint"` or `status_msg` pill.
  - Quiet `11pt` muted section header(s) (`2px` top for first, `4px` top for subsequent boundaries), `36px` capsule-highlighted rows (`row_sel` / `surface` hover), `22×22` hint key box (`a s d f j k l ;`) OR rounded-square favicon (`18×18`) / icon (`20×20`) / Nerd Font glyph, truncated title, optional accent `★` pin mark, right-aligned muted subtitle.
  - Side popout card (`24px` rounded card, `16px` dark well for image or wrapped `11pt` lines, footer title + dims).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --manifest-path ui-rs/Cargo.toml`
Expected: PASS (`0` failures).

- [ ] **Step 5: Commit**

```bash
git add -- ui-rs/src/render.rs ui-rs/src/lib.rs
git commit -m "feat(ui-rs): implement tiny-skia + cosmic-text CPU renderer for launcher and popout" -- ui-rs/src/render.rs ui-rs/src/lib.rs
```

---

### Task 7: Wayland `wl_shm` Layer-Shell Client, Input & Idle Buffer Cleanup (`ui-rs/src/input.rs`, `src/wayland.rs`, `src/main.rs`)

**Files:**
- Create: `ui-rs/src/input.rs`
- Create: `ui-rs/src/wayland.rs`
- Create: `ui-rs/src/main.rs`

**Interfaces:**
- Consumes: `proto.rs`, `assets.rs`, `render.rs`
- Produces:
  - `hemorrhagic-ui` binary accepting `--socket <path>` (default `$XDG_RUNTIME_DIR/hemorrhagic.sock`)
  - Pure testable `pub struct TextInput` + `pub fn map_key_to_event(...) -> InputOutcome` in `src/input.rs`

- [ ] **Step 1: Write failing unit tests in `ui-rs/src/input.rs`**

Test pure keyboard + caret logic without needing a live compositor:
1. Typing UTF-8 characters updates `TextInput`, moves `caret_byte`, emits `UiEvent::Query`.
2. `Ctrl+v` opens Clipboard scope (`UiEvent::SetScope { scope: "clipboard", toggle: true }`), while `Ctrl+Shift+v` triggers local clipboard paste at the caret and emits `UiEvent::Query` (matching existing swap!).
3. `Tab` / `Shift+Tab`, `Ctrl+1..8`, `Ctrl+w/t/f/b/d/m/;/p/./s`, `Ctrl+i`, `Ctrl+Shift+p`, `Ctrl+e/o/x/c/y/r/l/h/u`, `Enter`/`Shift+Enter`/`Ctrl+Enter`, `Esc`, `Right`/`Left`/`Backspace` on empty bar, and `Right` when `frame.right_accepts == true` (Shell scope completion accept) map to the exact `UiEvent` variants expected by `proto.blood`.
4. Receiving a daemon frame with `set_query: false` preserves local `TextInput` buffer + caret, whereas `set_query: true` replaces `TextInput` and moves `caret_byte` to end of string.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path ui-rs/Cargo.toml`
Expected: FAIL (`input.rs` missing).

- [ ] **Step 3: Implement `input.rs`, `wayland.rs`, and `main.rs`**

- `input.rs`: UTF-8 safe `TextInput` (insert, backspace, delete, Left/Right/Home/End, Ctrl+Backspace word delete, paste via `wl-paste -n` fallback or Wayland selection) + complete keybinding table matching `main.blood`.
- `wayland.rs`: SCTK + `calloop` application state:
  - Registers Wayland `EventQueue` + non-blocking daemon `UnixStream` (`LineConn` equivalent with inbox/outbox + `Writable` interest when outbox non-empty) in `calloop` → **0% idle CPU**.
  - On first `Frame { visible: true, .. }`: creates `zwlr_layer_surface_v1` (`Layer::Overlay`, `KeyboardInteractivity::Exclusive`, `exclusive_zone = -1`, centered), allocates `wl_shm` `SlotPool` sized to `(PANEL_W * scale, PANEL_H * scale)`, renders + commits; creates/updates secondary non-focusing `zwlr_layer_surface_v1` (`KeyboardInteractivity::None`, anchored `TOP | LEFT` with margins from `compute_popout_origin`) whenever `popout != None` and destroys it immediately when `popout == None`.
  - On `Hide`: destroys both `LayerSurface` + `WlSurface` handles, drops both `SlotPool`s + reusable `Pixmap`s, calls `assets.clear()`, resets hover/text state!
  - On pointer motion/click: hit-tests against `MainHitMap` (`row_rects` → `ClickRow`, outside `card_rect` → `ClickBackdrop`).
  - Tracks active `wl_output` logical size & integer scale factor and sends `UiEvent::Display` on change.
- `main.rs`: parses `--socket <path>`, connects to daemon, sends `UiEvent::Hello`, runs `calloop` loop cleanly until `DaemonMsg::Quit` or socket EOF.

- [ ] **Step 4: Run Rust tests and release build**

Run: `cargo test --manifest-path ui-rs/Cargo.toml && cargo build --release --manifest-path ui-rs/Cargo.toml`
Expected: All Rust tests PASS and `ui-rs/target/release/hemorrhagic-ui` builds cleanly with `0` warnings.

- [ ] **Step 5: Commit**

```bash
git add -- ui-rs/src/input.rs ui-rs/src/wayland.rs ui-rs/src/main.rs ui-rs/src/lib.rs
git commit -m "feat(ui-rs): implement Wayland wl_shm layer-shell client, input mapping, and hide-time memory cleanup" -- ui-rs/src/input.rs ui-rs/src/wayland.rs ui-rs/src/main.rs ui-rs/src/lib.rs
```

---

### Task 8: Nix Flake Packaging, Daemon Supervision, README & End-to-End Verification

**Files:**
- Modify: `flake.nix`
- Modify: `README.md`

**Interfaces:**
- Consumes: headless Blood package (`hemorrhagic-daemon`) from Task 4 and Rust crate (`ui-rs/`, `hemorrhagic-ui`) from Task 7
- Produces:
  - Unified `packages.x86_64-linux.hemorrhagic` (and `default`) installing `libexec/hemorrhagic-daemon`, `libexec/hemorrhagic-ui`, and wrapper `bin/hemorrhagic` setting `HEMORRHAGIC_UI_BIN` + `PATH` (`poppler-utils`) — with `wgpuNative`, `wgpuClang`, `vulkan-loader`, `vulkan-headers`, `freetype`, `harfbuzz`, `fontconfig` completely removed from `flake.nix`!
  - Updated `bloodDeps` fixed-output `outputHash` (now only `fuzzy` + `walk`, smaller and faster!) and `rustPlatform.buildRustPackage` for `hemorrhagic-ui`.

- [ ] **Step 1: Update `flake.nix` and `README.md`**

- Strip `wgpuNative`, `wgpuClang`, `uiDevLibs`, `uiHeaderPkgs`, and `VK_DRIVER_FILES` from `flake.nix`.
- Add `hemorrhagicUi = pkgs.rustPlatform.buildRustPackage { pname = "hemorrhagic-ui"; src = ./ui-rs; cargoLock.lockFile = ./ui-rs/Cargo.lock; buildInputs = [ pkgs.wayland pkgs.libxkbcommon ]; nativeBuildInputs = [ pkgs.pkg-config ]; ... }`.
- Recompute `bloodDeps` `outputHash` for `fuzzy` + `walk` only, and build `hemorrhagic-daemon` with bare `clangPkg` + `lldPkg`.
- Package wrapper `bin/hemorrhagic` delegating to `hemorrhagic-daemon` with `HEMORRHAGIC_UI_BIN=$out/libexec/hemorrhagic-ui` and `poppler-utils` on `PATH`.
- Keep `nixosModules.default` (`programs.hemorrhagic.enable`) unchanged so existing NixOS configs require zero edits.
- Update `devShells.default` to include `pkgs.cargo`, `pkgs.rustc`, `pkgs.wayland`, `pkgs.libxkbcommon`, `pkgs.pkg-config`, `blood`, `clangPkg`, `lldPkg`.
- Update `README.md` architecture & build summary to describe the headless Blood daemon + Rust `wl_shm` UI split.

- [ ] **Step 2: Run full end-to-end verification (Blood tests, Cargo tests, `--bench`, pure `nix build`, `ldd` audit)**

Run:
```bash
rm -f ./result && nix develop --command sh -c 'blood check . && blood test . && cargo test --manifest-path ui-rs/Cargo.toml' && nix build --out-link /tmp/hemorrhagic-result && /tmp/hemorrhagic-result/bin/hemorrhagic --bench && ldd /tmp/hemorrhagic-result/libexec/hemorrhagic-daemon /tmp/hemorrhagic-result/libexec/hemorrhagic-ui
```
Expected:
- `ok: check` and all Blood tests pass (`0` failed)
- All Cargo unit tests pass (`0` failed)
- `nix build --out-link /tmp/hemorrhagic-result` exits `0`
- `--bench` stays sub-millisecond (~300–400 µs/query)
- Neither binary links `libvulkan`, `libwgpu_native`, `libEGL`, `libGL`, `libgtk`, or `libQt`!

- [ ] **Step 3: Smoke-test live idle RSS (optional interactive check on Wayland session)**

Start `/tmp/hemorrhagic-result/bin/hemorrhagic daemon` on an isolated socket (or after restarting the daemon), toggle open/close once, wait 1 s while hidden, and check `ps -o pid,rss,comm` for both `hemorrhagic-daemon` and `hemorrhagic-ui` confirming combined idle RSS is **~15–20 MB** (down from ~92 MB).

- [ ] **Step 4: Commit**

```bash
git add -- flake.nix README.md
git commit -m "build(nix): package headless Blood daemon + Rust wl_shm UI and drop wgpu/Vulkan" -- flake.nix README.md
```
