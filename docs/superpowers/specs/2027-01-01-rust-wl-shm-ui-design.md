# Thin Resident Rust `wl_shm` UI + Headless Blood Daemon — Design

**Date:** 2027-01-01
**Status:** Approved

## Intent & Why

Hemorrhagic's resident daemon currently sits around ~92 MB idle RSS (down from 181 MB), and ~65–75 MB of that comes from `pkg/ui` pulling in `wgpu-native` + Mesa Vulkan + FreeType GPU state that stays mapped for the lifetime of the process even while hidden. Meanwhile, ~9,500 lines of tested Blood code (packed file arena, fuzzy ranker, Hyprland/CDP/MPD clients, async DNS, shell completion, frecency, pins, favicon/emoji/PDF/EPUB/video decoders) have zero UI dependency and fit comfortably in ~10–14 MB headless.

Splitting the UI out into a thin resident Rust `wl_shm` frontend (`hemorrhagic-ui`) backed by a headless Blood daemon (`hemorrhagic-daemon`):
- Drops combined idle RSS from ~92 MB to **~15–20 MB** (~10–14 MB headless Blood + ~4–6 MB Rust `wl_shm` with buffers destroyed while hidden) while keeping `<2–3 ms` reveal latency.
- Removes `wgpu-native`, Mesa Vulkan, and the `wgpu-clang` header wrapper from `flake.nix` completely.
- Preserves all ~9,500 lines and 50+ tests of Blood logic intact, while creating a clean UI boundary that stays reusable whether you later adopt a lighter Blood `pkg/ui` backend or finish a full Rust rewrite.
- Works identically on both Hyprland and River (`zwlr_layer_shell_v1` + `wl_shm` is compositor-agnostic; only the daemon's window-list provider is compositor-specific).

## Goals, Non-Goals, Anti-Goals

- **Goals:**
  - Remove the `ui` package dependency from `package.blood` and all `wgpu-native`/Vulkan dependencies from `flake.nix`.
  - Run `hemorrhagic-daemon` as a pure headless Blood `std.sys.Poll` (`epoll`) event loop with 0% idle CPU.
  - Build `ui-rs/` (`hemorrhagic-ui`), a thin resident Rust `wl_shm` Wayland client reproducing Hemorrhagic's exact look and interaction model (floating matte pill unfurling into a rounded card, dynamic sectioned Unified results with quiet inline headers, `Ctrl+1..8`, `jk` / `Ctrl+i` homerow hints, cached RGBA icons/favicons/emojis, and the non-focusing side preview popout).
  - Destroy `wl_shm` buffers, `tiny_skia::Pixmap`s, and decoded icon/preview caches immediately on hide so `hemorrhagic-ui` idles at ~4–6 MB RSS and 0% CPU.
  - Preserve 100% CLI and NixOS module compatibility (`hemorrhagic daemon`, `toggle|show [scope] [--hints]`, `hide`, `reload`, `quit`, `--bench`, standalone one-shot fallback, `programs.hemorrhagic.enable`).
- **Non-Goals:**
  - Rewriting indexers, ranker, CDP/MPD/Hyprland clients, or media/PDF/EPUB/emoji decoders in Rust.
  - Implementing River window-list/focus providers (`wlr-foreign-toplevel-management` / `river-status`) in this milestone — UI works on River out of the box, and a River window provider is a separate backend addition later.
  - Changing keybindings, ranking behavior, or visual styling beyond faithful CPU-rendered parity.
- **Anti-Goals:**
  - Loading Vulkan, OpenGL, EGL, GTK, Qt, or `wgpu` in either binary.
  - Keeping `wl_shm` pixel buffers or preview images mapped in memory while hidden.
  - Duplicating state-machine logic (`on_msg`, `recompute`, `hint_mode`, `jk` chord, scope resolution) across both Blood and Rust.
  - Regressing `--bench` ranking throughput or breaking pure `nix build`.

## Constraints

- **Blood backend:** Blood `v0.0.30`; `package.blood` depends ONLY on `fuzzy` and `walk` (no `ui` dep, no FFI callbacks).
- **Rust frontend (`ui-rs/`):** Stable Rust (`edition = "2021"`), packaged via `pkgs.rustPlatform.buildRustPackage` in `flake.nix` with committed `ui-rs/Cargo.lock`.
- **Single-socket compatibility:** `$XDG_RUNTIME_DIR/hemorrhagic.sock` (`0o600`) serves both existing one-shot CLI commands (`toggle|show|hide|reload|quit|ping` → `ok\n`) and the long-lived `hemorrhagic-ui` session (`ui-hello\n` → NDJSON stream).
- **Zero-copy asset handoff:** Blood continues writing `44×44` raw RGBA icons/favicons/emojis to `~/.cache/hemorrhagic/icons/<hash>.rgba` (`7744` bytes) and `HTM1` thumbnails to `~/.cache/hemorrhagic/thumbs/<hash>.thmb` (24-byte LE header + RGBA payload); only file paths travel over the Unix socket.

## Approaches Considered

### System Split
1. **Thin resident Rust `wl_shm` UI + headless Blood daemon (Chosen):** Combined idle RSS ~15–20 MB, `<2–3 ms` reveal, reuses ~9,500 lines + 50+ Blood tests, ships in ~1,400–1,800 lines of Rust, and cleanly separates UI from backend for any future Blood `pkg/ui` upgrade or full Rust rewrite.
2. **Spawn-on-toggle ephemeral Rust `wl_shm` UI + headless Blood daemon:** Saves ~4 MB idle (~10–14 MB total), but pays ~15–25 ms cold spawn + Wayland handshake + font lookup on every toggle. Rejected in favor of `<2–3 ms` reveal.
3. **Full single-binary Rust rewrite:** Lowest idle RAM (~8–15 MB) and drops Blood toolchain, but 4–6× larger scope rewriting every indexer, decoder, client, and ranker from scratch. Deferred for later.

### Rust Wayland & Rendering Stack
1. **`smithay-client-toolkit` (SCTK) + `calloop` + `tiny-skia` + `cosmic-text` (Chosen):** Pure-Rust CPU rendering with anti-aliased rounded rects/capsules/shadows (`tiny-skia`), automatic font fallback for `Maple Mono NL NF` + CJK/Unicode titles (`cosmic-text`), and battle-tested `zwlr_layer_shell_v1` / `wl_shm` `SlotPool` / `xkbcommon` key repeat / HiDPI scale / `calloop` multi-fd event loop (zero C font-stack wrappers, ~4–6 MB idle RSS).
2. **Raw `wayland-client` + `fontdue`:** Slightly smaller binary, but requires ~600 lines of manual Wayland protocol boilerplate (seat rebinding, key repeat timer, shm pool resizing, compositor ping/pong) and lacks multi-font fallback/shaping for CJK track & tab titles. Rejected.

## Architecture & Wire Protocol

### Process Topology & Ownership
- **`hemorrhagic` (CLI wrapper script / entrypoint):**
  - `hemorrhagic daemon`: runs `hemorrhagic-daemon daemon`, which binds `$XDG_RUNTIME_DIR/hemorrhagic.sock` (`0o600`), spawns `hemorrhagic-ui` as a child connected to that socket, and auto-respawns it if it ever disconnects unexpectedly.
  - `hemorrhagic toggle|show [scope] [--hints]`, `hide`, `reload`, `quit`: sends the existing 1-line command to `hemorrhagic.sock` (unchanged!).
  - `hemorrhagic --bench`: runs `hemorrhagic-daemon --bench` directly without touching Wayland or `hemorrhagic-ui`.
  - `hemorrhagic` (standalone fallback when no daemon is listening): starts an ephemeral daemon on a PID-scoped socket (`hemorrhagic-<pid>.sock`) + `hemorrhagic-ui`, exits cleanly when dismissed or activated.
- **State-machine ownership (Blood daemon):**
  - Blood owns `AppState`, `recompute`, `rank_scoped_full`, `visible_inline_section_headers`, `should_show_inline_sections`, `on_msg`, `hint_mode` + `jk` chord, `sync_dns_probe`, `sync_live_preview`, `sync_popout`, `execute_chosen`, `trim_idle_state`, and `bg_scan_stage`.
  - Blood runs a single-threaded `std.sys.Poll` (`epoll`) event loop over the listener fd, the active UI connection fd, and any transient CLI connection fds (`16 ms` wait while visible for DNS/preview debounce + worker drain; `5000 ms` wait when hidden for 0% idle CPU + 5-minute staged reindex).
- **Presentation & local text-edit ownership (Rust `hemorrhagic-ui`):**
  - Rust owns the `calloop` event loop over the Wayland display fd + daemon `UnixStream` fd, Wayland `wlr-layer-shell` main + popout surfaces, `wl_shm` `SlotPool` + `tiny-skia` rasterization, `cosmic-text` layout, HiDPI scale, local search-bar caret editing (including `Ctrl+Shift+v` Wayland clipboard paste), and pointer hover/click.
  - On `Hide`, Rust destroys both `zwlr_layer_surface_v1` / `wl_surface` handles, drops `SlotPool` + `Pixmap` buffers, and clears its decoded RGBA image map.

### NDJSON Wire Protocol (newline-delimited JSON over Unix socket)
- **Handshake (UI → Daemon):** `{"t":"ui_hello","disp_w":1920,"disp_h":1080,"scale":1}\n` (legacy single-line `ui-hello` also accepted; UI sends `{"t":"display","disp_w":...,"disp_h":...,"scale":...}` whenever Wayland output metrics change).
- **Events (UI → Daemon):**
  - `{"t":"query","value":"..."}` — local text field edited
  - `{"t":"key","action":"move","delta":1,"wrap":true}` (or `"activate"`, `"activate_slot"`, `"set_scope"`, `"toggle_hint"`, `"toggle_pin"`, `"drill_in"`, `"step_up"`, `"backspace_empty"`, `"clear_query"`, `"close_selected"`, `"open_editor"`, `"open_terminal"`, `"copy_selected"`, `"reload_index"`, `"quit"`, with typed modifier/index fields matching `Msg`)
  - `{"t":"click_row","index":2}` / `{"t":"click_backdrop"}`
- **Commands (Daemon → UI):**
  - `{"t":"frame","visible":true,"panel_open":true,"query":"...","set_query":false,"hint_mode":false,"right_accepts":false,"status_msg":"","sec_lbl":"","palette":{...},"rows":[...],"headers":[{"row":0,"label":"Files"}],"selected":0,"scroll_off":0,"popout":{...}}`
    - Each row in `rows` (at most `VISIBLE_ROWS = 8` visible rows!) carries `index`, `title`, `subtitle`, `glyph`, `icon_path`, `is_favicon`, `is_premultiplied`, `pinned`.
    - `popout` is either `{"kind":"none"}`, `{"kind":"image","path":"...thmb","w":396,"h":240,"title":"...","dims":"..."}`, or `{"kind":"text","lines":[...],"title":"...","dims":"..."}`.
  - `{"t":"hide"}` — immediately unmap surfaces and drop all `wl_shm` + image buffers.
  - `{"t":"quit"}` — cleanly terminate `hemorrhagic-ui`.

### Visual Parity & Layout Contract
- Geometry constants match existing `main.blood` / `popout.blood` verbatim (`PANEL_W = 608`, `PANEL_H = 624`, `SHADOW_X = 26`, `SHADOW_TOP = 20`, `VISIBLE_ROWS = 8`, row height `36`, bar height `38`, `POPOUT_W = 468`, `POPOUT_H = 458`, `Maple Mono NL NF` at `14pt` icon / `13pt` body / `11pt` meta).
- Soft drop shadow rendered in `tiny-skia` via a 3-pass concentric rounded-rect alpha falloff (or separable box blur over a small mask) cached per card height so steady-state typing repaints in `<1.5 ms`.
- Popout placement uses the exact `compute_popout_origin(disp_w, disp_h)` formula (`top = max(0, (disp_h - PANEL_H) / 2)`), flipping left of the launcher on narrow displays.

## Left to the Builder

- Exact Rust module decomposition inside `ui-rs/src/` and `Cargo.toml` crate minor versions pinned via `Cargo.lock`.
- Exact Blood JSON serializer helpers in `proto.blood` (reusing `std.json.Cursor` for parsing and `std.bytes.Bytes` with `json_escape` for zero-dependency emission).
- Verification of straight vs premultiplied alpha flags for icons/favicons (straight RGBA from `magick`/`ffmpeg`/`pdftoppm`) vs CBDT emojis (premultiplied RGBA from `emoji.blood`).
