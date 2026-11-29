# Sync button

Owner design, 2026-11-30 ([design doc](https://claude.ai/artifact/4F1gZVkhza8sZiY15buiUp)). One toolbar button replaces Pull and Push; Fetch stays separate in both modes.

## Rows

- [ ] **P1** Setting: Settings → Git → "Network buttons": "Separate Pull and Push" or "Single Sync button". Default: Single Sync button.
- [ ] **P1** Migration: the update that ships Sync switches existing Beta testers to it once and records that it did; never reset their choice again. The release notes and Help → What's new say so and how to switch back.
- [ ] **P1** One click: fetch → if incoming, pull with the saved Pull options (rebase/merge, auto-stash) → if the pull is clean and there are outgoing commits, push with the saved Push options. Skip steps with nothing to do. Never push after a failed or conflicted pull; show the normal recovery banner. Never force push. A rejected push shows a modal error and the button turns yellow.
- [ ] **P1** Color by state, fixed status colors independent of the accent: green in sync, yellow commits to pull and/or push, red conflict or paused rebase/merge, spinner running, gray no upstream/offline/unknown. Every state has tooltip text.
- [ ] **P1** Counter: one rounded box on the button, "↓2 ↑1" with a small arrow before each number. A zero count disappears and the box shrinks; both zero means no box.
- [ ] **P1** Split-button menu: Pull only, Push only, Sync options….
- [ ] **P1** Sync options dialog: one modal, Pull options on the left and Push options on the right, identical to today's forms and the same saved preferences, with one Sync primary button and Cancel. Opens from the menu and on first use per repository, like today's first-use network dialogs.
- [ ] **P1** No upstream: the button reads "Publish" and pushes with set-upstream after the first-use dialog.
- [ ] **P2** Per-repository override of the mode (open question, later).
