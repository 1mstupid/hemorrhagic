# Hemorrhagic Workflow Ergonomics Design

**Date:** 2027-01-01
**Status:** Ready for user approval (builder-checked)

## Intent & Why

Hemorrhagic already covers the providers and features needed for daily use, and idle warm-daemon RAM is down to ~92 MB RSS (~61 MB PSS). The remaining friction is **keystrokes and visual scanning** in everyday flows:

- Switching windows takes too many steps (`toggle` → `Ctrl+w` → `Ctrl+i` → scan reshuffled MRU rows → key), which matters even more with a potential move from Hyprland to River (where no visual overview exists).
- `Tab` / `Shift+Tab` is spent on cycling scopes even though scopes already have `Ctrl` chords and inline prefixes, leaving entry cycling on arrows / `Ctrl+j`/`k`.
- Direct site detection relies on a hardcoded 53-TLD list in `web.blood`, missing real domains on obscure TLDs (e.g. `comix.st`, `madokami.al`) while unconditionally forcing matched URLs to rank #1.
- Unified search wastes visible slots showing both an open Window and its duplicate `.desktop` App entry.
- `Ctrl+e` kills the Alacritty terminal as soon as `nvim` exits, and neither `Ctrl+e` nor `Ctrl+o` feeds frecency learning.
- Shell scope (`>` / `Ctrl+s`) has no autocompletion, and reopening the launcher gives no quick recall of the last file search.

All ranking, IPC, DNS, and indexing improvements live natively in Blood so they carry straight over to the Blood backend if a thin Rust `wl_shm` UI is split out in a follow-up project.

## Goals

1. **Entry navigation:** Rebind `Tab` / `Shift+Tab` to cycle results (with `Tab` peeking open on the blank bar, matching `Down`), and add always-on `Ctrl+1..8` jump chords for visible rows 1–8.
2. **Direct-to-scope + `--hints` IPC:** Extend CLI and Unix socket IPC to accept `toggle|show [scope] [--hints]` so a single compositor keybind can open directly into a scope with homerow hints already armed.
3. **Stable spatial window switching:** Sort Hyprland windows by workspace instead of MRU `focusHistoryID` so row positions and hint letters stay predictable, while preserving immediate live preview and landing initial selection on the first non-current window.
4. **Unified Window + App deduplication:** Suppress duplicate `.desktop` App rows in Unified search when a matching Window is already open, with `Shift+Enter` on a Window launching a fresh app instance.
5. **Dynamic async DNS site detection:** Replace the hardcoded TLD list with a debounced, cached background `std.sys.Dns.resolve` probe so any resolvable domain appears in results without stealing rank #1 from local matches.
6. **Editor handoff & secondary-action frecency:** Make `Ctrl+e` launch `nvim` in the target's directory and drop into interactive `$SHELL` on exit; record frecency and query picks for both `Ctrl+e` and `Ctrl+o`.
7. **Last file session recall:** Pressing `Up` (or `Ctrl+k`) on the blank bar restores the last `Files` / `PathBrowse` query and broot `file_root`.
8. **Shell scope autocompletion:** Rank lazily-loaded shell history (`$HISTFILE` / `~/.zsh_history` / `~/.bash_history`), statically-indexed `$PATH` binaries, and live path arguments in Shell scope, with `Tab` cycling rows, `Right` / `Ctrl+l` pulling the selected completion into the input bar, and `Enter` executing immediately.

## Non-Goals

- Thin Rust `wl_shm` frontend / headless daemon split (tracked as a separate follow-up project).
- Visual or aesthetic UI redesign (deferred until future `amane` shell work).
- River compositor window backend (Hyprland remains the active backend until migration).
- Full zsh `compdef` flag/subcommand completion for arbitrary CLI tools.

## Anti-Goals

