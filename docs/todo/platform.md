# Platform and accessibility

- [ ] **P2** Windows high contrast, mixed-DPI monitors (move a window between 100% and 150% screens) and screen-reader names (AccessKit) in the main window and dialogs.
- [ ] **P2** Windows 10 22H2 compatibility check (the testers may use it).
- [x] **P2** Keyboard-only path through every dialog listed in [../style-guide.md](../style-guide.md), Commit window included (checked with the `dialog_keyboard_tests` helpers).
- [ ] **P2** Owner focus after a modal closes: `modal_focus` restores it in the first frame after, while egui still applies the closed modal's layer, so the widget drops it (seen on the Commit file list after Discard > Cancel). Done when Delete works again without a click.
