# Testing: speed and size

Smoke: about 237 tests in about 45 s. Full run before Stable: `Test-Slow.ps1`, 524 tests in about 12 minutes (2026-11-29, 6 jobs) ([../testing.md](../testing.md#time-budget)).

- [ ] **P2** Full run speed, round two. Round one (2026-11-29) built fixtures with fast-import, split the longest scenarios and keeps desktop fixture templates on disk per test build (`%TEMP%\shovel-test-fixtures`); Git starts fell about 10% and the longest tests halved. Most remaining time is Shovel's own Git work per action (opening a conflict view about 16 starts, stage-all about 47), so the next gain is fewer Git starts in production code. Never weaken what a kept test checks.
- [ ] **P2** Some desktop tests still read accessibility nodes with an egui frame alive (for example `middle_close…`, `tab_drag…`). `workspace_interaction_tests::frame` now clears texture deltas, so they no longer abort the run; release the frame in the rest as they are touched.
