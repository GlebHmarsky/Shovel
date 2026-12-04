# Task 24: History: context menu on a commit with both local and remote branch

**Priority:** P1 · **Size:** M · **Depends on:** your answer

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `history_menu.rs`, `history_panel.rs`; `workspace_history_actions_tests`.

- **The premise differs from the code:** a commit with local `master` already gets a `master` submenu (Pull, Push, Rename, Copy name), also when it is checked out. Remote branches get no submenu at all.
- What can look like the complaint: `master` elsewhere than `origin/master`; Merge and Rebase greyed out on the checked-out commit; no Switch or Delete in that submenu.

## Open questions

- [ ] Which actions did you miss, on which commit (is `master` on the same commit)? A screenshot of the menu is enough.
- [ ] Should a commit with only `origin/master` also show the current branch's Pull, Push and Sync? Recommended: yes.

## Requirements (owner, 2026-12-04)

- Right-clicking a commit that carries origin/master (and the local master, or the current branch) must also show the actions for the local/current branch, not only the remote ones, even if the user is already on that branch.
- Right-click on a commit with origin/master and master shows actions for both.
