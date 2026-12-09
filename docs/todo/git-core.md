# Git core

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

- [ ] **P1** C02 **Shovel never races its own Git processes on the index.** Today an operation sometimes fails with "index is locked … try again". Audit the per-repository queue (user commands, status refresh, automatic fetch) so index writers never overlap; background work waits or yields, never fails.
  Check: a stress test (rapid stage/unstage/commit while status refresh and automatic fetch run) ends with no `index.lock` error; a lock held by another program shows an inline message naming it, not a popup.
  Effort: L · Needs: none. Related: audit A11, A13, A16.
