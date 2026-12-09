# Local Changes

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md).


None open from the 2026-12-09 list. Shipped: C04 (0.91.4), C06 (0.91.5), C05 and C07 (0.91.6). C06 readings: the amend confirmation dialog is gone (the pushed warning is the hint); a merge is shown against its first parent; Unstage on an amend row returns that file to the parent's version. Note: the "click selects everything" bug could not be reproduced headlessly; the old blue outline and resizing box were the likely cause and are gone.
C05 readings: a failed commit's message is still kept and listed; Shovel's own commit log (`CommitDrafts/shovel-commits.json`, newest 200) records only commits from the commit box. C07 readings: with Amend on, the menu offers only Amend and Push (Amend and Sync would rebase the amend onto the commit it replaces); Commit and Sync needs an upstream.