- Blocking the UI event loop with synchronous DNS, `curl`, or `zsh` subprocesses during typing (in-memory fuzzy ranking must remain sub-millisecond).
- Regressing idle warm-daemon RAM with unbounded caches or persistent shell history in memory when hidden.
- Flashing false-positive "Open URL" entries for local filenames (`main.rs`, `flake.nix`) or version strings (`v1.2`), or allowing a bare-domain DNS hit to outrank matching local entries.
- Breaking standalone one-shot mode, `hemorrhagic --bench`, or `blood --frozen test .`.

## Constraints

- Blood `v0.0.30` toolchain (`blood --frozen check .`, `blood --frozen test .`, `blood --frozen build --release`); zero new external Nix/package dependencies.
- Use Blood stdlib concurrency and networking (`std.sys.Dns`, `std.sync.Channel`, `std.sync.Atomic`, `std.tasks.Tasks`), keeping `rank_scoped_with_root` pure and synchronous for `--bench` and unit tests (with `std.sys.Dns.Memory` for offline DNS tests).
- `pkg/ui` maps physical Linux `Ctrl` to `ui.Mods { cmd: true }`.
- `trim_idle_state` on daemon hide must release transient shell history and live provider slices.

## Approaches

### Approach 1 — Debounced Async DNS Probe Only *(Chosen)*
Explicit URLs (`https://`, `http://`, `localhost:port`, IPv4, `.ts.net`, `.local`, `.lan`, `r/`, `gh/`) remain instant and synchronous. Any bare `host.tld` string is checked by a dedicated background worker (`fork` + `Channel` + generation counter, mirroring `preview_worker_loop` in `popout.blood`) running `std.sys.Dns.resolve(host)` after a 120 ms debounce, with a bounded in-memory positive/negative cache. Confirmed domains appear below matching local entries.
- **Why chosen:** Zero hardcoded TLD or file-extension lists to maintain, zero false-positive row flicker while typing filenames or version strings, works with `systemd-resolved` (`/etc/hosts`, LAN/Tailscale, arbitrary ccTLDs like `.st`/`.al`), and trivially unit-testable via `std.sys.Dns.Memory`. Tradeoff: ~120–150 ms wait on the first uncached lookup of a bare domain (0 ms on cache hits), and uncached bare domains do not resolve while offline.

### Approach 2 — Optimistic Syntax Match + Async DNS Pruning *(Rejected)*
Shows any bare `host.tld` not on a local file-extension blocklist immediately at 0 ms and hides it asynchronously if DNS returns `NXDOMAIN`.
- **Why rejected:** Flickers bogus "Open URL" rows on typos/version strings until DNS rejects them, and reintroduces a hardcoded file-extension exclusion list.

### Dropped Alternatives
- *Synchronous DNS or `curl`:* Blocks keystrokes and breaks pure `--bench` ranking.
- *Spawning `zsh` for completions:* 40–100 ms per-keystroke spawn latency.
- *Static ~1,500-entry IANA TLD list:* Collides with real file extensions (`.zip`, `.mov`, `.box`, `.now`) and misses `/etc/hosts` and LAN hosts.

---

## Detailed Design

### 1. Navigation: `Tab` / `Shift+Tab` and `Ctrl+1..8`

- **Rebind `Tab` / `Shift+Tab` (`main.blood`):**
  - `Tab` dispatches `Msg.Move { delta: 1i64, wrap: true }` (peeks open the panel on a blank bar, matching `Down` and `Ctrl+j`).
  - `Shift+Tab` dispatches `Msg.Move { delta: -1i64, wrap: true }`.
  - *(Agent call)* Remove `Msg.CycleScope` and `cycle_scope` since no keybinding invokes scope rotation anymore and every scope is reachable by `Ctrl` chord and/or inline prefix.
- **Always-on `Ctrl+1..8` (`main.blood`):**
  - Bind `Ctrl+1` through `Ctrl+8` (`ui.KeyIn.Char { ch: 49u32..56u32 }` with `ctrl`) to `Msg.ActivateSlot { slot: u64 }` (slots `0..7`).
  - When `is_panel_open(s)` and `s.scroll_off + slot < s.results.len()`, immediately invokes `activate_at(mut s, mut cmds, s.scroll_off + slot, false, false, false)`. Otherwise no-op.
  - *(Agent call)* Primary activation only (no `Ctrl+Shift+1..8`) because shifted digit keys produce layout-dependent symbols (`!`, `@`, `#`, …) in XKB.

