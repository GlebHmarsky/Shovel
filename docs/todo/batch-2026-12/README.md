# Batch 2026-12: 24 owner requests

Source: the owner's [Shovel TODO doc](https://claude.ai/artifact/CuPk2hfMxaVzGoKLerwagZ), 2026-12-04. One file per task, with the owner's requirements and the plan. Approved 2026-12-04 with the recommended answers; batches run in order. Report-only until approved: 2 (its changes), 10, 11 (structure) and 17 (step 2). Delete a file when its task ships.

| Task | Priority | Size | Depends on |
| --- | --- | --- | --- |
| [6 busy buttons](06-busy-buttons.md) | P1 | M | 1+4, 5 |
| [7 branch icon](07-branch-icon.md) | P1 | S | built (custom, owner's drawing); the owner's OK on screenshots |
| [8 menu icons](08-menu-icons.md) | P2 | M | 7, 1+4 |
| [9 sidebar icons](09-sidebar-icons.md) | P2 | M | built; the owner's OK on screenshots |
| [10 flash audit](10-flash-audit.md) | Report | L | best after 5, 6, 12, 13 and 17 |
| [11 settings cleanup](11-settings-cleanup.md) | P2 | M | parked: the owner discusses it last |
| [13 commit panel](13-commit-panel.md) | P1 | L | rebuilt after feedback; the owner's OK on screenshots |
| [14 message assist](14-message-assist.md) | P2 | L | 13, 15, 16 |
| [15 recent messages](15-recent-messages.md) | P1 | M | 13, 16 |
| [17 fast file operations](17-fast-file-operations.md) | P1; steps 1 and 2 shipped (0.83.0) | L | follow-ups only |
| [18 compact filter bar](18-compact-filter-bar.md) | P2 | M | 13 |
| [19 hunk staging](19-hunk-staging.md) | P1 | L | 12; best after 17 step 2 |
| [20 window drag stutter](20-window-drag-stutter.md) | P1 bug | M | the owner checks on their side first |
| [21 status block width](21-status-block-width.md) | P2 | S | after 1+4 (same file); best with 6 |
| [23 in sync cloud](23-in-sync-cloud.md) | P2 | S | built with 9; the owner's OK |

## Order

Tasks in one wave can run in parallel. `strings.json`, `screenshot_scenes.rs` and the docs are shared by almost all, with small additive edits; the orchestrator merges them.

1. **Wave 1:** 12 then 16 (one agent, shared tests) · 5 · 20 (probe) · 17 step 1 (report) · 7 (icon choice).
2. **Wave 2:** 1+4 · 13 · 17 step 2 (only after its report is approved; shares one test file with 13) · 3 · 9 · 24.
3. **Wave 3:** 6 then 21 (one agent) · 19 · 22 · 23.
4. **Wave 4:** 15 then 14 (one agent) · 8 · 11 (after approval) · 18 (shares one constant in `commit_message.rs` with 15).
5. **Wave 5:** 10 (report).

## Must be sequential (same files)

- `commit_message.rs`: 16 → 13 → 6 → 15 → 14.
- `commit.rs`, `commit_file_menu.rs`, `commit_diff.rs`: 12 → 17 step 2 → 19. `commit_queue.rs`: 17 step 2 → 6 → 15.
- `commit_file_list.rs`, `commit_window.rs`: 13 → 18.
- `toolbar.rs`, `network_forms.rs`, `sync_button.rs`: 1+4 → 6 → 21 → 8.
- `workspace_style.rs` icons: 7 → 9 → 15 → 8, and 9 → 23. 1+4 touches its menu helpers only.
- `tab_strip.rs`: 3 → 22.
- `workspace_events.rs`: 5 → 22. The task 20 probe must not edit it in wave 1.
