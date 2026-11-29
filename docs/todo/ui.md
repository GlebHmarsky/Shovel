# UI

Owner-reported UI work from the 2026-11-29 inbox. Rules that apply everywhere (status badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows.

## History rows and ref labels

- [ ] **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.

## Header

- [ ] **P1** Fork-style operation transition, replacing today's tucked-away operation text. The header block is a fixed-size clipped viewport: idle shows the repository with the branch below; busy shows the running operation ("Pulling origin/master…") with a spinner. On start the idle content rolls up and out and the busy content rolls in from below, ease-in-out, about 1 s (the owner tunes it); it rolls back when the last operation ends. Background work (automatic fetch) shows in a quieter style; user operations win.
- [ ] **P1** Transition rules: keep busy visible at least about 0.5 s; between back-to-back operations switch the text in place instead of rolling; show "+N queued" when several wait.
- [ ] **P2** On failure, roll back to idle and show the error in a modal. With Windows "reduce animations", cross-fade or switch instantly.

## Settings

- [ ] **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
