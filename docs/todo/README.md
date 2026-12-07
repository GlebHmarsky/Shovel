# TODO index

Open work, one file per area. Read this index and open only the file you need. Each row is a checkbox with a priority:

- **P0:** do now; it blocks clean work or releases.
- **P1:** next.
- **P2:** later or on request.

Rows that only the owner can move are tagged: (owner), (on request), (hardware), (Stable run). Everything else is open to agents.

When a row is done, delete it (the CHANGELOG records what shipped). Add new rows to the matching file. If a file grows past about 40 rows, split it.

| File | Covers | Top item |
| --- | --- | --- |
| [cleanup.md](cleanup.md) | Internal "Rust" naming, old builds on disk | P1 (owner): remove old Codex worktrees |
| [code-structure.md](code-structure.md) | Splitting oversized source files | — |
| [ui.md](ui.md) | Owner-reported layout, header, tabs, sidebar, Local Changes, Activity, menus, tooltips, icons, density and scale | P1: Activity entries, icon audit, commit hover card |
| [sync.md](sync.md) | Single Sync button replacing Pull and Push | — |
| [features.md](features.md) | Bugs and missing pieces in existing features | P2: localization readiness |
| [platform.md](platform.md) | High contrast, DPI, screen readers, Windows 10, keyboard | P2: high contrast, mixed DPI, screen readers |
| [testing.md](testing.md) | Test speed and suite size | — |
| [performance.md](performance.md) | Startup and history speed, Continuous History, tab memory | P2: opening speed |
| [updates.md](updates.md) | Update lifecycle, Stable tooling, signing, keys | P0: back up the update key |
| [batch-2026-12/](batch-2026-12/README.md) | The owner's 24 requests of 2026-12-04, one file per task | Waiting for the owner's go-ahead |
| [optimistic-ui.md](optimistic-ui.md) | Instant display for stash, branches, tags and Commit: design and owner decisions | P1: A, queue hand-off |
| [audit-2026-12-07.md](audit-2026-12-07.md) | Open findings of the 2026-12-07 whole-project audit (A08–A42) | P1: A08 external diff holds the repository |
| [flash-audit-low.md](flash-audit-low.md) | Remaining one-frame flashes from the 2026-12 audit | P2 |
| [backlog.md](backlog.md) | Optional advanced Git features | — |

The full list from before 2026-11-29 (the R01–R74 rows) is in Git history; see [../archive.md](../archive.md). Do not copy it back. If an old row turns out to matter, add one fresh row here.
