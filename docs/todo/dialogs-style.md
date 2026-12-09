# Dialogs and style

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C14 **Focus in the button's own colour, no blue ring.** Replace the rounded blue focus rectangle app-wide: a focused button gets a brighter, stronger border in its own hue (danger → vivid red; unfocused a softer red). Focus stays clearly visible for keyboard use. Define the rule once in [../style-guide.md](../style-guide.md).
  Check: screenshots of the discard dialog and a tabbed-through form in Dark, Light and high contrast; contrast tests pass.
  Effort: M · Needs: none.
- [ ] **P1** C15 **Enter continues, Esc cancels.** In every confirm dialog the default button is the action that continues (Cherry-pick focuses "Cherry-pick commit", not Cancel), danger styling kept. Audit cherry-pick, revert, reset, delete branch, rebase and the rest.
  Check: a test walks every confirm dialog and asserts the focused button is the action and Esc cancels.
  Effort: M · Needs: C14.
