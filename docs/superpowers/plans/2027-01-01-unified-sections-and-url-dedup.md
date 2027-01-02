# Unified Sections & URL Deduplication Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate duplicate URL rows across open tabs, bookmarks, and web matches, and organize unscoped (`.Unified`) search results into fixed-order, 3-item-capped sections with quiet inline headers.

**Architecture:** Add normalized URL comparison in `web.blood`, refactor `.Unified` ranking in `rank.blood` into per-category top-3 collectors emitted in fixed order with Tab-over-Bookmark and Web-against-Tab/Bookmark deduplication, and render non-selectable inline section headers in `main.blood` while keeping `s.results` a flat list of selectable rows so `Tab`, `Up`/`Down`, `Ctrl+1..8`, and `jk` hints remain 1-to-1 with visible items.

**Tech Stack:** Blood `v0.0.30`, `pkg/ui`, `pkg/fuzzy`, Nix flake (`nix develop` / `nix build`).

**Spec:** `docs/superpowers/specs/2027-01-01-unified-sections-and-url-dedup-design.md`

## Global Constraints

- Blood `v0.0.30`; zero new external Nix/Blood dependencies.
- `rank_scoped_full` must stay pure synchronous (no I/O or `needs` effects) for `--bench` compatibility.
- `s.results` must remain a flat `Vec<Entry>` of selectable entries only; section headers are UI-only visual rows skipped by navigation, `Ctrl+1..8`, and homerow hints.
- Scoped modes (`Ctrl+w/t/f/b/d/m/;/v/p/./s`, `@`, `t `, `f `, etc.) remain flat uncapped lists; `.Bookmarks` (`Ctrl+b`) must never suppress bookmarks against open tabs.
- Always remove any stale `./result` symlink before running `blood`, and verify pure Nix builds with `nix build --out-link /tmp/hemorrhagic-result`.

## Review Focus

- **Path/query case sensitivity vs authority case & trailing slash before `?`/`#`:** `https://YouTube.com/watch?v=AbCd` must not collide with `https://youtube.com/watch?v=abcd`, whereas `https://Reddit.com/r/unixporn/?sort=hot` must match `https://reddit.com/r/unixporn?sort=hot` (pinned in Task 1).
- **Searching by bookmark folder or custom bookmark title when the URL is already open in a tab:** The open tab must inherit the matched bookmark's text score, frecency, and `query_picks` boost so suppressing the bookmark never hides the match completely (pinned in Task 2).
- **No spurious DuckDuckGo fallback when a direct URL or DNS bare domain is deduplicated:** Typing `https://monkeytype.com` or DNS-confirmed `monkeytype.com` when `https://monkeytype.com/` is already in Tabs/Bookmarks must suppress the duplicate `.Web` row without appending a `"Search DuckDuckGo"` fallback row (pinned in Task 2).
- **Explicit `.Bookmarks` (`Ctrl+b`) scope fidelity:** Open tabs must not suppress entries in `.Bookmarks`, yet explicit direct URLs and DNS-confirmed hosts in `.Bookmarks` must still skip duplicating an exact normalized bookmark URL already in the ranked results (pinned in Task 2).
- **Scrolled multi-section `.Unified` headers & 1-to-1 slot alignment:** When `s.scroll_off > 0` starts mid-section, the top visible row still renders its section header, section boundaries render cleanly without clipping in `PANEL_H = 608.0`, and `ActivateSlot { slot }` still activates `s.results[s.scroll_off + slot]` (pinned in Task 3).

---

### Task 1: Normalized URL Deduplication Key in `web.blood`

**Files:**
- Modify: `web.blood`

**Interfaces:**
- Consumes: `strip_scheme` (private helper in `web.blood`)
- Produces: `pub fn normalize_dedup_url(url: str) -> str`

- [ ] **Step 1: Write the failing test in `web.blood`**

Append a test at the end of `web.blood`:

