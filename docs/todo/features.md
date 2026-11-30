# Features: bugs and gaps

Existing features that are broken or incomplete. Optional new features are in [backlog.md](backlog.md).

## Bugs

None open.

## Gaps

- [ ] **P2** Localization readiness: all text is in `strings.json`; check plural forms, date formats and right-to-left handling before adding a second language.
- [ ] **P1** Check for a read restart loop: in headless screenshot runs, frames painted every ~10 ms kept restarting the History, sidebar and filter reads so they never finished ("Updating repository lists…" for 20 s+). Find whether a repaint can restart an in-flight read in the real app; reads must finish regardless of frame rate.
