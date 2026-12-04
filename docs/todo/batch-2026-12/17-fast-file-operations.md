# Task 17: Performance: file operations must feel instant (target: as fast as Fork)

**Priority:** P1; step 1 report · **Size:** L · **Depends on:** step 2: report approval

## Step 1 result (0.81.0, measured on a loaded machine; rerun `scripts/Measure-FileOperations.ps1` on a quiet one)

- Click to moved row, stage / unstage / discard: normal 0.79 / 0.96 / 1.82 s (6 / 7 / 13 Git starts); LFS 1.62 / 1.51 / 3.43 s (6 / 9 / 17). Idle after 1.5–4.6 s. One Git start costs 120–250 ms here.
- One batched Git command per action, then a re-read of the paths, then always one full scan. LFS staging uses one `filter-process`.
- External changes show in 0.74 s (normal) and 1.4 s (LFS): the 80 ms debounce is negligible, the full scan is the cost.
- Stat-dirty LFS files are hashed again on every scan (1.5 s against 0.64 s once Git refreshes the index). With the LFS filter configured globally, every scan runs `check-attr` even without `.gitattributes`.
- Step 2 order: optimistic display layer; fewer helper processes around discard (12–16) and stage/unstage; cheaper full scans for working-tree-only changes; cache clean LFS hashes. untrackedCache and fsmonitor are not needed (`git status` is 127 ms on 5,000 files).

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** Step 1: test and script code only, or env-flagged spans. Step 2: `commit_queue.rs`, `commit.rs`, `commit_file_menu.rs`, `repository_watch.rs`, core `working.rs`, `files.rs`, `lfs.rs`.

- Not optimistic today. Staging a plain modified file takes about 6 Git starts before its row moves; a new, deleted or renamed file waits for a full status.
- At the 150 to 300 ms per Git start recorded for the owner's computer, that alone would explain 1 to 2 s. This is inferred, not measured.
- Batching already exists (one Git process for many files) and the LFS filter process is used for staging. Strongest LFS suspect: changed LFS candidates are hashed again in every full scan.
- A full status also follows every operation. External changes: 80 ms debounce (already shorter than the 100 to 200 ms suggested), then a full read.
- The optimistic list must be a display layer only; the real state used for the next action stays verified.
- Task 20's probe and this measurement can share one environment-flagged timing log.

## Open questions

- [ ] May Shovel turn on Git's untracked cache and fsmonitor? Both change a repository's config or start a daemon. Recommended: no until the measurements show a need.
- [ ] Which LFS repository may be measured? Recommended: a generated disposable one first, then yours read-only.

## Requirements (owner, 2026-12-04)

### Problem

Stage, unstage and discard in Shovel take around 1–2 seconds before the UI reacts, especially in repos with LFS files. In Fork the same operations look instant. Observations from a side-by-side test:
- Staging in Shovel: Fork shows the change almost immediately; Shovel itself is slow to update.
- Staging in Fork: Fork's UI moves the file instantly, with no spinner, while the real work seems to finish in the background; Shovel picks the change up 1–2 seconds later.
- So Fork most likely updates its UI optimistically and runs git in the background, while Shovel waits for git and then a full refresh before showing anything.
Shovel is written in Rust for speed; slow file operations defeat the point.

### Goal

Stage, unstage and discard feel instant (UI reacts in under 100 ms), and external changes (from Fork, the terminal, an editor) show up in under 300 ms, without ever lying about the final state.

### Step 1: measure first (report before changing anything)

- Add timing logs around each phase of stage, unstage and discard: UI event, git call(s), status refresh, list re-render.
- Measure on a normal repo and an LFS-heavy repo; record numbers in this doc.
- Check how git is called: one process per file or one batched call; whether a full git status runs after every operation; whether LFS clean filters run on every stage (they hash the whole file).
- Check how external changes are detected: file watcher, debounce delay, polling interval.

### Step 2: likely fixes, in order of expected impact

- Optimistic UI: move the file between Unstaged and Staged (or remove it on discard) the moment the user acts, run git in the background, then reconcile with the real result. On failure, put the file back and show the error. No spinner for these quick operations.
- Targeted refresh: after an operation, refresh only the affected paths instead of rescanning the whole working tree.
- Batching: stage or discard many files with one git call, not one per file.
- Faster status: enable git's untracked cache and file-system monitor (core.untrackedCache, core.fsmonitor) where supported; avoid re-hashing unchanged files.
- LFS: make sure git's long-running LFS filter process is used rather than one filter launch per file.
- External changes: watch .git/index and the working tree with a short debounce (about 100–200 ms) and refresh incrementally.
- In-process git: consider an in-process git library for read-heavy operations (status, diff) while keeping the git CLI where LFS filters must run.

### Rules

- Optimistic UI is fine; faking git itself is not. The repository state on disk must always end up exactly what the user asked for, and the UI must always converge to the real state.
- Discard is destructive: the UI may hide the file instantly, but the real discard must not be skipped or delayed in a way that could lose or resurrect changes. If it fails, show it.

### Acceptance criteria

- Baseline and after-fix timings recorded for normal and LFS repos.
- Stage, unstage and discard react visually in under 100 ms.
- Changes made in another tool appear in Shovel in under 300 ms.
- Failed operations roll the UI back and show an error.
- No mismatch between Shovel's lists and git status after any sequence of fast clicks.
