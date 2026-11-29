# UI

Owner-reported UI work from the 2026-11-29 inbox. Rules that apply everywhere (status badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Rows marked **ask the owner** need the owner's answer before building.

## Local Changes diff layout (critical)

- [ ] **P0** The Local Changes text diff shows raw Git headers (`diff --git`, `index`, `---`, `+++`) in large empty gaps, the changes start far down the pane, and the "1 added · 1 removed · sizes" summary floats alone. Target (Fork): a thin header bar with file icon, name, the small summary and compact view toggles; diff content top-aligned under it; each hunk starts with its `@@ … @@` line in a subtle color; a compact two-column line-number gutter; red/green lines in monospace at normal line height. Done when a headless test shows the first hunk line within one line height of the pane top and no `diff --git`/`index` lines.

## Local Changes and commit editor

- [ ] **P1** Remove the Untracked subgroup inside Unstaged: new files join the one Unstaged list with modified and deleted files, marked only by their badge, sorted by path.
- [ ] **P1** The commit message editor leaves a large empty gray area (about 200 px) below the Commit button. End the block with normal padding in sidebar Local Changes and the Commit window at several heights; add a layout assertion.

## File status badges

- [ ] **P1** One shared status badge component (see the style guide), used in Local Changes, Commit details, the Changes tab, the Stashes inspector and File History. Today Local Changes shows a plain `M`/`+` and Commit details a misaligned green `+`.

## History rows and ref labels

- [ ] **P1** Regression: the accent colors the current branch's ref label. Restore green for local branches (including the current one) and the red outline for remote branches. The accent stays on checked options, primary buttons and the current branch's graph line only.
- [ ] **P1** Tag labels: a muted, slightly blue-violet color like Fork's. Pick a first version; the owner reviews it.
- [ ] **P1** Stash labels keep a distinct neutral color, separate from branches and tags.
- [ ] **P1** Label text sits low and left in its chip and touches the border. Center it with even padding at 100% and 150%.
- [ ] **P1** **Ask the owner** (show a proposal first): crowded ref labels shrink and get cut off. Proposal: never shrink a label; show whole labels in priority order (current, local, remote, tags); merge a local branch and its remote on the same commit into one label with a remote marker; collapse the rest into a `+N` chip with a tooltip and a click list; fixed row height, labels capped at about 40% of the row.
- [ ] **P1** Settings → History → **Commit description in list**: **Marker** (default, owner confirmed) shows a small ↩ after the subject when the commit has a body; **Inline** shows `-` plus the body joined into one pale gray line, cut with an ellipsis at the author column. The subject is never truncated for the description; row height stays fixed. Keep the body in the details pane and tooltip.

## Sidebar ordering

- [ ] **P1** Branches: default branch (master/main) first, then other local branches by newest tip commit.
- [ ] **P1** Remotes: in each remote, the default branch first, then branches by newest tip commit.
- [ ] **P1** Tags: newest first (by tag or target commit date).
- [ ] **P1** Stashes: newest first. Submodules keep their alphabetical order.

## Header

- [ ] **P1** The central header block (repository and branch) merges with the repository selector. Add style-guide spacing; check normal and compact sizes, Light and Dark.
- [ ] **P1** A menu button (three lines) in the corner of the central header block, like Fork. It opens only the Activity history, exactly like clicking the block (no Fetch/Pull/Push); hover, pressed, focus states and an accessible name. The whole-block click keeps working.
- [ ] **P1** Fork-style operation transition, replacing today's tucked-away operation text. The header block is a fixed-size clipped viewport: idle shows the repository with the branch below; busy shows the running operation ("Pulling origin/master…") with a spinner. On start the idle content rolls up and out and the busy content rolls in from below, ease-in-out, about 1 s (the owner tunes it); it rolls back when the last operation ends. Background work (automatic fetch) shows in a quieter style; user operations win.
- [ ] **P1** Transition rules: keep busy visible at least about 0.5 s; between back-to-back operations switch the text in place instead of rolling; show "+N queued" when several wait.
- [ ] **P2** On failure, roll back to idle and show the error in a modal. With Windows "reduce animations", cross-fade or switch instantly.

## Messages and tools

- [ ] **P1** Open In → a tool without a configured path (e.g. Rider) puts "Application not found…" as undismissable text in the header. Show it in a `show_dialog` modal (close button, Escape, OK) with an **Open Tools settings** button next to OK (owner approved) that opens Settings → Tools.
- [ ] **P1** Replace the hand-drawn toolbar icons (aliased Fetch/Pull/Push arrows, tangled Branch icon, unfinished Open In square) with one open-source set, Phosphor or Lucide (owner approved), crisp at every scale, its license in the third-party notices. Open In matches Fork: a curved forward arrow (↪) with "Open in" below and a small dropdown chevron.
- [ ] **P2** The Console icon comes from the same set.

## Settings

- [ ] **P1** Accent color: a row of small color circles instead of the dropdown, with selected, hover and focus states and an accessible name per color.
- [ ] **P1** Apply the accent live while Settings is open; Cancel reverts to the saved accent, Save keeps it.
- [ ] **P1** Bring back the muted orange that was the default on 2026-11-28 (find it in the history of `workspace_style.rs`) as the new default; keep the current vivid one as **Bright Orange**.
- [ ] **P1** Bug: Settings → Git identity shows empty Name and Email although global `user.name`/`user.email` exist. Load them off the UI thread when the page opens.
- [ ] **P1** Remove **Load Global Identity** and **Apply Global Identity**: the fields show the global identity and the normal Save writes it, keeping the protection against values changed outside Shovel. Label the scope: "Global Git identity (applies to all repositories without their own setting)". Global only for now.
- [ ] **P1** **Ask the owner** before building: a commit refused for a missing identity. No placeholders and no arguing with Git; idea: the error offers a button that opens Settings → Git identity. Agree the exact flow first.
