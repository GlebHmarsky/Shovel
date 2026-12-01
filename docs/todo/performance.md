# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] **P2** **Opening speed.** Target: first rows under 400 ms on the owner's computer, where each Git start costs 150–300 ms. Since 0.75.0 a fresh open starts `git log --stdin` beside the refs read and feeds it the snapshot's exact tips (consistency kept; nested repositories keep the old order), `rev-parse` runs after the refs, and the superproject check runs only when a parent folder is a Git repository. Interleaved A/B on a quiet machine (Git start about 90 ms), medians: first rows Small 245 → 229 ms, Merge-20k 330 → 294 ms; fully loaded Merge-20k 633 → 548 ms; with competing work (`-Load`) first rows improved in every scenario, e.g. two opens at once 469 → 344 ms. Reads keep 2 slots (decided 2026-11-30). Background reads already wait for first rows. Next: re-measure on the owner's computer under normal load; close this row if first rows stay under 400 ms.
- [ ] **P1** **LFS discard downloads one object at a time.** Measured 2026-12-01 (`cargo test --release -p shovel-core --test lfs_timings -- --ignored --nocapture`, 200 × 5 MiB per branch, file remote): discarding 100 changed files whose objects must be downloaded takes `git restore` 2.1 s but Shovel 50 s, because unstaged discard runs `git checkout-index`, which fetches LFS objects one by one, with no progress. Switch discard to a batched path (e.g. `git restore --worktree --pathspec-from-file`) while keeping its hook and index rules, and report progress.
- [ ] **P2** **Discard overhead with local objects:** 100 LFS files 8.8 s vs `checkout-index` 1.1 s: about 24 extra Git starts, two full `git status` reads of every changed LFS file and four SHA-256 passes. Trim the re-reads.
- [ ] **P2** **Status read deadline:** the Local Changes status read has a 15 s deadline and costs about 1 s per 500 MiB of changed LFS content, so roughly 7 GB of changed LFS files could time out Local Changes and discard's opening check.
- [ ] **P2** **Checkout validation:** a 1 GiB LFS checkout with hydration takes Git 2.6 s, Shovel 5.0 s; the extra ~2.3 s is about 25 Git starts of validation, independent of size.
- [ ] **P2** **Progress gaps:** Pull's merge step has an observer but no `--progress`; the output callback stops after 1 MiB of stderr, so live progress freezes after about 20–30k LFS files. (Checkout now passes `--progress`, 0.76.0.)
- [ ] **P2** **Credentials for LFS during checkout and discard:** they run without Shovel's authentication session (`GIT_TERMINAL_PROMPT=0`), so an HTTPS LFS server works only if a credential helper already has the credentials; otherwise checkout fails with a smudge error instead of asking.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).

## Continuous History

Shipped 0.70.0; jump-ahead reads and whole-hash lanes in 0.73.0. A jump far past the stream reads up to 256 rows ahead (`git log --skip`) when that beats the stream: about 0.5 s instead of 9 s to the end of a 1M-commit repository with a commit-graph file; without one, Git walks everything first, so a jump to the middle gains little.

## Instant tab switching with bounded memory

Shipped 0.70.0 (`tab_memory.rs`: Recent 5 minutes, background budget 64 MiB). Left:

- [ ] **P2** **Tune the tiers** on the owner's real repositories using Activity's "Tab memory" entry; count diff and comparison memory too.
