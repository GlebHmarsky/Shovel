# Diff

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C16 **Solid change blocks and single-line staging.** Consecutive changed lines form one block: full-width background, no gaps or borders, red flowing straight into green inside a hunk. Hunks stay the stageable units. Selecting one line stages just that whole line.
  Check: before/after screenshots; tests stage and unstage one added and one removed line and compare the index with Git's.
  Effort: L · Needs: none.
