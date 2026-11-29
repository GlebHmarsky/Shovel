# Testing: speed and size

Smoke: about 225 tests in under 60 s. Full run before Stable: `Test-Slow.ps1`, about 19 minutes ([../testing.md](../testing.md#time-budget)).

- [ ] **P1** Confirm `Test-Slow.ps1` passes end to end. Last finished run (2026-11-29, 6 jobs): 506 of 510 passed in 18.3 min; the 4 failures were hang guards under load (all polling deadlines in tests are now 60 s) plus one stale test fixed since. The confirming run was stopped part way. If guards still trip, try `-Jobs 4` before raising them further.
- [ ] **P2** Full run: the longest scenarios take 100+ s each (`Build/slow-test-times.json`). Merge tests that build the same fixture and share read-only fixtures per binary. Never weaken what a kept test checks.
- [ ] **P2** Many desktop tests assert while an egui frame is alive; a failure there aborts the run instead of reporting (see the testing rule). Fix them as they are touched.
