# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] (owner: measure under daytime load) **P2** **Opening speed.** Target: first rows under 400 ms on the owner's computer, where each Git start costs 150–300 ms. Since 0.75.0 a fresh open starts `git log --stdin` beside the refs read and feeds it the snapshot's exact tips (consistency kept; nested repositories keep the old order), `rev-parse` runs after the refs, and the superproject check runs only when a parent folder is a Git repository. Interleaved A/B on a quiet machine (Git start about 90 ms), medians: first rows Small 245 → 229 ms, Merge-20k 330 → 294 ms; fully loaded Merge-20k 633 → 548 ms; with competing work (`-Load`) first rows improved in every scenario, e.g. two opens at once 469 → 344 ms. Reads keep 2 slots (decided 2026-11-30). Background reads already wait for first rows. Next: re-measure on the owner's computer under normal load; close this row if first rows stay under 400 ms.
- LFS (0.77.0, `lfs_timings`): discarding 100 changed 5 MiB LFS files whose objects must download 62.9 → 7.3 s (one batched download into the store before `checkout-index`, which keeps discard's hook rules); with local objects 9.1 → 5.1 s; checkout and discard ask through Shovel's sign-in prompt when an LFS filter is configured.
- Actions (0.79.0): Git starts before the first command: reset 17 → 8, revert and cherry-pick 16 → 7, interactive rebase 17 → 8, fetch 18 → 6, pull 19 → 6, push 25 → 8, sync with two remotes 21 → 6; after the action one start (0.78.0).
- LFS stash (0.90.0, `Measure-LfsStash.ps1`): 160 small LFS files, Git starts on push 87 → 49 and on apply 53 → 33; frames stayed under 1.3 ms before and after, so the UI thread never blocked. The "not responding" look came from no progress text, clicks queued invisibly, and reads competing with the stash. Ending Shovel from Task Manager mid-stash kills Git (Job Object) and can leave a half-reset worktree.
- [ ] **P2** Drop watcher reads during Shovel's own checkout and reset too, as during a stash; trim the stash's 0.9 s of checks before Git runs.
- [ ] **P2** (owner, later) Compare the LFS stash timing with a pre-0.83.1 build, built from its tag in a throwaway folder and never installed. The owner wants this done later in a planned way, not ad hoc.
- [ ] (owner: real repository) **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).

## Window drag

- [ ] **P1** C01 **Dragging and resizing the window is smooth** (change list 2026-12-09, was task 20 of 2026-12-04). Now about 5 fps on the owner's computer. Known: the drag is Windows' own move loop, position is saved only on close, headless frames take about 7 ms. Suspects in order: swap-chain/GPU wait (AutoVsync, frame latency 2, HighPerformance adapter on a hybrid laptop), other native windows presenting each frame, AccessKit with a UI Automation client, status polling or timers during the move loop. Probe: `SHOVEL_FRAME_LOG` set to a folder, drag, read `shovel-frames-<pid>.log`; headless: `cargo test --locked -p shovel-desktop --features slow-tests frame_time_over -- --nocapture`.
  Check: drag and resize keep up with the cursor on the owner's computer like other apps; root cause written here; a frame-time test guards it.
  Effort: M · Needs: none (one owner drag with the frame log).

## Continuous History

Shipped 0.70.0; jump-ahead reads and whole-hash lanes in 0.73.0. A jump far past the stream reads up to 256 rows ahead (`git log --skip`) when that beats the stream: about 0.5 s instead of 9 s to the end of a 1M-commit repository with a commit-graph file; without one, Git walks everything first, so a jump to the middle gains little.

## Instant tab switching with bounded memory

Shipped 0.70.0 (`tab_memory.rs`: Recent 5 minutes, background budget 64 MiB). Left:

- [ ] (owner: real repositories) **P2** **Tune the tiers** on the owner's real repositories using Activity's "Tab memory" entry; count diff and comparison memory too.
