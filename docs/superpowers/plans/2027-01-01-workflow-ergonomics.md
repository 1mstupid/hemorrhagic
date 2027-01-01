# Hemorrhagic Workflow Ergonomics Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cut daily keystrokes and visual scanning across `hemorrhagic` by rebinding `Tab`/`Shift+Tab` to entry navigation, adding `Ctrl+1..8` jump chords, direct-to-scope + `--hints` IPC, workspace-ordered windows, Unified Window+App deduplication (`Shift+Enter` fresh launch), debounced async DNS site detection, `Ctrl+e` shell handoff + secondary-action frecency, blank-bar `Up` file recall, and Shell scope autocompletion.

**Architecture:** All ranking, IPC, DNS probing, window/app matching, and shell-completion indexing stay purely in Blood modules (`ipc.blood`, `web.blood`, `dns.blood`, `shell.blood`, `index.blood`, `rank.blood`, `actions.blood`) decoupled from `pkg/ui` rendering in `main.blood`, so the backend carries straight over to a future thin Rust `wl_shm` UI. Async DNS uses a dedicated `fork` + `Channel` + `Atomic` generation worker mirroring `preview_worker_loop` in `popout.blood`, keeping `rank_scoped_full` synchronous and sub-millisecond; shell history loads lazily on entering Shell scope and trims back to 0 KB on hide.

**Tech Stack:** Blood `v0.0.30` (`std.sys.Dns`, `std.sync.Channel`, `std.sync.Atomic`, `std.tasks.Tasks`, `pkg/fuzzy`, `pkg/ui`), Nix devShell / flake.

**Spec:** `docs/superpowers/specs/2027-01-01-workflow-ergonomics-design.md`

## Global Constraints

- Toolchain: Blood `v0.0.30`; zero new external Nix or Blood package dependencies.
- Build/test commands: run inside `nix develop --command ...` (remove any `./result` symlink in the repo root before running `blood` commands, because Blood refuses symlinks inside package directories; always pass `nix build --out-link /tmp/hemorrhagic-result`).
- No blocking DNS, `curl`, or `zsh` subprocesses on the UI keystroke path; `rank_scoped_full` / `rank_all` / `--bench` must stay pure, synchronous, and sub-millisecond.
- Idle daemon memory hygiene: `trim_idle_state` must clear `idx.shell_history` and live snapshots; DNS cache is bounded to `256` entries; `$PATH` binary list is stored compactly.
- `pkg/ui` maps physical Linux `Ctrl` to `ui.Mods { cmd: true }`.
- `std.sys.Dns` is already provided by `std.sys.Host` in `main()`; offline unit tests use `provide { std.sys.Dns.Memory }`.

## Review Focus

1. **Inline `> ` vs `Ctrl+s` shell completion acceptance:** Accepting a completion when in `.Unified` inline `>` mode must preserve the `"> "` prefix so the launcher stays in Shell scope, whereas `Ctrl+s` (`.Shell` scope) must not prepend `"> "` (pinned in Task 7).
2. **Bare-domain candidate filtering with ports, paths, and non-domains:** `comix.st/manga/1` and `madokami.al:8443/list` must extract bare host `"comix.st"` / `"madokami.al"` and normalize to `https://...`, while `v1.2`, `0.0.30`, `a.b`, `foo.`, `.hidden`, `foo..bar`, `host:99999`, and whitespace/scope-prefixed strings must return `.None` without touching DNS (pinned in Task 2).
3. **Real `~/.zsh_history` quirks:** Embedded semicolons (`: 1700000000:0;echo a; echo b`), backslash multiline continuations, duplicate commands (newest occurrence must win MRU position 0), and malformed UTF-8 bytes must parse cleanly without truncation or panics (pinned in Task 3).
4. **Multiple windows of the same app + unmatched windows:** Two open windows of the same `.desktop` app must both stay visible in `.Unified` while suppressing the `.desktop` App entry and matching app keywords like `"terminal"`; `Shift+Enter` on a window with no matching `.desktop` app must safely fall back to focusing (pinned in Tasks 4 & 5).
5. **Async DNS arrival preserving selection and ignoring stale hosts:** A DNS result arriving after the user moved `s.selected` down must update `s.results` without resetting `s.selected` to `0`, a stale DNS result for an older query must be ignored, and transient DNS failures must not be cached negatively (pinned in Tasks 2 & 7; page-1 clamping with >8 local matches pinned in Task 5).

---

## File Map

| File | Responsibility |
|---|---|
| `ipc.blood` | Parameterized `IpcCmd` (`Toggle`/`Show` with `scope` + `hints`), scope token parsing, CLI arg parsing, wire serialization. |
| `web.blood` | Split synchronous `looks_like_explicit_url` from bare-domain `extract_bare_domain_candidate` and `build_confirmed_domain_match`; remove `KNOWN_TLDS` / `AMBIGUOUS_FILE_TLDS`. |
| `dns.blood` *(new)* | Background `std.sys.Dns.resolve` worker (`dns_worker_loop`, `dns_probe_host`), `DnsOutcome` (`Found`/`NotFound`/`Transient`), and bounded 256-entry `dns_cache_put`. |
| `shell.blood` *(new)* | `$PATH` + builtin binary scanner (`scan_path_bins`), zsh/bash history parser (`parse_shell_history_bytes`, `scan_shell_history`), trailing path-arg splitter (`split_shell_path_arg`), and completion formatter. |
| `index.blood` | Workspace-ordered `parse_hypr_clients_json`, `class_apps` map + `match_window_app_index`, and `Index.path_bins` / `Index.shell_history` fields. |
| `actions.blood` | `build_editor_command` + `open_in_editor(path, is_dir)` (dir + interactive `$SHELL` after `nvim`), and `.Window` `shift_pressed` fresh app launch in `activate_entry`. |
| `rank.blood` | Remove `cycle_scope`; add `rank_scoped_full` with Unified Window+App suppression + metadata/frecency inheritance, page-1-clamped non-first DNS insertion, and `.Shell` history/`$PATH`/path-arg ranking. |
| `main.blood` | Wire `Tab`/`Shift+Tab`, `Ctrl+1..8`, parameterized IPC/CLI, workspace initial window selection, `Shift+Enter` preview revert, `Ctrl+e`/`Ctrl+o`/Window frecency, blank-bar `Up` file recall, async DNS worker + debounce, and lazy Shell history + `Right`/`Ctrl+l` acceptance. |
| `README.md` | Update keybindings and CLI usage documentation. |

---

### Task 1: Parameterized IPC & CLI Scope/Hints Parsing

**Files:**
- Modify: `ipc.blood`

**Interfaces:**
- Consumes: `QueryMode` from `rank.blood` (same `hemorrhagic` namespace).
- Produces:
  - `pub enum IpcCmd { Toggle { scope: QueryMode, hints: bool }, Show { scope: QueryMode, hints: bool }, Hide, Reload, Quit }`
  - `pub fn parse_ipc_scope(raw: str) -> Option<QueryMode>`
  - `pub fn ipc_scope_token(scope: QueryMode) -> str`
  - `pub fn parse_ipc_cmd(raw: str) -> Option<IpcCmd>`
  - `pub fn format_ipc_cmd(verb: str, scope: QueryMode, hints: bool) -> str`
  - `pub fn parse_cli_scope_hints(args: [str]) -> (QueryMode, bool)`

- [ ] **Step 1: Write the failing test in `ipc.blood`**

Replace the existing `test "parse_ipc_cmd parses all daemon commands"` in `ipc.blood` with tests covering bare commands, scoped commands, `--hints`/`hints` in either order, all scope aliases, and CLI/wire round-trips:

