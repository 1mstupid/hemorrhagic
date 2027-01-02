# Unified Sections & URL Deduplication — Design

**Date:** 2027-01-01
**Status:** Approved

## Intent & Why

After trying the workflow-ergonomics build on real queries (e.g. `test`), two friction points stood out in unscoped (`.Unified`) search:
1. Bookmarked URLs that are also open in a Helium tab appear twice (once as a Bookmark, once as a Tab), and direct/DNS URL rows can also duplicate an already open/bookmarked URL.
2. Interleaving all providers in a single flat score-sorted list causes eyes to jump across Bookmarks, Files, Music, and Tabs on every row. Grouping results into fixed-order sections per scope makes unscoped search immediately scannable while preserving fuzzy + frecency ranking inside each section.

## Goals, Non-Goals, Anti-Goals

- **Goals:**
  - Deduplicate open Helium tabs against Helium bookmarks by normalized URL in `.Unified` search: open tab wins (suppressing the duplicate bookmark row) and inherits the bookmark's haystack/metadata matching and frecency/query-pick boost, mirroring Window+App deduplication.
  - Skip duplicate explicit direct-URL and async DNS `.Web` rows when the exact normalized URL is already present in materialized `.Tab`/`.Bookmark` results (in both `.Unified` and `.Bookmarks`), without triggering a DuckDuckGo fallback row when suppressed.
  - Group non-empty `.Unified` search results into contiguous fixed-order sections capped at `3` entries per section (`UNIFIED_SECTION_CAP = 3`), omitting empty sections.
  - Render quiet, non-selectable inline section headers in `.Unified` non-empty search while keeping 8 selectable rows visible so `Tab`, `Up`/`Down`, `Ctrl+1..8`, and `jk` hints skip headers and map 1-to-1 to selectable rows.
- **Non-Goals:**
  - Changing scoped views (`Ctrl+w/t/f/b/d/m/;/v/p/./s`, `@`, `t `, `f `, etc.) — explicit `Ctrl+b` continues showing all bookmarks without tab suppression, and explicit scopes remain flat uncapped lists.
  - Adding browser history indexing or modifying `frecency.json` schema.
  - Changing blank-bar `Pinned` / `Recent` peek behavior.
- **Anti-Goals:**
  - Splitting a section in half by inserting an async DNS `.Web` row in the middle of another section.
  - Clipping the 8th visible row when 5+ sections appear simultaneously in the layer-shell panel.
  - Regressing `--bench` ranking latency.

## Constraints

- Blood `v0.0.30`; zero new external Nix/Blood dependencies.
- Pure synchronous `rank_scoped_full` for `--bench` compatibility; `nix build` (`--frozen`) must pass.
- `s.results` remains a flat `Vec<Entry>` of selectable items only so navigation, scrolling, `Ctrl+1..8`, and homerow hints stay index-exact.

## Approaches Considered

1. **Flat interleaved ranking with bookmark-over-tab dedup** — keeps raw global score order, loses visual grouping; keeping bookmark over open tab would spawn duplicate browser tabs instead of focusing the open one. Rejected.
2. **Fixed-order uncapped sections** — clean visual grouping, but a noisy scope (e.g. 8 bookmarks or 8 files) pushes every subsequent section completely off the 8-row viewport. Rejected.
3. **Fixed-order sections capped at 3 items per section + open-tab-over-bookmark URL dedup (Chosen)** — keeps 3–4 scopes visible at a glance in the 8-row viewport, matches Window-over-App open-instance semantics, and keeps full uncapped lists one scope chord away (`Ctrl+f`, `Ctrl+b`, etc.).

## Decisions

- **URL normalization (`web.blood`):** `normalize_dedup_url(url)` lowercases `http://`/`https://` scheme and authority, preserves path/query case, and trims trailing `/` on the path before `?`/`#` (or end-of-string).
- **Fixed `.Unified` section order (`rank.blood`):**
  1. `Web` (only for explicit URLs or bangs; direct URL skipped if exact normalized URL is already in Tabs/Bookmarks)
  2. `Windows` (≤ 3)
  3. `Applications` (≤ 3, running apps suppressed)
  4. `Tabs` (≤ 3, inheriting matched bookmark text + frecency/query-pick)
  5. `Bookmarks` (≤ 3, open-tab URLs suppressed)
  6. `Files` (≤ 3, `.File` + `.Dir`)
  7. `Music` (≤ 3)
  8. `Actions` (≤ 3)
  9. `Web` (async DNS confirmed site if not already in Tabs/Bookmarks, else DuckDuckGo fallback when no direct/DNS/deduped URL matched)
- **UI rendering (`main.blood`):**
  - Inline quiet section headers render only when `(eff_mode is .Unified) && !s.query.is_empty()` whenever the visible row's section label differs from the previous visible row (including the first visible row at `s.scroll_off`).
  - Bump `PANEL_H` from `520.0` to `608.0` so the `.Hug`-sized card never clips row 8 even if 7–8 sections appear in one viewport.

## Left to the Builder

- Exact helper decomposition and internal data structures in `web.blood`, `rank.blood`, and `main.blood`.
- Updating existing Unified DNS-clamp tests to reflect the per-section cap of 3 and verifying `.Bookmarks` flat DNS clamping separately.
