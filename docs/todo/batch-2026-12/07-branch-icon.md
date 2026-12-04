# Task 7: Replace the branch icon

**Priority:** P1 · **Size:** S · **Depends on:** none

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `workspace_style.rs` (`BRANCH_GLYPH`, removes mirroring), `header_status.rs`.

- One source already (`BRANCH_GLYPH`, Phosphor `git-merge` mirrored). Because it is also the fallback, Remotes, Submodules and Worktrees show it.
- Available in the bundled font: `git-branch`, `git-fork`, `git-merge`. Plain `git-branch` was passed over on 2026-12-01 for its right-angle turns.
- Before and after pictures: the app's offscreen screenshots.

## Open questions

- [ ] Pick from a picture of the three candidates (I can render it without changing the app).

## Requirements (owner, 2026-12-04)

The current branch icon looks bad and needs a cleaner one.
- Pick a clear, conventional branch glyph (forking line with nodes) from the icon set already used in the app, so its stroke weight and size match the other toolbar icons.
- The app uses one shared branch icon everywhere (toolbar Branch button, branch lists, sidebar); replace it at the source so every place updates.
- New icon matches the style of the neighbouring icons in light and dark themes.
- Show the user a before/after screenshot before shipping.
