# UI

Owner-reported UI work from the 2026-11-29 inbox and the 2026-11-30 "Shovel UI inbox 2". Rules that apply everywhere (tabs, type and radius scales, spacing, tooltips, icons, badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows. Show the owner before/after screenshots (`scripts/Test-Screenshots.ps1`) for visual changes.

## History rows and ref labels

- [ ] (owner) **P1** Owner review: Local Changes, Commit file rows, File History, the Stashes inspector, Reflog and the sidebar now use History's inset rounded selection, with joined blocks for adjacent selected rows (`artifacts/overnight-screens/batch6/selected-rows/{before,after}`). The Stashes inspector rows show the message first, then "stash@{n} · date".


- [ ] (owner) **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.

- [ ] **P2** Light theme: the commit message box shows no focus border, because `selection.stroke` uses the white selection text color.

- [ ] **P2** Flicker audit 2026-12-05 (0.86.0): the 18 Low findings L1–L18 (one or two frames each) are open; the High and Medium ones are being fixed. Report: ask the orchestrator for `flash-audit.md`, or re-run the audit read-only.

## Toolbar and icons


- [ ] (owner) **P1** Owner review: the Branch icon is Phosphor `git-merge` flipped top to bottom (`BRANCH_GLYPH`), because Phosphor's `git-branch` turns at right angles, not 45°. Plain `git-branch` is a one-line change.
- [ ] (owner) **P1** Owner review: Sync, Pull and Push tooltips now say only what the action does, so the Sync state ("no upstream", "push rejected") shows only as the icon color and in the screen-reader name. Decide whether the state needs a visible line.

## Details pane

- [ ] (owner) **P1** Owner review: Commit / Changed files tabs shipped without a background bar; a variant with a subtle bar is in the overnight screenshots (`artifacts/overnight-screens/batch3/details/tabs-with-bar`).

## Menus and tooltips


- [ ] (owner) **P1** Owner review: the tooltip review removed every hash tooltip, including in destructive reviews (reset, undo, tag delete, force push). The style guide's target rule asks for the exact SHA on demand; it is still available through Copy SHA and the details pane. Decide whether reviews need it back (as text, not a tooltip).


## Density and type

- [ ] (owner) **P2** Review pass leftovers (owner decisions, 2026-12-01): Settings footer is Cancel then Save while other forms put the primary action first; footer button sizes differ (85×29, 70/76×28, 26 high); File History, Stashes and Reflog put Close/Cancel/Refresh bottom left; inspector tab choices (File History History/Blame, Stashes tracked/staged/unstaged) are blue buttons, not `accent_tab`; inspectors show full hashes, temp paths and repeat their title; inspector avatar 44 px vs 28 px in History; list row heights differ (History 23, sidebar 24, Local Changes 22, Reflog 27). Screenshots in `artifacts/overnight-screens/batch7/review/`.




## Window and settings

- [ ] (owner) **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
