# Task 22: Tab bar: show each repo's status without opening it

**Priority:** P1 · **Size:** M · **Depends on:** 2 (decisions), 3

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `tab_strip.rs`, `tab_markers.rs`, `divergence.rs`, `auto_fetch.rs`, `workspace_events.rs`; `workspace_tabs_tests`, auto-fetch and divergence tests; product.md.

- Each tab already keeps its last ahead/behind, but an inactive tab's counts are only marked stale after a fetch. Compute them in the auto-fetch worker.
- The uncommitted dot exists only for tabs with a chosen marker color, and unmarked inactive tabs are never scanned. An always-on dot adds status scans; keep them one at a time.
- No per-tab last-fetch time exists. Tabs get narrow with many open, so counts must hide when they do not fit.
- Shallow repositories show counts only when they are exact (0.80.1).

## Open questions

- [ ] Dot: a neutral gray when dirty for tabs without a chosen color (recommended), and nothing when clean?
- [ ] Last fetch: Git's own last fetch, including other tools (recommended), or only Shovel's?

## Requirements (owner, 2026-12-04)

The user keeps about 7 repos, with up to 3 in active use per day, and often needs to know whether another repo is up to date without switching to it.
- Each repo tab shows a compact status next to the uncommitted-changes dot: ↓N commits behind and ↑N commits ahead, counted for the branch currently checked out in that repo against its upstream (not other branches). Data comes from the global auto-fetch (task 2), so the user sees it without opening the repo. Both zero: nothing shown. Only one non-zero: show just that one (e.g. only ↓3). The tabs already have room for this.
- A small dot shows when the repo has uncommitted local changes, so the user notices changes made elsewhere while working on another project. The ahead/behind counts sit right next to this dot.
- Hovering the tab shows a tooltip: branch name, ahead/behind counts, last fetch time.
- Counts update after each auto-fetch for all open tabs, not just the active one.
- No counts when the branch is in sync; counts never block or slow tab switching.
