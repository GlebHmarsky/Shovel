# Task 17: Performance: file operations must feel instant (target: as fast as Fork)

**Priority:** P1 · **Size:** L · Steps 1 and 2 shipped in 0.83.0; only the follow-ups below remain.

## Result (0.83.0, `scripts/Measure-FileOperations.ps1 -Only desktop`, medians in ms, loaded machine)

| Repo | Action | Click to row, before / after | Settled, before / after |
| --- | --- | --- | --- |
| normal | stage / unstage / discard | 655 / 850 / 1692 → 1 / 0 / 1 | 1188 / 1282 / 2249 → 496 / 706 / 1032 |
| LFS | stage / unstage / discard | 1141 / 1125 / 3205 → 1 / 0 / 1 | 2809 / 1942 / 4335 → 809 / 546 / 1951 |
| normal | external edit / new file / stage | 680 / 714 / 939 → 356 / 248 / 636 | same |
| LFS | external edit / new file / stage | 1037 / 1117 / 1427 → 404 / 213 / 628 | same |

## Follow-ups

- [ ] P2: external edits take 356–404 ms (2 Git starts) against the 300 ms target; measure on a quiet machine before changing anything.
- [ ] P2: a stage made in another tool still needs a full read, because the index changed.
