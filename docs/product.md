# Product

Shovel is a free, open-source (MIT) Git client for Windows 10/11. Its layout is restrained like Fork, and its everyday actions are practical like Git Extensions. It runs Git for Windows and does not use an AI service. Today it is used by the owner and a five-person Beta group.

## Principles

- Every visible control performs a real Git or tool action and shows its progress and errors. No placeholders.
- Ordinary actions run when you click them, with no trust prompts. Destructive actions ask once and name their exact targets.
- Shovel keeps Git's own protections: hooks, filters, LFS, signing, credential helpers and SSH host checks.
- Closing a tab or view does not cancel accepted work. Shovel will not exit while accepted work is running.
- Users rarely open Settings, so the better or simpler mode is the default. People who want the familiar behavior notice and find the setting, and everyone sees that both options exist.

## Workspace

- Tabs hold repositories (up to 20 restored). They can be reordered by dragging, closed with a middle click, and switched with Left/Right in History. Optional colored markers show whether a tab's worktree is dirty.
- On launch Shovel shows the last saved first screen of history right away and labels it until live data arrives. Restored tabs warm in the background one at a time, only to their first screen. A tab left for 5 minutes keeps only its first screen, selection and scroll position and reloads the rest when shown; a recently left tab keeps its whole history and frees diffs and pictures. Background tabs share a 64 MiB budget, and the least recently used drops to its first screen first. Tabs with running or accepted work keep their data. Activity's "Tab memory" background entry lists each tab's level and size.
- External file and Git changes refresh the affected repository automatically.
- The compact header shows the repository and, below it, the branch with a branch icon. A running Git operation (Fetch, Pull, Push, Sync, Clone, Checkout, Rebase…) rolls in on the name line with its one-word name and muted context such as Git's progress line or Sync's step (fetching, pulling, pushing), for at least 1.5 s; a thin bar on the block's bottom edge shows its progress. Reading history, changes or the sidebar and staging only show a small spinner after the name. Click it to toggle the movable Activity window (a click outside it or Escape closes it), which lists runs Fork-style: the action and its target ("Fetch 'origin'"), a one-line result ("3 new commits", "Already up to date", "Failed: …") and the time. The details show the status with the full date and time, a summary line ("Pushed 15 of 15 objects, average 2.3 MB/s, succeeded"), each command as `$ git …` and its output; a running operation's progress updates in place. It filters All, User or Background runs, for this or all repositories, and removes a selected waiting request, including a waiting automatic fetch; started commands always finish. Its first background entry names the graphics adapter; if the default renderer fails to start, Shovel starts once more with DX12 or OpenGL, preferring the Windows software renderer, and records why.
- Toolbar: Fetch and Sync (or Pull and Push with ahead/behind badges, Settings → Git → Network buttons; a right-click on those buttons or the Sync menu overrides it for one repository), Commit, Open In, and Console (Git Bash). Each Open In or Console start is an Activity entry; a Git Bash console stays open there until it closes, and a closing tool refreshes its repository.
- Menus: File (recent repositories, Settings), Repository, View, Window, Help (shortcuts, release notes, updates).
- File → Clone repository… clones a URL or local path into a new or empty folder and opens it. Its collapsed Options add a shallow depth (fetch can deepen it later), single branch, recursive submodules or bare; they reset every time. A bare clone has no working tree, so it opens no tab and Shovel explains why.
- The Repository menu covers the History filter (Ctrl+F), stash, branch, tag, worktree (new, prune), Apply Patch, Bisect, Git Flow, LFS setup, Git executable, Refresh (F5), Undo Last Commit, Stashes and Reflog.

## History

