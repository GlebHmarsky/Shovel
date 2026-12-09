# Git LFS

Change list of 2026-12-09, "Minor update" section ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Ships as a minor release after every patch batch. Lock/unlock stays in [backlog.md](backlog.md).

- [ ] **P2** C17 **LFS Prune.** 1) "LFS Prune" in the repository's LFS menu, through the repository's queue (never beside pull, checkout or other LFS work), with real progress and the space freed. 2) For LFS repositories, a rare cheap background check (about daily, or on open after a long gap): directory size and `git lfs prune --dry-run`, no per-file reads or hashing. 3) When reclaimable > 30% of retained size, a small non-blocking toolbar bar beside the repository-name block, right of any update notice: "⚠ LFS 130 GB (~100 GB needed)" plus "Prune"; a short tooltip may point to Repository › LFS › Prune. Option "Always show LFS status" (default off) keeps the bar with stats below the threshold. Never prunes automatically.
  Check: tests on a disposable LFS repository: dry-run numbers within a few percent of the real result; bar shows only past 30% unless the option is on; prune refused while a pull runs; screenshots with and without the update notice.
  Effort: XL · Needs: C02, C10 (queue and progress on background tabs).
