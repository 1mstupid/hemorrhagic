# Lean Warm Daemon — Design Spec

## Intent & Why

`hemorrhagic`'s warm daemon currently sits around ~194 MB RSS (~107 MB PSS, ~85 MB private dirty heap) while idle, even though the entire 19,781-item index and fuzzy matcher only use ~16 MB peak RSS. This project is a daily-driver launcher and a sandbox for pushing Blood's performance, so we want the daemon meaningfully leaner while keeping it snappy and usable.

Profiling the live daemon (`PID 1478`) and `pkg/ui`'s Linux backend showed two main causes:
1. `pkg/ui` opens a new `FT_New_Face()` for every `(weight, size_pt)` pair in two separate caches (`text_linux.c` and the global `g_measure` cache in `wgpu_linux.c`). With ~9 MB CFF `.otf` `SFRoundedNerdFont` files across ~11 distinct `(weight, size)` pairs, FreeType unpacks ~1.8 MB of private heap per open face (~113 MB RSS / ~44 MB PSS / ~36 MB private heap total across 20 open faces).
2. Always-resident Vulkan / `wgpu-native` / Mesa RADV + glibc's un-trimmed `[heap]` high-water mark (`~77 MB` private dirty heap after transient scans and popout use, with no runaway leak across idle reindex cycles).

## Goals, Non-Goals, Anti-Goals

- **Goals:**
  - Cut idle warm-daemon RSS well below the ~90–100 MB target (expected ~50–70 MB RSS / ~30–45 MB PSS).
  - Preserve `<2 ms` instant toggle latency and all existing launcher functionality and Nerd Font iconography.
  - Keep changes clean, self-contained inside this repo, and easy to maintain across Blood updates.
- **Non-goals:**
  - Visual/UI redesign (deferred until `amane` stabilizes).
  - Window-switching workflow changes (`Ctrl+w` → `Ctrl+i` vs overview — deferred to a separate session).
  - Forking or patching `pkg/ui` or building `wgpu-native` from source.
- **Anti-goals:**
  - Trading away instant reveal latency (e.g., 100–250 ms cold Vulkan startup on every toggle).
  - Dropping Nerd Font icons in a way that breaks visual polish or requires custom icon rewiring.
  - Introducing maintenance burden via local upstream C/Rust patches.

## Constraints

- Keep Blood `v0.0.26` and the existing locked `pkg/ui` + prebuilt `wgpu-native` setup in `flake.nix`.
- `Maple Mono NL NF` (Regular & Medium, 2.3 MB `.ttf` each) is already installed on the target system and verified to use ~200× less private heap per `FT_New_Face` than `SFRoundedNerdFont` `.otf`.
- Pure Nix build (`nix build`) and Blood checks/tests (`blood check .`, `blood test .`) must stay green.

## Approaches Considered

1. **Lean Warm Daemon *(Picked)*:** Keep the single warm daemon (`<2 ms` reveal). Switch from CFF `.otf` `SFRounded Nerd Font` to TrueType `.ttf` `Maple Mono NL NF`, consolidate distinct font sizes, trim transient per-session state on hide, and tune glibc malloc retention in the Nix wrapper.
   - *Expected RAM:* ~50–70 MB RSS (~30–45 MB PSS).
   - *Tradeoffs:* Keeps Vulkan/Mesa/LLVM and `wgpu-native`'s default GPU blocks resident while idle, in exchange for `<2 ms` toggle and zero upstream patch maintenance.
2. **Warm Daemon + Patched `pkg/ui` & `wgpu-native`:** Approach 1 plus Nix patches to make `pkg/ui` share one `FT_Face` per font file (`FT_New_Size`), shrink its 4 MB glyph atlas and staging buffers, and compile `wgpu-native` from source with `MemoryHints::MemoryUsage`.
   - *Expected RAM:* ~40–55 MB RSS (~20–30 MB PSS) + much lower VRAM/GTT.
   - *Tradeoffs:* Same `<2 ms` toggle, but adds significant build complexity (Rust `wgpu-native` build in Nix) and ongoing patch rebasing against Blood updates.
