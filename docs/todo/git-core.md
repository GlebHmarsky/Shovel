# Git core

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).

None open. C02 shipped in 0.91.3: Shovel never raced itself (one index writer per repository, reads use `--no-optional-locks`); locks come from other programs, so Stage, Unstage, Commit and Discard wait up to 3 s (`core/index_lock.rs`) and then name the lock inline.
