# Architecture

One Cargo workspace (`Cargo.toml`) pins Rust `1.99.1` (`rust-toolchain.toml`) and targets `x86_64-pc-windows-msvc`. The version lives in `[workspace.package]`.

| Crate | Binary | Role |
| --- | --- | --- |
| `rust/core` (`shovel-core`) | — | Git, processes, scheduling, storage and update verification. No UI. |
| `rust/desktop` (`shovel-desktop`) | `Shovel.exe` | eframe/egui 0.37 UI on wgpu; Velopack updater |
| `rust/askpass` (`shovel-askpass`) | `ShovelAskPass.exe` | Git `GIT_ASKPASS`/`SSH_ASKPASS` helper; must sit next to `Shovel.exe` |

Resources: `rust/assets` (icon), `rust/desktop/resources/strings.json` (all UI text, looked up by key through `strings.rs`: `text`, `format` with `{0}` placeholders, `plural` with `Key.one`/`Key.other` CLDR forms; tests check every key and placeholder).

## Execution model

- **The UI thread only paints and reacts.** `Workspace` (`desktop/src/workspace.rs`, drawn by `workspace_ui.rs`) implements `eframe::App` and receives results as `Event` values from workers.
- **Scheduler** (`core/scheduler.rs`) owns accepted work. It has four lanes: `Read`, `Fetch`, `WorkingCopy`, `Exclusive`. Views hold job IDs and never cancellation handles. Once a job starts it runs to completion, except reads and automatic fetch, which can be cancelled.
- **Hand-off** (`core/handoff.rs`, `Scheduler::handoffs()`): per repository, the states Shovel's own successful jobs read before and left after. A queued request whose click-time state is on that chain is validated against the latest state instead; any outside change breaks the chain, and a failure clears it. Drawn-at-once changes: `ref_optimistic` (branches, tags, stashes over the real refs until a later read or a failure), `commit_optimistic` with `commit_instant`, `commit_pending` (the temporary History row) and `commit_stash_hold`.
- **Processes** (`core/process.rs`) launch Git in a Windows Job Object with bounded stdout/stderr and literal Unicode arguments, and drain descendants. A read can use an idle deadline (`Git::read_while_working`, used by the status read): it times out only when the process tree shows no output, CPU or I/O for a whole window. Once `CreateProcessW` succeeds, an accepted command cannot be cancelled.
- **Mutation gate:** a named, common-directory-wide mutex serializes writes across linked worktrees and Shovel windows. Acquire and release happen on the same worker thread.
- **Identity** (`core/identity.rs`) captures root, git, common-directory and file identity at review time. Submission rechecks it so that a replaced or changed repository is refused instead of being written.
- **Generations:** every read result carries a generation. Late results for an older view are dropped. A read that finds a new paused sequence is held while Shovel's own run for that worktree is running (`recovery_ui::PauseGate`); the first read after the run applies, and a pause started outside Shovel applies after 2 s.
- **Watching** (`desktop/repository_watch.rs`) uses `ReadDirectoryChangesW` on the worktree and Git directories, coalesced over 80 ms. It also reports the changed worktree paths and index writes: Local Changes re-reads only those paths (`Git::refresh_paths`) when the index file is unchanged and nothing else could differ, otherwise in full. While Shovel's own stash runs in a worktree, its notifications are dropped (the stash's result reads everything) and the files it writes are counted for the header. Without a watch, Shovel falls back to refreshing on activation plus a 30-second check.

## Core modules (`rust/core/src`)

