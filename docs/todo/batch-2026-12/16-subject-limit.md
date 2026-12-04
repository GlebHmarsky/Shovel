# Task 16: Commit subject: soft 50-character limit, never a hard block (bug)

**Priority:** P1 bug · **Size:** S · **Depends on:** none

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `commit_message.rs` (`char_limit(72)`), `strings.json`; `commit_queue_view_tests`; product.md.

- The only hard 72 block is one `char_limit`. Commit is never disabled by subject length. No other 72 or 50 message limit was found.
- The 72-column guide already exists but is drawn in both fields; keep it only in the description.
- Separate safety caps remain: 64 KiB per message (UI and core) and 16,384 / 65,536 characters in drafts.
- Today the counter sits above the field and counts from 72. Move it inside the field; its place left of the recent-messages button arrives with task 15.

## Open questions

- [ ] Keep the 64 KiB safety cap (recommended)? It is far above any real message.

## Requirements (owner, 2026-12-04)

### Current behavior (bug)

The subject field hard-stops typing at 72 characters. This blocks the user and the whole team from writing a longer subject when they want to. The limit was also supposed to be 50, not 72.

### Desired behavior

- No hard limit anywhere: the user can always type and commit a subject and description of any length.
- Subject (as in Fork): a counter in the subject field shows the characters left out of 50. It is hidden while the subject is empty and appears once the user starts typing. Up to 50 it is subtle: muted grey, low contrast (not white), a quiet hint rather than a rule.
  - Over 50: the counter turns a clearly visible yellow-orange and shows a negative number (e.g. -3).
  - Over 72 (50 + 22): the counter turns red, still negative.
  - Informational only; typing and committing are never blocked.
- Description: no counter. Draw a thin vertical guide line inside the description box at the 72-character column (the standard Git body wrap width), like the line-length ruler in code editors. Text past the line is allowed; the line just shows where lines get hard to read. Measure the column using the field's font (character width of the editor font; if the font is proportional, use the average character width).
- Subject line layout, left to right: placeholder / typed text, then empty space, then at the right edge inside the field: the character counter, followed by the recent-messages button from task 15. The counter sits immediately left of that button, on the same line, and typed text never runs under either of them.

### Acceptance criteria

- A subject longer than 72 characters can be typed and committed.
- Subject counter: normal up to 50, yellow negative from 51, red negative from 73.
- Commit is never disabled because of subject length.
- Search the code for any other hard 72 (or 50) limit on commit messages and remove it.
- Description shows a vertical guide line at 72 characters and no counter; long text is still allowed.
- Counter is hidden on an empty subject, muted grey while within 50, and fully visible (yellow-orange, then red) once over.
- Counter is inside the subject field on the right, directly before the recent-messages button.
