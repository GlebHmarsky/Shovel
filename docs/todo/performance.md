# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] (owner: measure under daytime load) **P2** **Opening speed.** Target: first rows under 400 ms on the owner's computer, where each Git start costs 150–300 ms. Since 0.75.0 a fresh open starts `git log --stdin` beside the refs read and feeds it the snapshot's exact tips (consistency kept; nested repositories keep the old order), `rev-parse` runs after the refs, and the superproject check runs only when a parent folder is a Git repository. Interleaved A/B on a quiet machine (Git start about 90 ms), medians: first rows Small 245 → 229 ms, Merge-20k 330 → 294 ms; fully loaded Merge-20k 633 → 548 ms; with competing work (`-Load`) first rows improved in every scenario, e.g. two opens at once 469 → 344 ms. Reads keep 2 slots (decided 2026-11-30). Background reads already wait for first rows. Next: re-measure on the owner's computer under normal load; close this row if first rows stay under 400 ms.
- LFS (0.77.0, `lfs_timings`): discarding 100 changed 5 MiB LFS files whose objects must download 62.9 → 7.3 s (one batched download into the store before `checkout-index`, which keeps discard's hook rules); with local objects 9.1 → 5.1 s; checkout and discard ask through Shovel's sign-in prompt when an LFS filter is configured.
- Actions (0.79.0): Git starts before the first command: reset 17 → 8, revert and cherry-pick 16 → 7, interactive rebase 17 → 8, fetch 18 → 6, pull 19 → 6, push 25 → 8, sync with two remotes 21 → 6; after the action one start (0.78.0).
- LFS stash (0.90.0, `Measure-LfsStash.ps1`): 160 small LFS files, Git starts on push 87 → 49 and on apply 53 → 33; frames stayed under 1.3 ms before and after, so the UI thread never blocked. The "not responding" look came from no progress text, clicks queued invisibly, and reads competing with the stash. Ending Shovel from Task Manager mid-stash kills Git (Job Object) and can leave a half-reset worktree.
- [ ] **P2** Drop watcher reads during Shovel's own checkout and reset too, as during a stash; trim the stash's 0.9 s of checks before Git runs.
- [ ] **P2** (owner, later) Compare the LFS stash timing with a pre-0.83.1 build, built from its tag in a throwaway folder and never installed. The owner wants this done later in a planned way, not ad hoc.
- [ ] (owner: real repository) **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).

## Frame costs

Measured with the slow-tier frame-time tests (release, `--features slow-tests -- --nocapture`), ui median/p95. Git starts per action: the ignored `measure_git_starts_per_action` and `measure_git_starts_to_stage_and_commit` tests.

- [x] (0.96.3) Per-row allocations: author picture lookup, ref chips laid out twice, sidebar section paths normalised per section, Local Changes selection lookups, diff palette and labels, avatar font family and initials. 22,210 commits 1.5/1.7 → 1.4/1.6 ms; 20k-line diff 0.08–0.10 → 0.06–0.09 ms; refs and the 10,000-file commit unchanged (1.1, 0.5 ms).
- Git starts (0.96.3, local fixture): open repository 14, select commit 4, fetch 8; open Local Changes 10, select and stage one file 14, commit 13.
- [ ] **P2** Toolbar: about 0.38 ms of every workspace frame (profiled, 22k-commit fixture), the largest single part. Find what it rebuilds each frame; done when under 0.1 ms.
- [ ] **P2** Sidebar: 0.75 ms over the 22k-commit fixture (100 branches, Branches open), 0.3 ms over 5,000 refs. Done when under 0.2 ms.
- [ ] **P3** History rows: about 11 µs each (30 rows, 0.33 ms): avatar 2.4 µs (picture session clone and lock, `ctx.fonts` per avatar), hash, author and subject layouts. Cache per-row galleys by commit and width.
- [ ] **P3** Staging one file starts 14 Git processes (row click, stage, follow-up reads); look for reads that repeat.

## Continuous History

Shipped 0.70.0; jump-ahead reads and whole-hash lanes in 0.73.0. A jump far past the stream reads up to 256 rows ahead (`git log --skip`) when that beats the stream: about 0.5 s instead of 9 s to the end of a 1M-commit repository with a commit-graph file; without one, Git walks everything first, so a jump to the middle gains little.

## Instant tab switching with bounded memory

Shipped 0.70.0 (`tab_memory.rs`: Recent 5 minutes, background budget 64 MiB). Left:

- [ ] (owner: real repositories) **P2** **Tune the tiers** on the owner's real repositories using Activity's "Tab memory" entry; count diff and comparison memory too.