3. **Headless Index Daemon + Ephemeral UI Process:** Keep a pure-Blood index daemon (~12–16 MB RSS, zero GPU/font state) and spawn a short-lived UI process on `toggle` that queries it over IPC and exits on hide.
   - *Expected RAM:* ~12–16 MB RSS idle (0 MB VRAM).
   - *Tradeoffs:* Lowest possible idle RAM, but sacrifices instant reveal for cold Vulkan/wgpu startup on every toggle and requires a client/server query protocol.

**Why #1 was picked:** #2 creates too much ongoing patch/build maintenance, and #3 sacrifices toggle latency (the other half of performance). #1 already cuts RAM well below 90–100 MB while keeping instant reveal and a clean repo.

## Decided Design

### User decisions
- Replace `SFRounded Nerd Font` with `Maple Mono NL NF` (Regular + Medium) in both the main launcher (`main.blood`) and preview popout (`popout.blood`), and update `README.md` to match.
- Stay on the single warm-daemon architecture with zero `pkg/ui` or `wgpu-native` forks.

### Agent calls (reviewable before planning)
- **Consolidate font sizes to 3 point sizes (`14.0`, `13.0`, `11.0`)** across `main.blood` and `popout.blood` (down from 7 sizes: `10.0, 10.5, 11.0, 12.0, 13.0, 13.5, 14.5`):
  - `14.0` (`FACE_REG`): search icon and row fallback icons.
  - `13.0` (`FACE_MED` / `FACE_REG`): search input field and row titles (selected / idle).
  - `11.0` (`FACE_MED` / `FACE_REG`): subtitles, section header, status/hint pill, hint badge, pin star, popout text body, popout title, and popout dims.
  - *Reason:* Cuts total `FT_Face` instances across `UiText` + `g_measure` from 34 (20 primary + 14 `DejaVuSans` fallbacks) to 16 (10 Maple `.ttf` + 6 `DejaVuSans` `.ttf`), and `11.0 pt` monospace keeps the 48-column popout text preview fitting cleanly inside `POPOUT_TEXT_W`.
- **Trim transient per-session state on hide and skip live-only scans on hidden daemon boot (`main.blood`):**
  - On `hide_daemon_panel`: clear `results`, `path_entries`, `path_dir_cached`, `idx.windows`, `idx.tabs`, `idx.clipboard`, `idx.processes` (all refreshed by `refresh_live_state` on `show_daemon_panel` after the blank pill reveals in `<1 ms`), clear `emoji_font` (`emoji_font = .None`, `emoji_font_tried = false`), and release GPU icon textures in `icon_ids` while **preserving `icon_failed`** (so missing icons/favicons aren't re-probed via subprocesses on reopen; cached `.rgba` icons reload from disk in `<0.5 ms` only when the results panel opens).
  - On hidden `run_daemon()` startup: build the static index without eagerly populating live-only slices (`windows`, `tabs`, `clipboard`, `processes`), since `show_daemon_panel` refreshes them on first open.
- **Tune glibc allocator retention (`flake.nix` wrapper & `devenv.nix` dev shell):**
  - Export defaults (`${VAR:-...}`) in the `hemorrhagic` wrapper: `MALLOC_ARENA_MAX=2`, `MALLOC_MMAP_THRESHOLD_=131072`, `MALLOC_TRIM_THRESHOLD_=131072`.
  - *Reason:* Prevents glibc from creating excess per-thread arenas across the daemon's 5 threads and encourages returning transient scan/decode buffers to the OS rather than holding a high `[heap]` water mark.

## Left to the Builder

- Check truncation column counts (`truncate_text` in `main.blood` / `popout.blood`) against `Maple Mono NL NF` monospace glyph widths so titles, subtitles, and popout lines don't awkwardly clip or under-fill.
- Add or update unit tests where applicable (e.g., idle-trim helper behavior, preserving `icon_failed` across hide) and run `blood check .`, `blood test .`, and `nix build`.
- Measure before/after on a live daemon instance (`smaps_rollup` RSS, PSS, `RssAnon`, `[heap]`, and post-reload / multi-cycle stability) to confirm the daemon lands well under the 90–100 MB target.
