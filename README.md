# Hemorrhagic

Minimal, native Wayland (`wlr-layer-shell`) desktop launcher written in [Blood](https://github.com/anomalyco/blood) (`v0.0.26`).

Initial state is a blank matte input bar (`Maple Mono NL NF`, themed from `~/.local/state/colors.ini`); results appear on a tightly hugged dropdown panel underneath only when typing, activating a scope chord, or peeking with `Down`.

## Features

- **Warm resident daemon** (`hemorrhagic daemon` + `hemorrhagic toggle|show|hide|reload|quit`): zero idle CPU via `watch_fd` over a `0o600` Unix socket (`$XDG_RUNTIME_DIR/hemorrhagic.sock`), instant reveal, automatic background reindex.
- **Zero-clone top-K fuzzy ranking** (`pkg/fuzzy`): broot-style path/multi-token file search (`alac/def`, `helix nix`, dotfile discipline) + persistent time-decayed frecency & per-query learning (`~/.local/state/hemorrhagic/frecency.json`).
- **Native loopback TCP clients** (no `xdg-open` / `curl` / `mpc` spawn tax):
  - **Helium CDP** (`127.0.0.1:9222`): live tab search/switch/close and ~3–9 ms direct tab opening (`PUT /json/new`) with Hyprland focus.
  - **MPD** (`127.0.0.1:6600` / `$MPD_HOST`): ~1 ms library indexing (`listallinfo`) and atomic play / queue-next / queue-add.
- **Unified providers**: Hyprland windows (Alt-tab `focusHistoryID` order), desktop apps, Helium live tabs & bookmarks, direct URLs & bangs (`~/.local/xdg/config/launcher-bangs.json`), broot-style home file search + live `~/` path browsing, MPD tracks, Lumin shell actions + custom aliases, Clipboard history (`%` / `Ctrl+v`, with native GPU image preview card + `imv` popout), native `/proc` Processes (`$` / `Ctrl+p`), Ophelia quick-ask (`?`), debounced `qalc` calculator (`=`), and compound-safe shell runner (`>`).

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
| `Ctrl+f` | `f ` | Indexed home files |
| `Ctrl+g` | `~/` or `/` | Live directory browser |
| `Ctrl+b` | — | Helium bookmarks & direct URLs |
| `Ctrl+d` | — | Desktop applications |
| `Ctrl+m` | `#` | MPD music tracks |
| `Ctrl+;` | `!` | Lumin shell actions & custom aliases |
| `Ctrl+v` | `%` | Clipboard history (text, links, images w/ live GPU preview) |
| `Ctrl+p` | `$` | Running processes (`/proc`, sorted by RSS) |
| `Ctrl+s` | `>` | Run shell command |
| — | `?` | Ask Ophelia (`Shift+Enter` asks in background) |
| — | `=` | Evaluate math via `qalc` (`Enter` copies result) |
| `Tab` / `Shift+Tab` | — | Cycle scopes forward / backward |

### Navigation & Actions

| Key | Action |
|---|---|
| `Down` / `Up`, `Ctrl+j` / `k` | Move selection (`Down` / `Ctrl+j` on blank bar peeks panel open; `Down`, `Enter` alt-tabs to previous window) |
| `Ctrl+i` | Toggle homerow hint mode (`a s d f j k l ;` to launch row 1–8; `Shift` + key for secondary action). Enabled automatically when opening any scope, peeking (`Down`), or drilling into a folder; press `Esc` or `Ctrl+i` to switch to typing/filtering |
| `Enter` | Primary action (launch / focus / open / drill dir / play track / restore clip / `SIGTERM` proc / copy calc) |
| `Shift+Enter` | Secondary action (queue track next / open file in Alacritty / open clip image in `imv` / `SIGKILL` proc / web fallback / Ophelia background) |
| `Ctrl+Enter` | Append music track to MPD queue |
| `Ctrl+l` / `Ctrl+h` (or `Right` / `Left` when query empty) | Drill into folder (or file's parent) / step up directory |
| `Backspace` (empty query) | Step up directory, exit scope, or collapse panel |
| `Ctrl+x` | Close selected Hyprland window / Helium tab, or `SIGTERM` selected process |
| `Ctrl+e` / `Ctrl+o` | Open selected file/folder in `nvim` / `alacritty` |
| `Ctrl+y` / `Ctrl+c` | Copy selected path, URL, PID, command, or track to Wayland clipboard (`wl-copy`) |
| `Ctrl+u` | Clear query / reset scope |
| `Ctrl+r` | Reload theme & re-index all providers |
| `Esc` | Exit hint mode, or dismiss launcher |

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