| Area | Modules |
| --- | --- |
| Git reads and history | `git` (reads, snapshots), `graph` (lanes, one row at a time), `history_index` (compact streamed rows), `history_stream` (`git log` streaming and the commit count), `history_filter` (filtered `log` arguments), `history_cache` (startup preview), `sidebar`, `divergence` |
| Working copy | `working` (status, stage, commit), `diff` (bounded diffs, hunks), `image_bytes` (old and new image bytes for previews, LFS store), `line_staging` (patches for selected diff lines), `files` (selected-file actions), `file_rules` (ignore targets and attributes), `file_tools` (external diff), `lfs`, `patches`, `drafts` (+ `drafts/recent`: uncommitted messages and your own commits; `drafts/words`: spelling words) |
| Branches and history actions | `branches`, `history_actions` (reset, revert, cherry-pick), `rebase_plan` (interactive rebase todo and messages), `repository_actions` (Repository menu), `recovery` (sequences), `reflog` (reflog pages, lost commits), `conflicts`, `conflict_text` |
| Stashes and files | `stashes`, `selected_stash`, `historical` (historical file actions), `file_history` (history, Blame) |
| Network and repositories | `network` (fetch/pull/push), `sync`, `force_push` (rejection check, review, lease), `authentication` (askpass broker), `remotes`, `cloning`, `initialization`, `submodules` |
| Platform | `process`, `scheduler`, `identity`, `case` (lock-name casing), `operation` (shared outcomes) |
| Storage and updates | `settings` (+ `settings/avatars`, `settings/sidebar_sections` per-repository open sections, `settings/network_buttons` per-repository Sync or Pull and Push), `updates` (+ `updates/floor`, `updates/keys`: the trusted update keys built in from `distribution/update-public*.pem`) |

## Desktop modules (`rust/desktop/src`)

