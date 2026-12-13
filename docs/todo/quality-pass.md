# Quality pass (paused 2026-12-13)

Shipped to master and green in CI: 0.94.4 through 0.95.1 (`3f4106d`).

## Not shipped: repaint batch, broken

Branch `worktree-agent-aa875b29c02ddd107`, commit `4999042` (worktree removed; check the
branch out again to work on it), based on 0.94.3 (`9bf0af9`). It merges into
master without conflicts. What it does:
- removes the 50 ms polls in sidebar, remotes and divergence;
- replaces the 25 ms exit polls with wake-on-completion (`Scheduler::wake_when_idle`,
  `read_workers::Workers::wake_when_drained`);
- focus skips fresh watched tabs;
- `tab_markers::forget` also drops fetch counts.

Problems, all in `cargo test -p shovel-desktop --features slow-tests`:
- [ ] **Hangs forever:** `updater::restart_tests::updater_handoff_waits_for_accepted_work_before_requesting_native_close`.
  It ran 10.5 h until the agent was stopped. Two causes:
  - The exit path no longer re-checks on a timer, so whatever this test waits for never wakes it.
  - The test has no hang guard. It needs a 20 s guard whatever the fix.
- [ ] **Fails:** `workspace_shutdown_tests::shutdown_waits_for_tool_handoff_completion`. It panics at `workspace_shutdown_tests.rs:306` and `:332`; the hand-off never wakes the exit wait.
- [ ] **Fails:** `divergence::tests::a_settle_without_a_comparison_stops_asking_for_frames`, the agent's own new test, at `divergence.rs:591`.
- [ ] A panic at `history_cache_tests.rs:320` was printed on another thread during the same run. Check whether it is related.
- Likely root cause: a tool hand-off or updater hand-off ends outside `Scheduler::dispatch_using`, so `wake_when_idle` never fires. Either wake from those paths too, or keep a slow fallback re-check (for example 1 s) while an exit waits.
- Never block on the output file of a test run that pipes through `Select-String`: the file stays empty until the run ends. Watch for hangs with a timeout instead.

## Still open from the pass
- [ ] Failed-read loop item (never done by the repaint batch).
- [ ] Notices: errors become an OK dialog; only the close-wait line stays.
- [ ] Cleanup:
  - one shared `oid` helper (14 copies);
  - a shared atomic save for settings.rs and drafts.rs;
  - drop `comparison::file_row`'s unused `_root`;
  - merge `frame_probe::FrameTimes` with the frame timer in frame_time_tests.rs.
- [ ] Clippy lints `assigning_clones`, `implicit_clone`, `manual_let_else`.
- [ ] Docs:
  - status.md;
  - testing.md counts;
  - code-structure.md oversized files;
  - architecture.md missing modules;
  - tick A23 and A40.
- [ ] A19: rebase plan refusal should go back into the editor.
- [ ] Workspaces rename: Escape seems to save the rename (from reading the code, not reproduced).
- [ ] Network:
  - Sync upstream fallback outside a narrowed refspec;
  - force push review there;
  - the 20k-file commit limit.
- [ ] Performance phase: plan it and measure, then discuss with the owner. Leads:
  - the History frame is still about 1.4 ms;
  - `avatars::picture` takes a lock per row;
  - ref chips are laid out twice per frame;
  - `sidebar_section_open` normalises paths every frame.
