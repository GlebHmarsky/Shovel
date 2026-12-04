# Task 15: Commit message: recent messages button (as in Fork)

**Priority:** P1 · **Size:** M · **Depends on:** 13, 16

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `commit_message.rs`, `commit_queue.rs`, core `drafts.rs` and a worker log read; `workspace_style.rs` for the icon; `toolbar.rs` (corner menu).

- No recent-messages feature exists. Committed messages can come from `git log` without storing anything; messages typed but not committed need a new small store.
- **The icon (three full lines and a half line) is not in Phosphor.** Closest stock: `text-align-left` or `text-align-justify`.
- There are almost no options icons to replace: only the top-right list icon, which toggles Activity. No dots icon exists. Split-button chevrons are not options icons.
- Undo: subject and description have separate undo, so one Ctrl+Z for both needs extra work.

## Open questions

- [ ] Draw the exact icon as a custom exception (recommended) or use a stock one?
- [ ] Does the Activity button change to this icon? It opens a log, not options, so I recommend no.
- [ ] Which uncommitted messages are kept: failed commits and text you replaced or cleared (recommended, newest 20 per repository)?

## Requirements (owner, 2026-12-04)

- At the right edge of the commit subject field, add a small button. Icon: three full-width horizontal lines plus a fourth, half-width line at the bottom, suggesting more items can appear.
- Clicking it opens a dropdown with recent commit messages, newest first (around 20, per repository, showing the subject line).
- Choosing a message fills the subject and description; if the box already has text, it is replaced (the user can undo with Ctrl+Z).
- The list also includes messages typed but not committed (e.g. after a failed commit), so they are not lost.
- This becomes the app's single "options / more" icon: replace every existing options or context-menu icon with it, everywhere in the app, so one icon means the same thing in all places.
- Button sits inside the subject field on the right and does not overlap typed text.
- Dropdown shows recent messages for the current repo; choosing one fills both fields.
- Keyboard: the dropdown supports Up/Down, Enter and Esc.
