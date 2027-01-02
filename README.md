# Hemorrhagic

Minimal, native Wayland (`wlr-layer-shell` + `wl_shm`) desktop launcher split into a headless [Blood](https://github.com/anomalyco/blood) (`v0.0.30`) daemon (`hemorrhagic-daemon`) and a thin resident Rust frontend (`hemorrhagic-ui`).

Initial state is a blank matte floating pill (`Maple Mono NL NF`, themed from `~/.local/state/colors.ini`); results unfurl smoothly inside the same rounded card with pill row highlights when typing, activating a scope chord, or peeking with `Down`.

## Architecture

- **`hemorrhagic-daemon` (Blood `v0.0.30`)**: Depends only on `fuzzy` and `walk` (links only `libc`). Owns indexing, ranking, Hyprland/CDP/MPD clients, async DNS, shell completion, frecency, pins, actions, and disk-cached icon/preview decoding over a `std.sys.Poll` event loop.
- **`hemorrhagic-ui` (Rust `wl_shm`)**: Uses `smithay-client-toolkit` + `calloop` + `tiny-skia` + `cosmic-text` (no Vulkan, `wgpu-native`, OpenGL, GTK, Qt, FreeType, HarfBuzz, or Fontconfig) to render the launcher card, inline sections, hints, and non-focusing side preview popout into `wl_shm` buffers. On `Hide`, it destroys both layer-shell surfaces and drops `wl_shm` `SlotPool`/`Pixmap` allocations, `SwashCache`, and loaded image caches while keeping `FontSystem` warm.
- **IPC & footprint**: Newline-delimited JSON (NDJSON) over `$XDG_RUNTIME_DIR/hemorrhagic.sock` (`0o600`), also serving CLI control commands. Measured on Wayland: `hemorrhagic-daemon` **6.7 MiB** + `hemorrhagic-ui` **5.8 MiB** (**12.5 MiB** combined cold idle; **16.4 MiB** post-toggle hidden; **19.3 MiB** while open), down from ~71 MiB RSS on the previous `wgpu-native`/Vulkan daemon, with **331 µs/query** average fuzzy search across 21,761 items (`--bench`).

## Features

- **Warm resident daemon** (`hemorrhagic daemon` + `hemorrhagic toggle|show [scope] [--hints]`, `hide|reload|quit`): zero idle CPU via `std.sys.Poll` over a `0o600` Unix socket (`$XDG_RUNTIME_DIR/hemorrhagic.sock`), instant reveal, direct-to-scope / armed-hints triggers, automatic background reindex, and clean UI respawn if `hemorrhagic-ui` exits unexpectedly.
- **Zero-clone top-K fuzzy ranking** (`pkg/fuzzy`): broot-style path/multi-token file search (`alac/def`, `helix nix`, dotfile discipline) + persistent time-decayed frecency & per-query learning (`~/.local/state/hemorrhagic/frecency.json`) across launches, `Ctrl+e`/`Ctrl+o`, and unified window focus.
- **Native loopback TCP clients** (no `xdg-open` / `curl` / `mpc` spawn tax):
  - **Helium CDP** (`127.0.0.1:9222`): live tab search/switch/close and ~3–9 ms direct tab opening (`PUT /json/new`) with Hyprland focus.
  - **MPD** (`127.0.0.1:6600` / `$MPD_HOST`): ~1 ms library indexing (`listallinfo`) and atomic play / queue-next / queue-add.
- **Unified providers**: Hyprland windows (workspace-ordered for stable spatial/hint positions, deduplicated against open `.desktop` apps in Unified search with `Shift+Enter` fresh launch, live preview & revert on `Esc`), desktop apps (with disk-cached XDG theme icons in `~/.cache/hemorrhagic/icons/`), Helium live tabs (with live preview & revert on `Esc`) & bookmarks (with cached favicons from Helium's local `Favicons` DB + CDP fallback), explicit URLs + bangs (`~/.local/xdg/config/launcher-bangs.json`) + debounced native async DNS site detection (`std.sys.Dns.resolve`, ranking below local matches), broot-style home file search (compact byte-arena index, per-filetype Nerd Font icons) + live `~/` path browsing, MPD tracks (with native loopback TCP album art preview), Lumin shell actions + custom aliases, Clipboard history (`%` / `Ctrl+v`), dedicated non-focusing `wlr-layer-shell` side popout (async `PoolTasks` background worker, 35 ms debounce, and persistent disk thumbnail cache in `~/.cache/hemorrhagic/thumbs/`) for images, video frames (`ffmpeg`), PDF page 1 (`pdftoppm` 2× supersampled raw P6 PPM downscaled natively in Blood), EPUB covers & metadata (native Blood ZIP/deflate + OPF parser), audio/MPD cover art & `ffprobe` metadata, code/text files, folder listings, archive contents, and long clipboard texts, native `/proc` Processes (`$` / `Ctrl+p`), Ophelia quick-ask (`?`), user-pinned startup items (`~/.local/state/hemorrhagic/pins.json`), and shell runner (`>`) with lazy history (`$HISTFILE`/`~/.zsh_history`/`~/.bash_history`), `$PATH` binary, and live path-argument autocompletion.

## Usage

```sh
hemorrhagic daemon                        # start resident daemon (in Hyprland autostart)
hemorrhagic toggle [scope] [--hints]      # instant toggle (or direct-to-scope, e.g. `toggle windows --hints`)
hemorrhagic show [scope] [--hints]        # show or switch directly to scope (e.g. `show clipboard`)
hemorrhagic reload                        # force refresh palette & all indexes
hemorrhagic quit                          # cleanly stop resident daemon
hemorrhagic --bench                       # index + 1,000-query benchmark on live corpus
```

## Keybindings

### Scopes & Prefixes

| Chord | Prefix | Scope |
|---|---|---|
| `Ctrl+w` | `@` | Hyprland windows (`@` also includes tabs) |
| `Ctrl+t` | `t ` | Helium live CDP tabs |
| `Ctrl+f` | `f ` or `~/` | Broot recursive file search (entering a folder focuses recursive fuzzy search on that subtree) |
| `Ctrl+b` | — | Helium bookmarks & direct URLs |
| `Ctrl+d` | — | Desktop applications |
| `Ctrl+m` | `#` | MPD music tracks |
| `Ctrl+;` | `!` | Lumin shell actions & custom aliases |
| `Ctrl+v` | `%` | Clipboard history (images & long texts w/ side layer-shell popout; `Ctrl+Shift+v` pastes into the input bar) |
| `Ctrl+p` | `$` | Running processes (`/proc`, sorted by RSS) |
| `Ctrl+.` | `:` | Emoji picker (full-color `Noto Color Emoji` rendered natively from font `CBDT` PNGs; `Enter` copies & closes, `Shift+Enter` copies inline) |
| `Ctrl+s` | `>` | Run shell command (with lazy history, `$PATH`, and path-arg autocompletion) |
| — | `?` | Ask Ophelia (`Shift+Enter` asks in background) |

### Navigation & Actions

| Key | Action |
|---|---|
| `Tab` / `Shift+Tab`, `Down` / `Up`, `Ctrl+j` / `k` | Move selection (`Tab` / `Down` / `Ctrl+j` on blank bar peeks panel open showing pins/recents; `Up` / `Ctrl+k` on blank bar recalls your last file search & broot folder; live-previews windows & tabs inside Window/Tab scopes) |
| `Ctrl+1`..`Ctrl+8` | Immediately activate visible row 1–8 without entering hint mode |
| `jk` / `Ctrl+i` | Enter homerow hint mode (`a s d f j k l ;` to launch row 1–8; `Shift` + key for secondary action). Fast `jk` chord (~200 ms) strips the `j` and activates hints anywhere (or peeks pins + hints from blank bar); `Esc` or `Ctrl+i` exits hint mode |
| `Ctrl+Shift+p` | Pin / unpin selected item to startup pins (`~/.local/state/hemorrhagic/pins.json`, or edit `default_pins` in `pins.blood`) |
| `Enter` | Primary action (launch / focus / open / focus broot subtree on dir / play track / restore clip / `SIGTERM` proc inline / run shell command) |
| `Shift+Enter` | Secondary action (spawn fresh instance of a Window's app on your original workspace / queue track next without closing / open file or dir in Alacritty / open clip image in `imv` / `SIGKILL` proc inline / web fallback / Ophelia background) |
| `Ctrl+Enter` | Append music track to MPD queue (keeps launcher open) |
| `Ctrl+l` / `Ctrl+h` (or `Right` / `Left` when query empty; `Right` also when `selected > 0` in Shell scope) | Accept selected Shell completion into input bar, or focus broot subtree on selected dir (or file's parent) / step broot root up one directory |
| `Backspace` (empty query) | Step up directory, exit scope, or collapse panel |
| `Ctrl+x` | Close selected Hyprland window / Helium tab, or `SIGTERM` selected process |
| `Ctrl+e` / `Ctrl+o` | Open selected file/folder in `nvim` (inside Alacritty in that directory, dropping into `$SHELL` on `:q`) / open in `alacritty`; both feed frecency |
| `Ctrl+y` / `Ctrl+c` | Copy selected file/folder to Wayland clipboard (`text/uri-list` so apps & browsers paste the actual file), clipboard image bytes, or URL/PID/command/track (`Ctrl+Shift+y` / `Ctrl+Shift+c` copies the plain text path) |
| `Ctrl+Shift+v` | Paste Wayland clipboard text into the search bar |
| `Ctrl+u` | Clear query / reset scope |
| `Ctrl+r` | Reload theme, pins & re-index all providers |
| `Esc` | Exit hint mode, or dismiss launcher (reverting any live-previewed window/tab) |

## Build & NixOS

```sh
# Pure Nix build (installs libexec/hemorrhagic-daemon, libexec/hemorrhagic-ui, and bin/hemorrhagic)
nix build

# Dev shell checks (Blood daemon + Rust wl_shm UI)
nix develop --command sh -c 'blood --frozen check . && blood --frozen test . && cargo test --manifest-path ui-rs/Cargo.toml'

# Local release builds from dev shell
nix develop --command sh -c 'blood --frozen build --release -o ./hemorrhagic-daemon && cargo build --release --manifest-path ui-rs/Cargo.toml'
```

The `bin/hemorrhagic` wrapper exports `HEMORRHAGIC_UI_BIN=$out/libexec/hemorrhagic-ui` and adds `poppler-utils` to `PATH` for PDF popout previews. To run a locally built daemon outside the Nix wrapper, point `HEMORRHAGIC_UI_BIN` at the local Rust binary:

```sh
HEMORRHAGIC_UI_BIN=./ui-rs/target/release/hemorrhagic-ui ./hemorrhagic-daemon
```

Add as a NixOS flake input:

```nix
inputs.hemorrhagic = {
  url = "github:1mstupid/hemorrhagic";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

And enable `inputs.hemorrhagic.nixosModules.default` with `programs.hemorrhagic.enable = true;` (unchanged; or install `inputs'.hemorrhagic.packages.default`).
