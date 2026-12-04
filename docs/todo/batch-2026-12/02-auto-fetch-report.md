# Task 2: Investigate: what does auto-fetch actually cover?

**Priority:** Report · **Size:** S · **Depends on:** none

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `auto_fetch.rs`, `workspace_events.rs`, `settings_ui.rs` (read only).

- **Answer: auto-fetch covers every open tab, not only the active one,** once that tab has been read in this session. A tab that has never been read is skipped.
- Interval 300 s by default, 10 to 3600 s, one global setting (Settings, Git). A tab's first fetch comes one full interval after it is first seen, not at startup.
- At most 2 run at once. Any user Git work in any repository cancels running automatic fetches, and those wait a full interval again.
- Repositories without remotes or with a paused operation are skipped. Failures only add a background Activity row and are retried at the next interval. It never asks for sign-in.
- It fetches Git's default remote and ignores the saved Fetch options. After a fetch only the selected tab re-reads; other tabs keep old counts marked stale (this is what task 22 has to change).

## Open questions

- [ ] Fetch once soon after startup, and after the PC wakes? Recommended: yes.
- [ ] Should it honor each repository's saved Fetch options? Recommended: yes for the remote choice.
- [ ] After user work cancels an automatic fetch, retry soon instead of a full interval later? Recommended: yes.

## Requirements (owner, 2026-12-04)

### Question

Auto-fetch runs roughly every 5 minutes. Does it fetch only the active (selected) tab, or every repository open in the tab bar?

### To do

- Check the code and document the current behavior here (interval, which repos, where it is configured).
- Report back before changing anything; the desired behavior is decided after that.