```blood
test "normalize_dedup_url lowercases scheme/host, strips trailing path slashes, and preserves path/query case" {
    assert normalize_dedup_url("https://www.reddit.com/r/unixporn/") == "https://www.reddit.com/r/unixporn"
    assert normalize_dedup_url("HTTPS://WWW.REDDIT.COM/r/unixporn///") == "https://www.reddit.com/r/unixporn"
    assert normalize_dedup_url("https://MonkeyType.com/") == "https://monkeytype.com"
    assert normalize_dedup_url("https://monkeytype.com") == "https://monkeytype.com"
    assert normalize_dedup_url("https://Reddit.com/r/unixporn/?sort=hot") == "https://reddit.com/r/unixporn?sort=hot"
    assert normalize_dedup_url("https://reddit.com/r/unixporn?sort=hot") == "https://reddit.com/r/unixporn?sort=hot"
    assert normalize_dedup_url("https://Example.com/docs/#intro") == "https://example.com/docs#intro"
    assert normalize_dedup_url("https://YouTube.com/watch?v=AbCd") != normalize_dedup_url("https://youtube.com/watch?v=abcd")
    assert normalize_dedup_url("https://Example.com/CasePath/") == "https://example.com/CasePath"
    assert normalize_dedup_url("  mailto:User@Example.COM ") == "mailto:user@example.com"
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL because `normalize_dedup_url` is not defined.

- [ ] **Step 3: Implement `pub fn normalize_dedup_url(url: str) -> str` in `web.blood`**

Rules:
- Trim whitespace; if empty return `""`.
- Detect `http://` or `https://` case-insensitively. For any other scheme/string, return `std.text.ascii_lower_str(t)`.
- Split after `://` into authority (up to first `/`, `?`, or `#`), path (from first `/` up to `?` or `#`), and suffix (from first `?` or `#` to end).
- Lowercase scheme + authority; strip all trailing `/` bytes from path; concatenate `"${scheme_low}://${auth_low}${trimmed_path}${suffix}"`.

- [ ] **Step 4: Run test to verify it passes**

Run: `rm -f ./result && nix develop --command sh -c 'blood check . && blood test .'`
Expected: `ok: check` and `47/47` tests passing (`0` failed).

- [ ] **Step 5: Commit**

```bash
git add -- web.blood
git commit -m "feat(web): add normalize_dedup_url for tab/bookmark/web deduplication" -- web.blood
```

---

### Task 2: Fixed-Order Sectioned Unified Ranking & URL Deduplication in `rank.blood`

**Files:**
- Modify: `rank.blood`
- Modify: `main.blood` (update flat slot-7 DNS test to `.Bookmarks` + add `.Unified` trailing DNS cursor-preservation assertion)

**Interfaces:**
- Consumes: `normalize_dedup_url(url: str) -> str` from `web.blood`
- Produces:
  - `pub const UNIFIED_SECTION_CAP: u64 = 3u64`
  - `pub fn unified_section_label(kind: EntryKind) -> str`
  - Updated `rank_scoped_full(...)` behavior in `.Unified` and `.Bookmarks`

- [ ] **Step 1: Write failing tests in `rank.blood` and update the flat slot-7 DNS test in `main.blood`**

1. In `rank.blood`'s existing test `"DNS-confirmed bare domains appear below local matches, clamped within page 1, and #1 when no local matches"`, update the `main.rs` Unified assertion to match the per-section cap of `3` (`r_main.len() == 4u64`, `r_main[0..3]` are `.File`, `r_main[3]` is `.Web` with `https://main.rs`) and add a `.Bookmarks` sub-check with 10 bookmarks verifying flat `.Bookmarks` still clamps DNS `https://main.rs` at slot `7`.
2. In `main.blood`'s existing test `"apply_async_dns_update preserves selected entry identity when DNS inserts at slot 7 under cursor"`, test flat slot-7 insertion under cursor in `.Bookmarks` (10 bookmarks matching `main.rs`, `st.selected = 7`, DNS inserts at slot 7 and shifts `st.selected` to `8`) and add a `.Unified` sub-check confirming trailing `Web` insertion preserves `st.selected`.
3. Add two new tests at the end of `rank.blood`:

