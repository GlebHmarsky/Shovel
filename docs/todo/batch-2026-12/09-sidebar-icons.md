# Task 9: Left sidebar: icons per section

**Priority:** P2 · **Size:** M · **Depends on:** 7

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `workspace_style.rs` (kind to glyph), `sidebar_panel.rs`, `management.rs`; `workspace_sidebar_tests`.

- Section headers have no icons today, only their rows do. Grouping by remote already exists; nothing to change there.
- Cloud, anchor, boat, `tree` and `tree-structure` are in the bundled font. **A submarine and a tree-plus-branch glyph are not**, and the style guide forbids hand-drawn icons.

## Open questions

- [ ] Allow custom Submarine and Worktree icons as an exception (recommended, drawn as one flat shape), or use stock `anchor` and `tree-structure`?
- [ ] Icons on section headers as well as rows? Recommended: both.

## Requirements (owner, 2026-12-04)

Each sidebar section (Branches, Remotes, Tags, Stashes, Submodules, Worktrees) and its items get a fitting icon. Every new icon replaces the old one everywhere it makes sense (sidebar, menus, dialogs, toolbar).

| Section | Icon | Change |
| --- | --- | --- |
| Branches | New branch icon from task 7 | Replace the current one |
| Remotes | Cloud | Replace the branch icon currently used |
| Tags | Current tag icon | Keep as is |
| Stashes | Current stash icon | Keep as is |
| Submodules | Submarine (as in Git Extensions) | Replace the branch icon currently used |
| Worktrees | A tree combined with a branch, so it reads as "working tree" | Replace the current one |

### Remotes list

- Keep grouping remote branches by remote, as Fork and Git Extensions do: a node per remote (origin, upstream) with its branches (master, develop) inside. (An earlier request to show a flat list was withdrawn.)

### Acceptance criteria

- Every sidebar section and its items use the icon from the table.
- Submodules and Remotes no longer use the branch icon anywhere in the app.
- Remote branches stay grouped under their remote (origin › master).
- New icons match the existing set in size and stroke weight, in light and dark themes.
- Send the user a screenshot of the sidebar before shipping.
