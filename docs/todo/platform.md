# Platform and accessibility

- [ ] **P2** Windows high contrast, mixed-DPI monitors (move a window between 100% and 150% screens) and screen-reader names (AccessKit) in the main window and dialogs.
- [ ] **P2** Windows 10 22H2 compatibility check (the testers may use it).
- [x] **P2** Keyboard-only path through every dialog listed in [../style-guide.md](../style-guide.md), outside the Commit window (checked by `dialog_keyboard_tests`).
- [ ] **P2** Commit window dialogs (`commit.rs`, `commit_file_menu.rs`): move from `dialog_actions` to `dialog_footer` so Tab follows the visual button order, add `dialog_initial_focus` (Cancel for discards), then delete `dialog_actions`. Done when a `dialog_keyboard_tests` check passes for each.
