# Testing: speed and size

Smoke: about 237 tests in about 45 s. Full run before Stable: `Test-Slow.ps1`, 524 tests in about 12 minutes (2026-11-29, 6 jobs) ([../testing.md](../testing.md#time-budget)).

- [ ] **P1** Full run speed (next batch, owner 2026-11-29): the longest scenarios take 50–110 s each (`Build/slow-test-times.json`), mostly building fixtures with many Git starts. Build fixtures with one `git fast-import` stream, merge tests that build the same fixture, share read-only fixtures per binary and split the longest scenarios. Target about 8–10 minutes. Never weaken what a kept test checks.
- [ ] **P2** Many desktop tests assert while an egui frame is alive; a failure there aborts the run instead of reporting (see the testing rule). Fix them as they are touched.
