# Performance

Reference: Fork shows first history rows in about 0.4 s.

- [ ] **P1** **Opening speed.** The median cold time to the first history layout is 835 ms on the small fixture and 1,425 ms on the merge-heavy fixture. Target: under 400 ms on small repositories. Profile which Git reads block the first page and defer the rest. Each Git start costs about 150–300 ms on the owner's computer (measured 2026-11-29, `git version` alone), so count processes first; Commit details now batches and prefetches its reads.
- [ ] **P1** Write a repeatable `scripts/Measure-Performance.ps1`. It should build disposable small, merge-heavy and 100k-commit fixtures and report cold/warm first rows, tab switch, refresh, stage/unstage and memory. Then compare future releases with it, not with C#.
- [ ] **P2** Large LFS discard and checkout timings with remote hydration.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).
