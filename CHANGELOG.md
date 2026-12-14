# Changelog

## Rust 1.0.0 - 2026-12-14

- Shovel 1.0: the first release numbered 1.0, with everything from 0.96.3 and no change in behavior. It is the next Shovel Stable.

## Rust 0.96.3 - 2026-12-13

- History, the sidebar, Local Changes and long diffs do less work per frame: author pictures, branch and tag labels, sidebar sections and diff colours are no longer recomputed for every row on every frame (a 22,000-commit History frame takes about 1.4 ms instead of 1.5 ms).

## Rust 0.96.2 - 2026-12-13

- An interactive rebase plan refused before Git starts (the branch moved, local changes appeared) reopens the editor with your typed messages and the reason, instead of losing them.
- Escape while renaming a workspace cancels the rename and keeps the old name; it used to save the typed name.
- In a single-branch clone, a branch whose upstream lies outside the fetch refspec now shows ahead/behind counts, and Fetch, Pull, Push and Sync work against it.

## Rust 0.96.1 - 2026-12-13

- Internal cleanup with no visible change: Git object ids are checked by one shared rule, settings and drafts are saved by one shared all-or-nothing writer, and stricter code checks are on.

## Rust 0.96.0 - 2026-12-13

- Errors and refusals (the tab limit, a paused operation, a chooser still open when closing, a Git selection failure and the like) open a dialog with OK instead of a red line under the toolbar. Several queue in order, Enter or Escape closes each, and their text can be copied.
- While Shovel waits to close, its message sits over the bottom of the window and no longer moves the layout, and it goes away once nothing waits.
- A failed repository init or clone is reported once, in its failure dialog.

## Rust 0.95.2 - 2026-12-13

- Closing Shovel while work finishes no longer spins the processor: the window used to repaint back to back for as long as the wait lasted, and now draws about three frames.
- Shovel no longer repaints 20 times a second while the sidebar, remotes or ahead/behind counts load, or after a Pull or Sync in a closed tab; each wait ends when its work does.
- Switching back to Shovel no longer rechecks every tab: a tab whose repository is watched and was read in the last 30 seconds is left alone.
- Git LFS checks of several open repositories no longer stop after the first one or two for an hour.
- A closed tab forgets its last fetch time and counts.

## Rust 0.95.1 - 2026-12-12

- Long diffs stay smooth while the pointer moves over them: a 20,000-line diff draws a frame in about 0.1 ms instead of 0.8–1.5 ms.
- The historical files window opens and scrolls smoothly over very large trees: 100,000 files went from about 56 ms per frame (and 181 ms to open) to under 0.2 ms.

## Rust 0.95.0 - 2026-12-12

- The interactive rebase editor asks before discarding commit messages you edited, whether you press Escape, × or Cancel.
- Escape in Stashes, File History, Reflog and the Commit window first closes an open menu or leaves the text field you are typing in; the next Escape closes the window.
- Every destructive confirmation uses the red button: drop stash, delete branch or tag, force push, Hard reset, remove remote, worktree or submodule, discard conflict edits and drop all commits.
- Enter in a form's last text field runs its action: New branch, Add remote, Create branch from Reflog and the Repository menu forms.
- "Shovel needs attention" is a standard dialog: it starts on its offered action (Force push, Set identity), Close is beside it, and Escape closes it.
- New branch and the Stashes options use Shovel's own checkboxes; Manage Remotes keeps Remove remote apart on the left, with Save and Cancel on the right.
- File → Open… is disabled at 20 tabs, and no other way of opening a repository goes past the limit.
- View → Refresh history shows F5 and File → Close tab shows Ctrl+W, as the tab menu does. The patch file pickers name their file types.

## Rust 0.94.7 - 2026-12-12

- History, the sidebar and the details pane stay smooth with thousands of commits, branches, tags or changed files. Drawing a frame takes about 1–2 ms instead of 7–30 ms (measured: 22,000 commits 6.8 → 1.4 ms, 5,000 refs 9.5 → 1.1 ms, a commit of 10,000 files 25.5 → 0.6 ms).
- An expanded file's diff on the Commit tab scrolls inside a box one pane high, so the file list below stays reachable.

## Rust 0.94.6 - 2026-12-12

- Blame opens files of more than about 12,000 lines instead of showing an error.
- Local Changes opens when the last commit's message is over 64 KiB or a merge message is not UTF-8.
- The recent-messages list looks through the newest 5,000 commits, so it stays fast in very large repositories.
- When Git LFS cannot download a discard's files in one batch, Activity says why.
- Cherry-pick previews start 6 fewer Git processes, and Stash Drop and Pop one fewer.

## Rust 0.94.5 - 2026-12-12

- A remote with several URLs (or none) no longer blocks Fetch, Pull, Push and Sync for the repository's other remotes; only actions that use that remote are refused.
- Pull with rebase no longer fails after downloading when the incoming commits add many thousands of files.
- Fetch follows the remote's configured fetch refspec, so a single-branch clone keeps fetching only its branch. A refspec that writes anywhere else, such as a mirror's, still fetches every branch into the remote's own folder, so local branches are never overwritten.

## Rust 0.94.4 - 2026-12-12

- No change in the app itself. After `Measure-Performance.ps1`, Git in the same terminal uses your own configuration again instead of a deleted test one.
- Stable promotion and payload builds find the built programs wherever Cargo put them, instead of a possibly stale copy.
- Tests no longer fail on a busy computer because a wait was too short, and tests no longer read your own Git configuration. `Test-Slow.ps1` shows compiler errors and forgets the times of deleted tests.

## Rust 0.94.3 - 2026-12-12

- Any workspace can be removed, Work and Home included, as long as one remains. Removing one asks first, says how many repository tabs close, and, if it is the open one, which workspace Shovel switches to.
- Drag workspaces up and down in the Workspaces window (or press Alt+Up and Alt+Down) to set their order; the toolbar menu follows it.
- Work and Home are created only the first time. Shovel never adds them back to a list you changed.

## Rust 0.94.2 - 2026-12-12

- The sidebar starts with the repository's name and a gear button that opens its Repository settings, the same window as right-clicking its tab.
- A search button at the right end of the History row (or beside the gear when History and Local Changes are not in the sidebar) opens the History filter, just like Ctrl+F.
- The History filter has a File name field: type part of a file's name, such as "Player", to list the commits that changed any file whose name contains it, in any folder. With a path filled in too, only files under that path count.

## Rust 0.94.1 - 2026-12-12

- Workspaces: the Workspaces button at the right end of the toolbar shows the open workspace and lists every workspace to switch to. Each workspace keeps its own open repository tabs, so switching closes this set and opens the other one (work already running in a closed tab still finishes).
- Configure… opens the Workspaces window: + adds a workspace, double-click or F2 renames it, − removes it. Put a "/" in a name to group workspaces in a folder ("Clients/Acme"); folders show as submenus.
- Every profile has Work (open by default, holding the tabs you had) and Home. They can be renamed but not removed.
- "Show workspace name in title bar" puts the open workspace's name at the top of the window and in the taskbar title.

## Rust 0.94.0 - 2026-12-12

- When a stash comes back with conflicts (after Sync, Pull or Pop), an orange band above History says so, with a Resolve button that opens the conflicted file.
- While any file is unresolved, the sidebar's Local Changes row and the toolbar's Commit button show an orange warning triangle.
- The bar for a paused merge, rebase, cherry-pick or revert is easier to notice: taller, larger text, a warning sign and a colored background, orange while it needs you and green once conflicts are resolved. It now says whether files still need resolving or you can continue.
- Resolve is orange and Continue is green, in the bar and in the Commit footer.

## Rust 0.93.0 - 2026-12-11

- History rings the checked-out commit's dot, so you can see where you are on any branch.
- On a detached HEAD (a commit checked out, not a branch), that commit's row also leads with an amber "Detached" label pointing at the ring. The header's second line shows the same label and the commit's short SHA where the branch name would be. Hover it for what a detached HEAD means.

## Rust 0.92.8 - 2026-12-11

