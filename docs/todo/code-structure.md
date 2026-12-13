# Code structure

Some desktop files are too large to work on safely or quickly. An edit to them costs a lot of reading, and agents lose their place.

| File | Size |
| --- | --- |
| `desktop/src/workspace_style.rs` | 153 KB, 3340 lines |
| `core/src/network.rs` | 76 KB, 1748 lines |
| `core/src/working.rs` | 75 KB, 1840 lines |
| `desktop/src/branches.rs` | 72 KB, 1629 lines |
| `desktop/src/history_row.rs` | 71 KB, 1588 lines |
| `desktop/src/diff_view.rs` | 65 KB, 1433 lines |
| `core/src/git.rs` | 64 KB, 1568 lines |
| `desktop/src/comparison.rs` | 60 KB, 1420 lines |
| `core/src/process.rs` | 59 KB, 1479 lines |
| `desktop/src/sidebar_panel.rs` | 49 KB, 1012 lines |
| `desktop/src/stashes.rs` | 48 KB, 1223 lines |
| `desktop/src/operations.rs` | 48 KB, 1140 lines |
| `desktop/src/commit.rs` | 48 KB, 1149 lines |
| `desktop/src/commit_file_menu.rs` | 47 KB, 1101 lines |
| `core/src/diff.rs` | 44 KB, 1243 lines |
| `desktop/src/tab_strip.rs` | 42 KB, 721 lines |
| `desktop/src/repository_menu.rs` | 41 KB, 1044 lines |
| `desktop/src/historical_files.rs` | 41 KB, 964 lines |
| `desktop/src/workspace_events.rs` | 41 KB, 928 lines |
| `desktop/src/conflict.rs` | 39 KB, 931 lines |
| `desktop/src/commit_message.rs` | 38 KB, 805 lines |
| `core/src/history_index.rs` | 37 KB, 886 lines |
| `core/src/scheduler.rs` | 35 KB, 1052 lines |
| `desktop/src/header_status.rs` | 35 KB, 831 lines |
| `desktop/src/repository_watch.rs` | 35 KB, 904 lines |
| `desktop/src/commit_queue.rs` | 34 KB, 844 lines |
| `desktop/src/tab_markers.rs` | 34 KB, 865 lines |
| `core/src/conflicts.rs` | 31 KB, 806 lines |

`main.rs` is now startup only; the workspace lives in `workspace*.rs` and the panel modules ([../architecture.md](../architecture.md)).

## Rules for every split

- One extraction per commit, with no behavior change. Move code, fix visibility, and make sure tests, Clippy and smoke still pass.
- Aim for files under about 40 KB or 800 lines. Keep one concept per module, and keep long lines short (rustfmt).
- Name modules after what the user sees (for example `toolbar`, `history_panel`) and record new ones in [../architecture.md](../architecture.md).
- No bump or CHANGELOG entry for pure refactors unless they ship with a feature.

## Tasks

- [ ] **P2** Split the files in the table, largest first, one extraction per commit. `workspace_style.rs` (153 KB) goes first: dialogs, buttons and palette are separate concepts. Test files and `screenshot_scenes.rs` are left out of the table.
