# Task 8: Icons in menus, starting with the top menu bar

**Priority:** P2 · **Size:** M · **Depends on:** 7, 1+4

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `toolbar.rs`, `repository_menu.rs`, `remotes.rs`, `context_menu.rs`, `workspace_style.rs` (`network_arrow`).

- No icon column exists. File, View, Window and Help use raw buttons; Repository uses `context_menu`. The column must be opt-in so context menus do not change yet.
- Fetch, Pull, Push and Sync icons are Shovel's own shapes, so they need a menu-size version to stay identical to the toolbar.
- Candidates exist for most items (folder, gear, stack, terminal, undo arrow and others); the rest stay empty.

## Open questions

- [ ] Do submenus and the recent-repositories list get the icon column too? Recommended: yes, empty where nothing fits.

## Requirements (owner, 2026-12-04)

Goal: improve readability by giving most menu items and action buttons their own icon, the way Git Extensions does (fetch/pull/push arrows, undo-commit back arrow, stashes, rebase, merge, create/delete branch with plus/minus, tags, and so on). Start with the top menu bar.

### Desired behavior

- Dropdown menus from the top menu bar (File, View, Repository, etc.) get an icon column to the left of the item labels, so the menu reads as two columns: icon, then label.
- Items with a fitting icon show it; items without one leave the icon slot empty so all labels stay aligned.
- Add an icon only where a clear, recognizable one exists. If it is hard to find a good fit, leave the slot empty rather than use a vague icon.
- Reuse the same icons as the toolbar for the same actions (Fetch, Pull, Push, Branch, etc.), from the app's existing icon set, so an action looks the same everywhere.
- Later phases (not this task): the same treatment for context menus, dropdowns from task 4, and other action buttons.

### Acceptance criteria

- Every top-menu dropdown has an aligned icon column; labels line up whether or not an item has an icon.
- Actions that also appear in the toolbar use the identical icon.
- Icons match in size and stroke weight and look right in light and dark themes.
- Send the user a screenshot of each menu before shipping.
