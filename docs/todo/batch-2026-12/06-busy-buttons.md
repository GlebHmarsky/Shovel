# Task 6: Busy state for running operations: disable the button and show progress

**Priority:** P1 · **Size:** M · **Depends on:** 1+4, 5

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `network_forms.rs`, `sync_button.rs`, `operations.rs`, `operation_admission.rs`, `header_status.rs`, `commit_message.rs`, `commit_queue.rs`, `repository_menu.rs`, `history_menu.rs`; operation, sync, header and commit queue tests.

- Today an identical request is dropped silently, and the same action with other options is queued. Sync shows a spinner but stays enabled; the others show none.
- The top-center bar already exists: accent colored, with Git's real percentage when reported. **Contradiction:** the task asks for grey and indeterminate, while the owner's 2026-11-29 rule asked for real progress.
- **Contradiction:** Commit stays enabled on purpose so you can commit right after Stage. Only a running or waiting Commit should grey it.
- All paths need the block: button, menus, open dialogs, Repository menu, History Pull and the sidebar.

## Open questions

- [ ] Keep real progress in grey, sliding only when Git gives none (recommended), or always sliding?
- [ ] While Sync runs, also disable Pull and Push (recommended), or only Sync? Other actions would still queue.
- [ ] Automatic fetch: leave the Fetch button normal (recommended)?

## Requirements (owner, 2026-12-04)

### Current behavior

During Sync a bright progress bar is shown, but the button still looks and acts clickable, so it is easy to start the same operation again by accident.

### Desired behavior

- While Fetch, Pull, Push or Sync runs, its toolbar button switches to a busy state:
  - the icon is replaced by a spinner (or spins);
  - the button is disabled and greyed out, and clicks do nothing;
  - its chevron/dropdown is disabled too.
- The top-center status button also shows that the operation is running, with a subtle grey indeterminate progress bar instead of the current bright one.
- The button returns to normal as soon as the operation finishes, fails, or stops and needs the user (e.g. conflicts, see task 5).
- A second run of the same operation cannot be started while the first is in progress, from the button, its dropdown or a keyboard shortcut.

### Other action buttons (Commit and similar)

- No spinner and no progress indicator: the spinner is only for the toolbar buttons Fetch, Sync, Pull and Push.
- As soon as the action starts (e.g. Commit is clicked), the button is greyed out and disabled until the action finishes or fails, so it cannot be triggered twice.

### Acceptance criteria

- Clicking a busy button does nothing; it looks clearly disabled.
- Spinner on the button and the grey progress indicator at top center appear for the whole operation.
- Both disappear on success, on error, and when the operation pauses for the user.
- Shortcuts and dropdown items for the running operation are also blocked.
- Fetch All Open Repositories (task 1) shows the busy state until every repo is done.
- Commit (and similar buttons) greys out and ignores clicks while running, with no spinner; it re-enables on completion or error.