- All Commits graph in one continuous list. Git streams the whole history in the background; the scrollbar covers every commit from the start, and rows not read yet show as faint bars until they arrive. Resting far past the stream reads that range first (text first, the graph once the stream catches up) when that is faster. Messages are kept for the newest 1,000 commits; a deeper commit's message is read when selected, and interactive rebase starts only within those 1,000. Stashes sit on a gray side lane attached to their base commit. Incoming commits that only exist upstream are muted gray, and the current branch uses the accent color.
- Up/Down select a commit and update its details. Home returns to the newest commit.
- The filter bar is hidden until Ctrl+F or Repository → Filter; it slides down from the top of History and pushes the list down (at once with Windows animations off), with focus in Message. It narrows the list by branch (instead of All Commits), author, message (both ignore case) and file or folder path. Git does the filtering and streams the matches; typing waits briefly and a newer filter cancels the older read. Clear empties it, and "No commits match" offers Clear. The × at its right end or Esc in the bar closes it and returns to All Commits. The bar reads "Filtered" while a filter is active. The bar and its filter are per tab and not kept after restart. Stashes are hidden while filtering; author and message filters draw the graph as plain dots because Git cannot link the matching commits. Finding a sidebar entry the filter hides clears the filter and closes the bar.
- The sidebar has Branches, Remotes, Tags, Stashes, Submodules and Worktrees. Tags, Remotes, Submodules and Worktrees start collapsed; each repository remembers which sections you open. Nothing in the sidebar is selected until you click it; the checked-out branch and worktree are bold. Clicking an entry finds it in history, waiting for the stream if needed.
- A tag's menu pushes that one tag to a chosen remote (never forced; an Activity entry like Push) or deletes it after one review naming the tag and its commit, optionally also on a remote (remote first; the local tag stays if that fails).
- Submodules: a row's menu opens the submodule as a tab, initializes or updates it (optionally recursively), syncs its URL, deinitializes it or removes it. Deinitialize lists the working files it deletes and refuses while the submodule has changes; Remove names the folder, the `.gitmodules` entry and `.git/modules/<name>` it deletes and leaves the removal staged. The section header adds a submodule (URL, path, optional branch; staged, not committed) or updates all recursively. Each is an Activity entry with sign-in prompts.
- Worktrees lists each worktree with its branch or detached commit and main, locked or prunable state. Double-click or the menu opens one in a tab. Remove asks once with the exact path; Git refuses one with changes unless the review's force option, which says what is lost, is chosen. A removed worktree's tab closes. Prune lists the stale entries it forgets.
- The context menu offers copy SHA, checkout, new branch or tag, cherry-pick (reviewed), revert, and Reset Branch to Here (one review with Soft, Mixed or Hard; Mixed is the default).
- Rebase interactively from here… lists the commits from that row to the branch tip, oldest first; a disabled entry says why (detached HEAD, a merge in the range, an operation in progress, a filter). Each row is Pick, Reword, Edit, Squash, Fixup or Drop (P, R, E, S, F, D); drag a row or press Alt+Up/Down to move it. Reword and squash chains get inline message editors, and "5 commits → 3" sums up the result. A leading squash or fixup, or an empty message, disables Rebase; dropping every commit asks once more. With local changes, Stash and Rebase stashes them first. Git runs the plan as an Activity entry; an Edit step or a conflict pauses it in the recovery banner.
- The lower pane has Commit (metadata, message, collapsed file rows with inline diffs) and Changes (file list plus diff).
- Every text diff with more than one hunk has Previous change and Next change buttons (Shift+F7 and F7). A header near the top of the view counts as the current hunk.
- Image diffs: a binary PNG, JPEG, GIF (first frame), BMP or ICO change shows Old and New side by side (only New when added, only Old when deleted), scaled to fit and never past 100%, on a checkerboard, each with its size in pixels and bytes. Local Changes compares index with working file (unstaged) or HEAD with index (staged); commits compare with the parent. LFS images use the local LFS store, or show the pointer with a note. Sides over 32 MiB or that fail to decode say so. Image and Details switch to the binary cards.

## Local Changes and commit