```blood
test "parse_ipc_cmd and CLI args handle scopes, aliases, and hints flag" {
    assert parse_ipc_cmd("toggle\n") is .Some(.Toggle { scope: .Unified, hints: false })
    assert parse_ipc_cmd("SHOW") is .Some(.Show { scope: .Unified, hints: false })
    assert parse_ipc_cmd("toggle windows hints") is .Some(.Toggle { scope: .Windows, hints: true })
    assert parse_ipc_cmd("toggle --hints win") is .Some(.Toggle { scope: .Windows, hints: true })
    assert parse_ipc_cmd("show clipboard") is .Some(.Show { scope: .Clipboard, hints: false })
    assert parse_ipc_cmd("show clip --hints") is .Some(.Show { scope: .Clipboard, hints: true })
    assert parse_ipc_cmd("toggle hints") is .Some(.Toggle { scope: .Unified, hints: true })
    assert parse_ipc_cmd("hide") is .Some(.Hide)
    assert parse_ipc_cmd("reload") is .Some(.Reload)
    assert parse_ipc_cmd("quit") is .Some(.Quit)
    assert parse_ipc_cmd("ping") is .None
    assert parse_ipc_cmd("toggle bogusscope") is .None

    assert parse_ipc_scope("tabs") is .Some(.Tabs)
    assert parse_ipc_scope("fil") is .Some(.Files)
    assert parse_ipc_scope("bmk") is .Some(.Bookmarks)
    assert parse_ipc_scope("app") is .Some(.Apps)
    assert parse_ipc_scope("mus") is .Some(.Music)
    assert parse_ipc_scope("act") is .Some(.Actions)
    assert parse_ipc_scope("procs") is .Some(.Processes)
    assert parse_ipc_scope("emj") is .Some(.Emoji)
    assert parse_ipc_scope("ask") is .Some(.Ophelia)
    assert parse_ipc_scope("cmd") is .Some(.Shell)

    let wire = format_ipc_cmd("toggle", .Windows, true)
    assert parse_ipc_cmd(wire) is .Some(.Toggle { scope: .Windows, hints: true })

    let a1: Vec<str> = ["windows", "--hints"]
    let (s1, h1) = parse_cli_scope_hints(a1.view_of())
    assert (s1 is .Windows) && h1
    let a2: Vec<str> = ["--hints", "music"]
    let (s2, h2) = parse_cli_scope_hints(a2.view_of())
    assert (s2 is .Music) && h2
    let a3: Vec<str> = []
    let (s3, h3) = parse_cli_scope_hints(a3.view_of())
    assert (s3 is .Unified) && !h3
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `nix develop --command blood test . -k "parse_ipc_cmd"`
Expected: FAIL (type/compile errors: `IpcCmd.Toggle` has no fields, `parse_ipc_scope`/`format_ipc_cmd`/`parse_cli_scope_hints` undefined).

- [ ] **Step 3: Implement parameterized `IpcCmd`, scope parser, and CLI helper in `ipc.blood`**

Update `IpcCmd` to carry `{ scope: QueryMode, hints: bool }` on `Toggle` and `Show`. Implement:
- `parse_ipc_scope(raw: str) -> Option<QueryMode>` mapping case-insensitive tokens: `unified` → `.Unified`; `windows`/`win` → `.Windows`; `tabs`/`tab` → `.Tabs`; `files`/`fil` → `.Files`; `bookmarks`/`bmk` → `.Bookmarks`; `apps`/`app` → `.Apps`; `music`/`mus` → `.Music`; `actions`/`act` → `.Actions`; `clipboard`/`clip`/`clp` → `.Clipboard`; `processes`/`procs`/`prc` → `.Processes`; `emoji`/`emj` → `.Emoji`; `ophelia`/`ask` → `.Ophelia`; `shell`/`cmd` → `.Shell`.
- `ipc_scope_token(scope: QueryMode) -> str` returning canonical names (`"unified"`, `"windows"`, `"tabs"`, `"files"`, `"bookmarks"`, `"apps"`, `"music"`, `"actions"`, `"clipboard"`, `"processes"`, `"emoji"`, `"ophelia"`, `"shell"`).
- `parse_ipc_cmd(raw: str) -> Option<IpcCmd>` splitting trimmed lowercase tokens on ASCII space; for `"toggle"` / `"show"`, accepting optional scope token and optional `"hints"` / `"--hints"` in any order, rejecting unknown tokens as `.None`.
- `format_ipc_cmd(verb: str, scope: QueryMode, hints: bool) -> str` formatting `"${verb}"`, plus `" ${ipc_scope_token(scope)}"` when not `.Unified`, plus `" hints"` when `hints`.
- `parse_cli_scope_hints(args: [str]) -> (QueryMode, bool)` parsing trailing CLI args after `toggle`/`show` (`--hints` or `hints` sets `hints = true`; any valid `parse_ipc_scope` token sets `scope`).
- Update the temporary pattern match in `main.blood` (`run_daemon` lines ~1545-1565) ONLY to destructure `.Toggle { .. }` and `.Show { .. }` so the whole package compiles (full daemon scope/hints behavior lands in Task 6).

- [ ] **Step 4: Run tests to verify they pass**

Run: `nix develop --command blood test . -k "parse_ipc_cmd"`
Expected: PASS (`passed=1 failed=0`).

- [ ] **Step 5: Commit**

```bash
git add -- ipc.blood main.blood
git commit -m "feat(ipc): support scoped and --hints toggle/show IPC commands" -- ipc.blood main.blood
```

---

### Task 2: Explicit URL Splitting & Async DNS Worker

**Files:**
- Modify: `web.blood`
- Create: `dns.blood`
- Modify: `rank.blood` (update 1 existing `"github.com"` test line to `"https://github.com"`)

**Interfaces:**
- Consumes: `std.sys.Dns`, `std.sys.DnsError`, `std.sync.Channel`, `std.sync.Atomic`.
- Produces:
  - In `web.blood`:
    - `pub fn looks_like_explicit_url(raw: str) -> bool`
    - `pub fn looks_like_url(raw: str) -> bool` (forwards to `looks_like_explicit_url`)
    - `pub fn extract_bare_domain_candidate(raw: str) -> Option<str>`
    - `pub fn build_confirmed_domain_match(raw: str) -> WebMatch`
  - In `dns.blood`:
    - `pub const DNS_DEBOUNCE_NS: u64 = 120000000u64`
    - `pub const DNS_CACHE_MAX: u64 = 256u64`
    - `@derive(Copy, Eq, Show) pub enum DnsOutcome { Found, NotFound, Transient }`
    - `pub struct DnsReq { pub gen: u64, pub host: str }`
    - `pub struct DnsRes { pub gen: u64, pub host: str, pub outcome: DnsOutcome }`
    - `pub fn dns_probe_host(host: str) -> DnsOutcome needs { std.sys.Dns }`
    - `pub fn dns_cache_put(mut cache: Map<str, bool>, host: str, resolved: bool)`
    - `pub fn dns_worker_loop(req_ch: std.sync.Channel<DnsReq>, res_ch: std.sync.Channel<DnsRes>, latest_gen: std.sync.Atomic<u64>) needs { std.sys.Dns }`

- [ ] **Step 1: Write failing tests in `web.blood` and `dns.blood`**

Update the test in `web.blood` (pinning Review Focus #2: ports, paths, uppercase domains, numeric versions, 1-char TLDs, invalid ports, scope prefixes, and whitespace):

```blood
test "explicit URLs stay synchronous while bare domains extract strictly for async DNS" {
    // Explicit URLs (instant, synchronous)
    assert looks_like_explicit_url("https://docs.rs")
    assert looks_like_explicit_url("http://example.org/a")
    assert looks_like_explicit_url("100.117.26.7:8085")
    assert looks_like_explicit_url("localhost:8085/unread")
    assert looks_like_explicit_url("box.tail123.ts.net:3000")
    assert looks_like_explicit_url("printer.local")
    assert looks_like_explicit_url("router.lan")
    assert looks_like_explicit_url("r/nixos")
    assert looks_like_explicit_url("gh/anomalyco/blood")
    assert !looks_like_explicit_url("github.com")
    assert !looks_like_explicit_url("comix.st")
    assert !looks_like_explicit_url("madokami.al")
    assert !looks_like_explicit_url("main.rs")

    // Bare domain candidates for async DNS
    assert extract_bare_domain_candidate("comix.st") is .Some("comix.st")
    assert extract_bare_domain_candidate("madokami.al") is .Some("madokami.al")
    assert extract_bare_domain_candidate("COmix.ST/manga/1?p=2") is .Some("comix.st")
    assert extract_bare_domain_candidate("madokami.al:8443/list") is .Some("madokami.al")
    assert extract_bare_domain_candidate("github.com") is .Some("github.com")
    assert extract_bare_domain_candidate("main.rs") is .Some("main.rs")

    // Rejected non-domains (never hit DNS)
    assert extract_bare_domain_candidate("https://comix.st") is .None
    assert extract_bare_domain_candidate("localhost:8085") is .None
    assert extract_bare_domain_candidate("100.117.26.7:8085") is .None
    assert extract_bare_domain_candidate("v1.2") is .None
    assert extract_bare_domain_candidate("0.0.30") is .None
    assert extract_bare_domain_candidate("a.b") is .None
    assert extract_bare_domain_candidate("foo.") is .None
    assert extract_bare_domain_candidate(".hidden") is .None
    assert extract_bare_domain_candidate("foo..bar") is .None
    assert extract_bare_domain_candidate("bad_host.com") is .None
    assert extract_bare_domain_candidate("comix.st:99999") is .None
    assert extract_bare_domain_candidate("comix.st:0") is .None
    assert extract_bare_domain_candidate("f comix.st") is .None
    assert extract_bare_domain_candidate("/etc/hosts.conf") is .None
    assert extract_bare_domain_candidate("~/notes.md") is .None
    assert extract_bare_domain_candidate("@comix.st") is .None
    assert extract_bare_domain_candidate("firefox") is .None

    let wm = build_confirmed_domain_match("comix.st/manga/1")
    assert wm.is_direct_url && wm.title == "comix.st" && wm.url == "https://comix.st/manga/1"
    assert match_web_direct("yt rust") is .Some(m) && m.bang_name == "YouTube"
}
```

Create `dns.blood` with offline unit tests using `provide { std.sys.Dns.Memory }` (pinning `Found`, `NotFound`, `Transient`, cache bound, and worker generation coalescing):

```blood
namespace hemorrhagic

