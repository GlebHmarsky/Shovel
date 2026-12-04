# Task 5: Hide the operation banner above history unless something needs the user

**Priority:** P1 bug · **Size:** M · **Depends on:** none

## Status (0.81.0)

- Done: History's banner, Branch, Sync and menus ignore reads made while Shovel's own run passes through a rebase (`recovery_ui::PauseGate`); an outside pause shows after 2 s.
- [ ] **5b:** Local Changes keeps its own context (`commit.rs` `refresh`/`apply`), so Commit, Amend and the Continue footer still look paused mid-Sync. Give `Editor` a `PauseGate`: record the scan start, observe `own_run` in `poll`, `admit` before `apply` in `Event::Loaded`, retry when held, `run_ended` when its own work or the workspace's changed paths finish.

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `recovery_ui.rs`, `workspace_ui.rs`, `repository_watch.rs`, `workspace_events.rs`; tests `commit_conflict_tests`, `workspace_conflict_tests`, plus a new clean-rebase Sync test; style guide and product.md.

- **Cause found:** the file watcher sees Git's temporary `rebase-merge` folder mid-Sync and re-reads the repository, and the banner shows whenever that read finds an operation. Nothing checks that Shovel itself is running it.
- The same read briefly disables the Branch button and makes Commit and Sync look paused. Fix those together.
- Hide it while Shovel's own run is active and until the first read that started after the run ended. Do not reuse `sequence_busy`: it also counts waiting work and linked worktrees and would hide a really paused banner.
- Already done: conflict banner, Skip for rebase, banner when opened mid-rebase, log reachable from the top-center button.

## Open questions

- [ ] A rebase running in an external terminal looks the same as a paused one. Wait about 2 s before showing the banner (recommended) or show it at once?

## Requirements (owner, 2026-12-04)

### Current behavior

During Sync, a "rebase in progress" banner appears above the commit history and shows what it is checking, even when everything goes fine. It confuses and alarms users.

### Desired behavior

- Long, multi-step operations (rebase during Sync/Pull, cherry-pick, merge, revert, etc.) show no banner above the history while they run normally.
- The banner appears only when the operation stops and needs the user: conflicts to resolve, or a paused state that needs Continue / Skip / Abort.
- Once the problem is resolved and the operation finishes, the banner disappears.
- The progress/details log of these operations moves to the top-center status button, where it is available on demand.

### Acceptance criteria

- A Sync with a clean rebase shows no banner above history.
- A rebase or cherry-pick that hits conflicts shows the banner with Continue / Abort (and Skip where applicable).
- After resolving and continuing, the banner goes away.
- The operation log is reachable from the top-center button, for both successful and failed operations.
- If the app is opened on a repo already mid-rebase or mid-cherry-pick, the banner is shown.
