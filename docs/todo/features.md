# Features: bugs and gaps

Existing features that are broken or incomplete. Optional new features are in [backlog.md](backlog.md).

## Bugs

None open.

## Gaps

- [ ] **P2** Revert and cherry-pick (`core/history_actions.rs`) read raw `parent` lines; use `log --no-walk --format=%P` like Commit details so a shallow boundary commit works.
- [ ] **P2** Activity: background, user and all-repository filters; remove individual waiting requests.
- [ ] **P2** Localization readiness: all text is in `strings.json`; check plural forms, date formats and right-to-left handling before adding a second language.
- [ ] **P2** External tools: track handed-off tool sessions and focus/resume races.
