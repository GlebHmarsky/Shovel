# Task 12: Local Changes: discard default and stale diff

**Priority:** P1 bug · **Size:** M · **Depends on:** none

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `commit.rs` (`Editor::apply`), `commit_file_menu.rs`, `commit_diff.rs`; `commit_queue_view_tests`, `commit_file_menu_review_tests`, `commit_line_staging_tests`.

- **Cause found:** when the focused file leaves the list, `apply` drops the focus but keeps the diff, and it is cleared only if the file is gone from disk. A test keeps this on purpose and must be reversed.
- Every case (discard, stage, unstage, external) ends in `apply`, so there is one fix point. Choosing the next file is new.
- Files and lines have two discard dialogs; single, many and Ctrl+A all use the files one. There is no Discard All command and no red button style yet.
- **Contradiction:** style guide and product.md say destructive reviews start on Cancel. Discard becomes the one exception; reset, delete and force push stay on Cancel.

## Open questions

- [ ] After staging a file, select the next Unstaged file (recommended) or follow it into Staged (today)?

## Requirements (owner, 2026-12-04)

### Current behavior

Discarding a file's changes in Local Changes shows a confirmation pop-up with Cancel and Discard. The focused (default) button is Cancel.

### Desired behavior

- The default, focused button in the discard confirmation is Discard, so Enter confirms the discard.
- Cancel stays available; Esc still cancels.
- Discard keeps its destructive styling so it is clear what Enter will do.

### Acceptance criteria

- Discard is focused when the pop-up opens; Enter discards.
- Esc and the Cancel button close the pop-up without discarding.
- Same behavior for single-file, multi-file and discard-all.

### Bug: diff panel keeps showing a removed file

When the last remaining file is removed from Local Changes (discarded, staged out or otherwise gone), the diff panel still shows that file's old changes, which no longer exist.
- When the Local Changes list becomes empty, the diff panel clears to its empty grey state, showing nothing.
- More generally, whenever the selected file leaves the list, the diff panel must update: show the next selected file, or the empty state if nothing is selected.
- Removing the only file clears the diff panel immediately.
- Removing the selected file among several moves selection and the diff updates to match.
- No stale diff after discard, stage, unstage, or an external change that removes the file.