```blood
test "Unified deduplicates open Tabs against Bookmarks, inherits bookmark metadata/frecency, suppresses duplicate Web rows, and keeps Ctrl+b full" {
    let frec = Frecency {}
    let b_reddit = make_entry(.Bookmark, "r/unixporn", "Other bookmarks · www.reddit.com", "https://www.reddit.com/r/unixporn/", "www.reddit.com", "r/unixporn Other bookmarks www.reddit.com https://www.reddit.com/r/unixporn/", false, 0u64, false)
    let b_monkey = make_entry(.Bookmark, "Monkeytype", "Other bookmarks · monkeytype.com", "https://monkeytype.com/", "monkeytype.com", "Monkeytype Other bookmarks monkeytype.com https://monkeytype.com/", false, 0u64, false)
    frecency_record(mut frec, b_reddit, 1000i64)
    frecency_record_query(mut frec, "ricing", b_reddit)

    let t_reddit = make_entry(.Tab, "r/unixporn - *NIX customization", "www.reddit.com", "tab-1", "https://www.reddit.com/r/unixporn", "r/unixporn - *NIX customization www.reddit.com https://www.reddit.com/r/unixporn", false, 0u64, false)
    let t_other = make_entry(.Tab, "Orca Changelog", "orca.dev", "tab-2", "https://orca.dev/changelog", "Orca Changelog orca.dev https://orca.dev/changelog", false, 0u64, false)

    let idx = Index {
        home: "/home/waltz"
        tabs: [t_other, t_reddit]
        bookmarks: [b_reddit, b_monkey]
        frecency: frec
    }
    let m = fuzzy.Matcher.new(.Insensitive)

    // Matching by URL/title in Unified keeps open Tab and suppresses duplicate Bookmark
    let r_uni = rank_scoped_full(mut m, idx, .Unified, "", "unixporn", [], "", 1000i64, 20u64)
    let tab_hits: u64 = 0u64
    let bmk_hits: u64 = 0u64
    for e in r_uni {
        if e.kind is .Tab && e.value == "tab-1" { tab_hits += 1u64 }
        if e.kind is .Bookmark && e.value.contains("unixporn") { bmk_hits += 1u64 }
    }
    assert tab_hits == 1u64 && bmk_hits == 0u64

    // Searching by bookmark folder ("Other bookmarks") still surfaces the open Tab via inherited metadata
    let r_folder = rank_scoped_full(mut m, idx, .Unified, "", "Other bookmarks", [], "", 1000i64, 20u64)
    assert r_folder.len() >= 2u64
    assert (r_folder[0].kind is .Tab) && r_folder[0].value == "tab-1"
    assert (r_folder[1].kind is .Bookmark) && r_folder[1].title == "Monkeytype"

    // Direct URL and DNS-confirmed bare domain matching existing Bookmark/Tab do not emit duplicate .Web or DuckDuckGo fallback
    let r_direct = rank_scoped_full(mut m, idx, .Unified, "", "https://monkeytype.com", [], "", 1000i64, 20u64)
    assert r_direct.len() == 1u64 && (r_direct[0].kind is .Bookmark) && r_direct[0].title == "Monkeytype"

    let r_dns = rank_scoped_full(mut m, idx, .Unified, "", "monkeytype.com", [], "monkeytype.com", 1000i64, 20u64)
    assert r_dns.len() == 1u64 && (r_dns[0].kind is .Bookmark) && r_dns[0].title == "Monkeytype"

    // Explicit .Bookmarks (Ctrl+b) keeps bookmarked URL even when open in a tab, yet suppresses duplicate .Web row
    let r_bmk = rank_scoped_full(mut m, idx, .Bookmarks, "", "unixporn", [], "", 1000i64, 20u64)
    assert r_bmk.len() == 1u64 && (r_bmk[0].kind is .Bookmark)

    let r_bmk_direct = rank_scoped_full(mut m, idx, .Bookmarks, "", "https://monkeytype.com", [], "", 1000i64, 20u64)
    assert r_bmk_direct.len() == 1u64 && (r_bmk_direct[0].kind is .Bookmark)
}

test "Unified groups non-empty results in fixed section order capped at 3 per section" {
    let f_arena = std.bytes.Bytes.new()
    let f_recs: Vec<FileRec> = [
        make_file_rec(mut f_arena, "Projects/test1.rs", false, 1u64, false),
        make_file_rec(mut f_arena, "Projects/test2.rs", false, 1u64, false),
        make_file_rec(mut f_arena, "Projects/test3.rs", false, 1u64, false),
        make_file_rec(mut f_arena, "Projects/test4.rs", false, 1u64, false),
    ]
    let idx = Index {
        home: "/home/waltz"
        windows: [
            make_entry(.Window, "test-win-1", "cls · ws 1", "w1", "cls", "test-win-1", false, 0u64, false),
        ]
        apps: [
            make_entry(.App, "TestApp", "Tool", "testapp", "testapp.desktop", "TestApp", false, 0u64, false),
        ]
        tabs: [
            make_entry(.Tab, "Test Tab 1", "a.dev", "t1", "https://a.dev/test", "Test Tab 1 a.dev", false, 0u64, false),
        ]
        bookmarks: [
            make_entry(.Bookmark, "Test Bmk 1", "b1.dev", "https://b1.dev", "b1.dev", "Test Bmk 1", false, 0u64, false),
            make_entry(.Bookmark, "Test Bmk 2", "b2.dev", "https://b2.dev", "b2.dev", "Test Bmk 2", false, 0u64, false),
            make_entry(.Bookmark, "Test Bmk 3", "b3.dev", "https://b3.dev", "b3.dev", "Test Bmk 3", false, 0u64, false),
            make_entry(.Bookmark, "Test Bmk 4", "b4.dev", "https://b4.dev", "b4.dev", "Test Bmk 4", false, 0u64, false),
        ]
        file_arena: move f_arena
        files: move f_recs
        music: [
            make_entry(.Music, "Test Track", "Artist · 3:00", "test.flac", "Artist", "Test Track Artist", false, 0u64, false),
        ]
        actions: [
            make_entry(.Action, "Test Action", "act", "true", "test", "Test Action test", false, 0u64, false),
        ]
    }
    let m = fuzzy.Matcher.new(.Insensitive)
    let r = rank_scoped_full(mut m, idx, .Unified, "", "test", [], "", 0i64, 40u64)

    // Expected order: Windows(1), Applications(1), Tabs(1), Bookmarks(3), Files(3), Music(1), Actions(1), Web fallback(1) = 12
    assert r.len() == 12u64
    assert unified_section_label(r[0].kind) == "Windows"
    assert unified_section_label(r[1].kind) == "Applications"
    assert unified_section_label(r[2].kind) == "Tabs"
    assert unified_section_label(r[3].kind) == "Bookmarks"
    assert unified_section_label(r[5].kind) == "Bookmarks"
    assert unified_section_label(r[6].kind) == "Files"
    assert unified_section_label(r[8].kind) == "Files"
    assert unified_section_label(r[9].kind) == "Music"
    assert unified_section_label(r[10].kind) == "Actions"
    assert unified_section_label(r[11].kind) == "Web"
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL (`UNIFIED_SECTION_CAP` / `unified_section_label` undefined, plus dedup/ordering assertions fail).

- [ ] **Step 3: Implement sectioned `.Unified` ranking & URL deduplication in `rank.blood`**

Add constants and helpers in `rank.blood`:
- `pub const UNIFIED_SECTION_CAP: u64 = 3u64`
- `pub fn unified_section_label(kind: EntryKind) -> str`:
  - `.Window => "Windows"`, `.App => "Applications"`, `.Tab => "Tabs"`, `.Bookmark => "Bookmarks"`, `.File | .Dir => "Files"`, `.Music => "Music"`, `.Action => "Actions"`, `.Web => "Web"`, fallback `""` for non-Unified kinds.
- `priv fn build_bookmark_url_map(bookmarks: [Entry]) -> Map<str, u64>` and `priv fn build_open_tab_url_set(tabs: [Entry]) -> Set<str>` using `normalize_dedup_url` (`.Bookmark` URL is `e.value`, `.Tab` URL is `e.extra`).
- `priv fn collect_unified_tabs_topk(...)`: scores each tab against `t` and, when `normalize_dedup_url(t.extra)` hits `bmk_by_url`, also scores `idx.bookmarks[b_ix]`, taking `max(tab_score, bmk_score)`, `max(frecency(tab_key), frecency(bmk_key))`, and honoring `pick_key` for either key.
- `priv fn collect_bookmarks_filtered_topk(...)`: skips bookmarks whose `normalize_dedup_url(b.value)` is in `open_tab_urls`.
- `priv fn results_contain_url(entries: [Entry], url: str) -> bool`: compares `normalize_dedup_url(url)` against `e.extra` for `.Tab` and `e.value` for `.Bookmark`.
- Update `.Bookmarks` arm in `rank_scoped_full`: collect bookmarks first; prepend explicit `WebMatch` only when `!wm.is_direct_url || !results_contain_url(ranked, wm.url)`; insert async DNS `.Web` via `insert_dns_entry_clamped` only when `!has_direct_web && !results_contain_url(out, dns_e.value)`.
- Update `.Unified` non-empty arm in `rank_scoped_full`:
  - Collect separate `Vec<ScoreRef>` buckets capped at `sec_cap = min(limit, UNIFIED_SECTION_CAP)` for:
    1. `top_win` (always)
    2. `top_app` (always, running apps suppressed)
    3. When `term.len() >= 2u64`: `top_tab` (inheriting bookmark metadata/frecency), `top_bmk` (open-tab URLs suppressed), `top_file`, `top_mus`, `top_act` (preserving existing `kind_bonus` and `min_score` thresholds).
  - Materialize sections in fixed order (`Windows` → `Applications` → `Tabs` → `Bookmarks` → `Files` → `Music` → `Actions`) into `local_out` respecting `limit`.
  - Check `match_web_direct_with(raw_query, idx.user_bangs.view_of())`:
    - If `.Some(wm)`: mark `has_web_url = true`; if `!wm.is_direct_url || !results_contain_url(local_out.view_of(), wm.url)`, prepend `.Web` at index 0 before `local_out` (clamped to `limit`).
  - Else check `maybe_dns_confirmed_entry(term, dns_confirmed_host)`:
    - If `.Some(dns_e)`: mark `has_web_url = true`; if `!results_contain_url(out.view_of(), dns_e.value)` and `out.len() < limit`, push `dns_e` into the trailing `Web` section (never splitting an earlier section).
  - If `!has_web_url && term.len() >= 2u64 && out.len() < limit`, push `fallback_search(term)` into the trailing `Web` section.

- [ ] **Step 4: Run tests to verify they pass**

Run: `rm -f ./result && nix develop --command sh -c 'blood check . && blood test .'`
Expected: `ok: check` and `49/49` tests passing (`0` failed).

- [ ] **Step 5: Commit**

```bash
git add -- rank.blood main.blood
git commit -m "feat(rank): group Unified results into capped fixed-order sections and dedup Tab/Bookmark/Web URLs" -- rank.blood main.blood
```

---

### Task 3: Inline Section Headers & Panel Headroom in `main.blood`

**Files:**
- Modify: `main.blood`

**Interfaces:**
- Consumes: `unified_section_label(kind: EntryKind) -> str` from `rank.blood`
- Produces:
  - `pub const PANEL_H: f32 = 608.0`
  - `pub fn visible_inline_section_headers(results: [Entry], scroll_off: u64, visible_rows: u64) -> Vec<(u64, str)>` (pure testable helper used by `draw_launcher` to determine which visible rows emit a section header)
  - Inline section header rendering in `draw_launcher`

- [ ] **Step 1: Write the failing test in `main.blood`**

Append a test at the end of `main.blood`:

```blood
test "visible_inline_section_headers emits top and boundary labels while scrolling and keeps Ctrl+1..8 aligned" {
    let entries: Vec<Entry> = [
        make_entry(.Tab, "T1", "a.dev", "t1", "https://a.dev", "T1", false, 0u64, false),
        make_entry(.Tab, "T2", "b.dev", "t2", "https://b.dev", "T2", false, 0u64, false),
        make_entry(.Bookmark, "B1", "c.dev", "https://c.dev", "c.dev", "B1", false, 0u64, false),
        make_entry(.Dir, "tests", "~/Projects", "/home/waltz/Projects/tests", "~", "tests", true, 1u64, false),
        make_entry(.File, "test.rs", "~/Projects", "/home/waltz/Projects/test.rs", "~", "test.rs", false, 1u64, false),
        make_entry(.Music, "Song", "Art · 3:00", "s.flac", "Art", "Song", false, 0u64, false),
    ]

    // From top: Tabs@0, Bookmarks@2, Files@3 (Dir and File share "Files"), Music@5
    let h0 = visible_inline_section_headers(entries.view_of(), 0u64, 8u64)
    assert h0.len() == 4u64
    assert h0[0].0 == 0u64 && h0[0].1 == "Tabs"
    assert h0[1].0 == 2u64 && h0[1].1 == "Bookmarks"
    assert h0[2].0 == 3u64 && h0[2].1 == "Files"
    assert h0[3].0 == 5u64 && h0[3].1 == "Music"

    // Scrolled partway into Tabs (scroll_off = 1): still shows "Tabs" above row 1
    let h1 = visible_inline_section_headers(entries.view_of(), 1u64, 4u64)
    assert h1.len() == 3u64
    assert h1[0].0 == 1u64 && h1[0].1 == "Tabs"
    assert h1[1].0 == 2u64 && h1[1].1 == "Bookmarks"
    assert h1[2].0 == 3u64 && h1[2].1 == "Files"

    // Offline scene layout renders inline sections cleanly with PANEL_H headroom and ActivateSlot still indexes selectable rows
    let st = AppState {
        pal: Palette {}
        idx: Index { home: "/home/waltz" }
        matcher: fuzzy.Matcher.new(.Insensitive)
        scope: .Unified
        query: "test"
        results: move entries
        scroll_off: 1u64
        selected: 1u64
        visible: true
    }
    assert PANEL_H >= 600.0
    let scene: ui.Scene<Msg> = ui.Scene.new(PANEL_W, PANEL_H)
    let fake = ui.FakeShell {}
    let text = ui.OutlineText {}
    let kind = scene.step_outline_with(st, mut fake, text, draw_launcher)
    assert !(kind is ui.engine.FrameKind.Idle)
    provide { std.sys.Host } {
        let _ = update(mut st, Msg.ActivateSlot { slot: 1u64 })
        assert st.should_exec is .Some(chosen) && chosen.title == "B1"
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `rm -f ./result && nix develop --command blood test .`
Expected: FAIL (`visible_inline_section_headers` not defined and `PANEL_H` is `520.0 < 600.0`).

- [ ] **Step 3: Implement `PANEL_H = 608.0`, `visible_inline_section_headers`, and inline section headers in `draw_launcher` in `main.blood`**

- Update `pub const PANEL_H: f32 = 608.0`.
- Implement `pub fn visible_inline_section_headers(results: [Entry], scroll_off: u64, visible_rows: u64) -> Vec<(u64, str)>`: iterate `i` from `scroll_off` to `min(scroll_off + visible_rows, results.len())`, emit `(i, lbl)` whenever `!lbl.is_empty()` and `(i == scroll_off || lbl != prev_lbl)`.
- In `draw_launcher`:
  - Define `show_inline_sections = panel_open && (eff_mode is .Unified) && !s.query.is_empty()`.
  - Define two header padding styles reusing `sec_style`:
    - `inline_sec_first`: `pad: ui.Insets { left: 12.0, top: 2.0, right: 12.0, bottom: 2.0, specified: true }`
    - `inline_sec_next`: `pad: ui.Insets { left: 12.0, top: 6.0, right: 12.0, bottom: 2.0, specified: true }`
  - Inside the `"list"` loop (`for i in s.scroll_off..stop`): when `show_inline_sections` is true, track `prev_sec` (or step through `headers`), and whenever a header matches row `i`, render:
    ```blood
    let h_style = if i == s.scroll_off { inline_sec_first } else { inline_sec_next }
    v.row_ix(10000u64 + i, ui.Box { w: .Fill, h: .Hug, align: .Center, snap: true, style: h_style }) { v =>
        v.text("sht", cur_sec, sec_style)
    }
    ```
  - Entry rows remain `v.row_ix(i, ...)` with `vis_idx = i - s.scroll_off`, so `HINT_LABELS[vis_idx]`, `Ctrl+1..8`, `ClickRow { index: i }`, and `Tab`/`Up`/`Down` require zero changes.

- [ ] **Step 4: Run full verification (check, tests, release benchmark, pure Nix build)**

Run:
```bash
rm -f ./result && nix develop --command sh -c 'blood check . && blood test . && blood build --release -o /tmp/hemorrhagic-test && /tmp/hemorrhagic-test --bench' && nix build --out-link /tmp/hemorrhagic-result
```
Expected:
- `ok: check`
- `50/50` tests passing (`0` failed, `0` skipped, `0` refused)
- `--bench` remains sub-millisecond (~300–400 µs/query)
- `nix build --out-link /tmp/hemorrhagic-result` exits `0`

- [ ] **Step 5: Commit**

```bash
git add -- main.blood
git commit -m "feat(ui): render quiet inline section headers in Unified search with 608px panel headroom" -- main.blood
```
