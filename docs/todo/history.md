# History

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C03 **Readable commit details pane, laid out as in Fork.** Header tabs Commit / Changes / File Tree. AUTHOR block: large coloured initial avatar, bold name, email with a chevron, full date with timezone. Small grey uppercase labels (SHA, PARENTS) in a left column. Subject large and bold, description in monospace, dividers between parts, changed files at normal size. Bigger base font and spacing.
  COMMITTER block beside AUTHOR (same row) when committer name, email or date differs; Author alone only when all three match. Parents as 7-char accent links that jump to the commit; hover shows a card with hash, subject, author, date.
  Check: screenshots (Dark, Light, 100% and 150%) of a plain commit, a rebased commit and a merge; parent click selects the parent in History; keyboard and screen-reader names work.
  Effort: L · Needs: none.