- **Shell:** `main.rs` (module list and startup only), `workspace` (`Workspace`, `Tab`, `Event`), `workspace_ui` (one frame: modal state, shortcuts, panel order), `workspace_events` (applies worker results), `workspace_history` (history reads, streaming, locate), `history_rows` (a tab's streamed rows), `tab_memory` (Active, Recent and Idle tab tiers, background budget), `workspace_open` (repositories, tabs, Local Changes), `workspace_lifecycle` (exit, preferences), `workspace_startup` (bounded startup read of settings, Git and fonts, at most 300 ms on the UI thread, before the first frame), `caption` (custom title bar), `frame_probe` (opt-in frame and window-drag timing log, `SHOVEL_FRAME_LOG`), `workspace_tabs`, `tab_markers`, `workspace_split`, `window_geometry` (saved sizes; `window_geometry/placement` restores the main window's position, monitor and DPI), `native_windows` (extra viewports), `ui_scale`.
- **Workspace panels:** `toolbar` (with the Activity popup; `header_status` rolls its header between repository and running operation), `tab_strip`, `sidebar_panel`, `details_panel`, `history_panel`; each reads the frame's `FrameFlags`.
- **Shared look:** `workspace_style` (palette, `show_dialog`, `dialog_checkbox`, close button), `avatars`, `avatar_provider`, `dates`, `numbers`, `path_text`.
- **History:** `history_view`, `commit_summary` (the details pane's Commit tab header and message; files and diffs are in `comparison`), `history_filter` (filter bar, debounced filtered reads), `history_row`, `history_menu`, `history_review`, `rebase_editor` (interactive rebase dialog), `history_cache`, `sidebar`, `divergence`.
- **Changes and commit:** `commit` (Local Changes state, reads and staging; `commit_window` draws the window or inline view, `commit_message` the message fields and Commit button (with `commit_recent_messages`, `commit_message_suggestions` for autocomplete, `commit_spelling` for spell check on a worker thread, and `commit_message_keys`, which lets an open popup take its keys before the Commit window), sizing the description box to its text, `commit_draft` saves drafts, `commit_file_list` the file panes, `commit_file_tree` builds their rows per view mode (Plain list, Tree, Combined list), `commit_file_filter` the filter bar, mode menu and cached rows, `commit_file_rows` paints file and folder rows, `commit_diff` the diff pane, `commit_conflict` routes conflicts and guards unsaved resolver edits), `commit_queue`, `commit_optimistic` (pending Stage, Unstage and Discard drawn over the verified snapshot), `commit_file_menu`, `commit_patch`, `commit_shell`, `diff_view` (`image_diff` draws image previews in it), `comparison`, `conflict`, `recovery_ui`.
- **Other features:** `operations` (the Activity queue; `operation_admission` reserves and binds requests made before a repository loads, `fetch_all` runs Fetch all open repositories, `operation_submission` starts network and local actions on the scheduler, forms in `network_forms`, Activity and failure windows in `activity_view`, the Sync button in `sync_button`, the force push review in `force_push`), `branches`, `remotes`, `stashes`, `reflog` (the Reflog window), `file_history`, `historical_files`, `repository_menu`, `repository_init`, `repository_tools`, `management` (sidebar tag, worktree and submodule reviews), `git_identity`, `git_selection`, `settings_ui`, `auto_fetch` (also returns each fetched tab's ahead/behind and last fetch to `tab_markers`, which holds every tab's status for `tab_strip`), `updater`, `update_restart`, `activity_output`, `activity_record` (Activity result lines and records), `git_progress` (one parser for Git's progress output, used by the header and Activity), `context_menu` (shared context menu items), `read_workers`, `file_picker`, `file_shell`.
- Tests sit beside the code in `*_tests.rs` files and run as headless egui input tests. Workspace tests share helpers in `workspace_interaction_tests` and are split by feature into `workspace_tabs_tests`, `workspace_layout_tests`, `workspace_sidebar_tests`, `workspace_history_actions_tests`, `workspace_conflict_tests` and `workspace_shutdown_tests`; `history_view_tests` holds the history fixtures used by `history_view_navigation_tests` and `history_view_refresh_tests`. `commit_queue_tests` holds the Local Changes harness for its child modules `commit_queue_{view,push,draft,index,retire}_tests` and `commit_file_view_tests`. `screenshots` (cfg(test)) draws headless `Workspace` frames offscreen with egui-wgpu on WARP into PNG files; `screenshot_scenes` lists the scenes (`scripts/Test-Screenshots.ps1`), and `commit::screenshot_hooks` opens Local Changes dialogs for them; `operation_queue_tests` holds the helpers for `operation_queue_{push,options,branch}_tests`; `commit_file_menu_tests` holds the file menu harness for `commit_file_menu_{inspect,patch,shell,review,tool}_tests`.

## Storage

- Profile: `%LOCALAPPDATA%\ShovelRust\Foundation`, or an explicit `--data-directory PATH` for isolated tests.
  - `settings.json` is versioned and bounded (512 KiB; `NetworkActions` keeps 400 entries). Saves are atomic with a backup, competing writers are detected, and a failed save keeps your edits.
  - `CommitDrafts/` holds revisioned drafts per worktree, and `<key>.recent.json` with the newest 20 uncommitted messages (text and time only), and `spelling-words.json` with the words added to the dictionary (2000 max).
  - `history-view.json` is a disposable cache of each tab's first screen of history.
- No credentials, Git output or diffs are ever persisted.
- The folder name `ShovelRust` is kept so existing installs keep their data. See [todo/cleanup.md](todo/cleanup.md).

## Updates

- Velopack packages with package ID `ShovelRust`. The installer is `Shovel-Setup.exe`.
- The feed is `releases.win-rust-beta.json` (or `…-stable.json`). It is a GitHub release asset under the tag `rust-beta` (or `rust-stable`) and is RSA-signed with the project update key. `core/updates.rs` verifies product, channel, architecture and package hash before anything is applied. Channel floors prevent downgrades.
- These identifiers contain "rust" for historical reasons. Installed copies poll exactly these names, so changing them needs a migration release.
- Desktop side: `updater` (controller and Updates dialog), `update_check` (signed feed, cached package), `update_transfer` (bounded HTTPS), `update_download` (Velopack download, re-verification), `update_restart` (restart preflight, handoff), `update_offer` (toolbar card, release notes).
