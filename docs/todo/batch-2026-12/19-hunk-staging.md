# Task 19: Diff: Fork-style hunk and line staging (first iteration)

**Priority:** P1 · **Size:** L · **Depends on:** 12; best after 17 step 2

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `diff_view.rs`, `commit_diff.rs`; core `line_staging.rs` is reused; `diff_view_line_tests`, `commit_line_staging_tests`; product.md.

- The Git side exists and is tested: exact lines stage, unstage and discard, with stale-patch refusal. The work is the diff view.
- A "hunk" here is a run of adjacent changed lines, smaller than Git's `@@` hunk. It must work in side-by-side too.
- Real text selection does not exist in the diff; line selection by dragging does and nearly fits.
- Renames, LFS, binary and type changes cannot be staged by line. They get no hunk buttons, only whole-file actions.
- Hover-only buttons need a keyboard path, so keep the keyboard line commands.

## Open questions

- [ ] Is copying selected text (Ctrl+C) wanted in this iteration? Recommended: yes, but highlight whole lines for staging.
- [ ] In a new file, can selected lines still be staged alone? Recommended: yes by selection; the hunk button takes the whole file.

## Requirements (owner, 2026-12-04)

### Current behavior

Partial staging shows per-line controls and markers on every line. With many changed lines the diff turns into an unreadable mess, and moving between individual lines is not useful.

### Desired behavior (as in Fork)

- Remove the per-line controls. The diff reads like a clean diff again.
- Hunks: changes are grouped into blocks (hunks) of adjacent removed (red) and added (green) lines.
  - Hovering a hunk highlights it.
  - In the hunk's top-right corner, slightly inset from the edge, two buttons appear: Stage and Discard. In the Staged view they are Unstage (and no discard).
  - A brand-new file is one hunk: Stage or Discard applies to the whole file.
- Line selection: the user can select text with the mouse anywhere in the diff, even part of a line. Every line touched by the selection is highlighted, and Stage / Discard then applies to those whole lines, not just the selected characters. The hunk is split accordingly; the rest stays unstaged.
- Discard of a hunk or of lines uses the discard confirmation from task 12.
- Implement on top of git itself (build a patch for the chosen hunk or lines and apply it to the index or working tree); no new external tool.
- Out of scope for now: the extra buttons and modes other apps have. Only hunk and line stage / unstage / discard in this iteration.

### Acceptance criteria

- No per-line clutter; diff is readable with many changes.
- Hovering a hunk highlights it and shows Stage and Discard in its top-right corner.
- Stage / Discard of a hunk affects exactly that hunk.
- Selecting part of one or several lines and pressing Stage stages those whole lines only; same for Discard and Unstage.
- New files stage or discard as a whole.
- After every action the diff and the file lists update instantly (see task 17) and match git diff / git diff --cached.
