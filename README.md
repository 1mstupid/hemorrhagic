# Hemorrhagic

Minimal, native Wayland (`wlr-layer-shell`) desktop launcher written in [Blood](https://github.com/anomalyco/blood) (`v0.0.26`).

Initial state is a blank matte floating pill (`SFRounded Nerd Font`, themed from `~/.local/state/colors.ini`); results unfurl smoothly inside the same rounded card with pill row highlights when typing, activating a scope chord, or peeking with `Down`.

## Features

- **Warm resident daemon** (`hemorrhagic daemon` + `hemorrhagic toggle|show|hide|reload|quit`): zero idle CPU via `watch_fd` over a `0o600` Unix socket (`$XDG_RUNTIME_DIR/hemorrhagic.sock`), instant reveal, automatic background reindex.
- **Zero-clone top-K fuzzy ranking** (`pkg/fuzzy`): broot-style path/multi-token file search (`alac/def`, `helix nix`, dotfile discipline) + persistent time-decayed frecency & per-query learning (`~/.local/state/hemorrhagic/frecency.json`).
- **Native loopback TCP clients** (no `xdg-open` / `curl` / `mpc` spawn tax):
  - **Helium CDP** (`127.0.0.1:9222`): live tab search/switch/close and ~3–9 ms direct tab opening (`PUT /json/new`) with Hyprland focus.
  - **MPD** (`127.0.0.1:6600` / `$MPD_HOST`): ~1 ms library indexing (`listallinfo`) and atomic play / queue-next / queue-add.
- **Unified providers**: Hyprland windows (Alt-tab `focusHistoryID` order, including floating & special-workspace windows, with live preview & revert on `Esc` and matched app icons), desktop apps (with disk-cached XDG theme icons in `~/.cache/hemorrhagic/icons/`), Helium live tabs (with live preview & revert on `Esc`) & bookmarks (with cached favicons from Helium's local `Favicons` DB + CDP fallback), direct URLs & bangs (`~/.local/xdg/config/launcher-bangs.json`), broot-style home file search (compact byte-arena index, per-filetype Nerd Font icons) + live `~/` path browsing, MPD tracks (with native loopback TCP album art preview), Lumin shell actions + custom aliases, Clipboard history (`%` / `Ctrl+v`), dedicated non-focusing `wlr-layer-shell` side popout (async `PoolTasks` background worker, 35 ms debounce, and persistent disk thumbnail cache in `~/.cache/hemorrhagic/thumbs/`) for images, video frames (`ffmpeg`), PDF page 1 (`pdftoppm` 2× supersampled raw P6 PPM downscaled natively in Blood), EPUB covers & metadata (native Blood ZIP/deflate + OPF parser), audio/MPD cover art & `ffprobe` metadata, code/text files, folder listings, archive contents, and long clipboard texts, native `/proc` Processes (`$` / `Ctrl+p`), Ophelia quick-ask (`?`), user-pinned startup items (`~/.local/state/hemorrhagic/pins.json`), and compound-safe shell runner (`>`).

## Usage

```sh
hemorrhagic daemon   # start resident daemon (in Hyprland autostart)
hemorrhagic toggle   # instant toggle (falls back to standalone if daemon isn't running)
hemorrhagic reload   # force refresh palette & all indexes
hemorrhagic quit     # cleanly stop resident daemon
hemorrhagic --bench  # index + 1,000-query benchmark on live corpus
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
| `Ctrl+s` | `>` | Run shell command |
| — | `?` | Ask Ophelia (`Shift+Enter` asks in background) |
| `Tab` / `Shift+Tab` | — | Cycle scopes forward / backward |

### Navigation & Actions

| Key | Action |
|---|---|
| `Down` / `Up`, `Ctrl+j` / `k` | Move selection (`Down` / `Ctrl+j` on blank bar peeks panel open showing pins, or recent windows/apps if unpinned; live-previews windows & tabs inside Window/Tab scopes) |
| `jk` / `Ctrl+i` | Enter homerow hint mode (`a s d f j k l ;` to launch row 1–8; `Shift` + key for secondary action). Fast `jk` chord (~200 ms) strips the `j` and activates hints anywhere (or peeks pins + hints from blank bar); `Esc` or `Ctrl+i` exits hint mode |
| `Ctrl+Shift+p` | Pin / unpin selected item to startup pins (`~/.local/state/hemorrhagic/pins.json`, or edit `default_pins` in `pins.blood`) |
| `Enter` | Primary action (launch / focus / open / focus broot subtree on dir / play track / restore clip / `SIGTERM` proc inline) |
| `Shift+Enter` | Secondary action (queue track next without closing / open file or dir in Alacritty / open clip image in `imv` / `SIGKILL` proc inline / web fallback / Ophelia background) |
| `Ctrl+Enter` | Append music track to MPD queue (keeps launcher open) |
| `Ctrl+l` / `Ctrl+h` (or `Right` / `Left` when query empty) | Focus broot subtree on selected dir (or file's parent) / step broot root up one directory |
| `Backspace` (empty query) | Step up directory, exit scope, or collapse panel |
| `Ctrl+x` | Close selected Hyprland window / Helium tab, or `SIGTERM` selected process |
| `Ctrl+e` / `Ctrl+o` | Open selected file/folder in `nvim` / `alacritty` |
| `Ctrl+y` / `Ctrl+c` | Copy selected file/folder to Wayland clipboard (`text/uri-list` so apps & browsers paste the actual file), clipboard image bytes, or URL/PID/command/track (`Ctrl+Shift+y` / `Ctrl+Shift+c` copies the plain text path) |
| `Ctrl+Shift+v` | Paste Wayland clipboard text into the search bar |
| `Ctrl+u` | Clear query / reset scope |
| `Ctrl+r` | Reload theme, pins & re-index all providers |
| `Esc` | Exit hint mode, or dismiss launcher (reverting any live-previewed window/tab) |

## Build & NixOS

```sh
# Pure Nix build
nix build

# Local dev shell (devenv or nix develop)
devenv shell -- sh -c 'blood check . && blood test . && blood build --release -o ./hemorrhagic'
```

Add as a NixOS flake input:

```nix
inputs.hemorrhagic = {
  url = "github:1mstupid/hemorrhagic";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

And enable `inputs.hemorrhagic.nixosModules.default` with `programs.hemorrhagic.enable = true;` (or install `inputs'.hemorrhagic.packages.default`).
