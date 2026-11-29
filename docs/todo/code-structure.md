# Code structure

Some desktop files are too large to work on safely or quickly. An edit to them costs a lot of reading, and agents lose their place.

| File | Size |
| --- | --- |
| `desktop/src/commit.rs` | 25 KB, 690 lines (window, message, draft, file panes, diff pane and conflict routing split out) |
| `desktop/src/commit_queue_tests.rs` | 84 KB |
| `desktop/src/operations.rs` | 22 KB, 580 lines (polling and recording; admission, submission, forms and Activity view split out) |

`main.rs` is now startup only; the workspace lives in `workspace*.rs` and the panel modules ([../architecture.md](../architecture.md)).

## Rules for every split

- One extraction per commit, with no behavior change. Move code, fix visibility, and make sure tests, Clippy and smoke still pass.
- Aim for files under about 40 KB or 800 lines. Keep one concept per module, and keep long lines short (rustfmt).
- Name modules after what the user sees (for example `toolbar`, `history_panel`) and record new ones in [../architecture.md](../architecture.md).
- No bump or CHANGELOG entry for pure refactors unless they ship with a feature.

## Tasks

- [ ] **P2** Split the remaining large `*_tests.rs` files by feature: `commit_queue_tests.rs` (84 KB), `operation_queue_tests.rs` (46 KB), `commit_file_menu_tests.rs` (45 KB). Workspace and history view tests are split.
