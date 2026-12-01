# UI

Owner-reported UI work from the 2026-11-29 inbox and the 2026-11-30 "Shovel UI inbox 2". Rules that apply everywhere (tabs, type and radius scales, spacing, tooltips, icons, badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows. Show the owner before/after screenshots (`scripts/Test-Screenshots.ps1`) for visual changes.

## History rows and ref labels

- [ ] **P2** In Light, a hovered History row uses almost the same blue as the selection (palette `hover` 70,103,134), so hover over another row reads as a second selection. Make hover a subtle tint.

- [ ] **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.
- [ ] **P2** Same selected-row style for other lists where it fits (Local Changes files, sidebar, Commit file rows, File History, Stashes inspector). Propose, owner reviews.

## Toolbar and icons

- [ ] **P1** Owner review: the Branch icon is Phosphor `git-merge` flipped top to bottom (`BRANCH_GLYPH`), because Phosphor's `git-branch` turns at right angles, not 45°. Plain `git-branch` is a one-line change.
- [ ] **P1** Owner review: Sync, Pull and Push tooltips now say only what the action does, so the Sync state ("no upstream", "push rejected") shows only as the icon color and in the screen-reader name. Decide whether the state needs a visible line.
- [ ] **P1** **Icon audit.** List every icon in the UI and replace remaining hand-drawn ones with Phosphor icons used as-is, so the UI shares one style. Add a headless check that renders each icon normal, disabled/gray and accent at 100% and 150% to catch overlap artifacts.

## Details pane

- [ ] **P1** Owner review: Commit / Changed files tabs shipped without a background bar; a variant with a subtle bar is in the overnight screenshots (`artifacts/overnight-screens/batch3/details/tabs-with-bar`).

## Activity

- [ ] **P1** **Fork-style entries.** Each row: a short title of action and target (e.g. `Fetch 'origin'`), a one-line human result below ("Already up to date", "3 new commits", "Failed: authentication required") and the time on the right. Drop "completed" and the repository name. The All / User / Background tabs still separate background work.
- [ ] **P1** **Detail pane** keeps the title, the status with full date and time ("succeeded 30 Nov 2026 23:34:31"), the exact command (`$ git fetch --prune origin`) and its output.
- [ ] **P1** **Live progress.** While an operation runs, the detail pane shows Git's current phase, counts and speed, updating the progress line in place instead of piling up repeated lines.
- [ ] **P1** **Readable record.** When it ends, keep a final summary line plus the command and its meaningful output, e.g. "Pushed 15 of 15 objects, average 2.3 MB/s, succeeded", "Pushed 10 of 15 objects, average 1.1 MB/s, cancelled by you" or "…, failed: <reason>". Git Extensions' logs are the reference.

## Menus and tooltips

- [ ] **P1** Owner review: the tooltip review removed every hash tooltip, including in destructive reviews (reset, undo, tag delete, force push). The style guide's target rule asks for the exact SHA on demand; it is still available through Copy SHA and the details pane. Decide whether reviews need it back (as text, not a tooltip).

- [ ] **P1** **Context menu audit:** one style for item order logic, separators, disabled states, shortcut hints on the right, and open/close behavior. Headless tests for open, hover-switch and close.

## Density and type

- [ ] **P1** **Compact buttons.** Reduce toolbar and dialog button inner padding to one compact value.
- [ ] **P1** **Type scale.** Define one small type scale in `workspace_style.rs` (body, small/secondary, section header) and apply it to the sidebar, toolbar buttons, menus, History rows and the details pane. The central header block keeps its two fonts.
- [ ] **P2** **Corner-radius scale** in `workspace_style.rs` (small for chips and buttons, medium for selections and panels), used everywhere. The P1 rounded selected row and tab need at least its first values.
- [ ] **P1** **Review pass** over the whole UI for spacing and text-size consistency in Light and Dark at 100% and 150%, with before/after screenshots for the owner.
- [ ] **P2** **Empty states.** Empty panes (no changes, no stashes, empty repository, no selection) show only the plain gray background: no placeholder text or illustrations.

## Window and settings

- [ ] **P2** **No jump at startup.** The window restores its saved position after settings load, so it can flash at the default spot for a moment first. Keep it hidden until settings load, or read the placement before the first frame.
- [ ] **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
