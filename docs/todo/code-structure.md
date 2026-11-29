# Code structure

Some desktop files are too large to work on safely or quickly. An edit to them costs a lot of reading, and agents lose their place.

| File | Size |
| --- | --- |
| `desktop/src/commit.rs` | 89 KB |
| `desktop/src/updater.rs` | 85 KB |
| `desktop/src/workspace_interaction_tests.rs` | 82 KB |
| `desktop/src/operations.rs` | 48 KB, 1.3k lines (the queue; forms and Activity view already split) |

`main.rs` is now startup only; the workspace lives in `workspace*.rs` and the panel modules ([../architecture.md](../architecture.md)).

## Rules for every split

- One extraction per commit, with no behavior change. Move code, fix visibility, and make sure tests, Clippy and smoke still pass.
- Aim for files under about 40 KB or 800 lines. Keep one concept per module, and keep long lines short (rustfmt).
- Name modules after what the user sees (for example `toolbar`, `history_panel`) and record new ones in [../architecture.md](../architecture.md).
- No bump or CHANGELOG entry for pure refactors unless they ship with a feature.

## Tasks

- [ ] **P2** `operations.rs`: split admission and initialization binding (`defer`, `bind_initialization`, `resolve_initialization`) from polling and recording results.
- [ ] **P2** `commit.rs`: split the Commit window shell, file lists, editor and conflict routing.
- [ ] **P2** `updater.rs`: split discovery, download/verify and restart UI.
- [ ] **P2** Split large `*_tests.rs` files by feature to match the new modules.
