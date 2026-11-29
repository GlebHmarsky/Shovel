# Code structure

Some desktop files are too large to work on safely or quickly. An edit to them costs a lot of reading, and agents lose their place.

| File | Size |
| --- | --- |
| `desktop/src/main.rs` | 187 KB, 3.9k lines |
| `desktop/src/operations.rs` | 129 KB |
| `desktop/src/commit.rs` | 89 KB |
| `desktop/src/updater.rs` | 85 KB |
| `desktop/src/workspace_interaction_tests.rs` | 82 KB |

## Rules for every split

- One extraction per commit, with no behavior change. Move code, fix visibility, and make sure tests, Clippy and smoke still pass.
- Aim for files under about 40 KB or 800 lines. Keep one concept per module, and keep long lines short (rustfmt).
- Name modules after what the user sees (for example `toolbar`, `history_panel`) and record new ones in [../architecture.md](../architecture.md).
- No bump or CHANGELOG entry for pure refactors unless they ship with a feature.

## Tasks

- [ ] **P1** `main.rs`: move `Workspace` state into `workspace/state.rs`, event handling (`Event`, `handle_event`) into `workspace/events.rs`, and each top-level panel (toolbar, central history, lower pane, dialogs dispatch) into its own module. Keep `main.rs` to startup (`main`, `native_options`) only.
- [ ] **P1** `operations.rs`: split the Fetch, Pull and Push forms (`network_forms`) from the Activity queue and output (`activity_queue`).
- [ ] **P2** `commit.rs`: split the Commit window shell, file lists, editor and conflict routing.
- [ ] **P2** `updater.rs`: split discovery, download/verify and restart UI.
- [ ] **P2** Split large `*_tests.rs` files by feature to match the new modules.
