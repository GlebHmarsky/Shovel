# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] **P2** **Opening speed.** Optimized build, 2026-11-29: first rows in about 420–470 ms on Small and 480–830 ms on Merge-20k; fully loaded 0.8–1.1 s; cached tab switch and reopen 1–11 ms. Target: first rows under 400 ms. First rows wait for two Git starts in a row (refs, then `log`), and each start costs 150–300 ms on the owner's computer. Starting `log` before the refs snapshot would weaken the consistency check, so it stays. Git processes per open (benchmark medians): first rows 5 → 4 (rev-parse, refs, `log`; the config listing now waits for the `log`), fully loaded 6. Remote names and the Remotes sidebar now come from that one config listing (was `git remote` plus three config reads per load), and Local Changes takes its remote names from its own listing. The sidebar's superproject check now rides on the history read's `rev-parse` (one Git start fewer per first open), and Local Changes opened within 30 s of a watched history read reuses its directories instead of its own `rev-parse` (refs and status still re-read; first status median about 750 → 460–570 ms under load). Decided 2026-11-30 by interleaved A/B (`Measure-Performance.ps1`, `-Load` for competing work; noisy machine): a third read slot cut first rows by 80–250 ms only when other reads compete (second open, status read, staging) and not for a plain open, so reads keep 2 slots; asking for the superproject after the first rows instead of in their `rev-parse` cost one more Git start and slowed contended loads by 170–360 ms, so it was rejected. Since 0.70.0 a listing still streaming 300 ms after its first rows adds one `rev-list --count` start for the scrollbar height. Remaining ideas: start `log` early with `--stdin` and feed it the snapshot's exact tips (keeps consistency, needs streaming stdin in `process.rs`); delay background reads until first rows show.
- [ ] **P2** Large LFS discard and checkout timings with remote hydration.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).

## Continuous History

Shipped 0.70.0. Left:

- [ ] **P2** **Jump-ahead reads.** Rows fill in Git's order only; dragging far down shows placeholders until the stream gets there. Read the range on screen first (graph lanes need the rows before it, so this needs a lane checkpoint or a second, graph-less read).
- [ ] **P2** **Full hashes in the graph.** Lanes and the duplicate check compare 8-byte hash prefixes (a clash is about 1 in 10⁸ for a million commits); compare full hashes on a prefix match.

## Instant tab switching with bounded memory

Shipped 0.70.0 (`tab_memory.rs`: Recent 5 minutes, background budget 64 MiB). Left:

- [ ] **P2** **Idle snapshot at the tab's own position.** An Idle tab left deep in history shows its first 200 rows until the reload reaches the old position, then jumps back to it.
- [ ] **P2** **Tune the tiers** on the owner's real repositories using Activity's "Tab memory" entry; count diff and comparison memory too.
