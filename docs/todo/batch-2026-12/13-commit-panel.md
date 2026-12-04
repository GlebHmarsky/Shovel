# Task 13: Commit panel: Fork-style message box and a left-column layout

**Priority:** P1 · **Size:** L · **Depends on:** 16

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `commit_window.rs`, `commit_message.rs`, `commit_file_list.rs`; `commit_queue_view_tests` (large rewrite), accessibility and screenshot tests; product.md.

- One shared function draws both Local Changes and the Commit window, so one change covers both.
- Already there: column width splitter and persistence, Enter to description, grow and shrink, subject + blank line + body.
- Missing: joined box, placeholders, one-line start (3 rows today), about 10-line cap (half the area today), right-aligned button, Backspace and paste rules.
- Must keep in the narrow column: Amend, Commit and Push with its target, Continue, the draft error row.

## Open questions

- [ ] Where does the Git hook output panel go? Recommended: under the diff.

## Requirements (owner, 2026-12-04)

This is the final design for everyone: it replaces the current panel, with no setting to switch back.

### Commit message box

- Subject and description look like one combined input: the description field sits directly under the subject, flush against it, separated only by a thin horizontal divider.
- Labels move inside the fields as placeholders: the subject shows a short placeholder (e.g. "Commit subject"), the description shows just "Description". No separate labels above the fields.
- Placeholders disappear as soon as the user types.
- Description starts at one line, the same height as the subject (it is currently two lines and looks odd). It grows one line at a time as the user adds lines, and the whole message block grows with it, taking space from the Unstaged/Staged lists above. Past a maximum height (about 10 lines) the description scrolls instead of growing. When text is deleted, it shrinks back.
- Enter in the subject does not add a new line: it moves the caret to the description. In the final commit message this is the standard subject, blank line, body format, so one Enter acts like Enter Enter. (If the autocomplete popup from task 14 is open, Enter accepts the suggestion instead.)
- Backspace at the very start of the description moves the caret back to the end of the subject.
- Pasting multi-line text into the subject puts the first line in the subject and the rest in the description.

### Layout

- The commit block no longer spans the full width of the window.
- Left column, top to bottom: Unstaged, Staged, commit message box (with the Commit button).
- Right side: the diff panel, using the full height.
- The left column width is resizable with a splitter and remembered between sessions.

### Spacing and Commit button

- The Commit button moves to the right edge of the commit block.
- The commit message block currently feels cramped against its borders: add more inner padding around it and a bit more space between the fields and the button, so it breathes.

### Acceptance criteria

- Subject and description render as one joined box with a divider, placeholders inside, no external labels.
- Unstaged, Staged and the message box are stacked in the left column; the diff takes the right side at full height.
- Column width is adjustable and persists across restarts.
- Works at small window sizes without overlapping or clipped controls.
- Screenshot sent to the user before shipping.
- Commit button is right-aligned; the message block has visibly more padding and nothing touches its borders.
- Empty description is one line high, equal to the subject; it auto-grows per line up to a cap, then scrolls, and shrinks back when lines are removed.
- Enter in the subject jumps to the description; the commit is saved as subject, blank line, description.
