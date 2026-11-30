# UI

Owner-reported UI work from the 2026-11-29 inbox. Rules that apply everywhere (status badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows.

## History rows and ref labels

- [ ] **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.

## Header

Owner decision 2026-11-29: staging, unstaging, history loading, locating a commit and "Reading changes" never roll the header.

## Local Changes

Owner requests 2026-11-30.

- [ ] **P1** **Description grows with its text.** The commit description box gets taller as lines are added (including wrapped lines), taking room from the file lists, up to a sensible cap; then it scrolls. Shrinks back when text is removed. Measure the current text on open too, so a restored long draft opens tall.
- [ ] **P1** **File list view modes.** Add a mode menu button at the right of the Unstaged/Staged header: Plain list (default, today's view), Tree (folders collapsible, files under them, like Fork's tree), and Combined list (one list of staged and unstaged). Room for more modes later. Staging, selection, multi-select and keyboard work the same in every mode.
- [ ] **P1** **File filter.** A search box at the left of that header filters both lists by path as you type (plain text; regex optional later).
- [ ] **P1** **Remember the mode.** The chosen view mode persists between sessions (app setting, not per repository unless that turns out wrong).
- Do not add the "collapse all" arrows or the ignore (eye) button seen in Fork's header; only the search box and the mode menu.

## Settings

- [ ] **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
