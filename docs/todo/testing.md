# Testing: speed and size

Smoke: about 306 tests in 27–80 s depending on load. Full run before Stable: `Test-Slow.ps1`, 631 tests in about 6 minutes (2026-12-01, 6 jobs) ([../testing.md](../testing.md#time-budget)).

- [ ] **P2** Flaky under full load: `file_history/empty_untracked_unborn_and_binary_blame_states_are_explicit` (core) failed once in a full `Test-Slow.ps1` run (2026-12-01, line 217: the history of a new untracked file returned an error) and passed in 8 parallel copies and the next full run. `Test-Slow.ps1` now prints the panic message; capture it when it recurs.

Round two closed 2026-12-01 (524 tests in 12 minutes → 631 in 6).