### 2. Direct-to-Scope & `--hints` CLI + IPC

- **CLI (`main.blood`):**
  - Support `hemorrhagic toggle [scope] [--hints]` and `hemorrhagic show [scope] [--hints]` (accepting `scope` and `--hints` in either order after `toggle`/`show`).
  - Supported case-insensitive `scope` tokens: `unified` (default), `windows`/`win`, `tabs`/`tab`, `files`/`fil`, `bookmarks`/`bmk`, `apps`/`app`, `music`/`mus`, `actions`/`act`, `clipboard`/`clip`/`clp`, `processes`/`procs`/`prc`, `emoji`/`emj`, `ophelia`/`ask`, `shell`/`cmd`.
  - Standalone fallback (when no daemon socket is reachable) applies the same initial `scope` and `hints` flag.
- **IPC wire format (`ipc.blood`):**
  - Extend `IpcCmd` to:
    - `Toggle { scope: QueryMode, hints: bool }`
    - `Show { scope: QueryMode, hints: bool }`
    - `Hide`, `Reload`, `Quit`
  - Single-line space-separated commands on `$XDG_RUNTIME_DIR/hemorrhagic.sock` (e.g. `toggle`, `toggle windows`, `toggle windows hints`, `show clipboard`). Existing bare `toggle`/`show` continue to parse as `{ scope: .Unified, hints: false }`.
- **Daemon visibility & switching behavior *(Agent call on already-visible transitions)*:**
  - `Show { scope, hints }`: reveals (if hidden) or stays visible, resets query/file_root, sets `s.scope = scope`, refreshes live state (if newly revealed), recomputes results, and sets `s.hint_mode = hints && s.results.len() > 0u64`.
  - `Toggle { scope, hints }`:
    - If hidden → behaves like `Show { scope, hints }`.
    - If already visible **in the same `scope`** → hides (dismisses) the launcher.
    - If already visible **in a different `scope`** → switches directly to `scope` (clearing query/file_root and applying `hints`) instead of hiding.
  - When `hints == true` with `scope == .Unified`, sets `s.peek_open = true` so pins/recents open with hints armed immediately.

### 3. Workspace-Ordered Hyprland Windows & Live Preview

- **Sorting (`index.blood` — `parse_hypr_clients_json`):**
  - Read `workspace.id` alongside `workspace.name` from `hyprctl -j clients`.
  - Sort all mapped windows (including the currently focused window) by:
    1. Regular workspaces (`is_special == false`) before special workspaces (`is_special == true`).
    2. Regular workspaces: numeric `workspace.id` ascending (`1, 2, …, 10`, falling back to lexicographic `workspace.name` if unavailable).
    3. Special workspaces: lexicographic `workspace.name` ascending.
    4. *(Agent call)* Tie-breaker within the same workspace: window hex address ascending (rather than `focusHistoryID`), so two windows on the same workspace never swap hint keys when switching between them.
- **Initial selection (`main.blood`):**
  - *(Agent call)* Keep the currently focused window in its real workspace slot so hint letters never shift.
  - When entering `.Windows` scope with an empty query (via `Ctrl+w`, `@`, or IPC), initialize `s.selected` to the first row whose `value != s.orig_hypr.win_addr` (falling back to `0` if none), and `clamp_scroll`.
  - Immediate live preview (`sync_live_preview`) stays unchanged: opening `.Windows` previews `s.selected` immediately and reverts to `s.orig_hypr` on `Esc`. Typing a non-empty filter query resets `s.selected = 0` as usual.

### 4. Unified Window + App Deduplication

