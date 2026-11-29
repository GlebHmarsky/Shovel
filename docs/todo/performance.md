# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] **P2** **Opening speed.** Optimized build, 2026-11-29: first rows in about 420–470 ms on Small and 480–830 ms on Merge-20k; fully loaded 0.8–1.1 s; cached tab switch and reopen 1–11 ms. Target: first rows under 400 ms. First rows wait for two Git starts in a row (refs, then `log`), and each start costs 150–300 ms on the owner's computer. Starting `log` before the refs snapshot would weaken the consistency check, so it stays. Remaining ideas: fewer reads after the first rows (the Commit sidebar re-inspects the repository), and a third read slot (inconclusive in one run).
- [ ] **P2** Large LFS discard and checkout timings with remote hydration.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).
