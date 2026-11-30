# Features: bugs and gaps

Existing features that are broken or incomplete. Optional new features are in [backlog.md](backlog.md).

## Bugs

None open.

## Gaps

- [ ] **P2** Localization readiness: all text is in `strings.json`; check plural forms, date formats and right-to-left handling before adding a second language.
- [ ] **P2** A History refresh cancels the sidebar and remotes reads even when the refresh turns out unchanged; in a repository whose refs change faster than a sidebar read, the sidebar can lag. Restart them only when the refs snapshot changed.
