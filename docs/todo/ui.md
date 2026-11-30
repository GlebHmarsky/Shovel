# UI

Owner-reported UI work from the 2026-11-29 inbox and the 2026-11-30 "Shovel UI inbox 2". Rules that apply everywhere (tabs, type and radius scales, spacing, tooltips, icons, badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows. Show the owner before/after screenshots (`scripts/Test-Screenshots.ps1`) for visual changes.

## History rows and ref labels

- [ ] **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.
- [ ] **P1** **Selected row rounded.** The selected History row is a rounded rectangle inset a few px left and right; hover stays full width, edge to edge. Graph and text don't move.
- [ ] **P2** Same selected-row style for other lists where it fits (Local Changes files, sidebar, Commit file rows, File History, Stashes inspector). Propose, owner reviews.
- [ ] **P1 Bug** **Incoming graph color.** On incoming commits the graph dot and line are a lighter gray than the text. Use the same darker muted gray as the commit text and author.
- [ ] **P1** **Incoming ref labels keep their colors.** Tags, local and remote branches and other refs on incoming commits are never grayed out; `origin/master` keeps its bright red outline.
- [ ] **P1** **Commit hover card.** Replace the History commit tooltip with a small card: author picture and name, subject large, description smaller and muted, friendly date. No hash, UTC offset or ref paths.

## Header

Owner decision 2026-11-29: staging, unstaging, history loading, locating a commit and "Reading changes" never roll the header.

- [ ] **P1** **Two levels.** Quick housekeeping (history refresh, status scans, cache reads) never rolls the header; it shows only a small spinner next to the project name. Real Git operations (Fetch, Pull, Push, Sync, Checkout, Rebase, Clone and similar) roll.
- [ ] **P1** **Only the project-name line rolls.** The name slides up and the operation text with its spinner slides in on that line; the branch line below stays fixed and visible.
- [ ] **P1** **Branch icon in the header,** before the branch name, the same icon as the toolbar Branch button.
- [ ] **P1** **Readable names.** The rolled-in line leads with the operation's one-word button name (Fetch, Pull, Push, Sync), then small muted context as width allows (e.g. "background, origin", or Git's current progress line for Pull and Push). Never "Automatic fetch …". Stays at least ~1.5 s (tunable) even if the operation finished sooner.
- [ ] **P1** **Sync shows its step:** "Sync" with muted context "fetching" → "pulling" → "pushing", switching in place without re-rolling.
- [ ] **P1 Regression** **Progress bar.** A thin bar along the bottom edge inside the header block's fixed frame. Real progress where Git reports it (counting and receiving objects for fetch, pull and clone; writing objects for push; LFS counts and bytes), otherwise an indeterminate sliding bar. Shown for Pull, Push, Sync, Clone and LFS; for Fetch only after about 1 s.

## Toolbar and icons

- [ ] **P1 Bug** **Sync icon overlaps.** The Sync icon is built from overlapping semi-transparent shapes, so the gray state shows darker seams. Every icon must be one shape (or flattened) so any color, including translucent gray, renders evenly.
- [ ] **P1** **New Sync glyph:** two solid filled arrows in the tilted style of the Fetch icon (keep Fetch as is), one down and one up. Color follows the Sync states (green, yellow, red, gray).
- [ ] **P1** **Branch icon redesign.** Use Phosphor's git-branch (or the closest Phosphor glyph) as-is: vertical main line with two nodes and the branch leaving at about 45° up-right to a third node, like Fork. Use it on the toolbar Branch button, the header branch label and everywhere else a branch icon appears.
- [ ] **P1** **Icon audit.** List every icon in the UI and replace remaining hand-drawn ones with Phosphor icons used as-is, so the UI shares one style. Add a headless check that renders each icon normal, disabled/gray and accent at 100% and 150% to catch overlap artifacts.
- [ ] **P1** **Toolbar tooltips:** one short line on what the action does. Fetch "Check the server for new commits without changing your files"; Pull "Download new commits into this branch"; Push "Upload your commits to the server"; Sync "Download new commits, then upload yours". No counts (the button shows them), "ahead/behind" or ref paths.

## Repository tabs strip

- [ ] **P1 Bug** **Seam.** Two thin divider lines and an 8–16 px empty gap sit between the tabs strip and the workspace. Remove both.
- [ ] **P1** **Active tab flows into the workspace,** like Fork: the selected tab uses the workspace (sidebar) gray and has no bottom border; inactive tabs stay on the darker strip. Light and Dark.
- [ ] **P1** **Only the selected tab is rounded,** top two corners only; its bottom stays square. Inactive tabs stay square in one row. The strip's own near-black background shows behind the rounded corners, never another color. Light and Dark.
- [ ] **P1** **Thinner strip** with smaller text, still full width.
- [ ] **P1** **Marker color shows the current choice.** In the tab's right-click color picker, ring the chosen marker color like the selected accent swatch in Settings → Appearance (one shared swatch component for both). With no marker, "no marker" gets the ring.

## Sidebar

- [ ] **P1** **Collapsed by default:** Worktrees, Submodules, Tags and Remotes start collapsed; Branches and Stashes keep their current default. A section the user expands or collapses keeps that state per repository.
- [ ] **P1 Bug** **No automatic selection on open.** On load the sidebar highlights a Worktrees entry (often the only one). Nothing in the sidebar is selected until the user clicks it; only History highlights HEAD.
- [ ] **P1** **Rows touch.** Remove the gap between sidebar rows (stashes especially, and all lists) so a multi-selection reads as one continuous block, like Fork. Keep a little inner padding so labels aren't cramped.