- Opens as a separate Commit window or a sidebar view (Settings → Appearance).
- The commit description box grows with its text, wrapped lines included, taking height from the file lists above, up to half of the Local Changes area (the lists keep at least four rows each); then it scrolls with the caret. It shrinks back to three rows when text is removed, and a restored long draft opens at full height.
- A bar above the file panes filters both lists by path as you type (case-insensitive; headers show "Staged (3 of 20)"; Esc clears it). Hidden files leave the selection, and Stage All and Ctrl+A take only matches.
- The view menu at its right picks Plain list, Tree (collapsible folders, single-folder chains merged, a folder stages as one operation) or Combined list (one list with a staged / partially staged / unstaged check box per path). The choice is app-wide, remembered, and also in Settings → Appearance.
- Up and Down move the file selection (Shift extends it); in Tree, Left and Right close and open folders.
- Lists conflicted, unstaged, untracked and staged files with multi-select (Ctrl, Shift, Ctrl+A). Stage or unstage selected files; hold Shift to act on the whole section.
- Line staging: in a text diff, click a `+`/`−` line (Shift extends, Ctrl toggles, drag selects a range; with the diff focused, Up/Down move, Space toggles, Shift+Up/Down extends). Stage lines, Unstage lines and Discard lines (one review naming the file and line count, starting on Cancel) sit in the diff bar and the line context menu. New, deleted, CRLF and no-final-newline files work; renamed, binary, LFS and filtered files refuse. A diff that no longer matches the index or file is refused, not applied.
- File menu: open, show in Explorer, copy paths, external diff, discard (confirmed), stash selected, ignore, LFS track, save patch, History, Blame.
- Ignore asks where to write the rule: the root `.gitignore` (default), the nearest nested `.gitignore` or a new one in the files' folder, `.git/info/exclude`, or the global excludes file (its actual path). It says who is affected, writes patterns relative to that file's folder and skips rules already in force.
- Commit editor: 72-character guide (50 recommended), Ctrl+Enter to commit, amend, and Commit+Push. Drafts are saved per worktree and survive restarts and failed commits.

## Network

- Fetch, Pull, Push and Sync open their options the first time per repository, then run directly with the remembered choices. The arrow button reopens the options.
- Sync (the default; existing profiles were switched once) fetches, pulls incoming commits with the Pull options, then pushes outgoing ones with the Push options, skipping idle steps. It never pushes after a failed or paused pull and never forces. Its icon is green in sync, yellow with commits to pull or push or after a rejected push, red during a paused merge or rebase, gray when unknown, and spins while running; a "↓2 ↑1" counter shows nonzero counts. Its menu offers Pull only, Push only and Sync options (Pull and Push forms side by side). Without an upstream it reads Publish and pushes with Set upstream.
- A push the remote refuses because it has new commits (Sync, Push only or the Push button) says to pull first and offers Force push (with lease)…; the Sync menu offers it too once the branch and its upstream have diverged. It fetches, then one review names the remote branch, the remote commits that would be removed and the local ones replacing them (ten each, then "and N more"), starting on Cancel. Git pushes only while the remote still holds the reviewed commit; if it moved, nothing is overwritten and nothing is retried.
- Pull options: rebase or merge, with automatic stash on by default.
- Automatic fetch is optional (10–3600 s) and never touches the worktree.
- Sign-in uses Shovel's own askpass prompts, Git Credential Manager and SSH agents.

## Recovery and conflicts

- A banner above History shows a paused merge, rebase, cherry-pick or revert, with Resolve, Continue (once conflicts are verified clear) and Abort (confirmed). A paused rebase also offers Skip (confirmed), and one stopped at an Edit step names the commit to amend. Continuing an interactive rebase still uses the messages its plan prepared.
- The conflict view shows two source cards with verified commit and author details. Pick one side, or both to open the configured external merge tool. An optional text editor is available.
- Repository → Reflog… opens a modeless window listing what Git recorded for HEAD, or a chosen local branch, 200 entries per page: local time, the action (commit, checkout, reset, rebase…), short SHA and subject. Commits no branch, remote branch or tag reaches are marked Lost. Selecting a row shows the commit and its files. Create branch here… names a new branch at the commit and never replaces an existing one; Check out (detached)… uses the checkout review with its local-changes choices and starts on Cancel; Copy SHA copies the full SHA. The window refreshes when the repository changes.

## Files and inspection

- Historical files: open a read-only copy, external diff, show in Explorer, reset the working file to a revision (reviewed), Save as, File Tree, History and Blame.
- File History windows are modeless and independent, with a timeline, one continuous revision list (streamed; the newest 20,000 commits for very long histories) and diffs.
- The Stashes inspector shows full stash contents and comparisons, with Apply, Pop and Drop.

## Settings and updates

- Settings categories: Appearance (Light/Dark, accent, scale 70–200%, commit layout), History and avatars, Diff, Git, Git identity, Tools, Updates.
- Updates: Shovel checks its channel (Beta or Stable) at startup and hourly. **Update Shovel** downloads, verifies and restarts only after you approve, and waits for running work first.
