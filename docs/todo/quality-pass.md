# Quality pass (paused 2026-12-13)

Shipped to master and green in CI: 0.94.4 through 0.95.1 (`3f4106d`).

## Still open from the pass
- [ ] Failed-read loop item (never done by the repaint batch).
- [ ] Notices: errors become an OK dialog; only the close-wait line stays.
- [ ] Cleanup:
  - one shared `oid` helper (14 copies);
  - a shared atomic save for settings.rs and drafts.rs;
  - drop `comparison::file_row`'s unused `_root`;
  - merge `frame_probe::FrameTimes` with the frame timer in frame_time_tests.rs.
- [ ] Clippy lints `assigning_clones`, `implicit_clone`, `manual_let_else`.
- [ ] Docs:
  - status.md;
  - testing.md counts;
  - code-structure.md oversized files;
  - architecture.md missing modules;
  - tick A23 and A40.
- [ ] A19: rebase plan refusal should go back into the editor.
- [ ] Workspaces rename: Escape seems to save the rename (from reading the code, not reproduced).
- [ ] Network:
  - Sync upstream fallback outside a narrowed refspec;
  - force push review there;
  - the 20k-file commit limit.
- [ ] Performance phase: plan it and measure, then discuss with the owner. Leads:
  - the History frame is still about 1.4 ms;
  - `avatars::picture` takes a lock per row;
  - ref chips are laid out twice per frame;
  - `sidebar_section_open` normalises paths every frame.
