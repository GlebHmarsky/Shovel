# TODO index

Open work, one file per area. Read this index and open only the file you need. Each row is a checkbox with a priority:

- **P0:** do now; it blocks clean work or releases.
- **P1:** next.
- **P2:** later or on request.

Rows that only the owner can move are tagged: (owner), (on request), (hardware), (Stable run). Everything else is open to agents.

When a row is done, delete it (the CHANGELOG records what shipped). Add new rows to the matching file. If a file grows past about 40 rows, split it.

| File | Covers | Top item |
| --- | --- | --- |
| [batches.md](batches.md) | Order of the 2026-12-09 change list (C01–C19): patch batches, then Minor | Batch 1: C02 index lock, C01 window drag |
| [git-core.md](git-core.md) | Git process queue and index locking | P1: C02 never race own Git processes |
| [local-changes.md](local-changes.md) | Commit box, Amend, recent messages, Stage/Commit buttons | P1: C04 fixed commit box |
| [history.md](history.md) | Commit details pane | P1: C03 Fork-style details |
| [repo-tabs.md](repo-tabs.md) | Tab menu, background tab progress, instant Local Changes | P1: C09 network buttons and counts |
| [toolbar.md](toolbar.md) | Sync/Pull/Push mode menu, Branch button | P1: C12 way back to Sync |
| [dialogs-style.md](dialogs-style.md) | Focus style, default buttons in confirm dialogs | P1: C14 focus in button colour |
| [diff.md](diff.md) | Diff rendering and line staging | P1: C16 solid blocks |
| [lfs.md](lfs.md) | LFS Prune (Minor update) | P2: C17 |
| [settings.md](settings.md) | Parked until the owner's Settings discussion | (owner) C18, C19 |
| [cleanup.md](cleanup.md) | Internal "Rust" naming, old builds on disk | P1 (owner): remove old Codex worktrees |
| [code-structure.md](code-structure.md) | Splitting oversized source files | — |
| [ui.md](ui.md) | Owner-reported layout, header, tabs, sidebar, Local Changes, Activity, menus, tooltips, icons, density and scale | P1: Activity entries, icon audit, commit hover card |
| [sync.md](sync.md) | Single Sync button replacing Pull and Push | — |
| [features.md](features.md) | Bugs and missing pieces in existing features | P2: localization readiness |
| [platform.md](platform.md) | High contrast, DPI, screen readers, Windows 10, keyboard | P2: high contrast, mixed DPI, screen readers |
| [testing.md](testing.md) | Test speed and suite size | — |
| [performance.md](performance.md) | Window drag, startup and history speed, Continuous History, tab memory | P1: C01 window drag |
| [updates.md](updates.md) | Update lifecycle, Stable tooling, signing, keys | P0: back up the update key |
| [batch-2026-12/](batch-2026-12/README.md) | The last open task of the owner's 2026-12-04 requests | P1: 17 follow-ups |
| [optimistic-ui.md](optimistic-ui.md) | Instant display for stash, branches, tags and Commit: design and owner decisions | P1: A, queue hand-off |
| [audit-2026-12-07.md](audit-2026-12-07.md) | Open findings of the 2026-12-07 whole-project audit (A08–A42) | P1: A08 external diff holds the repository |
| [flash-audit-low.md](flash-audit-low.md) | Remaining one-frame flashes from the 2026-12 audit | P2 |
| [backlog.md](backlog.md) | Optional advanced Git features | — |

The full list from before 2026-11-29 (the R01–R74 rows) is in Git history; see [../archive.md](../archive.md). Do not copy it back. If an old row turns out to matter, add one fresh row here.
