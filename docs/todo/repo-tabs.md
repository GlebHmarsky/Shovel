# Repository tabs

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C10 **Background tabs show their work.** A user-started command in a tab you are not viewing shows a spinner on that tab; when it ends, the repository refreshes in the background and the tab shows the new counts, status and a success or error badge. Every standalone pull, push and fetch shows trackable progress in the current tab and on background tabs.
  Check: push in repo B, switch to A: B's tab spins, then updates without being opened; scene test and screenshot.
  Effort: L · Needs: C09 (shipped 0.91.4).

Shipped: C08 (0.91.3), C09 (0.91.4), C11 (0.91.5). C09 reading: every user transfer (Fetch, Pull, Push, Sync, force push, Commit and Push, tag push, remote deletions) greys and refuses the others; LFS, submodule update and clone do not; automatic fetch never greys.
C11 reading: every tab keeps its last known rows (not only dotted ones), up to 1 MiB per tab; marked background tabs now list rows every 15 s instead of a yes/no check. Flash L3 is fixed for tabs scanned before.
