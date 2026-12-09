# Batches: change list of 2026-12-09

Source: the owner's [change list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL). Every "To-do changes" row ships first, as patch releases (the owner's choice, 2026-12-09); "Minor update" follows as one minor release. Each batch is one Beta delivery. Items in a batch run in parallel unless marked "one agent".

**Effort** (subagent work to finish, tests and screenshots included): **S** one agent, a few files, one short pass · **M** one agent, one full pass · **L** one agent with several passes, or two in sequence · **XL** several agents or steps, design check first.

## Patch batches

| Batch | Release | Items | Why together |
| --- | --- | --- | --- |
| 1 (shipped) | 0.91.3 | C02 index lock (L) · C01 window drag (M) · C08 tab menu (S) · C12 + C13 toolbar (S+S, one agent) | C02 unblocks C09, C10, C11, C17; the rest are independent |
| 2 (shipped) | 0.91.4 | C04 commit box (L) · C03 commit details (L) · C14 focus ring (M) · C09 network buttons and counts (M) | C04 unblocks the commit-area chain; C09 needs C02 |
| 3 (shipped) | 0.91.5 | C06 amend (L) · C15 default button (M) · C16 diff blocks and line staging (L) · C11 instant Local Changes (M) | Each needs only batch 1 or 2 |
| 4 (shipped) | 0.91.6 | C05 recent messages then C07 split buttons (M+M, one agent) · C10 background tabs (L) | C05 and C07 share the commit area with C06; C10 needs C09 |

0.91.4 and 0.91.6 were never published: each was still building when the next version was pushed, and publishing refuses a commit that is no longer master's tip. The next version carries their changes. Since 0.92.1 such a superseded run skips publishing instead of failing ([../releases.md](../releases.md)). Running builds are not cancelled from here: there is no authenticated `gh`, and GitHub keeps only the newest queued run.

## Minor batch

| Batch | Release | Items | Why |
| --- | --- | --- | --- |
| 5 (shipped) | 0.92.0 | C17 LFS Prune (XL) | Needs the queue (C02) and background progress (C10) |

## Parked

C18 drafts flag in Settings and C19 Settings cleanup ([settings.md](settings.md)): only after the owner's Settings discussion.

## Files shared within a batch

- Commit area (`commit_window.rs`, `commit_message.rs`, `commit_recent_messages.rs`): C04 → C06 → C05 → C07, never two at once.
- `toolbar.rs`, `sync_button.rs`: C12/C13 → C09 → C10 → C17.
- `strings.json`, `screenshot_scenes.rs` and docs: small additive edits; the orchestrator merges them.