test "dns_probe_host distinguishes Found, NotFound, and Transient using Dns.Memory" {
    provide { std.sys.Dns.Memory } {
        std.sys.DnsTable.set("comix.st", ["1.2.3.4"])
        std.sys.DnsTable.set_error("missing.nope", std.sys.DnsError.NotFound { host: "missing.nope" })
        std.sys.DnsTable.set_error("offline.al", std.sys.DnsError.TemporaryFailure { host: "offline.al" })

        assert dns_probe_host("comix.st") is .Found
        assert dns_probe_host("missing.nope") is .NotFound
        assert dns_probe_host("offline.al") is .Transient
    }
}

test "dns_cache_put enforces DNS_CACHE_MAX bound and preserves newest entry" {
    let cache: Map<str, bool> = Map.new()
    for i in 0..DNS_CACHE_MAX {
        dns_cache_put(mut cache, "h${i}.test", true)
    }
    assert cache.len() == DNS_CACHE_MAX
    dns_cache_put(mut cache, "fresh.st", true)
    assert cache.len() == 1u64
    assert (cache.get("fresh.st") catch { NotFound {} => false }) == true
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `nix develop --command blood test . -k "dns_probe_host"`
Expected: FAIL (`dns_probe_host`, `looks_like_explicit_url`, `extract_bare_domain_candidate` undefined).

- [ ] **Step 3: Implement URL classification in `web.blood` and async DNS worker in `dns.blood`**

In `web.blood`:
- Delete `KNOWN_TLDS`, `AMBIGUOUS_FILE_TLDS`, `is_known_tld`, `is_ambiguous_file_tld`.
- Implement `looks_like_explicit_url(raw: str) -> bool`: returns `true` for schemes (`http://`, `https://`, `file://`, `magnet:?`, `mailto:` with `@`), shorthands (`r/` len >= 4, `gh/` with `/` after `gh/`), `localhost`, `is_ipv4(host)`, `.ts.net` (len > 7), `.local` (len > 6), `.lan` (len > 4). Have `looks_like_url(raw)` call `looks_like_explicit_url(raw)`.
- Implement `extract_bare_domain_candidate(raw: str) -> Option<str>`:
  - Trim `raw`; return `.None` if empty, `has_whitespace(t)`, starts with `/`, `~`, `@`, `#`, `!`, `%`, `$`, `?`, `:`, `>`, or `looks_like_explicit_url(t)`.
  - Slice authority before first `/`, `?`, or `#`.
  - If authority contains `:`, validate the substring after `:` parses as `u64` in `1..=65535` (return `.None` if malformed or out of range, or if multiple `:` exist).
  - Lowercase host; reject if `host.len() > 253` or labels count `< 2`; check every label with `is_valid_host_label(l)`; check final TLD label has `len >= 2` and every byte is ASCII `[a-z]`.
  - Return `.Some(host)`.
- Implement `build_confirmed_domain_match(raw: str) -> WebMatch`: normalizes via `normalize_url(raw.trim())`, sets `title = domain_of(url)`, `subtitle = url.clone()`, `is_direct_url = true`, `bang_name = "Open URL"`.
- Update the existing single-line assertion in `rank.blood` (`r4 = rank_all(mut m, idx, "github.com", ...)` → `"https://github.com"`) so the entire `blood test .` suite stays green immediately after Task 2 (Task 5 then adds full bare-domain DNS ranking tests).

In `dns.blood`:
- Implement `dns_probe_host(host: str) -> DnsOutcome needs { std.sys.Dns }`: calls `std.sys.Dns.resolve(host)` returning `.Found` if `addrs.len() > 0u64` else `.NotFound`; maps `DnsError.NotFound` and `DnsError.InvalidHost` to `.NotFound`; maps `TemporaryFailure`, `ServerFailure`, `OutOfMemory`, `Platform` to `.Transient`.
- Implement `dns_cache_put(mut cache: Map<str, bool>, host: str, resolved: bool)`: if `!cache.contains(host) && cache.len() >= DNS_CACHE_MAX`, clear `cache = Map.new()`; then `cache.insert(host.clone(), resolved)`.
- Implement `dns_worker_loop(req_ch, res_ch, latest_gen)`: identical coalescing loop to `preview_worker_loop` in `popout.blood` — blocks on `req_ch.recv()`, drains any newer pending items via `try_recv()`, skips stale `cur.gen != latest_gen.load(.Acquire)`, runs `dns_probe_host(cur.host)`, and sends `DnsRes` if generation is still current.

- [ ] **Step 4: Run tests to verify they pass**

Run: `nix develop --command blood test .`
Expected: ALL tests pass (`failed=0`).

- [ ] **Step 5: Commit**

```bash
git add -- web.blood dns.blood rank.blood
git commit -m "feat(web,dns): split explicit URLs from async std.sys.Dns bare-domain probe" -- web.blood dns.blood rank.blood
```

---

### Task 3: Shell History, `$PATH` Binaries, and Path-Arg Helpers

**Files:**
- Create: `shell.blood`
- Modify: `index.blood`

**Interfaces:**
- Consumes: `expand_home`, `parent_of`, `basename_of` from `index.blood`.
- Produces:
  - In `shell.blood`:
    - `pub const SHELL_HISTORY_MAX: u64 = 2000u64`
    - `pub struct ShellPathArg { pub prefix: str, pub dir: str, pub filter: str, pub raw_dir_prefix: str }`
    - `pub fn parse_shell_history_bytes(data: [u8], max_entries: u64) -> Vec<str>`
    - `pub fn scan_shell_history(home: str) -> Vec<str> needs { std.sys.Fs, std.sys.Env }`
    - `pub fn scan_path_bins() -> Vec<str> needs { std.sys.Fs, std.sys.Env }`
    - `pub fn split_shell_path_arg(term: str, home: str) -> Option<ShellPathArg>`
    - `pub fn format_shell_completion_cmd(pa: ShellPathArg, name: str, is_dir: bool) -> str`
  - In `index.blood`:
    - `Index.path_bins: Vec<str> = []` (populated in `build_static_index()`)
    - `Index.shell_history: Vec<str> = []` (empty at boot; loaded lazily on Shell scope entry)

- [ ] **Step 1: Write failing tests in `shell.blood`**

Create `shell.blood` with tests pinning Review Focus #3 (extended zsh timestamps, embedded semicolons, `\` continuations, MRU deduplication, malformed UTF-8 resilience) and path-argument splitting/formatting:

```blood
namespace hemorrhagic

test "parse_shell_history_bytes handles zsh extended format, semicolons, continuations, MRU dedup, and invalid UTF-8" {
    let raw = std.bytes.Bytes.new()
    raw.push_str(": 1700000001:0;git status\n")
    raw.push_str(": 1700000002:0;echo a; echo b\n")
    raw.push_str(": 1700000003:0;echo line1\\\nline2\n")
    raw.push_str("plain_cmd --flag\n")
    // Duplicate of earlier command must win MRU slot 0
    raw.push_str(": 1700000004:0;git status\n")
    // Line containing invalid UTF-8 byte 0xff must not crash
    raw.push_str(": 1700000005:0;printf ")
    raw.push_byte(255u8)
    raw.push_str("ok\n")

    let hist = parse_shell_history_bytes(raw.view_of(), 100u64)
    assert hist.len() == 5u64
    assert hist[0].starts_with("printf ")
    assert hist[1] == "git status"
    assert hist[2] == "plain_cmd --flag"
    assert hist[3] == "echo line1 line2"
    assert hist[4] == "echo a; echo b"

    // Respects max_entries cap keeping most recent
    let capped = parse_shell_history_bytes(raw.view_of(), 2u64)
    assert capped.len() == 2u64 && capped[1] == "git status"
}

test "split_shell_path_arg and format_shell_completion_cmd handle ~/, /, ./, ../ arguments" {
    assert split_shell_path_arg("nvim", "/home/waltz") is .None
    assert split_shell_path_arg("git commit -m foo", "/home/waltz") is .None

    let p1 = split_shell_path_arg("mpv ~/Vid", "/home/waltz")
    assert p1 is .Some(pa1) && pa1.prefix == "mpv " && pa1.dir == "/home/waltz" && pa1.filter == "Vid"
    assert format_shell_completion_cmd(pa1, "Videos", true) == "mpv ~/Videos/"
    assert format_shell_completion_cmd(pa1, "clip.mp4", false) == "mpv ~/clip.mp4"

    let p2 = split_shell_path_arg("cat ~/Projects/hem/", "/home/waltz")
    assert p2 is .Some(pa2) && pa2.prefix == "cat " && pa2.dir == "/home/waltz/Projects/hem" && pa2.filter.is_empty()
    assert format_shell_completion_cmd(pa2, "main.blood", false) == "cat ~/Projects/hem/main.blood"

    let p3 = split_shell_path_arg("ls /etc/nix", "/home/waltz")
    assert p3 is .Some(pa3) && pa3.dir == "/etc" && pa3.filter == "nix"
    assert format_shell_completion_cmd(pa3, "nixos", true) == "ls /etc/nixos/"

    let p4 = split_shell_path_arg("bat ./src/ma", "/home/waltz")
    assert p4 is .Some(pa4) && pa4.dir == "./src" && pa4.filter == "ma"
    assert format_shell_completion_cmd(pa4, "main.rs", false) == "bat ./src/main.rs"
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `nix develop --command blood test . -k "parse_shell_history_bytes" -k "split_shell_path_arg"`
Expected: FAIL (functions undefined).

- [ ] **Step 3: Implement `shell.blood` and add `path_bins` / `shell_history` to `Index` in `index.blood`**

In `shell.blood`:
- `SHELL_BUILTINS: [str; 10] = ["cd", "export", "unset", "alias", "echo", "kill", "fg", "bg", "source", "exec"]`.
- `parse_shell_history_bytes(data: [u8], max_entries: u64) -> Vec<str>`:
  - Convert via `std.text.from_utf8_lossy(data)` so malformed UTF-8 never fails.
  - Join backslash-continued physical lines (joining with a single space `" "` so rendered single-line launcher rows stay clean).
  - For each logical line: if it starts with `": "` and contains `";"` where every char between `": "` and `";"` is a digit or `":"` (zsh extended timestamp `: <ts>:<dur>;`), strip up through the first `";"`; otherwise keep the line as-is.
  - Trim whitespace; skip empty lines.
  - Walk in reverse (newest first), deduplicating with a `Set<str>` up to `max_entries`.
- `scan_shell_history(home: str) -> Vec<str> needs { std.sys.Fs, std.sys.Env }`:
  - Try candidate paths in order: `$HISTFILE` (if non-empty), `"${home}/.zsh_history"`, `"${home}/.bash_history"`.
  - Read first existing file via `std.sys.Fs.read_regular_bounded(path, 2097152u64)` (2 MB cap) and pass to `parse_shell_history_bytes(..., SHELL_HISTORY_MAX)`.
- `scan_path_bins() -> Vec<str> needs { std.sys.Fs, std.sys.Env }`:
  - Seed `seen: Set<str>` and `out: Vec<str>` with `SHELL_BUILTINS`.
  - Iterate `:`-separated dirs in `$PATH` (deduping dirs); for each entry from `std.sys.Fs.list(dir)`, skip `.`/`..` and `FileKind.Dir`, add unique names to `out`. Sort alphabetically.
- `split_shell_path_arg(term: str, home: str) -> Option<ShellPathArg>`:
  - Find the last space (`' '`) in `term`; return `.None` if no space or token after it is empty.
  - Let `prefix = term[0..(sp + 1)]`, `tok = term[(sp + 1)..len]`.
  - Require `tok` to be `"~"`, `"."`, `".."`, or start with `"~/"`, `"/"`, `"./"`, `"../"`.
  - If `tok` ends with `"/"` or is `"~"`, `"."`, `".."`:
    - `dir = expand_home(tok, home)` (stripping trailing `/` except root `"/"`)
    - `filter = ""`
    - `raw_dir_prefix = if tok.ends_with("/") { tok } else { "${tok}/" }`
  - Otherwise split at last `"/"`:
    - `raw_dir_prefix = tok[0..(last_slash + 1)]`
    - `dir = expand_home(if last_slash == 0 { "/" } else { tok[0..last_slash] }, home)`
    - `filter = tok[(last_slash + 1)..len]`
- `format_shell_completion_cmd(pa: ShellPathArg, name: str, is_dir: bool) -> str`: returns `"${pa.prefix}${pa.raw_dir_prefix}${name}${if is_dir { "/" } else { "" }}"`.

In `index.blood`:
- Add `pub path_bins: Vec<str> = []` and `pub shell_history: Vec<str> = []` to `Index`.
- In `build_static_index()`, initialize `path_bins: scan_path_bins()` and `shell_history: []`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `nix develop --command blood test . -k "parse_shell_history_bytes" -k "split_shell_path_arg" -k "build_static_index"`
Expected: PASS (`passed=3 failed=0`).

- [ ] **Step 5: Commit**

```bash
git add -- shell.blood index.blood
git commit -m "feat(shell): add zsh/bash history parser, PATH scanner, and path-arg splitter" -- shell.blood index.blood
```

---

### Task 4: Workspace-Ordered Windows, App-Class Map, `Ctrl+e` Editor Shell Handoff, and `Shift+Enter` Window Fresh Launch

**Files:**
- Modify: `index.blood`
- Modify: `actions.blood`
- Modify: `main.blood` (unpack 3-tuple from `scan_apps_with_icons` and pass `is_dir` to `open_in_editor`)

**Interfaces:**
- Consumes: `Index`, `Entry`, `parent_of`, `shell_quote` from `index.blood` / `actions.blood`.
- Produces:
  - In `index.blood`:
    - `Index.class_apps: Map<str, u64> = Map.new()`
    - `pub fn scan_apps_with_icons(home: str) -> (Vec<Entry>, Map<str, str>, Map<str, u64>) needs { std.sys.Fs, std.sys.Env }`
    - `pub fn match_window_app_index(win: Entry, class_apps: Map<str, u64>) -> Option<u64>`
    - Workspace-sorted `parse_hypr_clients_json(json_text: str) -> Vec<Entry>`
  - In `actions.blood`:
    - `pub fn build_editor_command(path: str, is_dir: bool, shell_bin: str) -> (str, str)`
    - `pub fn open_in_editor(path: str, is_dir: bool) needs { std.sys.Process, std.sys.Env }`
    - Updated `activate_entry` `.Window` arm launching matched `.App` on `shift_pressed`.

- [ ] **Step 1: Write failing tests in `index.blood` and `actions.blood`**

Update the existing `parse_hypr_clients_json` test in `index.blood` and add a `match_window_app_index` test (pinning Review Focus #4: multiple windows of the same app + unmatched window):

```blood
test "parse_hypr_clients_json sorts stably by workspace (regular numeric, then special) with hex tie-breaker" {
    let sample = "[{\"address\":\"0xbbb\",\"mapped\":true,\"hidden\":false,\"floating\":false,\"title\":\"WS2 B\",\"class\":\"alacritty\",\"focusHistoryID\":0,\"workspace\":{\"id\":2,\"name\":\"2\"}},{\"address\":\"0xaaa\",\"mapped\":true,\"hidden\":false,\"floating\":false,\"title\":\"WS2 A\",\"class\":\"alacritty\",\"focusHistoryID\":3,\"workspace\":{\"id\":2,\"name\":\"2\"}},{\"address\":\"0xddd\",\"mapped\":true,\"hidden\":false,\"floating\":true,\"title\":\"Scratch\",\"class\":\"imv\",\"focusHistoryID\":1,\"workspace\":{\"id\":-98,\"name\":\"special:magic\"}},{\"address\":\"0xccc\",\"mapped\":true,\"hidden\":false,\"floating\":false,\"title\":\"WS10\",\"class\":\"helium\",\"focusHistoryID\":2,\"workspace\":{\"id\":10,\"name\":\"10\"}},{\"address\":\"0xeee\",\"mapped\":true,\"hidden\":false,\"floating\":false,\"title\":\"WS1\",\"class\":\"sioyek\",\"focusHistoryID\":4,\"workspace\":{\"id\":1,\"name\":\"1\"}}]"
    let wins = parse_hypr_clients_json(sample)
    assert wins.len() == 5u64
    assert wins[0].title == "WS1"
    assert wins[1].title == "WS2 A"
    assert wins[2].title == "WS2 B"
    assert wins[3].title == "WS10"
    assert wins[4].title == "Scratch" && wins[4].subtitle == "imv · flt · sp:magic"

    let (wa, wf) = parse_hypr_active_win_origin(sample, "2", "")
    assert wa == "bbb" && !wf
}

test "match_window_app_index resolves exact class, dotted tail, title fallback, and unmatched windows" {
    let ca: Map<str, u64> = Map.new()
    ca.insert("alacritty", 0u64)
    ca.insert("helium", 1u64)
    let w1 = make_entry(.Window, "nvim", "Alacritty · ws 1", "aaa", "Alacritty", "nvim Alacritty", false, 0u64, false)
    let w2 = make_entry(.Window, "GitHub", "net.imput.helium · ws 2", "bbb", "net.imput.helium", "GitHub net.imput.helium", false, 0u64, false)
    let w3 = make_entry(.Window, "Custom", "unknown-app · ws 3", "ccc", "unknown-app", "Custom unknown-app", false, 0u64, false)

    assert match_window_app_index(w1, ca) is .Some(0u64)
    assert match_window_app_index(w2, ca) is .Some(1u64)
    assert match_window_app_index(w3, ca) is .None
}
```

Add a test in `actions.blood` for `build_editor_command`:

```blood
test "build_editor_command uses parent dir for files, self dir for dirs, and drops into interactive shell after nvim" {
    let (d1, cmd1) = build_editor_command("/home/waltz/Projects/hemorrhagic/main.blood", false, "/run/current-system/sw/bin/zsh")
    assert d1 == "/home/waltz/Projects/hemorrhagic"
    assert cmd1.contains("--working-directory '/home/waltz/Projects/hemorrhagic'")
    assert cmd1.contains("nvim \"$1\"; exec \"$2\"")
    assert cmd1.contains("'/home/waltz/Projects/hemorrhagic/main.blood'")
    assert cmd1.contains("'/run/current-system/sw/bin/zsh'")

    let (d2, cmd2) = build_editor_command("/home/waltz/Projects/hemorrhagic", true, "")
    assert d2 == "/home/waltz/Projects/hemorrhagic"
    assert cmd2.contains("'sh'")
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `nix develop --command blood test . -k "parse_hypr_clients_json" -k "match_window_app_index" -k "build_editor_command"`
Expected: FAIL (`match_window_app_index` and `build_editor_command` undefined; `parse_hypr_clients_json` still sorts by `focusHistoryID`).

- [ ] **Step 3: Implement workspace sorting, `class_apps`, `build_editor_command`, and `.Window` fresh launch**

In `index.blood`:
- Add `pub class_apps: Map<str, u64> = Map.new()` to `Index`.
- Update `scan_apps_with_icons(home)` to return `(Vec<Entry>, Map<str, str>, Map<str, u64>)`:
  - Helper `insert_if_absent(mut m: Map<str, u64>, key: str, idx: u64)` inserts only when `!key.is_empty() && !m.contains(key)`.
  - For each parsed `.desktop` entry pushed at `app_ix = out.len()`, populate `class_apps` in priority order: `wm_class` (lowercased), `.desktop` id stem, tail segment after last `.`, `entry.title_low`, `exec_bin` (lowercased).
  - Update `scan_apps(home)` and `build_static_index()` to unpack the 3-tuple and store `class_apps`.
- Implement `match_window_app_index(win: Entry, class_apps: Map<str, u64>) -> Option<u64>`:
  - Try `cls = ascii_lower_str(win.extra.trim())`; then tail after last `.` in `cls`; then `win.title_low`. Return `.Some(ix)` on first hit, else `.None`.
- Update `parse_hypr_clients_json(json_text: str) -> Vec<Entry>`:
  - Parse `ws_id: i64` from `workspace.id` (`ws.i64_or("id", 0i64)?`) alongside `ws_name`.
  - Compute `is_special = ws_name.starts_with("special:")`.
  - Sort tuples `(is_special, ws_id, ws_name, hex, entry)` using comparator:
    1. `is_special` (`false` before `true`)
    2. If `!is_special`: `ws_id` ascending (when both non-zero or differing), then `ws_name` ascending; if `is_special`: `ws_name` ascending.
    3. Tie-breaker: `hex` ascending.
  - Keep ALL mapped windows (including `focusHistoryID == 0`) in their workspace slots.

In `actions.blood`:
- Implement `pub fn build_editor_command(path: str, is_dir: bool, shell_bin: str) -> (str, str)`:
  - `dir = if is_dir { path.clone() } else { parent_of(path) }`
  - `sh_bin = if shell_bin.trim().is_empty() { "sh" } else { shell_bin.trim().clone() }`
  - `cmd = "alacritty --working-directory ${shell_quote(dir)} -e sh -c 'nvim \"$1\"; exec \"$2\"' _ ${shell_quote(path)} ${shell_quote(sh_bin)}"`
  - Return `(dir, cmd)`.
- Update `pub fn open_in_editor(path: str, is_dir: bool) needs { std.sys.Process, std.sys.Env }`: reads `std.sys.Env.var("SHELL") ?? ""`, calls `build_editor_command`, and runs `spawn_detached(cmd)`.
- Update `activate_entry` `.Window` arm:
  - When `shift_pressed`, check `match_window_app_index(e, idx.class_apps)`: if `.Some(app_ix)` and `app_ix < idx.apps.len()`, launch `idx.apps[app_ix]` (using `alacritty -e sh -c ...` when `app.extra == "terminal"`, else `spawn_detached(app.value)`). Otherwise call `focus_hypr_window(e.value)`.

In `main.blood`:
- Update the 3 `scan_apps_with_icons` call sites (`ReloadIndex`, `refresh_static_index`, `refresh_one_static_source`) to unpack `(apps, class_icons, class_apps)` and store `class_apps`.
- Update `OpenEditor` call site to pass `open_in_editor(e.value, e.kind is .Dir)`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `nix develop --command blood test . -k "parse_hypr_clients_json" -k "match_window_app_index" -k "build_editor_command"`
Expected: PASS (`passed=3 failed=0`).

- [ ] **Step 5: Commit**

```bash
git add -- index.blood actions.blood main.blood
git commit -m "feat(windows,editor): workspace window sort, class_apps map, fresh spawn, and zsh handoff" -- index.blood actions.blood main.blood
```

---

### Task 5: Ranking Engine — Unified Dedup, Non-First DNS Insertion, and Shell Autocompletion

**Files:**
- Modify: `rank.blood`

**Interfaces:**
- Consumes:
  - `looks_like_explicit_url`, `extract_bare_domain_candidate`, `build_confirmed_domain_match` from `web.blood`
  - `split_shell_path_arg`, `format_shell_completion_cmd` from `shell.blood`
  - `Index.class_apps`, `Index.path_bins`, `Index.shell_history`, `match_window_app_index` from `index.blood`
  - `VISIBLE_ROWS` (`8u64`) from `main.blood` (or `priv const DNS_MAX_SLOT: u64 = 7u64` matching `VISIBLE_ROWS - 1`)
- Produces:
  - `pub fn rank_scoped_full(mut m: fuzzy.Matcher, idx: Index, scope: QueryMode, file_root: str, raw_query: str, path_entries: [Entry], dns_confirmed_host: str, now_sec: i64, limit: u64) -> Vec<Entry>`
  - `rank_scoped_with_root` / `rank_scoped` / `rank_all` remain pure and forward with `dns_confirmed_host = ""`.
  - Removes `cycle_scope`.

- [ ] **Step 1: Write failing tests in `rank.blood`**

Update the existing `rank.blood` test (removing `cycle_scope` asserts and updating `"github.com"` to test `dns_confirmed_host`), and add dedicated tests pinning Unified dedup + metadata inheritance (Review Focus #4), non-first page-1-clamped DNS placement (Review Focus #5), and Shell completion ranking:

```blood
test "Unified deduplicates open Windows against Apps, inherits metadata/frecency, and keeps Ctrl+d full" {
    let ca: Map<str, u64> = Map.new()
    ca.insert("alacritty", 0u64)
    ca.insert("helium", 1u64)
    let frec = Frecency {}
    let alac_app = make_entry(.App, "Alacritty", "Terminal", "alacritty", "Alacritty.desktop", "Alacritty Terminal shell console", false, 0u64, false)
    let hel_app = make_entry(.App, "Helium", "Web Browser", "helium", "helium.desktop", "Helium Web Browser", false, 0u64, false)
    frecency_record(mut frec, alac_app, 1000i64)
    frecency_record_query(mut frec, "term", alac_app)

    let idx = Index {
        home: "/home/waltz"
        apps: [alac_app, hel_app]
        class_apps: ca
        windows: [
            make_entry(.Window, "nvim", "Alacritty · ws 1", "aaa", "Alacritty", "nvim Alacritty ws1", false, 0u64, false),
            make_entry(.Window, "htop", "Alacritty · ws 2", "bbb", "Alacritty", "htop Alacritty ws2", false, 0u64, false),
        ]
        frecency: frec
    }
    let m = fuzzy.Matcher.new(.Insensitive)

    // Typing "terminal" finds both running Alacritty windows via inherited App metadata and suppresses .App duplicate
    let r_term = rank_scoped_full(mut m, idx, .Unified, "", "terminal", [], "", 1000i64, 10u64)
    assert r_term.len() >= 2u64
    assert (r_term[0].kind is .Window) && (r_term[1].kind is .Window)
    for e in r_term {
        assert !((e.kind is .App) && e.value == "alacritty")
    }

    // Non-running app (Helium) still appears in Unified
    let r_hel = rank_scoped_full(mut m, idx, .Unified, "", "helium", [], "", 1000i64, 10u64)
    assert r_hel.len() >= 1u64 && (r_hel[0].kind is .App) && r_hel[0].title == "Helium"

    // Explicit .Apps scope (Ctrl+d) NEVER suppresses running apps
    let r_apps = rank_scoped_full(mut m, idx, .Apps, "", "alac", [], "", 1000i64, 10u64)
    assert r_apps.len() == 1u64 && (r_apps[0].kind is .App) && r_apps[0].title == "Alacritty"
}

test "DNS-confirmed bare domains appear below local matches, clamped within page 1, and #1 when no local matches" {
    let f_arena = std.bytes.Bytes.new()
    let f_recs: Vec<FileRec> = [
        make_file_rec(mut f_arena, "Projects/demo/main.rs", false, 2u64, false),
    ]
    for i in 0..10u64 {
        f_recs.push(make_file_rec(mut f_arena, "Projects/p${i}/main.rs", false, 2u64, false))
    }
    let idx = Index {
        home: "/home/waltz"
        file_arena: move f_arena
        files: move f_recs
    }
    let m = fuzzy.Matcher.new(.Insensitive)

    // No local matches -> confirmed comix.st lands at index 0
    let r_comix = rank_scoped_full(mut m, idx, .Unified, "", "comix.st", [], "comix.st", 0i64, 12u64)
    assert r_comix.len() >= 1u64 && (r_comix[0].kind is .Web) && r_comix[0].value == "https://comix.st"

    // Unconfirmed comix.st -> only DuckDuckGo fallback, not direct URL
    let r_unconf = rank_scoped_full(mut m, idx, .Unified, "", "comix.st", [], "", 0i64, 12u64)
    assert r_unconf.len() == 1u64 && r_unconf[0].subtitle == "Search DuckDuckGo"

    // 11 matching local main.rs files -> local files stay rows 0..6, confirmed https://main.rs clamped at row 7 (page 1)
    let r_main = rank_scoped_full(mut m, idx, .Unified, "", "main.rs", [], "main.rs", 0i64, 12u64)
    assert r_main.len() >= 8u64
    assert r_main[0].kind is .File
    assert (r_main[7].kind is .Web) && r_main[7].value == "https://main.rs"
}

test "Shell scope ranks MRU history when empty, keeps raw command at row 0, and ranks history, PATH, and path args" {
    let idx = Index {
        home: "/home/waltz"
        shell_history: ["nixos-rebuild switch --flake .", "git status", "mpv ~/Videos/a.mkv"]
        path_bins: ["git", "grep", "nixos-rebuild", "nvim"]
    }
    let m = fuzzy.Matcher.new(.Insensitive)

    // Empty shell query shows MRU history
    let r_empty = rank_scoped_full(mut m, idx, .Shell, "", "", [], "", 0i64, 10u64)
    assert r_empty.len() == 3u64 && r_empty[0].value == "nixos-rebuild switch --flake ."

    // Non-empty query keeps exact typed command at row 0, followed by history + PATH (deduped)
    let r_nix = rank_scoped_full(mut m, idx, .Shell, "", "nix", [], "", 0i64, 10u64)
    assert r_nix.len() >= 3u64
    assert r_nix[0].value == "nix" && r_nix[0].subtitle == "sh -c"
    assert r_nix[1].value == "nixos-rebuild switch --flake ."
    assert r_nix[2].value == "nixos-rebuild"

    // Exact match in history/PATH is not duplicated under row 0
    let r_exact = rank_scoped_full(mut m, idx, .Shell, "", "git status", [], "", 0i64, 10u64)
    assert r_exact.len() == 1u64 && r_exact[0].value == "git status"

    // Path argument completion uses path_entries and keeps raw command at row 0
    let dir_entries: Vec<Entry> = [
        make_entry(.Dir, "Videos", "~", "/home/waltz/Videos", "~", "Videos", true, 1u64, false),
        make_entry(.File, "notes.txt", "~", "/home/waltz/notes.txt", "~", "notes.txt", false, 1u64, false),
    ]
    let r_path = rank_scoped_full(mut m, idx, .Shell, "", "mpv ~/Vid", dir_entries.view_of(), "", 0i64, 10u64)
    assert r_path.len() == 2u64
    assert r_path[0].value == "mpv ~/Vid"
    assert r_path[1].value == "mpv ~/Videos/" && r_path[1].subtitle == "dir"
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `nix develop --command blood test . -k "Unified deduplicates" -k "DNS-confirmed" -k "Shell scope ranks"`
Expected: FAIL (`rank_scoped_full` undefined).

- [ ] **Step 3: Implement `rank_scoped_full` and remove `cycle_scope` in `rank.blood`**

In `rank.blood`:
- Delete `cycle_scope` (and remove `cycle_scope` calls in `main.blood` temporarily if `Msg.CycleScope` still exists — replace `CycleScope` arm in `main.blood` with no-op until Task 6 removes it cleanly).
- Implement `rank_scoped_full(..., dns_confirmed_host: str, now_sec: i64, limit: u64) -> Vec<Entry>`, with `rank_scoped_with_root` forwarding `""` for `dns_confirmed_host`.
- **Unified Window + App dedup helper:**
  - Build `suppressed_apps: Set<u64>` by calling `match_window_app_index(w, idx.class_apps)` for each `w` in `idx.windows`.
  - In `.Unified` empty-query unpinned fallback, skip `idx.apps[i]` when `suppressed_apps.contains(i)`.
  - In `.Unified` non-empty query:
    - Add `collect_unified_windows_topk`: for each window `w`, compute `w_score = score_entry(..., w, 320i64)`. If `match_window_app_index(w, idx.class_apps)` is `.Some(app_ix)` (in bounds), also compute `a_score = score_entry(..., idx.apps[app_ix], 320i64)`, take `best = max(w_score, a_score)` (matching if *either* matches), and add `frecency_bonus_for_key(frec, frecency_key(app), now_sec)` + `500i64` if `pick_key == frecency_key(app)`.
    - Add `collect_apps_filtered_topk`: identical to `collect_topk` for `idx.apps` except `if suppressed_apps.contains(i) { continue }`.
- **DNS-confirmed bare domain insertion (in `.Unified` and `.Bookmarks`):**
  - Check `dns_web_opt`: if `!has_direct_web && !dns_confirmed_host.is_empty()`, check `extract_bare_domain_candidate(term) is .Some(h) && h == dns_confirmed_host`; if so, construct `build_confirmed_domain_match(term)` as a `.Web` `Entry`.
  - Insert `dns_web` into `out` at `ins_pos = if out.len() < 7u64 { out.len() } else { 7u64 }` (clamped within page 1 `0..=7`, shifting elements at `ins_pos..` right and keeping `out.len() <= limit`).
  - Only append DuckDuckGo `fallback_search` when `!has_direct_web && dns_web_opt is .None && term.len() >= 2u64 && out.len() < limit`.
- **Shell scope (`.Shell`) ranking:**
  - Empty `term`: return up to `limit` entries from `idx.shell_history` (`make_entry(.Shell, cmd, "history", cmd, "", cmd, false, 0u64, false)`).
  - Non-empty `term`:
    - Push row 0: `make_entry(.Shell, term, "sh -c", term, "", term, false, 0u64, false)`.
    - Check `split_shell_path_arg(term, idx.home)`:
      - If `.Some(pa)` and `path_entries.len() > 0u64`: if `pa.filter.is_empty()`, take entries in directory order; else fuzzy-rank `path_entries` with `collect_files_topk`; convert each into `.Shell` entry with `cmd = format_shell_completion_cmd(pa, e.title, e.is_dir)`, `title = cmd`, `value = cmd`, `subtitle = if e.is_dir { "dir" } else { "path" }` (skipping exact duplicate of `term`).
      - Else: score `idx.shell_history` (skipping exact `term`, adding a gentle MRU recency bonus e.g. `max(0, 180 - idx * 2)` so recent commands beat stale ones) and, when `!term.contains(" ")`, also score `idx.path_bins` (skipping exact `term` and any command already selected from history). Emit top `limit - 1` entries (`subtitle: "history"` or `"bin"`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `nix develop --command blood test . -k "rank_scoped" -k "Unified deduplicates" -k "DNS-confirmed" -k "Shell scope ranks"`
Expected: PASS (`passed=4 failed=0`).

- [ ] **Step 5: Commit**

```bash
git add -- rank.blood main.blood
git commit -m "feat(rank): add Unified dedup, page-1 DNS site slot, and Shell completion ranking" -- rank.blood main.blood
```

---

### Task 6: Core `main.blood` Ergonomics — Navigation, IPC Scopes/Hints, Window Selection, Frecency, File Recall & Preview Revert

**Files:**
- Modify: `main.blood`

**Interfaces:**
- Consumes:
  - `IpcCmd`, `parse_cli_scope_hints`, `format_ipc_cmd` from Task 1 (`ipc.blood`)
  - `match_window_app_index`, `open_in_editor(path, is_dir)` from Task 4 (`index.blood`, `actions.blood`)
  - `rank_scoped_full` from Task 5 (`rank.blood`)
- Produces:
  - Pure testable helpers in `main.blood`:
    - `pub fn select_initial_window_row(results: [Entry], active_win_addr: str) -> u64`
    - `pub fn should_revert_preview_before_exec(chosen: Entry, shift: bool) -> bool`
    - `pub fn resolve_exec_frecency_target(chosen: Entry, scope: QueryMode, shift: bool, idx: Index) -> (Option<Entry>, bool)`
    - `pub fn capture_last_file_session(scope: QueryMode, file_root: str, query: str) -> Option<(QueryMode, str, str)>`

- [ ] **Step 1: Write failing unit tests in `main.blood`**

Add unit tests in `main.blood` covering initial window selection, `Shift+Enter` preview revert, `.Window -> App` frecency & scope-gated `query_picks`, and last file session capture:

```blood
test "select_initial_window_row skips active window and falls back to 0" {
    let w0 = make_entry(.Window, "WS1", "cls · ws 1", "aaa", "cls", "WS1", false, 0u64, false)
    let w1 = make_entry(.Window, "WS2", "cls · ws 2", "bbb", "cls", "WS2", false, 0u64, false)
    let two: Vec<Entry> = [w0.clone(), w1.clone()]
    assert select_initial_window_row(two.view_of(), "aaa") == 1u64
    assert select_initial_window_row(two.view_of(), "bbb") == 0u64
    assert select_initial_window_row(two.view_of(), "zzz") == 0u64
    let one: Vec<Entry> = [w0]
    assert select_initial_window_row(one.view_of(), "aaa") == 0u64
}

test "should_revert_preview_before_exec triggers only on Window + Shift" {
    let w = make_entry(.Window, "Term", "alacritty", "aaa", "alacritty", "Term", false, 0u64, false)
    let a = make_entry(.App, "Alacritty", "Terminal", "alacritty", "Alacritty.desktop", "Alacritty", false, 0u64, false)
    assert should_revert_preview_before_exec(w, true)
    assert !should_revert_preview_before_exec(w, false)
    assert !should_revert_preview_before_exec(a, true)
}

test "resolve_exec_frecency_target records matched App in Unified and skips query_picks in Windows scope" {
    let ca: Map<str, u64> = Map.new()
    ca.insert("helium", 0u64)
    let app = make_entry(.App, "Helium", "Browser", "helium", "helium.desktop", "Helium", false, 0u64, false)
    let win = make_entry(.Window, "GitHub", "helium · ws 1", "aaa", "helium", "GitHub helium", false, 0u64, false)
    let idx = Index { apps: [app], class_apps: ca }

    let (t1, qp1) = resolve_exec_frecency_target(win, .Unified, false, idx)
    assert t1 is .Some(e1) && (e1.kind is .App) && e1.value == "helium" && qp1

    let (t2, qp2) = resolve_exec_frecency_target(win, .Windows, false, idx)
    assert t2 is .None && !qp2

    let (t3, qp3) = resolve_exec_frecency_target(win, .Windows, true, idx)
    assert t3 is .Some(e3) && (e3.kind is .App) && e3.value == "helium" && !qp3
}

test "capture_last_file_session records non-empty Files/PathBrowse and skips empty Ctrl+f peeks" {
    assert capture_last_file_session(.Files, "", "") is .None
    assert capture_last_file_session(.Windows, "", "alac") is .None
    assert capture_last_file_session(.Files, "/home/waltz/Projects", "") is .Some((.Files, "/home/waltz/Projects", ""))
    assert capture_last_file_session(.Unified, "", "f flake.nix") is .Some((.Files, "", "flake.nix"))
    assert capture_last_file_session(.Unified, "", "~/Projects/a") is .Some((.Files, "", "Projects/a"))
    assert capture_last_file_session(.Unified, "", "/etc/nix") is .Some((.PathBrowse, "", "/etc/nix"))
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `nix develop --command blood test . -k "select_initial_window_row" -k "should_revert_preview_before_exec" -k "resolve_exec_frecency_target" -k "capture_last_file_session"`
Expected: FAIL (helpers undefined).

- [ ] **Step 3: Implement core ergonomics wiring in `main.blood`**

In `main.blood`:
- **`Msg` & `AppState`:**
  - Replace `Msg.CycleScope` with `Msg.ActivateSlot { slot: u64 }`.
  - Add to `AppState`:
    - `pub exec_scope: QueryMode = .Unified`
    - `pub last_file_scope: QueryMode = .Unified`
    - `pub last_file_query: str = ""`
    - `pub last_file_root: str = ""`
  - Ensure `trim_idle_state` does **NOT** clear `last_file_*`.
- **Bindings (`draw_launcher`):**
  - Bind `Tab` → `Msg.Move { delta: 1i64, wrap: true }` and `Shift+Tab` → `Msg.Move { delta: -1i64, wrap: true }`.
  - Bind `Ctrl+1`..`Ctrl+8` (`ch: 49u32..56u32` with `ctrl`) → `Msg.ActivateSlot { slot: 0u64..7u64 }`.
- **Pure helpers:**
  - `select_initial_window_row(results, active_win_addr)`: returns first index `i` where `results[i].kind is .Window && results[i].value != active_win_addr`, else `0u64`.
  - `should_revert_preview_before_exec(chosen, shift)`: returns `(chosen.kind is .Window) && shift`.
  - `resolve_exec_frecency_target(chosen, scope, shift, idx)`:
    - If `chosen.kind is .Window`: resolve `match_window_app_index(chosen, idx.class_apps)`; if `.Some(ix)` (in bounds): in `.Unified` return `(.Some(idx.apps[ix].clone()), true)`; in non-`.Unified` with `shift` return `(.Some(idx.apps[ix].clone()), false)`; else `(.None, false)`.
    - For all other kinds: return `(.Some(chosen.clone()), true)`.
  - `capture_last_file_session(scope, file_root, query)`: compute `(eff_mode, term) = resolve_mode(scope, query)`; if `eff_mode is .Files` and `(!term.is_empty() || !file_root.is_empty())` return `.Some((.Files, file_root.clone(), term))`; if `eff_mode is .PathBrowse` and `!term.is_empty()` return `.Some((.PathBrowse, "", term))`; else `.None`.
- **`recompute` & window selection:**
  - When `(eff_mode is .Windows) && term.is_empty() && s.results.len() > 0u64`, set `s.selected = select_initial_window_row(s.results.view_of(), s.orig_hypr.win_addr)` and `clamp_scroll(mut s)` (instead of forcing `0`).
- **Handlers (`on_msg`, `activate_at`, `execute_chosen`):**
  - `ActivateSlot { slot }`: clear `last_j_ns` and `hint_mode`; if `is_panel_open(s) && s.scroll_off + slot < s.results.len()`, call `activate_at(mut s, mut cmds, s.scroll_off + slot, false, false, false)`.
  - `Move { delta, .. }` when `!is_panel_open(s)` and `delta < 0i64`: if `!(s.last_file_scope is .Unified)`, restore `s.scope = s.last_file_scope`, `s.file_root = s.last_file_root.clone()`, `s.query = s.last_file_query.clone()`, `s.peek_open = false`, call `recompute(mut s)`, and `cmds.focus(search_field_id())`.
  - `OpenEditor` / `OpenTerminal`: record `frecency_record`, `frecency_record_query`, `save_frecency`, capture last file session, then call `open_in_editor(e.value, e.kind is .Dir)` / `open_in_terminal(...)` and dismiss.
  - `activate_at`: record `s.exec_scope = s.scope`; when `should_revert_preview_before_exec(e, shift)` is `true`, do **NOT** clear `s.did_preview_win` / `s.did_preview_tab` so `hide_daemon_panel` / `run_standalone` reverts before launching!
  - `hide_daemon_panel` & `run_standalone` shutdown: capture last file session via `capture_last_file_session(state.scope, state.file_root, state.query)`; if `chosen_opt is .Some(chosen)`: when `should_revert_preview_before_exec(chosen, shift) && (state.did_preview_win || state.did_preview_tab)`, call `revert_live_preview(mut state)` **before** `execute_chosen(...)`!
  - `execute_chosen`: use `resolve_exec_frecency_target(chosen, exec_scope, shift, state.idx)` for `frecency_record` / `frecency_record_query` / `save_frecency`.
- **Parameterized IPC & CLI (`main`, `run_standalone`, `run_daemon`, `show_daemon_panel`):**
  - Update `show_daemon_panel(..., init_scope: QueryMode, init_hints: bool)`: sets `state.scope = init_scope`, `state.peek_open = init_hints && (init_scope is .Unified)`, reveals, refreshes live state, recomputes, and sets `state.hint_mode = init_hints && state.results.len() > 0u64` before final `step_and_present`.
  - Helper `switch_visible_scope(mut sh, mut pop, ..., mut scene, mut state, scope, hints)` for when the daemon is already visible and receives `Show { scope, hints }` or `Toggle { scope, hints }` with a *different* scope: resets query/file_root, sets `scope`, `peek_open = hints && (scope is .Unified)`, recomputes, sets `hint_mode = hints && results.len() > 0`, focuses search, and invalidates.
  - In `run_daemon`: `Toggle { scope, hints }` hides if `state.visible && state.scope == scope`, switches via `switch_visible_scope` if `state.visible && state.scope != scope`, or opens via `show_daemon_panel` if hidden.
  - In `main()`: for `toggle` / `show`, parse trailing args with `parse_cli_scope_hints(args[1..args.len()])`, send `format_ipc_cmd(cmd, scope, hints)` over IPC, and pass `(scope, hints)` into `run_standalone(scope, hints)` on fallback.

- [ ] **Step 4: Run tests to verify they pass**

Run: `nix develop --command blood test .`
Expected: ALL tests pass (`failed=0`).

- [ ] **Step 5: Commit**

```bash
git add -- main.blood
git commit -m "feat(ui): wire Tab/Ctrl+1..8 nav, scoped IPC, window selection, file recall, and frecency" -- main.blood
```

---

### Task 7: Async DNS Worker, Lazy Shell Autocompletion Wiring, Docs & Final Verification

**Files:**
- Modify: `main.blood`
- Modify: `README.md`

**Interfaces:**
- Consumes:
  - `DNS_DEBOUNCE_NS`, `DnsReq`, `DnsOutcome`, `DnsRes`, `dns_cache_put`, `dns_worker_loop` from Task 2 (`dns.blood`)
  - `extract_bare_domain_candidate` from Task 2 (`web.blood`)
  - `scan_shell_history`, `scan_path_bins`, `split_shell_path_arg` from Task 3 (`shell.blood`)
  - `rank_scoped_full` from Task 5 (`rank.blood`)
- Produces:
  - Pure testable helpers in `main.blood`:
    - `pub fn shell_accept_query(scope: QueryMode, completed_cmd: str) -> str`
    - `pub fn apply_async_dns_update(mut s: AppState, host: str, outcome: DnsOutcome) -> bool needs { std.sys.Fs, std.sys.Env }`

- [ ] **Step 1: Write failing unit tests in `main.blood`**

Add unit tests pinning Review Focus #1 (inline `> ` vs `Ctrl+s` completion acceptance) and Review Focus #5 (preserving `s.selected` on async DNS arrival, ignoring stale hosts, not caching transient errors, and trimming `idx.shell_history` on hide):

```blood
test "shell_accept_query preserves inline > prefix in Unified and omits it in Shell scope" {
    assert shell_accept_query(.Unified, "nixos-rebuild switch") == "> nixos-rebuild switch"
    assert shell_accept_query(.Shell, "nixos-rebuild switch") == "nixos-rebuild switch"
    assert shell_accept_query(.Unified, "mpv ~/Videos/") == "> mpv ~/Videos/"
}

test "apply_async_dns_update preserves selected row, ignores stale hosts, and skips caching Transient" {
    let f_arena = std.bytes.Bytes.new()
    let f_recs: Vec<FileRec> = [
        make_file_rec(mut f_arena, "Projects/a/main.rs", false, 2u64, false),
        make_file_rec(mut f_arena, "Projects/b/main.rs", false, 2u64, false),
    ]
    let st = AppState {
        pal: Palette {}
        idx: Index { home: "/home/waltz", file_arena: move f_arena, files: move f_recs }
        matcher: fuzzy.Matcher.new(.Insensitive)
        scope: .Unified
        query: "main.rs"
        visible: true
    }
    provide { std.sys.Host } {
        recompute(mut st)
        assert st.results.len() >= 2u64
        st.selected = 1u64

        // Transient failure is NOT cached and does not change results
        let changed_tr = apply_async_dns_update(mut st, "main.rs", .Transient)
        assert !changed_tr && !st.dns_cache.contains("main.rs")

        // Stale host caches result without disturbing active query
        let changed_stale = apply_async_dns_update(mut st, "other.st", .Found)
        assert !changed_stale && st.dns_cache.contains("other.st") && st.selected == 1u64

        // Active host Found inserts https://main.rs while preserving st.selected == 1
        let changed_hit = apply_async_dns_update(mut st, "main.rs", .Found)
        assert changed_hit && st.selected == 1u64
        assert st.results.len() >= 3u64 && (st.results[2].kind is .Web) && st.results[2].value == "https://main.rs"
    }
}
```

Also extend `test "trim_idle_state clears transient live data..."` in `main.blood` to assert `st.idx.shell_history` is cleared while `st.idx.path_bins`, `st.dns_cache`, and `st.last_file_*` are preserved.

- [ ] **Step 2: Run tests to verify they fail**

Run: `nix develop --command blood test . -k "shell_accept_query" -k "apply_async_dns_update" -k "trim_idle_state"`
Expected: FAIL (`shell_accept_query`, `apply_async_dns_update`, `st.dns_cache` undefined).

- [ ] **Step 3: Wire async DNS worker, debounce, lazy shell history, and shell completion acceptance in `main.blood` and update `README.md`**

In `main.blood`:
- **Add fields to `AppState`:**
  - `pub dns_cache: Map<str, bool> = Map.new()`
  - `pub dns_pending_host: str = ""`
  - `pub dns_pending_ns: u64 = 0u64`
  - `pub dns_inflight_host: str = ""`
  - `pub shell_history_loaded: bool = false`
- **Update `trim_idle_state`:** clear `s.idx.shell_history = []`, `s.shell_history_loaded = false`, `s.dns_pending_host = ""`, `s.dns_pending_ns = 0u64`, `s.dns_inflight_host = ""` (keep `s.dns_cache`, `s.idx.path_bins`, and `s.last_file_*`).
- **Update static index refresh paths (`ReloadIndex`, `refresh_static_index`, `refresh_one_static_source`):** refresh `idx.path_bins = scan_path_bins()` (and reset `shell_history_loaded = false` on `ReloadIndex`).
- **Update `recompute` (add `std.sys.Env` to `recompute`, `focus_broot_dir`, `kill_and_remove_process` `needs`):**
  - Compute `(eff_mode, term) = resolve_mode(s.scope, s.query)`.
  - If `eff_mode is .Shell`:
    - If `!s.shell_history_loaded`: load `s.idx.shell_history = scan_shell_history(s.idx.home)` and set `s.shell_history_loaded = true`.
    - If `split_shell_path_arg(term, s.idx.home)` is `.Some(pa)`: cache-load `s.path_entries = list_directory(pa.dir, s.idx.home)` when `s.path_dir_cached != pa.dir`.
  - Compute `dns_host`: when `(eff_mode is .Unified || eff_mode is .Bookmarks)` and `extract_bare_domain_candidate(term)` is `.Some(h)` and `(s.dns_cache.get(h) catch { NotFound {} => false })`: `dns_host = h`, else `""`.
  - Call `rank_scoped_full(..., dns_host, s.now_sec, 40u64)`.
- **Implement `shell_accept_query` & wire `DrillIn` / `Right` in `.Shell`:**
  - `shell_accept_query(scope, completed_cmd)`: returns `"> ${completed_cmd}"` if `scope is .Unified` else `completed_cmd.clone()`.
  - In `draw_launcher`: in addition to existing empty-query `Right` binding, bind `v.key(ui.KeyIn.Right, ui.Mods {}, Msg.DrillIn)` when `panel_open && (eff_mode is .Shell) && (s.query.is_empty() || s.selected > 0u64)`.
  - In `on_msg` `.DrillIn`: when `eff_mode is .Shell` and `s.selected < s.results.len()`, set `s.query = shell_accept_query(s.scope, s.results[s.selected].value)`, clear `s.status_msg` & `s.hint_mode`, `recompute(mut s)`, and `cmds.focus(search_field_id())`.
- **Implement `apply_async_dns_update` and `sync_dns_probe`:**
  - `apply_async_dns_update(mut s, host, outcome)`:
    - On `.Found` → `dns_cache_put(mut s.dns_cache, host, true)`.
    - On `.NotFound` → `dns_cache_put(mut s.dns_cache, host, false)`.
    - On `.Transient` → do not cache; return `false`.
    - Check if `s.visible`, effective mode is `.Unified` or `.Bookmarks`, and `extract_bare_domain_candidate(term)` equals `host`: if so and `outcome is .Found`, save `prev_sel = s.selected` and `prev_scroll = s.scroll_off`, call `recompute(mut s)`, restore `s.selected = min(prev_sel, s.results.len() - 1)` and `s.scroll_off = prev_scroll`, `clamp_scroll(mut s)`, and return `true`. Otherwise return `false`.
  - `sync_dns_probe(mut s, dns_req_ch, dns_res_ch, dns_gen, mut scene)`:
    - Drain `dns_res_ch` via `try_recv()`, applying each result with `apply_async_dns_update` and invalidating `scene` if changed; clear `s.dns_inflight_host` when matching.
    - When `s.visible` and effective mode is `.Unified` or `.Bookmarks`, check `extract_bare_domain_candidate(term)`:
      - If `.Some(h)` and `!s.dns_cache.contains(h)` and `h != s.dns_inflight_host`: debounce `DNS_DEBOUNCE_NS` (120 ms) using `s.dns_pending_host` / `s.dns_pending_ns`, then increment `dns_gen`, set `s.dns_inflight_host = h`, and `dns_req_ch.try_send(DnsReq { gen, host: h })`.
      - If `.None` or cached: clear `s.dns_pending_host = ""`.
- **Spawn & join `dns_worker_loop`:**
  - Add `std.sys.Dns` to `run_standalone` and `run_daemon` `needs`.
  - Inside `scope { ... }` in both `run_standalone` and `run_daemon`, fork `dns_worker_loop(dns_req_ch, dns_res_ch, dns_gen)` alongside `preview_worker_loop`, call `sync_dns_probe(...)` on each visible iteration, bump `dns_gen` on `hide_daemon_panel`, and close/join/release the DNS channels cleanly on shutdown.
- **Update `README.md`:**
  - Document `hemorrhagic toggle|show [scope] [--hints]`, `Tab`/`Shift+Tab` entry cycling, `Ctrl+1..8` jump chords, blank-bar `Up` file recall, workspace-ordered windows, Unified Window+App deduplication (`Shift+Enter` fresh launch), async DNS site detection, `Ctrl+e` interactive shell handoff, and Shell scope autocompletion (`Right`/`Ctrl+l`).

- [ ] **Step 4: Run full test suite, release build, benchmark, and Nix package build**

Run:
```bash
rm -f ./result
nix develop --command sh -c 'blood check . && blood test . && blood build --release -o /tmp/hemorrhagic-test && /tmp/hemorrhagic-test --bench'
nix build --out-link /tmp/hemorrhagic-result
```
Expected:
- `blood check .` succeeds with 0 errors.
- `blood test .` passes all tests (`failed=0`).
- `/tmp/hemorrhagic-test --bench` reports sub-millisecond average query latency (~300–500 µs/query).
- `nix build --out-link /tmp/hemorrhagic-result` succeeds cleanly (runs `--frozen check`, `--frozen test`, `--frozen build --release`).

- [ ] **Step 5: Commit**

```bash
git add -- main.blood README.md
git commit -m "feat(ergonomics): wire async DNS probe, Shell autocompletion, and update README" -- main.blood README.md
```