## Local Changes

- [ ] **P1 Bug** **Section headers full width.** The Unstaged and Staged header bars are inset at the sides; make each span its pane edge to edge.
- [ ] **P1 Bug** **Stray divider.** A visible divider above Staged can't be dragged.
- [ ] **P1** **Staged header is the splitter.** Remove that divider; the Staged header's top edge resizes Unstaged vs Staged, sitting flush against the Unstaged list with no extra line or gap. Vertical-resize cursor on hover, saved proportion, sensible minimum for both lists.

## Details pane

- [ ] **P1** **Commit / Changed Files are real tabs,** like Fork: text-only labels in one row at the top of the details pane, active one in the accent color with an accent underline, inactive muted with no background, no button boxes. Prefer no extra full-width bar; show the owner both variants.
- [ ] **P1** **Message readability.** In the Commit tab, a thin separator between the author/date header and the message, and a clear left inset (larger than now) for the message. The message starts at exactly the same position for every commit, so arrowing through commits keeps the eye in one place.

## Activity

- [ ] **P1 Bug** **All / User / Background** use a hard-coded blue instead of the Appearance accent. Restyle them with the shared tab component (see the style guide).
- [ ] **P1** **Fork-style entries.** Each row: a short title of action and target (e.g. `Fetch 'origin'`), a one-line human result below ("Already up to date", "3 new commits", "Failed: authentication required") and the time on the right. Drop "completed" and the repository name. The All / User / Background tabs still separate background work.
- [ ] **P1** **Detail pane** keeps the title, the status with full date and time ("succeeded 30 Nov 2026 23:34:31"), the exact command (`$ git fetch --prune origin`) and its output.
- [ ] **P1 Bug** **Collapses after User tab.** After switching to User, the Activity window can't be resized downward and collapses into a thin strip under the header. Keep its size stable across tabs and content, with the saved size and a sensible minimum.
- [ ] **P1** **Light dismiss.** A click anywhere outside the Activity window or Escape closes it, like a context menu; remove its × button. It stays movable.
- [ ] **P1** **Live progress.** While an operation runs, the detail pane shows Git's current phase, counts and speed, updating the progress line in place instead of piling up repeated lines.
- [ ] **P1** **Readable record.** When it ends, keep a final summary line plus the command and its meaningful output, e.g. "Pushed 15 of 15 objects, average 2.3 MB/s, succeeded", "Pushed 10 of 15 objects, average 1.1 MB/s, cancelled by you" or "…, failed: <reason>". Git Extensions' logs are the reference.

## Menus and tooltips

- [ ] **P1 Bug** **Menu bar close.** After clicking a top menu, hover-switching to other menus works, but sometimes a click outside or on the same title doesn't close the open menu. One click outside, on the title, or Escape always closes it.
- [ ] **P1** **Context menu audit:** one style for item order logic, separators, disabled states, shortcut hints on the right, and open/close behavior. Headless tests for open, hover-switch and close.
- [ ] **P1** **Tooltip review.** Check every tooltip against the style-guide rule; delete ones that only repeat the visible label. Technical detail stays available elsewhere (details pane, Activity).

## Density and type

- [ ] **P1** **Compact buttons.** Reduce toolbar and dialog button inner padding to one compact value.
- [ ] **P1** **Type scale.** Define one small type scale in `workspace_style.rs` (body, small/secondary, section header) and apply it to the sidebar, toolbar buttons, menus, History rows and the details pane. The central header block keeps its two fonts.
- [ ] **P2** **Corner-radius scale** in `workspace_style.rs` (small for chips and buttons, medium for selections and panels), used everywhere. The P1 rounded selected row and tab need at least its first values.
- [ ] **P1** **Review pass** over the whole UI for spacing and text-size consistency in Light and Dark at 100% and 150%, with before/after screenshots for the owner.
- [ ] **P2** **Empty states.** Empty panes (no changes, no stashes, empty repository, no selection) show only the plain gray background: no placeholder text or illustrations.

## Look

- [ ] **P2** In Light, the tab strip band turns almost black behind a modal's dimming (seen in screenshots). Check against the real app and match the rest of the dimmed window.

## UI scale

- [ ] **P1 Bug** **Added badge at 130%.** The green `+` badge renders like a rotated ×. Draw status badges as crisp vector shapes aligned to the pixel grid (see the style guide).
- [ ] **P1** **Scale in 1% steps.** Settings → Appearance → Scale accepts any value in 1% steps within the supported range (e.g. 125%).
- [ ] **P1** **Ctrl+Plus / Ctrl+Minus** keep 10% steps and snap to the nearest multiple of 10 (125% → 130% up, → 120% down). Both save the same setting.

## Window and settings

- [ ] **P1 Bug Regression** **Window position not restored.** The main window reopens at a slightly different spot each launch, usually near the top-left, even when closed normal-size on the primary monitor. Restore saved position, size, monitor and maximized state (`window_geometry.rs`); fall back to the primary monitor's work area when the monitor is gone or the position is off-screen. Suspect a caption/DPI offset applied on every save, or the OS default position. Test repeated close/reopen cycles (identical position) and a second monitor.
- [ ] **P1** **Automatic fetch every 5 minutes.** Default interval 300 s instead of 60 s for new profiles; existing profiles that never changed it move to 5 minutes once; an explicit choice is kept.
- [ ] **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
