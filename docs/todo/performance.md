# Performance

Reference: Fork shows first history rows in about 0.4 s. Measure with `scripts/Measure-Performance.ps1` (optimized build; `-Trace` lists every Git process with its wait and run time) and compare its medians between releases.

- [ ] **P2** **Opening speed.** Optimized build, 2026-11-29: first rows in about 420–470 ms on Small and 480–830 ms on Merge-20k; fully loaded 0.8–1.1 s; cached tab switch and reopen 1–11 ms. Target: first rows under 400 ms. First rows wait for two Git starts in a row (refs, then `log`), and each start costs 150–300 ms on the owner's computer. Starting `log` before the refs snapshot would weaken the consistency check, so it stays. Git processes per open (benchmark medians): first rows 5 → 4 (rev-parse, refs, `log`; the config listing now waits for the `log`), fully loaded 6. Remote names and the Remotes sidebar now come from that one config listing (was `git remote` plus three config reads per load), and Local Changes takes its remote names from its own listing. The sidebar's superproject check now rides on the history read's `rev-parse` (one Git start fewer per first open), and Local Changes opened within 30 s of a watched history read reuses its directories instead of its own `rev-parse` (refs and status still re-read; first status median about 750 → 460–570 ms under load). Decided 2026-11-30 by interleaved A/B (`Measure-Performance.ps1`, `-Load` for competing work; noisy machine): a third read slot cut first rows by 80–250 ms only when other reads compete (second open, status read, staging) and not for a plain open, so reads keep 2 slots; asking for the superproject after the first rows instead of in their `rev-parse` cost one more Git start and slowed contended loads by 170–360 ms, so it was rejected. Remaining ideas: start `log` early with `--stdin` and feed it the snapshot's exact tips (keeps consistency, needs streaming stdin in `process.rs`); delay background reads until first rows show.
- [ ] **P2** Large LFS discard and checkout timings with remote hydration.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).

## Continuous History (owner, 2026-11-30)

Paging is slow and confusing: Shovel makes you wait for a 200-commit page before moving on. Replace it with one continuous, virtualized list like Fork.

- [ ] **P1** **Full scroll height at once.** On open, quickly count all commits in the All Commits scope and reserve count × row height, so the scrollbar can be dragged to the very first commit immediately.
- [ ] **P1** **Stream the whole history** in the background into a compact in-memory index (hash, parents, author, date, subject, refs) and build the graph incrementally as rows arrive. First rows still appear immediately.
- [ ] **P1** **Render only visible rows.** Scrolling past what has been read shows empty rows briefly and prioritizes reading that range, then fills them in. Smooth scrolling, no blocking waits.
- [ ] **P1** **Remove all paging UI and settings:** "Showing 1–200", "more commits are available", Older/Newer/First page controls, the View menu entries and related settings. Home, sidebar "locate in history" and selection work across the whole history.
- [ ] **P1** **Bounded memory** for very large repositories (compact row format; test with the 100k and 1M-commit fixtures). The startup history cache keeps working with the new model.

## Instant tab switching with bounded memory (owner, 2026-11-30)

Goal: any repository tab opened today shows its history immediately on click, while background tabs use as little memory as possible. The owner usually works in one repository and switches occasionally.

- [ ] **P1** **Tiered tab memory** (timings tunable):
  - **Active tab:** everything in memory (full history index, graph, diffs, Local Changes).
  - **Recently used** (switched away less than 5–10 minutes ago): keep the compact history index, graph layout, selection and scroll position; free diffs, file contents, avatars and render caches. Switching back is instant.
  - **Idle** (not viewed for 5–10 minutes or more): keep only a small snapshot (first screen of rows, selection, scroll position) so the tab still opens instantly; reload the rest in the background after switching. Watchers keep marking it stale.
- [ ] **P1** **Startup warm-up to Idle only.** Keep preparing restored tabs one at a time after launch, but only to the Idle level (first screen), not full history.
- [ ] **P1** **Memory budget** across background tabs; when exceeded, drop the least recently used tab to Idle first. Accepted work and running operations keep their tab's data.
- [ ] **P2** **Memory per tab** in a diagnostics view (or log) to tune the tiers and budget.