- When another program has a file open (a level open in a game editor, say) and Pull, Sync or their rebase needs to replace it, Shovel asks "Couldn't write <file>, another program may be using it. Try again?". Close the file there and choose Yes: Git carries on where it was. Git waits until you answer.
- No stops cleanly: Shovel ends what Git left half done and puts your branch, staged changes and local changes back as they were before the Pull. The notice names the file. If some file cannot be put back, your local changes stay in the stash list as "autostash" and are never lost.
- A rebase that a file in use stopped before it began (only its autostash left, so Git could neither continue nor abort it) now shows "A rebase stopped before it began". Abort puts your local changes back. Continue is not offered there.
- "Finish or abort the paused Git operation first" now says where: Continue or Abort in the bar above History.

## Rust 0.92.7 - 2026-12-10

- Screen readers read the commit SHA in History details as "SHA" followed by the hash, not the bare hash.

## Rust 0.92.6 - 2026-12-10

- Repository settings: right-click a repository tab, or choose Repository → Repository settings…, to change settings for that repository only. Its title names the repository, so you always know which settings you are changing.
- Each setting there starts as "Same as app (…)". A setting you change for the repository gets an accent bar and a Reset link.
- Per repository: tab color and pull/push counts; automatic fetch and how often; Pull rebase or merge, auto-stash, push all tags, fetch from all remotes; Sync or separate buttons; LFS status; the commit name and email (saved in the repository's own Git configuration); the author-picture server; the merge tool.
- Sign-in shows each remote's host, whether Git reaches it by HTTPS, SSH or a local folder, and which credential helper keeps your sign-ins. It never shows or changes a password.
- In Settings, a setting's tooltip says when some repositories use their own value.

## Rust 0.92.5 - 2026-12-10

- Settings has eight pages: General, Local Changes, History, Diff, Network, Git identity, Tools and Updates. Commit layout and the file view moved to Local Changes; fetch, the toolbar buttons and LFS status are under Network.
- Network sets what Fetch, Pull and Push start with in a repository where you have not chosen yet: rebase or merge, stash local changes automatically, and push all tags. A choice you make in a repository's form is still remembered for that repository.
- Local Changes has "Show messages from all repositories" and a new "Keep text you typed and cleared", off by default, which lists cleared commit-box text in Recent messages as "Not committed".
- Tools: each Open in application shows the program Shovel found in grey and has a Browse… button. "Merge conflicts with" lists Git's own setting, the merge tools installed on this computer (Visual Studio Code, Rider, Visual Studio, WinMerge, KDiff3, Beyond Compare, Meld, P4Merge, TortoiseGitMerge), another Git tool, or a custom command.

## Rust 0.92.4 - 2026-12-10

- Settings explain each option in a tooltip when you point at it, instead of paragraphs of grey text, and leave more room between settings so each one reads as its own.
- Quick choices are dropdowns: Color theme, Local Changes files (the same items and icons as the Local Changes menu), Diff default layout, update channel, and how often to fetch automatically (1 minute to 1 hour).
- Save comes before Cancel in Settings, as in every other Shovel form, and slider tracks stand out from the page in Dark and Light.
- History → Commit description shows the same icon History draws. Author pictures: the server address field sits under "From the repository's server" and works for any host, not only Gitea.
- A new installation from the Shovel Stable installer starts on Shovel Stable, and one from the Beta installer on Shovel Beta. An existing installation keeps its channel.

## Rust 0.92.3 - 2026-12-09

- Commit message hints offer changed files by name only, without folders or extension: `Source/Game/PlayerController.cpp` is suggested as `PlayerController`, and `Foo.cpp` with `Foo.h` as one `Foo`.
- Ctrl+Space opens the commit message hints at the caret, in the subject or the description, even before two letters are typed.

## Rust 0.92.2 - 2026-12-09

- The commit description starts one row tall and grows with each line you type, wrapped lines included, up to about 8 rows or the height you drag its top edge to, then scrolls. Deleting text shrinks it again.
- The faint guide at column 72 of the commit description is back.
- Shovel no longer uses CPU, GPU or Git while it sits idle. A text caret stops blinking after a few seconds without typing, as in other Windows apps, and tab markers update from the repository's own change notifications instead of running Git every 15 seconds.

## Rust 0.92.1 - 2026-12-09

- The commit description is one full-width field again, with no line at column 72, and the first letter you type sits exactly where the placeholder was, in both the subject and the description.
- A Commit, Stage or Unstage button that can't run greys out as a whole. Its arrow still opens the menu and lights up on its own when you point at it.

## Rust 0.92.0 - 2026-12-09

- Repository › Git LFS › Prune LFS objects frees old local Git LFS copies through the repository's queue, never beside a pull or checkout, with progress in the header and the space freed in Activity.
- When old LFS copies take at least 30% more space than a repository needs, a small toolbar bar shows the cache size with a one-click Prune. Shovel checks about once a day in the background and never prunes by itself.
- New Settings › Git option "Always show LFS status" keeps the LFS sizes in the toolbar.

## Rust 0.91.6 - 2026-12-09

- Stage, Unstage and Commit are split buttons: their chevrons offer Stage All, Unstage All, Commit and Push, and the new Commit and Sync (commit, then fetch, pull with rebase and push), so nothing depends on holding Shift.
- When Commit and Push is refused because the remote has new commits, it explains what to do and offers Force push (with lease), as Push does.
- Recent messages lists only commits you made in this repository and messages of commits that failed. Text you typed and then cleared or replaced no longer fills the list.
- A "Show from all repositories" checkbox in Recent messages lists commits you made through Shovel in other repositories, for example to reuse a submodule's message when committing its bump in the parent. The choice is remembered.
- Tabs you aren't viewing show a spinner while a command you started there runs; hover it for the action and Git's progress. When the command ends, the tab updates its counts and shows a green check or red cross until you open it.

## Rust 0.91.5 - 2026-12-09

- Amend works as in Fork: ticking it fills in the last commit's message, the button reads "Amend Last Commit", and Staged shows everything the amended commit will contain; Unstage there takes a file out of it. Unticking brings your draft back.
- Amending a commit that is already pushed shows a warning beside the button instead of asking in a dialog.
- Confirm dialogs (cherry-pick, reset, delete, drop stash, force push and the rest) start on their action, so Enter continues and Escape cancels; danger actions stay red. Holding Enter from the menu that opened a dialog no longer answers it.
- Changed lines in a diff form one solid block, removed lines flowing straight into added ones, with no gaps or outlines.
- Click a changed line's numbers to stage, unstage or discard just that line; Ctrl+click and Shift+click pick more.
- Local Changes on a tab with a changes dot opens at once with its last known files and count, then updates them in place. The "Local Changes (n)" count no longer disappears when you switch tabs.

## Rust 0.91.4 - 2026-12-09

- History's commit details are larger and laid out like Fork: author picture, bold name, email and full date; the committer beside them when it differs (for example after a rebase); the SHA; and parent links that jump to the parent and show its subject, author and date on hover. The details tabs are now Commit and Changes, and new profiles start with a taller details pane.
- The commit message box in Local Changes has a fixed height: drag its top edge to resize it (remembered), and long descriptions scroll inside it instead of pushing the file lists. Clicking into it no longer draws a blue outline around the box.
- Commit has a chevron menu with Commit and Commit and Push.
- Focused buttons no longer show a blue outline: their own border turns stronger in the button's colour (vivid red on Discard, a stronger accent on primary actions, strong gray on others). High contrast shows focus with a thicker border.
- While a push, pull or fetch runs in a repository, whatever started it (Local Changes' Commit and Push included), Sync, Fetch, Pull and Push are greyed out, and their tooltip says what they wait for.
- When a command ends in a tab you are not viewing, that tab's ahead/behind counts update straight away, so the tab strip and the Push and Pull counts are right when you come back.

## Rust 0.91.3 - 2026-12-09

- Dragging the Shovel window is smooth again: Shovel no longer redraws the window on every step of a drag, and resizing no longer waits for the display's refresh between steps.
- Stage, Unstage, Commit and Discard no longer fail when another program, such as an editor or a shell prompt, holds the Git index for a moment: Shovel waits up to 3 seconds and tries again. If the index stays locked, Local Changes names the lock file instead of opening a failure window.
- Right-clicking a repository tab offers "Copy repository path". Move left and Move right are gone; drag tabs to reorder them.
- Pull's and Push's dropdowns offer "Buttons for this repository", so a repository switched to separate Pull and Push can go back to Sync.
- The Branch button shows a small plus beside its icon and says "New branch" on hover, since it always creates a branch.

## Rust 0.91.2 - 2026-12-07

- Reset File To and Save as no longer cut a file over 64 MiB short. Shovel used to write only the first 64 MiB of a large old version and report success; the file now goes straight from Git to disk, whatever its size.
- Discarding staged files, checking out with "Discard tracked changes" and picking Current or Incoming in a conflict no longer run the repository's post-checkout hook. Checkout with discard runs it once, for the switch, as `git switch` does, instead of twice. A failing hook no longer reports a discard as failed after it was done, or leaves a picked side unstaged.
- Commit hooks see the same environment as in a terminal. Shovel used to tell Git to read every path literally for the whole command, which hooks inherited, so a hook checking `'*.txt'` saw no files. Shovel now marks only its own paths as literal.
- Commit messages keep lines that start with `#`, such as "#123 Fix the parser" or a Markdown heading, as `git commit` does with a message file. An interactive rebase keeps them in reworded and squashed messages too, and Git's own notes are still removed.
- Stashing selected files no longer runs every tracked file through its clean filter (Git LFS), only the selected ones, and the stashed files no longer look changed to every later refresh.
- Discarding hundreds of files at once and filtering History by a file with many commits no longer fail on Windows' command-line length limit.
- Very large repositories open and show their changes instead of failing with an output-limit error:
  - Local Changes lists up to 200,000 files. With more untracked files, as in a freshly initialized game project, each untracked folder shows as one row and the list header says so.
  - Repositories with hundreds of thousands of tracked files, tens of thousands of branches and tags, or more than 256 stashes open; History and the sidebar show the newest 256 stashes.
  - A file name containing "link" or "sdir", such as `Hyperlink.h`, no longer turns off Shovel's quick check of the index.
  - The output-limit message no longer blames commit messages.

## Rust 0.91.1 - 2026-12-07

- Stashing selected files no longer runs the repository's post-checkout hook. Shovel prepared the stash with a Git command that counts as a checkout, so hooks such as plugin updaters ran during the stash, could fail with "unable to read" errors in other repositories, and stopped the stash. Stashing selected files now runs no hooks, like Git's own stash, and no longer waits for them.

## Rust 0.91.0 - 2026-12-05

- Commit shows at once: the staged files and message leave, and History shows the new commit on top with "Committing…" and a hollow dot until Git finishes. A refused commit gives back its files and message with the error under the diff; if you already typed a new message, the failed one goes to Recent messages instead.
- Creating, renaming or deleting a branch or tag, stashing and dropping a stash show at once in the sidebar and on History's labels while Git works. Ones still being created are muted, with no menu until Git has made them. If Git fails, the change goes away and the error shows.
- While a stash runs, the files it takes stay in Local Changes, dimmed and marked "Being stashed". A failed stash gives them back; one that saved the stash but left files behind says so.
- Actions you queue behind Shovel's own work now run on its result: click Stash and then Create branch, Pull, Drop stash or Commit, and the second one no longer stops as "changed". Changes made by other programs in between are still refused, and a queued stash drop finds the right stash even after the numbers shift.
- A waiting request says what it waits for: "Pull: waiting for Create stash" in the header's second line after 0.3 s, "Waiting for: Create stash" in its button's tooltip, and in Activity.

## Rust 0.90.0 - 2026-12-05

- A long stash, for example of many Git LFS files, now shows what it is doing: the header and Activity say "Saving local changes", then "Updating files: N", and a sliding bar appears after a second. Stage, Unstage and Discard clicks waiting behind it show as queued. Shovel no longer re-reads the repository while the stash runs, so it starts about 40% fewer Git processes.

## Rust 0.89.0 - 2026-12-05

- Staging, unstaging or discarding a file keeps a file selected: the next file in the list, or the same file in the other list when its list empties (for a discarded file, its staged changes when it has them). The diff no longer goes blank between the click and Git's result.

## Rust 0.88.1 - 2026-12-05

- Publishes the 0.88.0 changes below. 0.88.0 was never released because one of its tests did not wait long enough on the slower build server; Shovel itself is unchanged.

## Rust 0.88.0 - 2026-12-05

- Fewer flashes. Old content now stays on screen, dimmed if it may be out of date, until the new content arrives, and "Loading…" text appears only after about 0.3 s, without moving anything:
  - Returning to a tab keeps History's files and diff and the Local Changes diff.
  - Choosing a commit, switching parent or pressing F5 keeps the old list dimmed instead of inserting a loading line.
  - After a refresh, the rows you are scrolled to and the selected commit stay shown.
  - The paused rebase, merge, cherry-pick or revert banner keeps its buttons in place, and Continue in Local Changes stays put while files stage.
  - Local Changes no longer flashes "Showing previous diff" or a blank diff on every stage.
  - Shovel opens with your saved theme, zoom and tabs on its first frame.
  - A quick Fetch no longer shows a late progress bar, and the Sync button stays busy until the new counts arrive.
  - Closing while background reads finish no longer flashes a notice.
  - Checkout, cherry-pick, Undo Last Commit and Ignore reviews open with their content ready, without jumping, and keep focus on Cancel.
- Every right-click menu and toolbar arrow menu has the icon column, with the toolbar's icons for the same actions and red icons on destructive items.
- Focused text fields, including the commit message box, show a visible focus outline in the Light theme.
- The commit subject counter shows the characters left of 50 again, going below zero past it (12, 0, -3).

## Rust 0.87.0 - 2026-12-05

- Commit message spell check: misspelled words in the subject and description get a red wavy underline, using Windows' English spell checker. Right-click one for up to five suggestions or Add to dictionary, which keeps the word in Shovel's own list for every repository. Changed file names, code names, `backticked` text, links and paths are never flagged.

## Rust 0.86.0 - 2026-12-05

- The commit subject has a Recent messages button: your own recent commits on any branch and messages you typed but did not commit (a failed commit, cleared or replaced text). Choosing one fills subject and description; Ctrl+Z puts back what was there.
- While you type a commit message, Shovel suggests changed file names and names from the diff on screen; Tab or Enter inserts, Esc closes.
- Local Changes: the filter bar is compact, with a magnifier and a smaller view-mode button. Click the magnifier or press Ctrl+F to open the filter; Esc or leaving it empty folds it back, and a typed filter keeps it open. The view-mode menu shows each mode's icon.
- New: Delete remote branch… in the History remote-branch submenu and the sidebar's remote-branch menu. The review names the branch, the server and its commit; nothing is deleted if someone pushed to the branch since.
- Fetching a remote from the sidebar while another remote's Fetch runs now queues it; a Fetch of the same remote is greyed with the reason.
- The File, View, Repository, Window and Help menus show an icon column. Fetch, Pull, Push, New branch, Open, Stashes, Console and Open In use the same icons as the toolbar; items without a clear icon leave the slot empty so labels line up.

## Rust 0.85.0 - 2026-12-05

- Local Changes diff reads clean again: hover a block of changes for Stage and Discard (Unstage in Staged) in its corner, or select any text, even part of a line, to stage, unstage or discard every line it touches. Ctrl+C copies the selected text; with the diff focused, Enter stages and Delete discards. A new file stages or discards as one block.
- While Fetch, Pull, Push or Sync runs, its toolbar button shows a grey spinner, ignores clicks and disables its menu, and Sync also disables Pull and Push. A second run is refused from menus, shortcuts, History branch menus, the sidebar and open option dialogs. Commit greys out while a commit runs, not while files stage.
- The top-center status block is wider (up to 320 px), stays centered, and its progress bar is a subtle grey.
- Repository tabs: pull/push counts are off by default; turn them on per repository with right-click → Show pull/push counts. The grey local-changes dot is gone: only a marker color you chose shows local changes, and only those tabs are checked in the background.

## Rust 0.84.0 - 2026-12-05

- Local Changes: the commit message box joins subject and description in one box with hints inside, sits under the file lists in the left column, and leaves the diff the full height on the right. The empty description is one line high and grows up to about 10 lines. Enter in the subject moves to the description, Backspace at its start goes back, and a multi-line paste into the subject fills both. Commit sits at the right, Git hook output shows under the diff, and the subject counter reads its length against 50 (for example 35/50).
- New branch icon, drawn after the owner's sketch, everywhere a branch is shown. Sidebar sections have their own icons: clouds for remotes, a submarine for submodules and a twig with commit rings for worktrees. In History, a branch in sync with its upstream ends in a small cloud instead of a red circle, and one that is ahead, behind or unpublished starts with the branch icon.

## Rust 0.83.1 - 2026-12-05

- Git LFS files written in the last 2 seconds are always hashed again on refresh, so a same-size change made right after a refresh is never missed.

## Rust 0.83.0 - 2026-12-04

- Stage, unstage and discard move or hide their files the moment you click, while Git works in the background. A failed action puts the files back and shows the error. Changes from other tools and Shovel's own writes refresh only the files involved, and Git LFS files that did not change are no longer hashed again on every refresh. Discard starts about half as many Git processes and no longer rolls the header.
- History: right-clicking a commit shows a submenu for every branch on it, local and remote, so `main` and `origin/main` appear side by side. A local branch offers Switch, Pull, Push, Sync, Merge into current, Rebase current onto it, Check out as worktree, Rename, Copy name and Delete. A remote branch offers Checkout, which switches to its local branch or creates one that tracks it, Check out as worktree and Copy name.
- Repository tabs show ↓behind ↑ahead for each repository's checked-out branch, updated after every automatic fetch, and a grey dot when it has uncommitted changes. The tab tooltip shows the branch, the counts and the last fetch time, including fetches by other tools.
- Automatic fetch runs a few seconds after a repository opens and again soon after the PC wakes from sleep, instead of waiting a full interval. It fetches the remote saved in the repository's Fetch options.

## Rust 0.82.0 - 2026-12-04

- Every toolbar arrow (Fetch, Pull, Push, Sync, Branch) opens a small menu instead of a window. Each has "<Action> options…", which opens the saved options. The menus close with Escape, a click outside or a choice, and work with the arrow keys and Enter.
- New: Fetch → Fetch all open repositories fetches every open tab with its saved options, three at a time. It skips repositories without a remote, and one failing repository does not stop the others; failures are listed together in one window.
- Fetch, Pull, Push, Sync and Publish run on the first click, with the defaults until you change the options. Saved options are kept for many more repositories.
- Local Changes no longer disables Commit and Amend, or shows Continue, while Sync rebases cleanly.

## Rust 0.81.0 - 2026-12-04

- Discard in Local Changes starts on a red Discard button, so Enter discards. Esc and Cancel still cancel, and a held Enter or Ctrl+Enter never answers it.
- When the selected file leaves its list (discarded, staged, unstaged, committed or changed outside Shovel), the next file in that list is selected and its diff shown. An empty list clears the diff pane instead of showing changes that no longer exist.
- The commit subject no longer stops at 72 characters. A counter inside the field shows the characters left of 50: grey, orange past 50 and red past 72. Committing is never blocked by length, and the 72-column guide shows only in the description.
- Sync and Pull no longer flash a "rebase in progress" banner above History, or a paused Branch and Sync button, while a rebase runs normally. The banner appears only when the operation stops for you, and a rebase started outside Shovel shows it once it has stayed paused for 2 seconds.
- The repository tab bar is exactly as tall as its tabs, with no dark band above them. Hovered and selected tabs fill the bar with rounded top corners.
- Diagnostics: set the SHOVEL_FRAME_LOG environment variable to a folder to log frame timings while the window is dragged or resized. It is off by default.

## Rust 0.80.1 - 2026-12-02

- Sync works in shallow clones. It shows commit counts whenever the downloaded history is enough to know them, pulls and pushes without counts when it isn't, and explains when the clone is too shallow to combine your branch with the server's. It used to fail after Fetch.

## Rust 0.80.0 - 2026-12-01

- File History no longer shows a read error now and then when Git finishes listing a file's history while the computer is busy.

## Rust 0.79.0 - 2026-12-01

- Actions start sooner: Shovel checks the repository with fewer Git processes before it runs them. Fetch, Pull and Sync start with 6 instead of 18 or more (no longer more for every remote), Push with 8 instead of 25, and reset, revert, cherry-pick and interactive rebase with about half as many as before. Every safety check stays.

## Rust 0.78.0 - 2026-12-01

- Checkout, Fetch, Pull, Push, cherry-pick, revert, rebase and stash finish sooner: Shovel checks the result with one Git process instead of four.
- Commit and Stage All refresh Local Changes with one Git process fewer.

## Rust 0.77.0 - 2026-12-01

- Discarding changes to Git LFS files whose content is not on this computer downloads it all at once: 100 large files take seconds instead of a minute, with progress in the header and Activity. Discard also does fewer checks twice, so even with local content it finishes about twice as fast.
- Checking out a branch, or discarding files, in a repository that uses Git LFS asks for your sign-in when the LFS server needs it, instead of failing.
- Checking out a branch starts sooner: Shovel runs 9 Git processes before switching instead of 26.
- Local Changes no longer gives up reading a repository with many gigabytes of changed LFS files while Git is still working.
- Pull shows Git's progress while it updates your files, and progress keeps updating during very large operations.

## Rust 0.76.0 - 2026-12-01

- Checking out a branch shows Git's progress in the header and Activity, including Git LFS downloads ("Filtering content: 45% (90/200)").
- The conflict view's file icon no longer covers the start of the path, and a side's status and size are spaced apart.
- A release check now refuses builds that need Windows components missing from Windows 10 22H2.

## Rust 0.75.0 - 2026-12-01

- History opens faster: Shovel starts reading the commit list while it reads the branches, so first rows show sooner, most of all when other work is running.
- File History is one continuous list without pages. Arrow keys, Page Up/Down, Home and End move across the whole list; very long histories show the newest 20,000 commits.
- Screen readers hear every control in the main window and its dialogs, with selected and checked states. In Windows high contrast, bold text, highlighted rows and the header progress bar stay readable.
- A window maximized onto another monitor reopens there, at that monitor's scale.
- Toolbar captions and the header line up, Settings labels sit level with their controls, File History's narrow list no longer overlaps names and dates, and the interactive rebase list uses the shared selection style.

## Rust 0.74.0 - 2026-12-01

- Local Changes, the commit file list, File History, the Stashes window, Reflog and the sidebar use History's rounded selection. Rows touch, and several selected rows read as one block.
- Empty panes show only their background, without filler text such as "Select a file to view its diff".
- The sidebar shows ahead and behind counts with arrow icons, and the file menu header reads "3 files selected".
- Counts read correctly in the singular ("1 commit is listed", "Delete 1 stash"), File History dates follow your regional format, and transfer speeds use your number format.
- Shovel can trust a next update key alongside the current one, so the update key can be changed in the future without reinstalling.
- The Stashes window lists each stash's message first, with its name and date below.

## Rust 0.73.0 - 2026-12-01

- Text, buttons and corners follow one scale: body text 13, small text 11, titles 15; buttons are more compact. History subjects are now the same size as the author and date.
- In Light, hovering a row is a pale tint instead of the selection blue, so it no longer looks like a second selection.
- Jumping far down a large History shows those commits sooner: Shovel reads the rows on screen ahead of the full listing when that is faster, and draws their graph once the listing catches up.
- A tab you have not viewed for a while reopens at the commit and scroll position you left, and fills in around it.
- The window opens directly at its saved place instead of appearing at the default spot first.
- Each repository can use the Sync button or separate Pull and Push buttons, whatever Settings says: right-click Fetch, Pull, Push or Sync, or use the Sync menu.
- The sidebar no longer re-reads its lists after a refresh that changed nothing.

## Rust 0.72.0 - 2026-12-01

- Activity lists each run like Fork: the action and its target ("Fetch 'origin'"), a one-line result such as "3 new commits", "Already up to date" or "Failed: repository not found", and the time. While Git works, its current progress updates in place. A finished run's details start with a summary such as "Pushed 4 of 4 objects, average 395 KB/s, succeeded", then each command and its output.
- History: the selected row is a rounded block, and hovering a commit shows a card with the author, a friendly date, the subject and the description. Incoming commits keep their branch and tag label colors, and their graph lines match their muted text.
- Every context menu has one style: the main action first, then navigation and copy, destructive actions last in red, separators between groups and shortcuts on the right. Clicking a disabled item no longer closes the menu.
- Remaining hand-drawn icons (dialog and window buttons, menu and section arrows, folders, file and drag icons) are now from the same icon set.
- Tooltips are short and plain: no hashes, ref paths or repeated labels.
- Opening Explorer or a console for a repository whose folder is gone now says so in a sentence instead of showing an internal name.

## Rust 0.71.0 - 2026-12-01

- The header rolls only for real Git work (Fetch, Pull, Push, Sync, Clone, Checkout, Rebase and similar), and only its project-name line moves; the branch line below stays, now with a branch icon. The rolled-in line names the action in one word, with Git's progress or Sync's step (fetching, pulling, pushing) in small text, and a thin bar along the bottom shows real progress. Reading history or changes and staging show only a small spinner next to the name.
- Repository tabs sit directly on the workspace: no gap or divider lines, a thinner strip, and only the selected tab is rounded and shares the workspace color. The tab's color picker rings the current marker color.
- The sidebar opens with Tags, Remotes, Submodules and Worktrees collapsed and remembers your choice per repository. Nothing in it is selected until you click it; the current branch and worktree are bold. Rows touch, so several selected stashes read as one block.
- The details pane's Commit and Changed files are plain tabs in the accent color. The commit message starts at the same spot for every commit, inset under the author with a thin line above it.
- A new Sync icon (two solid arrows) and a branch icon with its branch leaving at an angle; gray icons no longer show darker seams. Toolbar tooltips say in one line what Fetch, Pull, Push and Sync do.
- A click next to the menu titles now always closes an open menu, and a menu closes when Shovel loses focus.

## Rust 0.70.0 - 2026-12-01

- History is one continuous list instead of 200-commit pages. Shovel reads the whole history in the background and the scrollbar covers every commit from the start, so you can drag straight to the first commit; rows not read yet show as faint bars until they arrive. Home, arrows, sidebar "find in history" and filters work across the whole history. Older/Newer/First page and "Showing 1–200" are gone.
- Large repositories use less memory: about 135 bytes per commit (a million commits in about 130 MB). Full messages are kept for the newest 1,000 commits; a deeper commit's message is read when you select it.
- Background tabs use less memory. A tab you left recently keeps its whole history and frees diffs and pictures, so switching back is instant. A tab not viewed for 5 minutes keeps only its first screen, selection and scroll position, shows them at once when you return and reloads the rest. Background tabs share a memory budget; tabs with running work keep everything. Activity → Background → "Tab memory" lists each tab's level and size.
- Restored tabs warm up at startup only to their first screen.
- The sidebar no longer stays on "Updating repository lists…" when something asks for the same lists again while they are being read.

## Rust 0.69.1 - 2026-12-01

- Publishes the changes listed under 0.69.0, whose Beta build stopped at a release check.

## Rust 0.69.0 - 2026-12-01

- The main window opens where you left it: same position, size, monitor and maximized state. If that monitor is gone or the spot is off-screen, it opens centered on the main monitor.
- Activity closes when you click outside it or press Escape, like a menu, and has no × button. It keeps its size on every tab, even when a tab is empty. All / User / Background use the Appearance accent color.
- Local Changes: the Unstaged and Staged headers span the whole pane, and the Staged header is the splitter. Drag it to share the height between the two lists; Shovel remembers the split.
- Settings → Appearance → Scale accepts any whole percent, such as 125%. Ctrl+Plus and Ctrl+Minus still move in 10% steps and snap to the next multiple of 10.
- File status badges stay crisp at every scale; the green + no longer looks like a tilted ×.
- Automatic fetch runs every 5 minutes by default. Profiles that kept the old 1-minute default move to 5 minutes once; an interval you choose is kept.

## Rust 0.68.0 - 2026-11-30

- Local Changes has a filter above the file lists: type part of a path to narrow both lists, with counts such as "Staged (3 of 20)". Esc or × clears it. Stage All and Ctrl+A act only on the files shown.
- The menu at the right of that bar switches the file lists between Plain list, Tree and Combined list. Tree shows collapsible folders, merges single-folder chains into one row and stages a whole folder at once. Combined shows staged and unstaged files in one list with a check box per file; a dash marks a partly staged file. Shovel remembers the choice, which is also in Settings → Appearance.
- Up and Down move the file selection in Local Changes, and Shift extends it. In Tree, Left and Right close and open folders.
- The commit description box grows with its text, wrapped lines included, up to half of Local Changes, and then scrolls. A restored long draft opens at full size.
- Settings keeps the History "commit description" choice after Save.

## Rust 0.67.0 - 2026-11-30

- History → right-click → Rebase interactively from here… lists the commits oldest first. Reorder them by dragging or Alt+Up/Down, and set each to pick, reword, edit, squash, fixup or drop; reword and squash get message fields in the list. With local changes, Stash and Rebase stashes them first. A stop to edit a commit shows Continue, Skip and Abort in the banner.
- When a push is refused because the remote has new commits, its failure window offers Force push (with lease)…. Shovel fetches, lists the remote commits that would be overwritten and the local ones replacing them, and pushes only while the remote is still at the commit you reviewed. The Sync menu has the same entry when the branch has diverged. Sync itself never force pushes.
- Image changes (PNG, JPEG, GIF, BMP, ICO) show the old and new images side by side with their size, in Local Changes, Commit, History and the other diff views. Image / Details switches back to the binary card.
- Submodules can be added, deinitialized and removed from the sidebar, and updated recursively. Deinitialize and Remove first list the files and folders they delete; the result is staged, not committed.
- Ignore asks where the rule goes: the root .gitignore, a .gitignore in the file's folder, this clone's .git/info/exclude, or your global excludes file. Rules already in force are skipped.
- Release pages list only the installer, the update package and release-metadata.zip, which holds the signed feed, release notes and checksums.

## Rust 0.66.0 - 2026-11-30

- Stage, unstage or discard single lines: select changed lines in a Local Changes diff (click, Shift, Ctrl, drag, or Up/Down and Space) and use Stage lines, Unstage lines or Discard lines in the diff header or the right-click menu. Discarding asks once, naming the file and the line count.
- Repository → Reflog… shows where HEAD and each branch have been. Commits no branch or tag reaches are marked Lost; create a branch at one or check it out to get it back.
- The History filter is hidden until you press Ctrl+F or choose Repository → Filter. It slides in above History and the × at its right end (or Esc) closes it and clears the filter.
- Clone has Options for a shallow depth, a single branch, recursive submodules and a bare clone.
- Closing a dialog gives keyboard focus back to what had it, so Delete works again in Local Changes after cancelling a discard.

## Rust 0.65.0 - 2026-11-30

- History has a filter bar: narrow the list by branch, author, message or file and folder path. Git does the filtering, 200 rows per page as before. Ctrl+F focuses it, Esc or Clear removes it, and filters stay with their tab until restart. Author and message filters show the graph as dots, because Git cannot link the matching commits.
- Tags can be pushed one at a time to a chosen remote, and deleted after one review that names the tag and its commit, optionally on a remote too.
- The sidebar lists worktrees with their branch and state. Open one in a tab, remove it after a review that shows the exact path (forcing removal of one with changes is a separate, explained choice), or prune stale entries from the Repository menu.
- The Commit window's Amend, Discard and Stash reviews start on a safe control and Tab follows the buttons as shown. Holding Enter or pressing Ctrl+Enter no longer confirms an open review, and Left then Enter in the Discard review no longer discards.
- Staging or unstaging a file starts two fewer Git processes.

## Rust 0.64.0 - 2026-11-30

- Pull and Push are now one Sync button, and this update switches you to it once. Sync fetches, pulls when there are incoming commits and pushes when there are outgoing ones, with your saved Pull and Push options. It never pushes after a failed or conflicted pull and never force pushes. To get the separate buttons back, choose Settings → Git → Network buttons → Separate Pull and Push; Shovel keeps that choice.
- The Sync button shows its state in color: green in sync, yellow with commits to pull or push, red during a conflict or paused rebase or merge, gray with no upstream. Its counter reads "↓2 ↑1" and hides zero counts. Its menu offers Pull only, Push only and Sync options…, a dialog with the Pull options on the left and the Push options on the right.
- A branch with no upstream shows Publish, which pushes and sets the upstream.

## Rust 0.63.1 - 2026-11-30

- Pull and Push show filled curved arrows again, and Fetch the same arrow as a hollow outline.
- The marker after a commit subject that has a description is a thin gray arrow instead of a blue emoji tile.

## Rust 0.63.0 - 2026-11-30

- Dialogs work from the keyboard alone: focus starts on a safe control (Cancel in reviews of destructive actions, the first field in forms), Tab follows the visual order of the buttons, Enter never starts a destructive action on its own, and focused buttons, radios and checkboxes show a visible border. The Commit window follows in a later release.
- Screen readers name the branch pickers, the stash message field and the compare picker that had no name.
- Open In and Console track the tools they start: a double click opens one console, a tool that ends shows its exit code in Activity and refreshes the repository, and an editor that fails opens the failure window. The update restart question counts only consoles that are still open.

## Rust 0.62.0 - 2026-11-29

- The header names what an operation acts on: "Pulling origin/master…", "Fetching upstream…", "Queued: Pull origin/main". Activity, the sign-in prompt and the failure window use the same name.
- Activity shows automatic fetches while they wait or run, and a waiting one can be removed like any other waiting request.
- Staging, unstaging and conflict views start far fewer Git processes: opening a conflict view needs 12 instead of 23, and Stage all with a conflict open 17 instead of 46.
- Local Changes opens faster right after history, and opening a repository no longer starts a separate Git process for the sidebar.
- Revert and cherry-pick work on the oldest commit of a shallow clone.

## Rust 0.61.1 - 2026-11-29

- Repositories open with fewer Git processes: the first history rows need four instead of five, and the Remotes sidebar and Local Changes reuse the configuration that history already read instead of starting their own.
- Screen readers hear the running or queued operation as soon as the header starts to roll, and its spinner is announced as a progress indicator.

## Rust 0.61.0 - 2026-11-29

- The header shows the running operation: the repository and branch roll up and "Pulling…", "Pushing…" or "Committing…" rolls in with a spinner, then rolls back when the work ends. Several waiting operations show "+N queued"; automatic fetch shows in a quieter style. With Windows animations turned off the header switches instantly.
- The conflict editor opens and saves UTF-16 files without a byte-order mark, files in the Windows ANSI code page and files with a `working-tree-encoding` attribute, byte for byte. Text the file's encoding cannot hold is refused instead of being changed.
- Partial clones fetch missing file contents when a diff, checkout or Blame needs them instead of failing.
- Commit details works for the oldest commit of a shallow clone.
- Opening a bare repository explains that it has no working tree and suggests cloning it.

## Rust 0.60.1 - 2026-11-29

- Commit details opens file diffs at once: the first files' diffs are read ahead when a commit is selected and kept while it stays selected. Uncached diffs open about twice as fast, with fewer Git processes run side by side.
- New regression checks: a settled window with a repository open asks for no repaints, and long inline diffs draw only the rows in view.

## Rust 0.60.0 - 2026-11-29

- Toolbar icons come from the Phosphor icon set and stay crisp at every scale; Open In shows a curved arrow with a dropdown chevron.
- History tag labels start with a tag icon on a tinted cell, so a tag never reads as a branch.
- The repository and branch block in the header no longer touches the repository tabs, and a menu button in its corner opens the Activity log.

## Rust 0.59.0 - 2026-11-29

- Local Changes diffs start at the top under a file header bar, without Git's header lines or large gaps.
- Untracked files sit in the one Unstaged list by path, and the commit editor no longer leaves an empty band under Commit.
- File status uses one shared badge everywhere; conflicts show an orange warning triangle.
- History labels: local branches green, remote branches red, tags muted violet, text centred. Crowded rows keep whole labels, merge a branch with its remote and collapse the rest into +N.
- New setting Commit description in list: a small marker (default) or the body inline.
- The sidebar lists the default branch first, then the most recently updated; tags newest first.
- Settings > Git identity loads the global identity when opened and saves it with Save. A commit refused for a missing identity offers Set Git identity.
- Open In failures appear in a dialog with Open Tools settings.
- Accent colors are picked from color circles and preview live; the calmer Orange is the default again, with Bright Orange kept.

## Rust 0.58.0 - 2026-11-29

- If graphics fail to start, Shovel starts once more with DirectX 12 or OpenGL and prefers the Windows software renderer, so it opens on old GPUs, virtual machines and Remote Desktop. Activity names the graphics adapter in use.
- Stable releases are promoted with one reviewed script that keeps the approved Beta files unchanged.

## Rust 0.57.0 - 2026-11-29

- Local Changes keeps keyboard focus on the file list when a status refresh fails, so Copy, Delete and Enter keep working without another click.
- Settings and update messages name the channels Shovel Beta and Shovel Stable.
- Shovel no longer imports settings or commit drafts from the retired C# version on first start.

## Rust 0.56.0 - 2026-11-29

- Diffs with more than one change have Previous change and Next change buttons again. F7 and Shift+F7 do the same. Each jump lands on the change's header in unified and side-by-side views.
- Shovel Stable releases are approved through the acceptance run and the owner's approval record.

## Rust 0.55.0 - 2026-11-28

- Commit files start collapsed, show colored status badges and expand their diff directly below the selected row.
- Historical-file menus open immutable content, launch configured external comparisons, reveal files in Explorer, review worktree-only resets to the selected or previous state, open History/Blame and the file tree, export files, and copy paths. LFS locking is excluded.
- File History supports independent modeless windows, a revision timeline, author/date/SHA/status/path rows, the selected file diff, and revision actions including separate windows, Reveal in Shovel, Open, Explorer, Reset, Save as and commit copying.
- Retain the pending appearance accent, incoming-commit classification, network checkbox styling and default Pull auto-stash improvements.

## Rust 0.54.0 - 2026-11-26

- Review Reset Branch to Here in one dialog with the destination commit and Soft, Mixed or Hard choices. Mixed is selected initially. The dialog explains what Hard can discard and asks before running Git.
- Center Shovel forms and confirmations on their owner, block background tab and keyboard input while they are open, and use a shared title, close button, scrolling body and action row. Manage Remotes edits local URLs in a compact form.
- Show recovery above History. Resolve opens the configured Local Changes or Commit layout. Continue is available there once Shovel verifies that conflicts are resolved.
- Review a cherry-pick before running it, with options to apply without committing or append the origin. Undo Last Commit reviews the first parent and keeps staged changes and working files.
- Reveal a reachable stash from the sidebar. Offer the inspector for detached stashes. A single stash on the newest base sits above that commit until a newer commit moves the stash to its own lane.

## Rust 0.53.0 - 2026-11-26

- Press Up or Down in History to select commits and update their details immediately. Press Left or Right to switch to an adjacent repository and keep each tab's history position.
- Draw stashes at commit size on a separate gray lane. Right-click a stash in History to Apply, Pop or Drop it.
- Align the Fetch, Pull and Push forms around the remote and branch fields, use more visible checkboxes, and focus the primary action when the dialog opens.
- Highlight the close button in Shovel's in-app dialog title bars when the pointer is over it.
- Make generated author initials bold and white on a wider palette of colored gradients.

## Rust 0.52.8 - 2026-11-26

- Mark new Local Changes files with a green plus. Show one centered preview for an added binary or LFS file, and keep both previews with centered captions for modified LFS files. Added text uses the existing green diff lines.
- Press Home in History to return to the newest commit from any page.
- Show conflict sources with verified operation roles, refs, commits, authors and file status. Choose Use Ours or Use Theirs, or select both sides to Merge in the configured external tool. Open the Shovel text editor separately when available.

## Rust 0.52.7 - 2026-11-26

- Stop the Local Changes files divider at the fixed-height commit editor and scroll long descriptions inside the editor.
- Limit new commit subject input to 72 characters, flag subjects longer than the recommended 50, and preserve existing drafts.
- Select all files in the focused Staged or Unstaged list with Ctrl+A. Ctrl-click toggles files, Shift-click selects a range, and Ctrl+Shift-click adds a range. Ctrl+A in a commit field selects its text.

## Rust 0.52.6 - 2026-11-22

- Shift-click selects a range in Local Changes. Ctrl-click toggles files and Ctrl+Shift-click adds a range.
- Selected files stay blue in the active window and turn gray when the window loses focus.
- Show a single Unstaged count above the file list.

## Rust 0.52.5 - 2026-11-20

- Left-align text diffs and their line numbers. Hide inline whitespace, layout, hunk and change-navigation controls.
- Open selected diffs while Local Changes refreshes. Read the patch and line counts together and skip hunk preparation for previews.
- Overlap scoped status and index reads after staging.

## Rust 0.52.4 - 2026-11-20

- Focus Discard by default. Use Enter to confirm or Left and Enter to cancel.
- Keep the reading position during history refreshes and reveal incoming commits when already at the top.
- Restore gray stash markers at reachable bases. Keep detached-base stashes in the sidebar.
- Retain Pull and Push counts while a refreshed comparison is pending. Dim incoming rows slightly and use subtle, lighter-bottom avatar gradients.
- Keep whole-file staging and history actions available during routine reads. Skip selected changes that have disappeared.

## Rust 0.52.3 - 2026-11-19

- Right-click a commit to create a branch or tag, merge or rebase the current branch, reset, check out the commit, cherry-pick, or revert.
- Save a commit as a patch, compare it with tracked Local Changes, or copy its details. Branch submenus provide pull, push, fast-forward, rename, and copy as applicable.
- Dim incoming commits, their graph rows, and their ref labels while keeping local outgoing commits in their usual colors.

## Rust 0.52.2 - 2026-11-19

- Keep saved stashes in the sidebar. Give them the same row and icon geometry as branches, with gray markers.
- Scroll across history page boundaries in either direction.
- Open any repository tab in File Explorer or the console from its context menu.
- Show up to two initials on brighter author tiles with a subtle gradient.

## Rust 0.52.1 - 2026-11-19

- Retain Pull and Push counts while reading history and upstream state. Preserve cached Local Changes counts on temporary status errors and keep the selected stash comparison during list refresh.
- Remove the Local Changes branch and status strip. Keep the commit controls below the description and show the character count on the subject only.
- Label submodule tabs as `Project :: Submodule`.
- Select multiple stashes in the sidebar and delete the reviewed selection after confirming its count.

## Rust 0.52.0 - 2026-11-19

- Development build with the commit message guides, direct conflict resolution, and stale diff cleanup.

## Rust 0.51.10 - 2026-11-19

- Add column 72 guides and live character counts to the commit editor. Enter moves from the subject to the description, and Ctrl+Enter commits the current draft.
- Clear a retained conflict diff when a fresh status scan confirms the conflict is gone.

## Rust 0.51.9 - 2026-11-19

- Show paused rebase controls below repository tabs and hide them while Shovel runs the rebase.
- Open the resolver when selecting a conflicted file. Choose both sides to merge, one side to resolve, or neither to restore the common base.
- Show conflict markers and Git LFS sizes, and keep unresolved files out of ordinary staging.
- Show progress animation only in the top repository header and save commit drafts quietly.

## Rust 0.51.8 - 2026-11-19

- Remove the strip above the menus in restored windows and reduce the height of the menu and toolbar rows.

## Rust 0.51.7 - 2026-11-19

- Open options on the first Fetch, Pull, and Push in each repository. Confirm the action once to use the saved choices on later toolbar clicks.

## Rust 0.51.6 - 2026-11-19

- Use square, contiguous repository tabs on a dark strip with left-aligned markers and thin dividers.
- Put recent repositories in File, window controls in Window, and release notes and keyboard shortcuts in Help.
- Add Repository menu shortcuts and commands for tags, linked worktrees, patch application, bisect, Git Flow features, and Git LFS.
- Warm restored tabs one at a time after the active repository is ready, including the initial commit comparison.

## Rust 0.51.5 - 2026-11-19

- Use matching arrows for Fetch, Pull, and Push, with a hollow Fetch arrow and an upward Push arrow.
- Show cached Local Changes rows while Git verifies the worktree. Use one button per file group and hold Shift to switch to Stage all or Unstage all.
- Keep the last diff visible until its replacement is ready. Show full relative paths in the file list and move manual refresh to F5.
- Show old and new binary file extensions, compact and exact sizes, and LFS badges. Show text controls only for text diffs.

## Rust 0.51.4 - 2026-11-19

- Label Open In and Console, make the History and Local Changes rows clickable across the sidebar, and keep the compact repository header in place when Update Shovel appears.
- Open Activity below the repository header in a movable, resizable window with a run list and full output.
- Click Update once to download, verify, and restart when current work allows it.
- Show saved stashes with full-size gray commit markers. Keep unusual stash entries accessible from the Stashes sidebar.

## Rust 0.51.3 - 2026-11-19

- Ask short confirmation questions with the affected targets and direct action buttons.
- Keep progress on the branch line in the repository header. Show the selected repository's changed-file count on Local Changes.
- Give Commit a full-width summary and file list. In Changed Files, show a color-coded path list beside the diff and remember the divider. Refresh lives in the Repository menu and on F5.

## Rust 0.51.2 - 2026-11-18

- Draw each saved stash as a small gray marker beside its original base commit. The stash connection ends at that commit and regular history keeps its Git topology, lane colors, and connections.

## Rust 0.51.1 - 2026-11-18

- Start reading and selecting commits while Shovel checks the current refs. Paging and repository actions become available after verification.
- Keep history selection, scroll position, and comparisons when moving between repositories or reopening recently closed tabs.
- Keep Local Changes rows, selected files, diffs, and drafts during tab switches. Windows file notifications refresh the affected repository in the background.
- Switch and close tabs while repository-owned dialogs are open. Accepted Git commands continue on their original repository, and Shovel waits for them before exiting.
- Give visible history and Commit reads priority. Reuse unchanged history and avoid extra Git reads for Local Changes and Remotes.
- Check for updates when opening Updates and keep verified downloads when selecting **Later**. Respect configured SSH and foreground credential manager settings.

## Rust 0.51.0 - 2026-11-18

- Check the signed update feed when opening Updates from the toolbar or Help. Use **Later** to close the dialog and keep a verified download ready.
- Honor Git’s configured SSH command and variant and the credential manager’s interaction settings for foreground authentication. Automatic Fetch stays noninteractive.
- Skip obsolete Git reads and automatic Fetch requests that are cancelled before Windows starts them.
- Reject a dangling Windows junction at `commondir` during repository identity checks, including when it appears during a read.

## Rust 0.50.23 - 2026-11-18

- Use Refresh or F5 in Local Changes to recover after a draft read or save fails. Shovel keeps newer saved text and can confirm a draft that was already written before its worker stopped.
- Retry an interrupted checkout review without closing it or giving up its place in the repository queue. Shovel still checks the original worktree, branch and commit before accepting checkout.
- Keep the verified update available for another Restart if the background restart checks stop unexpectedly.

## Rust 0.50.22 - 2026-11-18

- Navigate the vertical Settings categories with Up, Down, Home and End. Tab enters the selected form, and Windows accessibility exposes each category and its associated page.
- Validate both global Git identity fields before writing. Keep invalid edits available for correction, support the stated Unicode character limit, and recover the form after an interrupted request.
- Check worktree identity, unfinished Git operations and index conflicts before restarting for an update. An active bisect postpones restart, and a large reference set no longer makes a clean worktree block it.
- Report interrupted History work and finish pending Git requests with a failure when their repository could not open. The current History page stays visible after interrupted paging or reference navigation.

## Rust 0.50.21 - 2026-11-18

- Report a failed Git worker launch in Activity and release its queue so a separate linked worktree can continue.
- Return interrupted update checks and downloads to a retryable state. Keep a verified update available when a background check fails.
- Reject a linked worktree identity if its `.git` or `commondir` pointer changes while Shovel checks where the operation would run.

## Rust 0.50.20 - 2026-11-18

- Protect accepted Git work during an update restart. Shovel pauses command dialogs while closing and checks the queue again before exiting. A competing Windows process that has already exited now releases the restart guard even if it returned status 259.
- Open configured editors or Git Bash while Git is starting without letting the tool hold Git's input or output pipes open.
- Mask authorization headers, cookies, password and token fields, and password-bearing URLs in Git diagnostics while retaining the surrounding error text.

## Rust 0.50.19 - 2026-11-18

- Reopening Shovel restores Restart when the current signed update is already verified in the installation cache. If Windows cannot start the update helper, Shovel stays open with the package ready for retry or installer repair.
- Coordinate repository mutations across Windows sessions while retaining the original per-session lock for the C# client.
- Report a Git worker that loses its result and refresh the repository before retry. An automatic Fetch worker failure leaves accepted user commands queued.
- Prepare Windows pipe workers before launching Git. If Windows rejects the process start, Shovel closes the unused pipes and returns the launch error.

## Rust 0.50.18 - 2026-11-18

- If saving settings fails during an update restart, Shovel stays open with the update ready and explains how to retry.
- Keep the verified update package readable and protected against replacement through restart handoff. A package in use gives a retryable cache error.
- Keep earlier queued requests in order when a deferred action fails its preparation checks. Activity reports the failure at the request’s turn.
- Show mixed-direction repository paths correctly in Activity, authentication prompts and failure details. Hover an Activity row for its full path and copy the exact path from mixed-direction failure details.

## Rust 0.50.17 - 2026-11-18

- Settings keeps its categories on the left and groups related controls under section headings. Preview unified and side-by-side diffs at the selected font size before saving. Edit application paths together in Tools. Narrow windows stack labels above fields and keep Save and Cancel in reach.
- Since the last Beta, History can load author pictures using the saved provider. Activity shows Git exit results and filters manual and background commands by repository.
- Recover unsaved commit messages on exit and reopen failed commits in their original worktree. Repository tabs distinguish matching names and restore the selected repository. File History and Stashes remember their window sizes.

## Rust 0.50.16 - 2026-11-18

- Hold Shift when clicking Commit, or press Ctrl+Shift+Enter, to commit and push that exact commit to the configured upstream. A rejected push keeps the local commit and explains what happened.
- Scroll large Local Changes lists without laying out every row, keep files selected as they move between Staged and Unstaged, and see modified files update before the wider scan finishes. Failed refreshes keep the last rows visible and disable stale actions until a successful refresh.
- Queue Pull and Push while a repository opens. Accepted work continues after its tab closes, and automatic Fetch allows staging to proceed. Localized commit dates and accessible file and history rows make changes easier to review.
- Open the same repository through different Windows path spellings. Preserve its drafts and pending work, and keep an old commit draft separate when a different repository replaces the selected folder.
- Keep Git output responsive during Clone and hooks. Show redacted diagnostics for interrupted reads and give the masked AskPass response keyboard focus immediately.
- Show download progress and version-specific release notes. Retry interrupted or damaged downloads, keep the highest verified version for each channel, and recheck the signed offer and open worktrees before restart.

## Rust 0.50.15 - 2026-11-18

- Keep an autostash and its detached former branch tip on the shared parent's history lane. Route the newer commit's edge around them to preserve Git's parent relationships.

## Rust 0.50.14 - 2026-11-18

- Name the installed Windows app and shortcuts Shovel. Ship `Shovel.exe` in `Shovel-Setup.exe` and retain the existing signed update package and profile identities.

## Rust 0.50.13 - 2026-11-18

- Grey history commits ahead of the checked-out branch's configured upstream. Show green local branch badges and red remote branch badges, and hide HEAD aliases from the workspace.

## Rust 0.50.12 - 2026-11-18

- Add optional per-repository colored tab markers. A hollow circle means the working tree is clean, and a filled circle means it has local changes.

## Rust 0.50.11 - 2026-11-18

- Apply refreshed history and sidebar data after open menus close. Preserve the visible commit's scroll position across ordinary refreshes when it remains on the page.

## Rust 0.50.10 - 2026-11-18

- Reduce the top toolbar height and tighten spacing in the repository status card.

## Rust 0.50.9 - 2026-11-18

- Check the selected Rust update channel at startup and every hour by default. Show an Update Shovel button by the repository status when a verified newer release is available.

## Rust 0.50.8 - 2026-11-18

- Show the current Git phase and pending requests in the central repository status. Add activity spinners there, beside the lower Commit action, and in the Changed files controls while comparisons load.

## Rust 0.50.7 - 2026-11-18

- Choose a toolbar Commit window or a sidebar Local Changes view in File → Settings → Appearance. The sidebar switches between History and the in-workspace commit editor.

## Rust 0.50.6 - 2026-11-18

- Show changed files in the lower History pane as a left-aligned Change and Path table. Select a row to open its diff.

## Rust 0.50.5 - 2026-11-18

- Show Pull and Push badges only for positive commit counts.
- Open the Git output window automatically for failed foreground operations. Keep successful commands and background fetch activity in Activity.
- Add an Open In... destination icon and a separate Console icon that opens Git Bash in the selected repository.

## Rust 0.50.4 - 2026-11-18

- Draw a stash directly above its base on the same graph lane when no branch line already leads into that base.

## Rust 0.50.3 Stable promotion - 2026-11-18

- Owner-approved promotion of the existing 0.50.3 application to the independent Rust Stable channel; application files and Cargo version remain unchanged.
- Use a Stable installer/package, signed Stable feed and normal GitHub release while preserving Rust Beta, C# feeds and GitHub Latest.
- Fresh 0.50.3 profiles still default to Beta; select Rust Stable in update settings. Full parity and installed-update acceptance remain open.


## Rust 0.50.3 - 2026-11-16

- Make Rust the application on master; remove C# application/projects and obsolete delivery tooling, preserving history and old release feeds.
- Move application assets into the Rust tree and make release scripts support master.
- Build native Windows payloads and signed Rust Beta installers in GitHub Actions; publish new versions without changing C# feeds or GitHub Latest.
- Full functional parity, native UI acceptance, final installed update and paired benchmarks remain unfinished.

## Rust 0.50.2 - 2026-11-10 (local test build; not published)

- Recheck accepted work before final exit and preserve failed-save choices. Drain automatic fetch, repository reads, draft restoration, conflict previews and updater workers before closing.
- Track startup, checkout review, repository chooser and tool/submodule handoff workers through completion; keep accepted commands and required writes alive.
- Bound update HTTP phases without a 30-second whole-download cap.
- Local Windows x64 payload only. Full parity, native UI acceptance, final installed update and paired benchmarks remain unfinished.

## Rust 0.50.1 - 2026-11-10 (local test build; not published)

- Match shared Ctrl+Plus/Minus scaling to the C# 70-200% range and 10% steps, ignore held-key repeats, and persist changes without exiting. Keep newer shortcuts when an earlier settings save completes.
- Include repository-ordered Fetch/New Branch dialogs and submissions, native process ownership fixes, Unicode-compatible C#/Rust mutex names, and stale repository replacement rejection since the previous local build.
- Local Windows x64 payload only; full parity, native UI acceptance, final update verification and paired performance measurements remain open. No publication, installation or merge.

## Rust 0.50.0 - 2026-11-10 (local test build; not published)

- Add selected submodule Open, indexed Update and URL Sync, with literal paths, parent/child ownership, native dirty-file protection and retained Activity output.
- Show cached sidebar branch tracking details; preserve preparation-free menus and refresh affected child tabs.
- Include the preceding Rust work: native init/clone and remote management, reviewed branch activation, exact-target sidebar Fetch, ahead/behind badges, startup/history retention and repository-owned queues/draft recovery.
- Include the source fix for non-default UI-scale geometry; native Windows geometry and wider visual/authentication acceptance remain open.
- Produce a local-only Windows x64 test payload. No installer execution, GitHub publication, main merge or Rust Stable promotion. Full parity, final installed update and paired performance evidence remain in TODO.

## Rust 0.49.2 - 2026-11-07 (Rust Beta)

- Publish native Rust installers and signed updates through the existing GitHub credential integration.
- Verify artifact hashes, exact Rust release commits, anonymous downloads and C# release isolation during publication.
- Allow the owner-requested partial Rust Beta while keeping full parity and explicit approval mandatory for Rust Stable.
- Preserve the independent Rust application, settings and update identity. Remaining feature and verification gaps stay in TODO.

## Rust 0.49.1 - 2026-11-07 (installer preview, separate Rust branch)

- Accept the pinned Velopack packager’s NotesHTML field while rejecting duplicate/unknown metadata fields; retain signature and Rust channel verification.
- Align sidebar, Branch placement, file-list sizing and graph curves with the C# workspace.
- Locate tags and stashes across history pages; preserve tab dragging and pane layouts.
- Use remembered modal Fetch/Pull/Push options, categorized settings and cancellable automatic fetch.
- Add global Git identity editing, repository Open in tools, shared action history and Rust-only signed update discovery/download/restart.
- Add signed native Windows installer packaging without merging C# or changing its release feeds. Full parity and installed-update/performance acceptance remain pending.

## 0.47.0 and older - 2026-10-23 to 2026-11-05 (C#)

- The retired C# version. Its release notes are in Git history; see [docs/archive.md](docs/archive.md).
