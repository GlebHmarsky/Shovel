# Features: bugs and gaps

Existing features that are broken or incomplete. Optional new features are in [backlog.md](backlog.md).

## Bugs

- [ ] **P0** Diff **Previous/Next Change** does not move to the previous or next hunk. The controls were removed from the diff pane until fixed. Repair the navigation, add a headless test, then restore the buttons and shortcuts.

## Gaps

- [ ] **P1** Conflict editor: legacy and BOM-less encodings (UTF-8 and BOM-marked UTF-16 already work).
- [ ] **P1** Clone and open: explain or handle bare, shallow, partial and sparse repositories clearly; check hosted sign-in during clone.
- [ ] **P2** Activity: background, user and all-repository filters; remove individual waiting requests.
- [ ] **P2** Localization readiness: all text is in `strings.json`; check plural forms, date formats and right-to-left handling before adding a second language.
- [ ] **P2** External tools: track handed-off tool sessions and focus/resume races.