- **App lookup index (`index.blood`):**
  - Alongside `class_icons`, build `class_apps: Map<str, u64>` during `scan_apps_with_icons` mapping lowercased `StartupWMClass`, `.desktop` id stem, tail segment after the last `.`, `title_low`, and `Exec` basename to the corresponding index in `idx.apps` (without overwriting higher-priority exact matches).
  - Add `match_window_app_index(win: Entry, class_apps: Map<str, u64>) -> Option<u64>` checking `win.extra` (lowercased Hyprland class), its tail segment after `.`, and fallback `win.title_low`.
- **Suppression & ranking in `.Unified` (`rank.blood`):**
  - In `.Unified` scope only (both non-empty queries and unpinned empty-query fallback), compute the set of `idx.apps` indices matched by any open window in `idx.windows` and exclude those indices when collecting `idx.apps`.
  - Never suppress apps in explicit `.Apps` scope (`Ctrl+d`).
  - *(Agent call — jump-or-launch metadata inheritance)* When scoring a `.Window` in `.Unified` that resolves to a suppressed `.App` via `match_window_app_index`, score it using `max(score_entry(win), score_entry(matched_app))` and inherit the matched App's `frecency_bonus` (`app:<exec>`) and `query_pick_key` match. That way queries targeting the app's `.desktop` `Name`, `GenericName`, `Keywords`, or learned alias (e.g. `"terminal"`, `"browser"`, `"term"`) still surface and focus the running Window instead of returning empty or spawning a duplicate.
- **Frecency & `query_picks` recording for `.Window` (`main.blood`):**
  - *(Agent call)* Capture `exec_scope: QueryMode` alongside `exec_query` when committing an activation. When `execute_chosen` runs for a `.Window` that resolves to a matched `.App`:
    - Record `app:<exec>` frecency on both `Enter` (in `.Unified`) and `Shift+Enter` (in any scope), so always-open daily apps don't decay out of frecency.
    - Record `query_picks` under `app:<exec>` when activated from `.Unified` (both `Enter` and `Shift+Enter`), and skip `query_picks` when invoked from `.Windows` scope (`Ctrl+w` / `@`) so filtering windows by a tab/page title (e.g. `"gh"`) never pollutes `.Unified` query aliases.
- **`Shift+Enter` spawns a fresh instance (`actions.blood`, `main.blood`):**
  - In `activate_entry` for `.Window`:
    - `shift_pressed == false`: focus existing window (`focus_hypr_window`, unchanged).
    - `shift_pressed == true`: resolve matched `App` via `match_window_app_index(e, idx.class_apps)` and launch it (honoring `extra == "terminal"` identically to `.App` activation). If no app matches, fall back to focusing the window.
  - Works identically from hint mode (`Shift + <hint key>` passes `shift = true`).
  - *(Agent call — live-preview revert on fresh spawn)* When committing a `.Window` activation with `shift == true` while live preview is active (`did_preview_win` / `did_preview_tab`), revert Hyprland back to `orig_hypr` **before** launching the new app instance so it opens on the user's original workspace rather than the temporarily live-previewed workspace. (Normal `Enter` keeps the live-previewed window as today.)

### 5. Dynamic Async DNS Site Detection (Approach 1)

- **URL classification (`web.blood`):**
  - Remove `KNOWN_TLDS` and `AMBIGUOUS_FILE_TLDS`.
  - Keep `looks_like_explicit_url(raw: str) -> bool` synchronous and instant for:
    - Schemes: `http://`, `https://`, `file://`, `magnet:?`, `mailto:` (with `@`).
    - Shorthands: `r/<sub>`, `gh/<owner>/<repo>`.
    - Local/IP hosts: `localhost`, IPv4, `.ts.net`, `.local`, `.lan`.
  - Add `extract_bare_domain_candidate(raw: str) -> Option<str>`:
    - Rejects empty strings, whitespace, explicit URLs, and scope-prefixed queries (`/`, `~`, `@`, `#`, `!`, `%`, `$`, `?`, `:`, `>`).
    - Extracts host before optional `/`, `?`, `#`, and strips optional valid `:port` (`1..65535`).
    - Requires `>= 2` dot-separated valid DNS labels (`[a-zA-Z0-9-]`, 1..63 chars, no leading/trailing `-`, total `<= 253`).
    - Requires the final label (TLD) to be `>= 2` ASCII letters (`[a-zA-Z]+`) so numeric version strings like `v1.2` or `0.0.30` never trigger DNS.
    - Returns lowercased bare `host`.
