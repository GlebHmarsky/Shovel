# Optimistic UI: showing results at once for stash, branch, tag and Commit

## How it works

Stage, Unstage and Discard already work this way (0.83). Shovel keeps two pictures:
- the last state Git actually reported;
- the screen, which is that state with your pending actions drawn on top.

Every request is checked against the real state, never against the screen. When Git finishes, its own result replaces the drawn change. If Git fails, the drawn change is dropped and the error shows.

The same model extends to branches, tags and stashes (in the sidebar and History) and to Commit.

## Rules that apply to every operation

- **Shown at once, confirmed later.** A drawn change stays until a real read shows the result or the action fails. It never blanks in between.
- **Nothing drawn is saved or acted on.** Entries still being created get no right-click menu; their tooltip says "Creating…".
- **Queued work waits visibly.** For example, "Pull: waiting for stash" shows in three places: the header's second line, the Pull button's tooltip, and Activity.
- **Accepted work always finishes.** Shovel refuses to exit while it runs.

## Per operation

### Stash push
- **Shown at once:** the affected rows stay in Local Changes, dimmed and marked "being stashed". They can't be staged, discarded or edited. "Stashing…" appears at the top of the sidebar's Stashes.
- **When Git finishes:** the rows leave and the stash entry takes its real name.
- **If it fails:** the rows become editable again, the entry goes away, and the error shows.
- **If it partly fails** (the stash was saved, but another program holds some files): Shovel shows the real state. The stash exists, and the leftover files show normally, with a warning that the stash also holds them. Nothing is undone blindly.

### Stash drop
- **Shown at once:** the entry leaves the sidebar.
- **If it fails:** the entry comes back with the error.
- **Queued drops:** Shovel finds each stash by its commit hash, not its number, because the numbers shift.

### Branch create
- **Shown at once:** the name appears in Branches, muted, with "Creating…". Its label shows on the start commit in History.
- **If it fails:** both go away with the error, for example "already exists".

### Branch rename
- **Shown at once:** the new name replaces the old one everywhere, including the header if it's the current branch.
- **If it fails:** the old name comes back.
- **If it partly fails** (renamed, but its settings such as the upstream weren't moved): the real state shows, with a warning.

### Branch delete (after the existing confirmation)
- **Shown at once:** the label disappears.
- **If it fails:** it comes back with Git's reason, for example "not fully merged".

### Tag create
- **Shown at once:** the label appears on its commit and in Tags, muted.
- **If it fails:** it disappears with the error.

### Tag delete (after confirmation, optionally on a remote too)
- **Shown at once:** the label disappears.
- **If it partly fails** (deleted on the remote but kept locally, or the other way round): the real state shows, and the error says which one failed.

### Commit
- **Shown at once:** the staged files leave and the message box clears. A temporary top row appears in History:
  - your subject and your name,
  - "now",
  - "Committing…" where the hash would be,
  - a hollow dot on the graph.
- **When Git finishes:** the dot fills in and the hash appears.
- **If it fails** (for example a hook refuses it): the files and the message come back, with the error under the diff. If you've already started typing a new message, the failed one goes to Recent messages instead of overwriting what you typed.
- **If a hook changes files and the commit still succeeds:** the real file list shows afterwards.
- **Commit and Push, where the commit works but the push fails:** the commit stays; only the push shows an error.

### Not included (they show real progress instead)
Stash apply and pop, pull, sync, merge, rebase, cherry-pick, revert, checkout.

## Owner's decisions (2026-12-05)

1. A failure stops every queued request in that repository, as today.
2. Amend stays as it is today.
3. No tag rename.
4. Commit stays greyed out while one is pending.

## Follow-ups (shipped in 0.91.0)

- [ ] P1 (owner): Try the header's "Pull: waiting for Create stash" line in 0.91.0 and decide whether it stays; the first answer was "no need", then "let's test it once". To remove it: drop `Busy::waiting`/`waiting_in`, `header_waiting`, `show_waiting`, `HeaderWaitingFor` and the `header-waiting` scene; the tooltip and Activity text stay.
- [ ] P2: While the temporary "Committing…" row is drawn, keyboard scroll targets below HEAD are one row off.
- [ ] P2: A branch-only History filter can still show the temporary commit row; pass the real filter state to `history_rows`.
- [ ] P2: A failed stash shows a generic line in Local Changes; carry Git's error text from the scheduler record.
- [ ] P2: Test a partial branch rename (renamed, upstream config not moved).
- [ ] P2: Stage, Unstage and Discard record no hand-off, so a queued branch or network action after them is checked against the click-time state.
