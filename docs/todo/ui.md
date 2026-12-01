# UI

Owner-reported UI work from the 2026-11-29 inbox and the 2026-11-30 "Shovel UI inbox 2". Rules that apply everywhere (tabs, type and radius scales, spacing, tooltips, icons, badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows. Show the owner before/after screenshots (`scripts/Test-Screenshots.ps1`) for visual changes.

## History rows and ref labels

- [ ] **P1** Owner review: Local Changes, Commit file rows, File History, the Stashes inspector, Reflog and the sidebar now use History's inset rounded selection, with joined blocks for adjacent selected rows (`artifacts/overnight-screens/batch6/selected-rows/{before,after}`). The Stashes inspector rows show the message first, then "stash@{n} · date".
- [ ] **P2** File History at its narrow list width: the author and date text overlaps the avatar.


- [ ] **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.

## Toolbar and icons


- [ ] **P1** Owner review: the Branch icon is Phosphor `git-merge` flipped top to bottom (`BRANCH_GLYPH`), because Phosphor's `git-branch` turns at right angles, not 45°. Plain `git-branch` is a one-line change.
- [ ] **P1** Owner review: Sync, Pull and Push tooltips now say only what the action does, so the Sync state ("no upstream", "push rejected") shows only as the icon color and in the screen-reader name. Decide whether the state needs a visible line.

## Details pane

- [ ] **P1** Owner review: Commit / Changed files tabs shipped without a background bar; a variant with a subtle bar is in the overnight screenshots (`artifacts/overnight-screens/batch3/details/tabs-with-bar`).

## Menus and tooltips


- [ ] **P1** Owner review: the tooltip review removed every hash tooltip, including in destructive reviews (reset, undo, tag delete, force push). The style guide's target rule asks for the exact SHA on demand; it is still available through Copy SHA and the details pane. Decide whether reviews need it back (as text, not a tooltip).


## Density and type

- [ ] **P1** **Review pass** over the whole UI for spacing and text-size consistency in Light and Dark at 100% and 150%, with before/after screenshots for the owner.

- [ ] **P2** An expanded sidebar section with no items ("Stashes 0", "Branches 0" in an empty repository) draws a tiny stray guide-line stub under its header.

## Window and settings

- [ ] **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