- **Async worker & bounded cache (`dns.blood` or `web.blood` + `main.blood`):**
  - Spawn a background worker task (`fork { dns_worker_loop(...) }`) in both `run_daemon` and `run_standalone` with unbounded `Channel<DnsReq>`, `Channel<DnsRes>`, and `Atomic<u64>` generation counter.
  - Worker coalesces burst requests (resolving only the latest generation) and calls `std.sys.Dns.resolve(host)`:
    - `addrs.len() > 0` → `DnsOutcome.Found`.
    - `DnsError.NotFound` / `DnsError.InvalidHost` → `DnsOutcome.NotFound` (cached as `false`).
    - *(Agent call)* `DnsError.TemporaryFailure` / `ServerFailure` / other errors → `DnsOutcome.Transient` (NOT cached, so recovering from offline/flaky DNS works immediately without restarting the daemon).
  - Active scopes: only probe when effective mode is `.Unified` or `.Bookmarks`.
  - Debounce: wait `120 ms` (`120_000_000 ns`) after the last query change before dispatching an uncached host.
  - Cache: `Map<str, bool>` on `AppState` capped at `256` entries (cleared when capacity exceeded; retained across hide/show so repeat domains resolve in 0 ms).
- **Non-first ranking (`rank.blood`):**
  - Thread `dns_confirmed_host: str` (empty unless current query's candidate host is cached `true`) into `rank_scoped_with_root` (existing `rank_all` / `rank_scoped` pass `""` and remain 100% pure).
  - Explicit URLs and bangs stay at index 0 as before.
  - A DNS-confirmed bare domain (`https://<query>`) is inserted **after** matching local entries, *(Agent call)* clamped to at most index `VISIBLE_ROWS - 1` (`min(local_count, 7)`) so it never steals #1 from a matching local file/app/window (`main.rs`), naturally takes #1 when nothing local matches (`comix.st`, `madokami.al`), and never gets buried off-screen below page 1 when fuzzy file matches are plentiful.
  - When an async `DnsRes` arrives for the active query while visible, recompute results while **preserving the user's current `s.selected` row** (so moving the cursor isn't disrupted) and invalidate the scene.

### 6. `Ctrl+e` Editor Terminal Handoff & Secondary-Action Frecency

- **`open_in_editor(path: str, is_dir: bool)` (`actions.blood`):**
  - Working directory: `dir = if is_dir { path } else { parent_of(path) }`.
  - Shell: `std.sys.Env.var("SHELL")` with non-empty fallback `"sh"`.
  - Command: `alacritty --working-directory <quoted_dir> -e sh -c 'nvim "$1"; exec "$2"' _ <quoted_path> <quoted_shell>` so quitting `nvim` drops directly into an interactive shell (`zsh`) in `<dir>`.
- **Frecency on `Ctrl+e` and `Ctrl+o` (`main.blood`):**
  - Record `frecency_record`, `frecency_record_query`, and `save_frecency` when executing `OpenEditor` or `OpenTerminal` on `.File` / `.Dir` entries before hiding.

### 7. Blank-Bar `Up` Recalls Last File Session

