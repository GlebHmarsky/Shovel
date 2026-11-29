# Performance

Reference: Fork shows first history rows in about 0.4 s.

- [ ] **P1** **Opening speed.** The median cold time to the first history layout is 835 ms on the small fixture and 1,425 ms on the merge-heavy fixture. Target: under 400 ms on small repositories. Profile which Git reads block the first page and defer the rest.
- [ ] **P1** Write a repeatable `scripts/Measure-Performance.ps1`. It should build disposable small, merge-heavy and 100k-commit fixtures and report cold/warm first rows, tab switch, refresh, stage/unstage and memory. Then compare future releases with it, not with C#.
- [ ] **P1** History → Commit: expanding a file's inline diff takes about 2 s, worst for newly added files. Target under 150 ms for typical files. Check whether the read is queued or cold, whether the whole commit is re-diffed for one file, how new files are read and whether long diffs render unbounded. Likely fix: prefetch per-file diffs off the UI thread on selection (bounded, cancelled on change), cache per commit and path, virtualize long diffs, show the expander at once without a layout jump. Add a timing test on a disposable fixture (a new 2,000-line file and a modified file).
- [ ] **P2** Large LFS discard and checkout timings with remote hydration.
- [ ] **P2** Test on the owner's real asset repository (read-only, with the owner's agreement).
