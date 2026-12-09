# Repository tabs

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C10 **Background tabs show their work.** A user-started command in a tab you are not viewing shows a spinner on that tab; when it ends, the repository refreshes in the background and the tab shows the new counts, status and a success or error badge. Every standalone pull, push and fetch shows trackable progress in the current tab and on background tabs.
  Check: push in repo B, switch to A: B's tab spins, then updates without being opened; scene test and screenshot.
  Effort: L · Needs: C09 (shipped 0.91.4).
- [ ] **P1** C11 **Local Changes opens instantly on a tab with a changes dot.** Keep each repository's last known status (the data that lit the dot), show it in the first frame on switch, refresh in the background and update in place with a subtle loading hint. Find and remove the delay where possible.
  Check: switching to a tab with a dot shows its file list in the first frame (scene test); a changed file updates in place without the list blanking.
  Effort: M · Needs: C02. Related: flash audit L3.

Shipped: C08 (0.91.3), C09 (0.91.4). C09 reading: every user transfer (Fetch, Pull, Push, Sync, force push, Commit and Push, tag push, remote deletions) greys and refuses the others; LFS, submodule update and clone do not; automatic fetch never greys.
