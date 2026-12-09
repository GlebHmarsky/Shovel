# Dialogs and style

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C15 **Enter continues, Esc cancels.** In every confirm dialog the default button is the action that continues (Cherry-pick focuses "Cherry-pick commit", not Cancel), danger styling kept. Audit cherry-pick, revert, reset, delete branch, rebase and the rest.
  Check: a test walks every confirm dialog and asserts the focused button is the action and Esc cancels.
  Effort: M · Needs: C14 (shipped 0.91.4).

Shipped: C14 (0.91.4). Reading taken: "all buttons" means anything drawn as a button; text fields, tabs, swatches and list rows keep their blue focus outline. In Light the focused border is a deeper shade of the fill, in Dark a brighter one.
