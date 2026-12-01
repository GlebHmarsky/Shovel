# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] **P2** **Opening speed.** Target: first rows under 400 ms on the owner's computer, where each Git start costs 150–300 ms. Since 0.75.0 a fresh open starts `git log --stdin` beside the refs read and feeds it the snapshot's exact tips (consistency kept; nested repositories keep the old order), `rev-parse` runs after the refs, and the superproject check runs only when a parent folder is a Git repository. Interleaved A/B on a quiet machine (Git start about 90 ms), medians: first rows Small 245 → 229 ms, Merge-20k 330 → 294 ms; fully loaded Merge-20k 633 → 548 ms; with competing work (`-Load`) first rows improved in every scenario, e.g. two opens at once 469 → 344 ms. Reads keep 2 slots (decided 2026-11-30). Background reads already wait for first rows. Next: re-measure on the owner's computer under normal load; close this row if first rows stay under 400 ms.
- LFS (0.77.0, `lfs_timings`): discarding 100 changed 5 MiB LFS files whose objects must download 62.9 → 7.3 s (one batched download into the store before `checkout-index`, which keeps discard's hook rules); with local objects 9.1 → 5.1 s; checkout and discard ask through Shovel's sign-in prompt when an LFS filter is configured.
- [ ] **P2** **Steps before each action:** actions now finish with one Git start (0.78.0; was four: the snapshot's directories and remotes are reused when only safe commands ran, and unmerged entries come from the index file). The larger cost is now before the action: `history_actions::execute_history` and `rebase_plan` call `validate_local` twice (two config-stamp reads plus a full `inspect` each), and `prepare_network` runs three Git starts per remote.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).

## Continuous History

Shipped 0.70.0; jump-ahead reads and whole-hash lanes in 0.73.0. A jump far past the stream reads up to 256 rows ahead (`git log --skip`) when that beats the stream: about 0.5 s instead of 9 s to the end of a 1M-commit repository with a commit-graph file; without one, Git walks everything first, so a jump to the middle gains little.

## Instant tab switching with bounded memory

Shipped 0.70.0 (`tab_memory.rs`: Recent 5 minutes, background budget 64 MiB). Left:

- [ ] **P2** **Tune the tiers** on the owner's real repositories using Activity's "Tab memory" entry; count diff and comparison memory too.