- **Session memory (`main.blood`):**
  - Persist `last_file_scope: QueryMode`, `last_file_query: str`, and `last_file_root: str` on `AppState` across hide/show (do **not** clear in `trim_idle_state`; in-memory only, no extra disk file).
  - Record whenever dismissing or activating from an effective `.Files` or `.PathBrowse` session where `!term.is_empty() || !s.file_root.is_empty()` *(Agent call: skips empty `Ctrl+f` peeks so a real file search isn't overwritten)*.
  - Normalize inline `f <term>` / `~/<term>` unified queries to `last_file_scope = .Files` with `last_file_query = term` so recall restores clean `Files` scope state.
- **Recall trigger (`main.blood`):**
  - In `Msg.Move { delta, .. }` when `!is_panel_open(s)` and `delta < 0i64` (`Up` or `Ctrl+k`): if `!(s.last_file_scope is .Unified)`, restore `scope`, `file_root`, `query`, recompute results, and keep search focused. If nothing has been recorded yet, no-op.

### 8. Shell Scope (`>` / `Ctrl+s`) Autocompletion

- **Data sources (`index.blood`):**
  - **`$PATH` binaries (static):** `scan_path_bins() -> Vec<str>` walks `$PATH` directories at boot, 5-minute background refresh, and `Ctrl+r`, deduplicating executable/regular/symlink filenames plus common shell builtins *(Agent call: `cd`, `export`, `unset`, `alias`, `echo`, `kill`, `fg`, `bg`, `source`, `exec`)*. Stored compactly in `Index`.
  - **Shell history (lazy, zero idle RAM):** `scan_shell_history(home: str) -> Vec<str>` loads on entering Shell scope (if not already loaded for the current visible session) and is cleared in `trim_idle_state` on hide. Checks `$HISTFILE`, then `~/.zsh_history`, then `~/.bash_history`; parses both zsh extended format (`: <ts>:<dur>;<cmd>`, including `\`-escaped continuations) and plain lines, deduplicating MRU-first and capping at 2,000 entries.
  - **Live path argument completion:** When the shell term contains whitespace and the last whitespace-delimited token starts with `~/`, `/`, `./`, or `../` (or is `~` / `.`), resolve its directory using `list_directory` (reusing `path_dir_cached` / `path_entries` so repeated keystrokes don't re-stat the directory).
- **Ranking (`rank.blood`):**
  - Empty query in `.Shell`: show MRU shell history entries (up to `limit`).
  - Non-empty query in `.Shell`:
    - **Row 0 is always the exact raw typed command** (`subtitle: "sh -c"`) so pressing `Enter` always executes literally what you typed with no accidental history substitution.
    - When completing a path argument: rows `1..N` show matching files/dirs under that directory, formatted with the full completed command as `value` (appending `/` for directories so chained completions work seamlessly).
    - Otherwise (first token or general command): rows `1..N` show fuzzy-ranked matches from shell history (recency-weighted, skipping any exact duplicate of row 0) and `$PATH` binaries (for first-token queries, skipping exact duplicate of row 0).
- **Interaction (`main.blood`):**
  - `Tab` / `Shift+Tab`: cycle suggestions (consistent across all scopes).
  - `Enter`: immediately runs the selected row (`e.value`).
  - `Ctrl+l` (always) and `Right` (when `s.query.is_empty() || s.selected > 0u64` in `.Shell`, so normal text caret movement stays intact while typing on row 0): pull the selected suggestion's command into `s.query` (preserving the `> ` prefix if invoked via inline `>` in `.Unified`, or setting `s.query` directly in `Ctrl+s` `.Shell` scope), reset `s.selected = 0`, and recompute so you can keep editing/adding arguments.

---

## Left to the Builder

- Module layout: whether the DNS worker lives in a new `dns.blood` file or `web.blood`, and whether shell history / `$PATH` scanning lives in `index.blood` or a new `shell.blood`.
- Internal storage representation for `$PATH` binaries and shell history (e.g. `Vec<Entry>` vs compact string/arena representation) as long as idle RAM stays flat and `--bench` stays sub-millisecond.
- Exact fuzzy score bonus weights for shell history vs `$PATH` binaries and exact `pkg/ui` key-routing detail for `Right` when `selected > 0` in Shell scope (matching the behavioral rule above).
- Updating `README.md` keybinding and CLI documentation once implementation lands.
