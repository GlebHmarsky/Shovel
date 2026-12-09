# Repository tabs

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).


Shipped: C08 (0.91.3), C09 (0.91.4), C11 (0.91.5), C10 (0.91.6). None open from the 2026-12-09 list. C09 reading: every user transfer (Fetch, Pull, Push, Sync, force push, Commit and Push, tag push, remote deletions) greys and refuses the others; LFS, submodule update and clone do not; automatic fetch never greys.
C11 reading: every tab keeps its last known rows (not only dotted ones), up to 1 MiB per tab; marked background tabs now list rows every 15 s instead of a yes/no check. Flash L3 is fixed for tabs scanned before.
C10 readings: a success badge clears after 60 s or when the tab opens; a failure stays until the tab opens; automatic fetch shows no spinner or badge.
