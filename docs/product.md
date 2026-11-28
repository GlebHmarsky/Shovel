# Product

## Historical files and file history (0.55.0)

The Commit tab lists changed files with status badges and collapsed diffs. Click a file to expand its comparison beneath the row; click again to collapse it. The Changes tab retains its file-list and comparison layout.

Right-click a historical file for Open, configured External Diff against its parent or working file, Show in File Explorer, Reset File To its state at or before the commit, Blame/Timeline, History, Show in File Tree, Save as, and path copying. Open exports an immutable read-only temporary copy. Save as uses a bounded native-filtered export. Reset reviews the actual destination and immutable revision, changes only that working file, and preserves staged and unrelated work. A changed review must be opened again. A state where the file is absent removes the reviewed working file. Rename comparisons use the original parent-side path. No LFS lock/unlock commands are added.

File History windows browse independently of the workspace and each other. Commits appear on the left with author, date, SHA, subject, path and status; the chosen file revision appears on the right. The timeline selects revisions on the current page. Revision menus open another history window, reveal the commit in Shovel, open immutable content or Explorer, reset the working file, save a copy and copy commit identifiers/details. Existing captured-tip rename-following, paging and committed Blame remain in use.

**2026-11-16 migration:** The owner approved Rust replacing C# on master. Current build commands and GitHub automation are in [README](../README.md). Earlier C# paths/branch policies describe the historical baseline, archived at codex/csharp-archive-0.47.0. Unchecked parity and verification requirements remain open.

## History navigation and stash actions (0.53.0)

History selects the newest visible commit for a new view. Press Up or Down in History to select a commit on the current page and update its details. Left and Right switch to adjacent repository tabs and keep each tab's history position. Home returns to the first page. Focused text inputs retain their own arrow behavior.

Commits reachable from the current branch's configured upstream but not from the current branch use muted gray graph markers and text, including when another local branch contains them. The current local branch uses the selected appearance accent. In Settings → Appearance, choose Orange, Blue, Teal or Purple. Orange is the default. The accent also applies to checked network options and the primary network action. Windows high contrast uses system colors.

Reachable stashes have gray commit-sized markers in a separate full-width lane to the right. Stashes with the same base keep their own markers and link to that base. Right-click a stash in History for Apply, Pop or Drop. Drop asks for confirmation of the clicked stash.

## Window and dialog behavior (0.54.0)

Shovel centers forms and confirmations in the window they belong to. Use the upper-right close control, Cancel or Escape where available. While a modal dialog is open, clicks and shortcuts stay with the dialog. Activity, Help, File History and Blame remain available as inspectors. The Stashes inspector allows normal workspace interaction until you open its Drop confirmation.

Manage Remotes shows the chosen remote and its local fetch and push URLs. Saving updates the repository configuration. Removing a remote asks for confirmation and leaves branches on the server available.

## History reviews and recovery

The recovery banner sits above History, alongside the sidebar. Resolve opens the configured Local Changes or Commit layout and selects a conflicted file. Once the working state has been checked and the conflicts are resolved, Continue becomes available in the banner and in the Commit footer. The footer also accepts Ctrl+Enter for that action. Abort opens a separate confirmation.

Click a stash in the sidebar to select its History entry. If History cannot reach the stash, the Stashes inspector opens. Double-click opens the inspector for either kind of stash. One stash on the first commit in History sits above its base in the same lane. Older bases and bases shared by multiple stashes use independent leaves to the right.

Cherry-pick reviews the selected commit and destination before running Git. Commit the changes is selected initially. Clear it to apply to the index and working files for review. Append origin uses Git's commit-message attribution when creating a commit. A background preview can report conflicts or an already-applied change for supported clean working states.

History → Reset Branch to Here opens one review with the current branch and destination commit. Mixed, the initial choice, keeps working files and unstages changes. Soft preserves the index and working files. Hard replaces the index and tracked working files, discards uncommitted tracked changes and can delete untracked or ignored files in the way. Shovel runs the selected mode only when you press the named branch action.

Repository → Undo Last Commit reviews the current branch's tip and first parent. Confirm to move the local branch back while preserving the index and working files. An earlier published commit will still be present on the remote.

## Repository menu and tab warming (0.51.6)

Repository tabs share a dark strip with thin dividers. Markers sit at the left edge of their tabs. File lists recent repositories, Window controls the current window, and Help opens keyboard shortcuts and bundled release notes.

The Repository menu opens Fetch, Pull and Push options, saves a stash, and creates a branch, tag or linked worktree. Apply Patch changes working files through native Git. Bisect starts from reviewed good and bad revisions and can mark, skip or end the session. Git Flow configures production and development branches and starts or merges a named feature. The merged feature branch stays available. Git LFS uses the configured Git installation for local setup, fetch, pull and tracking patterns.

After startup verifies the active repository and its initial reads settle, Shovel warms restored tabs one at a time. The background read prepares the first history page, sidebar data and the initial commit comparison. Click a warmed tab to use its existing page immediately.

## Repository workspace (0.51.3)

The current branch and operation progress share one line below the repository name. Local Changes counts distinct changed paths, including staged, unstaged, untracked and conflicted files. The count is read off-thread for the selected repository and updates when its worktree or index changes. In the Commit window layout, the toolbar Commit button shows the count when there are changes.

Commit shows the author, subject, message body and changed paths across the pane. Changed Files shows a path list with change letters and a diff. Drag the divider to set the list width. Shovel saves it across sessions. Use Repository → Refresh or F5 to retry an inspector read.

## Local Changes selection and editor (0.52.7)

Shift-click selects files between the last clicked file and the new one in the same pane. Ctrl-click toggles individual files. Ctrl+Shift-click adds a range. Ctrl+A selects all files in the focused Staged or Unstaged list or selects text in the focused commit field. Selected rows are blue while the window has focus and gray when it loses focus. The Unstaged header shows the total count.

The files divider stops at the top of the fixed-height editor. Long descriptions scroll inside the editor. The subject field shows how many characters remain up to 72 and highlights subjects above the recommended 50. New input observes the 72-character limit. Existing drafts keep their full subject.

## Local Changes diff pane (0.52.5)

Text and line numbers start at the left edge of each diff column. The pane omits whitespace, whole-file, side-by-side, hunk and change-navigation controls. File selection can open a diff during a background status scan, with the previous diff visible until the replacement is ready.

In 0.52.8, a green plus marks new files. An added binary or LFS file has one centered New preview. Modified LFS files keep both previews with the Old and New captions centered. Added text uses the diff's added-line styling.

## Local Changes (0.51.5)

The selected repository's latest status scan supplies file rows immediately when available. Shovel verifies the worktree in the background before accepting file changes. Files use one repository-relative path per line. The Unstaged and Staged sections have one action each. Hold Shift to act on the entire section. F5 retries status and draft reads.

The previous diff stays visible during a selection or refresh. Hunk operations become available again when the new diff is ready. If a file becomes clean, its last diff stays visible. A verified removal can clear it. Binary cards show each side's extension, size and LFS status. Text options appear with text comparisons.

Selecting a conflicted file opens its resolver. The cards show each side's operation role, known ref or stash, commit and author details, and file status. During rebase, Ours is the rebased result so far and Theirs is the commit being replayed. Stash attribution uses the exact Apply or Pop target and unmerged entries observed by Shovel during this session. When Git supplies no verified source, the card shows the role without a commit.

Select one side to apply it and stage the file. Select both sides to launch the configured external merge tool. Deselect both sides to restore the common base when one exists. Edit result in Shovel opens the optional text editor for supported files. Stage and Stage All skip unresolved files. Recovery controls appear below the repository tabs when a rebase pauses.

The commit editor shows a guide at column 72 in both fields and a remaining-character count on the subject. Enter moves from the subject to the description. Ctrl+Enter attempts the commit. Shovel separates a nonempty description from the subject with one blank line. When a refresh verifies that a conflict is gone, its old diff clears.

Pull and Push badges keep the last verified counts for the same branch and upstream while Shovel checks for updates. Submodule tabs read `Project :: Submodule`. In the sidebar, Ctrl-click stash rows to toggle selection or Shift-click to select a range. Right-click a selected stash to review and delete the selection.

## Network toolbar and remembered options (0.51.7)

Fetch, Pull and Push each open their options the first time you use the main button in a repository. Click the named action in the dialog to run Git and confirm the saved options. Later clicks run directly with those choices. Use the arrow or Repository menu to reopen options. Closing the dialog saves edits, and the first-use prompt stays active until you submit the action.

The toolbar accepts requests while a repository tab loads. Requests use the original repository's branch and remote choices when ready. Closing the tab keeps the request.

Pull enables automatic stash by default for repositories with no saved choice. An explicit saved choice takes precedence.

In 0.53.0, Fetch, Pull and Push show aligned destination fields before the operation options. Pull lists cached branches for the selected remote and shows the current local destination. The branch dropdown also accepts a branch name. The action button starts focused when Git is available. Enter activates the focused control. Cancel closes the form and remembers changes without starting Git. Close buttons in Shovel's in-app dialogs highlight on hover.

## Repository tab markers (0.50.12)

Right-click a tab to pick a colored circle or clear it with the crossed circle. The choice is saved per repository folder. A hollow circle means the working tree is clean. A filled circle means there are staged, unstaged, untracked, or conflicted files. A dash in the circle indicates that status is pending or unavailable. Only marked inactive tabs receive the optional local status checks, one at a time in the background.

## Toolbar and activity (0.51.4)

**Open In** and **Console** show captions on the toolbar. **History** and **Local Changes** respond across the full sidebar row. Click the compact repository header to show or hide Activity. The window opens below the header. Drag its title or edges to move or resize it, and select a run to see its complete output.

## Update discovery (0.51.4)

Shovel checks the selected Rust Beta or Rust Stable channel at startup and every hour while running. **File → Settings → Updates** controls the hourly check. When a verified release is available, **Update Shovel** appears beside the header without moving it. Click it to approve download, verification, and restart for that release. **Help → Shovel updates** checks for an offer and provides the same **Update** action.

Shovel waits for accepted work to finish. Before restarting it rechecks the selected channel, the verified package, and each worktree. Repository conflicts or unfinished operations can block restart, and an offer change requires approval of the new release.

## Operation progress (0.50.8)

The central repository status shows the current Git action and phase, and includes the number of queued requests when applicable. A spinner appears during active or queued work and history reads. The lower Commit controls show current Local Changes activity, and Changed files shows a spinner while reading a comparison. Completed results remain available after the spinners stop.

## Commit layout (0.50.7)

In **File → Settings → Appearance**, **Commit layout** selects the toolbar **Commit** window or the sidebar **Local Changes** view. The toolbar window is the default for existing profiles. In sidebar mode, **History** and **Local Changes** switch the active repository’s main pane. The Local Changes view stays open after submitting a commit and uses the same staging, diff, draft and Git operation handling as the window.

Local Changes lists conflicted, tracked and untracked files above the staged list. Rows show the filename first and its folder alongside it. Hover or focus a row with a screen reader to read its status and full path, including the original path of a rename. With the file list focused, Ctrl+C copies selected repository-relative paths and Ctrl+Shift+C copies full paths.

## Rust toolbar and Git output (0.50.5)

Pull and Push show a badge when their upstream count is positive. **Open In...** opens a destination menu, and the adjacent **Console (Git Bash)** icon opens Git Bash in the active repository.

Failed foreground Git operations open a window with the repository, operation, error and available command output. Successful operations, including those with warnings, continue without opening the window. Output stays available in Activity, where automatic fetch reports its results.

## Rust Git executable selection (2026-11-10)

Repository > Git executable opens the native executable picker, then checks the selected Git off-thread. The choice applies to this session, matching the C# baseline; restart uses normal discovery. Cancel or a failed version check keeps the prior executable and useful repository view. Selection waits for startup/loading and accepted work to finish and for repository dialogs/draft saves to settle. The picker/version check blocks further workspace submission with a visible explanation. Successful selection invalidates repository caches, refreshes the selected repository and preserves saved drafts and settings. An active automatic Fetch yields to the picker. Shovel waits for that process to finish before using the selected executable. [Evidence and limits](evidence/rust-git-selection-2026-11-10.json).

## Rust history reopening (2026-11-10)

On orderly exit, Rust saves the selected verified history page. The next launch can show that page, selection and scroll position immediately with an explicit last-known timestamp while current data loads. Cached rows do not authorize Git actions or comparison reads. If live reading fails or Git is unavailable, the retained preview remains labelled and Refresh retries normally.

Each open repository retains its current history page, selection, scroll position and comparison pane. Recently closed tabs can also reuse their page and comparison when reopened. The closed-tab cache is bounded, and active work remains attached to its original repository. Automatic fetch can update an inactive repository without loading its history. [Mechanism and bounds](architecture.md#rust-history-cache-2026-11-10).

External file and Git changes refresh the affected repository automatically. A worktree edit updates open Local Changes and the optional dirty marker. Ref changes refresh selected history in the background, with the existing rows visible while Git reads. Inactive tabs keep their view and refresh on return when they have pending ref changes.

Returning to inline Local Changes keeps the last file list, selection, diff and draft visible. A recent, observed repository reuses its existing status until an external change requires an update. The editor refreshes after returning if the previous read failed or observation is unavailable.

## Checkout and remembered workspace state (0.47.0 Beta)

**Rust 0.52.4.** Delete opens Discard with focus on the confirmation button. Enter confirms. Left moves focus to Cancel. History refresh follows the newest commits when the view is already at the top and keeps the visible commit in place when browsing older rows. Reachable stash bases have a gray marker in history. Detached stashes remain in the sidebar. Whole-file staging stays available during routine refresh.

**Rust 0.52.3.** Right-click a commit for Git actions, patch export, and a comparison with tracked Local Changes. Incoming commits and their refs use muted gray.

**Rust 0.52.2.** Saved stashes are listed in the sidebar. Their rows use branch spacing and gray branch icons. Double-click a stash to inspect it. History follows branches, remote-tracking branches, tags and HEAD. A commit independently reachable through those roots appears as a regular commit.

Scroll past the top or bottom of the history page to move to the adjacent page. Right-click any repository tab to open its folder in File Explorer or the console.

Checkout opens a confirmation immediately and checks local changes after display. Clean trees show the target and confirmation only. Dirty trees offer **Don’t change**, **Stash and reapply**, or **Discard tracked changes**. Keep uses native Git overwrite protection. Stash and reapply includes untracked files and attempts to restore staged state; failure/conflicts retain the saved stash for recovery. Discard removes tracked edits while keeping untracked/ignored files and submodule worktrees. Native checkout hooks and filters remain enabled. Approval waits for the local scan; no mutation runs on opening the confirmation.

Fetch/Pull/Push arrows edit remembered repository options, including Pull strategy/auto-stash, all-remotes Fetch and Push tags/upstream. Closing the options keeps choices, even without submitting. Main buttons use them. Until a destination is explicitly changed, Git’s current configured destination remains authoritative. Explicit Pull/Push destinations apply only on the branch where they were chosen; flags carry across branches. Automatic fetch retains its separate background policy. Missing saved remotes report a failure rather than silently choosing a different target.

Sidebar group expansion persists through refresh/fetch and restarts. Resizable windows and their adjustable panes retain geometry in the profile; old geometry remains the migration fallback. Commit is resizable with close-only native caption controls. Attention windows without output shrink to the message/actions instead of presenting an empty log box. Harmless Git stat-cache refreshes no longer invalidate staged-content reviews; real staged changes still require a fresh review.


## Repository-owned work (0.46.0 Beta)

**Rust Fetch options (2026-11-10):** the arrow is available during initialization and queues against its original repository. Duplicate requests coalesce; waiting requests can be removed in Activity. The dialog identifies its repository, survives tab closure and saves choices on dismissal without fetching. Later conflicting work waits until dismissal. Pull/Push options still require their cached metadata. New Branch also queues during initialization, keeping its original repository through options, clean/dirty checkout review and submission. The submitted command inherits the dialog’s queue position ahead of later requests; cancellation creates no branch. Initialization that reveals an active sequence rejects New Branch with its normal reason. Broader ownership acceptance remains in TODO R09.

Opening Commit shows cached content immediately and starts its own local scan without cancelling repository initialization. Commit remains one modal editor. Submitting Commit closes it immediately; the command, hooks and reconciliation continue in the background. Closing a repository tab or Stashes view also leaves accepted work running. Reopening a repository reconnects to its retained owner and result.

Independent repository work, history reads and working-copy actions during Fetch can proceed concurrently. Conflicting index/worktree/ref mutations wait in repository order; duplicate requests share one attempt. Controls require actual data/targets, not general application idleness. Requests made before initialization wait for valid repository context. Views retain useful rows and drafts while fresh data loads.

Activity includes All repositories and individual Remove waiting request actions. Failure, stale targets or conflicts stop the remaining waiting requests for that repository with an explanation; already running commands and other repositories continue. A failed background Commit preserves its message and actual staged state and offers Reopen Commit from its notification and Activity. It never silently reopens the editor.

Started user commands, including manual Fetch and configured hooks/tools, cannot be cancelled by navigation, window closure or a process deadline. Only automatic fetch may be preempted for user work. App exit/update restart is refused with an explanation while accepted work remains. A settled merge/rebase conflict may be left for later and does not itself block exit. Running-command cancellation is deferred until the owner revisits it; a hung external command can therefore keep exit blocked. Obsolete comparison reads remain cancellable. Queue/history are session-only.

## Categorized settings and author pictures (0.45.0 Beta)

**File → Settings** has categories on the left and a scrolling form on the right. Save persists application preferences together and applies them immediately; Cancel leaves them unchanged. Opening or switching categories does no Git, network or executable discovery. Errors retain edits. The categories expose working preferences discussed during daily use:

| Category | Editable preferences |
| --- | --- |
| Appearance | Dark/Light and 70–200% app scale in 10% steps, shared with Ctrl+Plus/Minus. Window/pane sizes and tab order continue saving automatically. |
| History & avatars | Left/right branch and tag labels (Left default), picture source and optional Gitea website base address. |
| Diff | A local sample shows unified or side-by-side lines at the chosen 9–24 font size as you edit. Save sets the defaults for Commit and History. Each comparison also has its own layout toggle. |
| Git | Automatic fetch enablement and 10–3600-second interval; enabled every 60 seconds remains the default. |
| Git identity | Explicitly load and apply global name/email using the selected Git installation. Repository-specific identity overrides remain in effect. |
| Tools | The Open in table pairs Rider, Visual Studio Code, Git Bash and Visual Studio with their executable paths. An empty path enables discovery when you use the application. The external merge tool has separate controls for Git configuration, a named tool or a custom command. |
| Updates | Stable/Beta channel and periodic checks. One Update click approves the offered release and restart. |

**Apply global identity** is a separate, immediate Git action; the form states that Cancel cannot undo it. Load reads only the two identity keys. Apply rejects a changed reviewed identity and respects native Git locks. If a write only partly succeeds, the message requires loading the actual values before retrying; it does not roll back unrelated configuration.

History rows and the Commit overview show a colored initial immediately. **Repository host** (default) loads GitHub pictures, or pictures from the configured Gitea address when the repository's remote matches that host. Enter the website base URL, including any subpath, in History & avatars. **Gravatar** and **Colored initials only** are alternatives. Images load asynchronously with bounded, session-only caching; scrolling and history publication never wait for them. Unavailable, rate-limited or private profiles retain initials without attention dialogs. Gitea can also use an exact public email match when commit metadata is inaccessible. No Git credentials or cookies are sent. Authenticated profile access, other providers and per-repository avatar overrides remain outside this delivery. [Implementation](architecture.md#settings-and-avatar-services-0450); [verification](roadmap.md#categorized-settings-and-author-pictures-0450-beta).

## Background fetch and history actions (0.44.0 Beta)

Automatic fetch is optional background work: failures/warnings remain in Activity → Background and never open attention dialogs or flash the taskbar. User-submitted failures retain attention and logs. The default interval is **60 seconds**; the previous ten-second default migrates once, while other saved intervals remain unchanged. File → Settings continues to control enablement and interval.

Fetch no longer reserves the worktree for its whole network lifetime. Commit inspection, staging, unstaging and committing can proceed during fetch; opening another repository remains available. User requests take precedence over automatic fetch, while genuinely conflicting mutations retain scoped serialization and stale-target checks. Controls must not become unavailable solely because background fetch is active.

History branch/tag labels can appear before or after the commit message. **File → Settings** saves the placement; Left remains the default. Activity details show the selected operation's executed commands and output, with bounded, redacted session-only retention. Quiet operations still identify what ran and its outcome.

The historical Changes file list exposes Open, External Diff, Show in File Explorer, Reset File To, Blame/Timeline, History, Show in File Tree, LFS, Save as, Copy Path and Copy Full Path. Restore choices identify Current HEAD, the selected commit or its selected parent; destructive submission confirms the exact source/path, preserves the index and unrelated files, and leaves restored content as local changes. Open/Save export native filtered content up to 64 MiB; Open uses a temporary copy. LFS offers Track/Untrack rules, without locks or asset migration. These menus apply to the main history Commit/Changes pane, including history-selected stashes. [Implementation and limits](architecture.md#background-fetch-and-history-actions-0440); [verification](roadmap.md#background-fetch-and-history-actions-0440-beta).

## External merge-tool configuration (0.43.0 Beta)

**File → Settings → Tools → External merge tool** saves an application-wide choice: Git's configured default, a named Git tool with an optional absolute executable path, or a custom command. Browse selects an executable only when clicked. Opening/changing options performs no Git calls or tool discovery. Save persists the tool and auto-fetch preferences together; failure retains edits and leaves running preferences unchanged.

The existing conflict pane defaults to **Saved Shovel tool** when a saved override exists. Its chooser still allows Git default or another named tool for that file. Only **External merge tool** launches it; selection and saving settings never resolve files. Custom commands use Git's shell and quoted `$BASE`, `$LOCAL`, `$REMOTE`, `$MERGED` variables. They must wait until editing finishes, write the merged result and return zero only for successful resolution; nonzero means failure/cancellation. The app verifies that Git actually removed the unmerged index entries afterward.

Overrides apply only to the launched Git process; repository/global Git configuration is unchanged. Tools that detach remain outside reliable process tracking. Settings are local profile data, not shared Git configuration. Third-party GUI input, encoding extensions and block-level merging are outside this delivery. [Evidence](roadmap.md#external-merge-tool-configuration-0430-beta).

## Auto-fetch settings (0.42.0 Beta)

**File → Settings** opens immediately from saved preferences. Enable or disable automatic fetch for all open repositories and choose an interval of **10–3600 whole seconds**. The default is enabled every 60 seconds from 0.44.0. Save persists both values across launches and applies them immediately; Cancel changes nothing. Invalid input explains the supported range. A failed save retains edits for retry and leaves the running preference unchanged; profiles protected from writing explain why Save is unavailable.

Changing the interval or enabling auto-fetch starts a fresh interval instead of triggering a fetch immediately. Disabling stops new background fetches and requests cancellation of those already running, without cancelling manual operations. Settings closes after the preference is saved/applied; existing operation ownership retains cancellation/reconciliation until completion. Busy repositories and queued user actions still take precedence, with at most two background fetches. No working-tree polling, pulls or new authentication prompts are introduced. [Verification and limits](roadmap.md#auto-fetch-settings-0420-beta).

## Queued toolbar actions and quiet feedback (0.41.0 Beta)

**Confirmed 2026-11-03:** Fetch/Pull/Push, their options, New/Switch Branch, Commit and explicit Refresh accept requests while a repository read or operation is running. One request per action/repository waits in order; repeated clicks share the pending/running request. The queue stays with the original repository when tabs change. A queued options/editor window opens when that repository becomes available. Cancel removes pending requests for the selected tab and cancels its cancellable active work. Different repositories can still run concurrently; linked worktrees serialize. Missing targets (for example, no upstream) remain unavailable, and stale contextual/destructive actions retain their existing validation and availability rules.

Queued work participates in close/update guards and takes precedence over auto-fetch. Execution validates the repository and requested branch again; it reports changed targets instead of silently switching branches. Queues are session-only and never replay after restart.

Elapsed counters, badges, entrance/completion animations and the indeterminate operation strip are removed. Plain phase/outcome text, errors, cancellation and the activity log remain. Log timestamps identify when an operation started; they do not count elapsed time. This supersedes the historical timed-feedback descriptions below.

Tab dragging continues across the whole main window. A translucent full-width tab slot previews the destination, neighboring tabs move into their prospective positions, and a label follows the pointer. Escape restores the original order and visuals.

Initial inspection publishes repository/branch context before the history walk completes. History already draws only viewport rows; the full 200-row page and stable graph/paging remain intact. No extra 25-row Git query is added: measured formatting was under 4 ms, while Git discovery/inspection/history dominated. [Evidence and limitations](roadmap.md#queued-actions-and-quiet-feedback-0410-beta).

## Repository workflows (0.40.0 Beta)

**Confirmed 2026-11-02:** operations stay with their repository while you switch tabs and start work in another repository. Same-repository and linked-worktree mutations remain serialized; a busy repository cannot be closed until its operation finishes. Options/Commit/Stashes remain ordinary owned modals. Completed results and logs remain associated with their repository; opening another tab never cancels its Git operation.

Commit closes after a successful commit and reconciliation. **Ctrl+Enter** works throughout the editor, with the same validation and amend confirmation as the button; Ctrl+Shift+Enter retains Commit and Push behavior. Failed commits retain the editor and message. If the commit succeeds but its optional push fails, the editor closes and an attention dialog retains the push failure and logs. **F5** refreshes repository metadata and the local-change count; in Commit it refreshes the file list when idle.

**Auto-fetch defaults to 60 seconds from 0.44.0** after startup, using each validated open repository's default Fetch target. It uses existing credentials without interactive prompts, respects Git configuration/hooks and never pulls or changes working files. Busy repositories, active sequences and modal Commit work are skipped. At most two background fetches run concurrently; overdue repositories are taken oldest-first on later ticks, so many tabs/slow servers can extend the interval. Restored tabs become eligible when inspected; no history preload is added. From 0.42.0, File → Settings controls enablement and interval. Background results and failures appear in Activity → Background without attention dialogs or taskbar flashing. App close cancels and drains background fetch.

Foreground failures, conflicts and unsuccessful refreshes open a themed attention dialog with repository, operation, result and selectable logs. Successful Git warnings remain in Activity. An inactive app flashes its taskbar button without forced activation. Logs remain bounded in session memory. Explicit cancellation stays quiet. The conflict banner places Resolve / Continue / Abort before its explanatory text.

Window splits preserve their proportions during resize/maximize/scale, subject to minimum pane sizes; saved pixel geometry is restored and converted into proportional layout. Stash connections end at the actual base and cannot assign their lane/color to an ordinary commit. [Verification and limits](roadmap.md#repository-workflows-and-attention-0400-beta).

## Side-by-side diffs and approved updates (0.39.0)

**Side by side** switches text comparisons in Commit/Changes and Local Changes between unified and aligned Old/New columns. Change runs pair in order with blanks for unmatched lines; context, line numbers and newline markers remain visible. Long lines wrap, both sides share scrolling, columns resize, and Local Changes selection still stages/unstages whole hunks. Binary/LFS cards and the inline conflict editor retain their behavior. The toggle lasts for the current comparison model; it is not yet persisted.

Opening **Help > Shovel updates** checks immediately, as does changing channel. Launch and periodic checks only discover releases. **Update and restart** approves the displayed version, then downloads, verifies and requests the existing guarded restart. Cancel/failure leaves the app usable; Check again retries discovery and a blocked verified update can retry restart without downloading again. This owner-confirmed flow supersedes 0.34.0 automatic download/restart. Stable 0.39.1 is published with owner approval; subsequent routine deliveries remain Beta-only.


## Workspace refinements (0.38.0)

The bottom **Commit** tab combines author/date, refs, SHA and a single full commit message above clickable changed files and the existing text/binary diff. **Changes** keeps the comparison-only view; Operations remains available for actual operations. Repository/Diagnostics bottom tabs are removed. Selecting commits or locating them from the sidebar preserves the chosen bottom tab.

**Ctrl+Plus / Ctrl+Minus** (including numeric keypad) changes all app-owned windows by 10%, bounded to 70–200%. Scale is saved in the existing profile and restored at launch; there is no visible scale setting yet. “Preview” is removed from the caption. Tab dragging displays the repository name in a translucent gray card, a drop boundary and a small shift of the neighboring tab. Escape cancels without reordering.


Updated 2026-11-01. [Requirements](requirements.md) owns acceptance; [architecture](architecture.md) owns mechanisms; [roadmap](roadmap.md) owns delivery evidence.

**0.36.1 Beta:** standard LFS selections use faster exact-content validation and reconciliation during Discard. Confirmation, native filters/hooks, progress and Cancel keep their existing behavior. Unsupported/mixed selections use normal Git status; no optimistic removal of changed rows. [Measured results and limits](roadmap.md#lfs-discard-refactor-0361-beta).

## Clone and remote management (0.33.0)

**Rust implementation (2026-11-10):** Repository and sidebar remote menus now open native Add/Manage forms from cached names/configuration. Configured remotes appear even before Fetch, with expandable tracking branches. Save supports one local fetch URL and an optional push URL; clearing push restores native fallback. Unsupported multiple/inherited/credential-bearing values remain visible and read-only, with removal still available for local remotes. Remove names the exact remote and repository before submission. Accepted work remains repository-owned after closing the tab; Activity retains failures and affected linked-worktree caches refresh. These operations contact no server. [Verification](rust-rewrite.md#remote-management-checkpoint-2026-11-10) separates functional checks from pending general native appearance/accessibility acceptance.


**File / Repository → Clone repository** opens immediately with source URL or absolute local path, destination and optional branch/tag. Submit clones into a new or empty directory with progress, Cancel and the existing authentication prompts, then opens the resulting repository and history. Normal filters, LFS and checkout hooks remain enabled. A cancelled/failed clone reports its result and leaves any native Git partial output in place; Shovel opens a valid remaining repository without replaying the clone or deleting files.

**Repository → Manage remotes**, also available from the sidebar remote menus, uses cached local configuration. Save updates the fetch URL and optional push URL; clearing the latter restores Git's fetch-URL fallback. Remove confirms the remote/repository target, then removes local remote configuration and tracking refs. Neither action contacts the server or changes local branch tips/working files. Execution rechecks repository identity and configuration and refreshes after failures as well as success. Multiple/inherited/credential-bearing URLs cannot be edited in this form; unsupported cases remain visible with a reason.

Clone is a normal full checkout with default `origin`; recursive submodule, shallow/bare controls and custom SSH-command interaction remain outside this increment. [Architecture](architecture.md#clone-and-remote-management-0330) owns execution bounds; live authentication and installed desktop acceptance remain separate from headless evidence.

## Daily-use interactions (0.31.0)

**0.37.0 Beta:** the inline conflict editor also reads BOM-marked UTF-16 LE/BE. The result label shows the encoding that will be saved: a single checked side keeps native side checkout; editing with both checked preserves the working file's detected encoding and BOM. Unicode characters and existing line endings are retained without automatic conversion. Git may leave one side as the initial working result for a UTF-16 binary conflict; inspect both sources and edit or choose a whole side. Normal non-conflict UTF-16 comparisons still use binary cards. BOM-less UTF-16, UTF-32, legacy encodings, configured `working-tree-encoding` and custom filters remain native side/external-tool workflows.

**0.36.0 Beta:** the inline conflict toolbar now offers an external merge-tool chooser beside its launch button. Keep **Configured default**, choose a named Git-configured tool, or select a common Git-supported tool. Selection does no preparation and changes no configuration; launch runs native Git mergetool for this file and checks whether it was resolved/staged. Availability is checked on launch; tool errors/output and cancellation remain in the existing operation flow. Editor text is not saved by the external-tool action. From 0.43.0, [File → Settings](#external-merge-tool-configuration-0430-beta) can save an executable-path/custom-command override; this per-file selector lasts for the current conflict editor.

Selecting a file or commit retains the last completed, labelled comparison until the new one is ready. Loading/error status explains the retained view; a completed empty result clears it. Stale visible hunks cannot be staged. Unchanged refreshes preserve row identity and native focus instead of rebuilding the selected rows. Since 0.38.0 selecting a history commit or stash preserves the bottom tab; Commit combines metadata and comparisons, while Changes shows comparisons alone.

The central repository button opens a session activity panel with **All / User / Background**, retained selection, operation outcome/duration and available Git output. It performs no preparation. Entries are bounded and are not persisted. Inactive repository tabs use the dark strip, the selected tab stays gray, and adjacent toolbar arrows use the same quiet surface. Nonzero ahead/behind counts appear beside the icons; zero/unknown counts are hidden.

Commit window dimensions and file-list, staged/unstaged, message and conflict-result splits survive reopening and clean exit. The main history/file splitter is saved too; restored sizes are clamped to the available workspace. Layout changes are not crash-persistent.

Conflict resolution now occupies the existing Commit diff pane. Both whole-file sides start checked; unchecking one previews the remaining source. **Resolve and stage** performs the native side operation and stages the file. Keeping both checked uses the editable result, initially the working file including markers; there is no automatic concatenation or block-level selection. Checkbox changes never mutate Git. This supersedes the separate editor described in the historical 0.30.0 workflow below.

## Purpose

**Shovel** is a lightweight Windows 10/11 Git client for about 30 initial coworkers using development repositories, including C++/TypeScript. Aim for Fork's restrained layout and Git Extensions' practical capabilities, with original assets. AI maintains the code; the shipped app needs no AI service. English first, localization-ready; signed-feed installers and in-place updates are implemented, with broader installed acceptance still pending.

**Confirmed priorities, 2026-10-29:** first replace Fork for the owner's daily work and personal testing; broader coworker distribution comes later. Motivations are inspectable source, control over workflow/visual details, fewer routine clicks and evaluating AI-maintained software. These motivations are not a security finding about Fork or a security guarantee for Shovel. Public MIT source and all new releases share GlebHmarsky/Shovel (2026-10-31); the previous separate release host is an archived migration endpoint. [Distribution](distribution.md) owns publishing and recovery.

<a id="requested-next-workflows-not-implemented"></a>
## Requested workflow direction

- **Conflict resolution:** delivered in 0.30.0; see [the workflow and current limits](#conflict-resolution-and-faster-reopening-0300). The supplied Screenshot_19.png informed the requested named-side layout; no broader visual-parity claim.
- **LFS locking:** low priority, desired for a later experiment. Server capability/authentication and actual lock workflows are unverified. No live server test or automatic fetch is authorized by this planning discussion.

The general diff-view preference question was left unanswered; no side-by-side default, image-preview priority or individual-line staging decision is inferred. [TODO](../TODO.md#next-priorities) owns sequencing.

**Confirmed 2026-10-27:** deliver usable functionality with its UI. Every requested button/feature must perform its Git/tool action and expose real results, progress and errors. No new placeholder/no-op controls or UI-only completion claims. Existing disabled prototypes are debt to implement or omit as their area is revised, not a permanent design. Temporary disabling is for actual unavailable state/dependencies.

The work environment is already trusted. No repository-trust modal on open, restore, first operation or ordinary dialog opening; no repeated consent checkbox for configured Git programs. Selecting the normal action authorizes it. **Do not introduce extra safety measures or approval layers without a concrete requirement.** Retain normal Git data-loss protections, destructive-action confirmation and required authentication/SSH host verification. This replaces older prototype-retention and routine trust-gate requirements; runtime gaps are tracked in TODO.

## Conflict resolution and faster reopening (0.30.0)

Select a conflicted file in Local Changes. Since 0.31.0 its inline diff pane reads actual index stages after display. Current/incoming cards show available branch/ref names and commit IDs; during rebase they are explicitly the rebased result and replayed commit. Stash/patch conflicts with no recorded source retain honest generic labels. Checkboxes only select: **Resolve and stage** applies one chosen side or saves the editable merged result when both are selected, then stages that path. An absent side means deletion. Resolving a file does not continue a sequence automatically.

Ordinary UTF-8 and, since 0.37.0, BOM-marked UTF-16 text up to 512 KiB in the saved encoding (including BOM), 20,000 lines and 16,384 characters per line supports numbered side inspection, whole-file preview and direct result editing. Remaining conflict markers or malformed Unicode are rejected without losing edits. Reload retains typed result text. Binary/LFS/filtered/unsupported-encoding files use native side checkout or the external merge tool; no pointer is saved as an asset. The external button uses the saved Shovel tool, a chosen named tool or Git's configured default. Errors, static status and cancellation remain visible; failed staging keeps the saved result, while stale index/config/attributes/file data require reload. Closing unsaved editor text confirms that file. No automatic rollback or backup cleanup.

During a merge/rebase, an orange banner above history offers **Resolve** (Local Changes), **Continue** and **Abort**. Abort uses the active Git operation and its existing target-specific destructive confirmation. Stash conflicts use per-file resolution without inventing a Continue/Abort sequence. History stash rows have their own **Apply / Pop / Drop** menu; Drop confirms the saved target, and submission validates the current selector/hash.

On clean shutdown, Shovel saves the selected repository's last verified history page, selection and scroll. On restart it can show this explicitly labelled last-known view while fresh data loads. It never restores mutation readiness or replays commands. Missing/invalid/replaced-repository cache data is ignored. Tab dragging moves individual tabs left/right and persists their order; the disabled strip retains the selected theme while Commit is open.

Since **0.30.1**, unstaged discard uses Git's file checkout, matching Fork: native LFS/smudge conversion and index hooks remain enabled, while post-checkout branch automation does not run. Hook files, branch operations and staged-discard behavior are unchanged. Exact selected scope, partial staging, progress, cancellation and error reconciliation remain. Standard LFS v1 assets are compared locally with their stored SHA-256 pointer so restored assets leave Local Changes; custom filters/extension pointers remain conservatively visible. [Measurements and remaining limits](roadmap.md#lfs-discard-0301).

## History actions and network split buttons (0.29.0)

Right-click a history row (or use Menu / Shift+F10) for **Checkout (Detached HEAD)**, **Reset branch to here → Soft / Mixed / Hard**, **Copy SHA** and **Revert commit**. The menu captures that row's full object ID and cached repository state; opening it performs no Git or filesystem preparation. Reopen after a tab/page/refresh change. Copy includes the full hash. Checkout enters detached HEAD without creating a branch or forcing over dirty files; the repository panel labels that state.

Reset requires an attached branch. Confirmation names the repository, branch, current tip and target, explaining the selected mode: Soft preserves index/worktree; Mixed resets the index but preserves working files; Hard replaces index/tracked working content and can delete obstructing untracked/ignored files. There is no automatic backup or rollback. The previous tip/output and Git reflog can help recover commits, not all discarded edits. Submodule contents are not recursively reset.

Revert creates an inverse commit using Git's generated message. For a merge, choose the explicit numbered parent/hash; Shovel never guesses a mainline. Existing dirty/index protections and configured hooks/signing remain. Failures retain output/history; a conflicted Revert exposes the existing Continue/Skip/Abort workflow. New mutations are unavailable during an active sequence; Reset is not a substitute for Abort.

**Fetch, Pull and Push** now have a direct main action and an adjacent arrow for their existing settings modal. Commit always opens its workspace. Fetch uses the current branch's configured remote, otherwise origin or a sole remote. Push uses Git's selected push remote and supported single-branch `simple` (default), `current`, or `upstream`/`tracking` destination; it can differ from Pull's upstream. Missing/ambiguous targets, `nothing`/`matching`, custom push refspecs, URL-only/dot remotes and automatic upstream creation require explicit options/setup. Main Push sends only the current branch, without force or tags. Options choices affect that attempt only. Pull defaults remain below. Submission owns validation, authentication, execution and top-center progress/cancellation; menu/options opening never queries a server.

## Direct Pull (0.28.0)

Confirmed split-button behavior: **Pull** executes the current branch's configured upstream immediately; the adjacent arrow opens the existing Pull modal for alternate targets/settings and its normal submit flow. Keep the established default: **Rebase, auto-stash off**. Modal choices apply to that submission only; no new remembered settings. No options window or extra confirmation for the default action. Both routes share actual command progress, cancellation, retained errors/output and history reconciliation.

The arrow remains preparation-free. Direct Pull requires an attached branch and an unambiguous cached remote-tracking upstream; otherwise its localized help points to upstream setup or Pull options. Submission validates the actual configured remote/server branch before fetching, so changed/custom tracking mappings are not guessed from a ref suffix. Unsupported mappings can use explicit targets in the modal. Normal Git dirty-worktree protections, hooks and authentication remain. Opening tabs never initiates Pull.

## Current workspace

Implemented through **0.30.1**; ordinary action buttons authorize their configured Git behavior without an extra consent step.

Branch menu: delete local branch, set upstream to an existing remote-tracking branch, or unset upstream. Options use cached refs; submission validates targets. Deletion confirms branch/tip and retains Git's merged and checked-out-worktree protections. No force deletion or remote operation is implied.

Commit drafts now survive closing tabs/restarting. Restore happens after the modal appears; newer typing wins. Successful commit clears only its submitted text, while failed commit retains it. Storage errors remain visible without blocking Git; conflicting copies can require manual recovery. See the persistence limits in architecture.

- Open/restored tabs read local history automatically, without consent settings. Read does not mean fetch. Selected saved tab loads first; others load on selection.
- Tabs immediately show cached rows, then validate identity off-thread. Snapshots older than 30 seconds refresh on tab/window activation; Repository → Refresh is manual. No history preload or local-status polling; the explicitly enabled auto-fetch cadence is described above. Loading/failure keeps rows with stale/error status; missing/replaced/inaccessible identity clears rows. Explicit reopen binds a changed location.
- **All Commits:** ancestry of local branches, remote-tracking branches, tags, current HEAD and saved stashes, including detached HEAD. Other reflog-only and unreachable history is excluded. Unborn HEAD does not hide other branches. No scope/filter selector; legacy narrower settings are ignored; scope help is accessible.
- Headerless virtualized history begins directly below repository tabs. Graph, ref badges, description, author, local commit date and time, and short hash occupy fixed columns. Dates follow Windows regional settings. History has a fixed sort order and column widths. Description adapts to width. Merge nodes have a hollow marker and parent help.
- Selecting a row exposes full message, author/committer, original-offset dates, hash, parents and full refs below. Row labels are bounded previews with full tooltip/details; parsed messages within the read limit remain complete.
- View offers Older/Newer, range and status. Ctrl+Page Up/Down or scrolling past a page edge navigates 200-row pages with no total commit ceiling. Home returns to the newest commit when the History list has focus. Cache: three visited tabs, one page each, character budget, and 128 back cursors plus First history page. Other tabs retain session-only pages. The selected verified page also supplies the persisted startup preview. Eviction reloads page one. Refresh preserves the page for unchanged refs and HEAD. Otherwise it restarts and retains the selected hash if present.
- Loading, end/shallow boundary, empty and errors are distinct; View and Diagnostics expose limits. Read failures over retained rows show a compact diagnostic link. Failed/cancelled paging retains rows; ref/boundary changes require refresh. Missing objects are never fetched implicitly. Original Git stderr remains in session Diagnostics.
- Tab context menu: Refresh, Move left/right, Close, Close others; acts on clicked tab. Middle-click closes it. Active close cancels its read/selects a neighbor; inactive close preserves selected work. Closing never deletes repositories.

Pull shows **behind**, Push **ahead**, comparing the configured upstream from the local snapshot, even with a separate push destination. Counts load after rows. Zero is measured; dash means pending/unavailable/cancelled/failed. Help includes upstream/time/reason. Detached/unborn/no-upstream/missing-upstream/shallow cannot imply synchronization. Failed refresh retains stale counts; no server freshness claim without fetch.

Same-author peers use a muted yellow **row background**, retaining ordinary text color. Matching remains exact raw name/email ordinally and case-sensitively, without mailmap/committer; nonblank email required. Selected rows keep normal selection styling. High contrast suppresses the peer fill; accessible text explains the relation. Graph lanes use compact straight runs/rounded joins and hollow merge markers; selection preserves lane colors. Since 0.26.0, branch lanes stay fixed until their shared target; stash folding preserves visible-page size and original parent metadata.

The main footer and permanent history page-control bar are removed in 0.27.0. Installed version remains under Help; results/settings notices and limits remain in Diagnostics. Settings problems are also visible in the top-center caption. Caption glyphs are enlarged; their existing hit targets and window commands are retained. Tooltips give short action/count hints rather than prototype explanations.

## Compact caption and history (0.26.0)

File/View/Repository/Window/Help share the main window's draggable caption strip with its title and Minimize, Maximize/Restore and Close controls. Empty caption space retains standard move/double-click/system-menu behavior through WPF WindowChrome; Close follows existing shutdown handling. Other dialogs retain their native captions. The left toolbar is Open, **Fetch, Pull, Push, Commit**.

Each standard saved stash is one gray history entry connected to its base. Details retain its real parents and message. The Stashes inspector exposes staged and untracked content and Apply/Pop/Drop. Objects independently reachable through normal branches, tags, HEAD, or a stash base remain visible. Unusual stash entries remain available in the sidebar. All Commits retains 200 visible rows per page.

Branch tracks keep their lane and color until the actual shared ancestor, including consecutive merges with the same base. Wider rounded turns replace short zigzags. Independent roots, octopus and criss-cross merges and page boundaries use the same bounded graph rules. Layout remains capped at 64 occupied/reserved columns; unusually wide history reports the existing limit instead of drawing false connections.

## Operation feedback (0.25.0)

The top-center repository/branch panel keeps fixed title, status and duration positions. Timed Git actions and Stage/Unstage/Commit display elapsed seconds in a small capsule; phase text stays separate so changing digits cannot move it. The timer includes validation/execution and final reconciliation, not only the Git subprocess. A running command remains running through that reconciliation. History reads, page/ref navigation and refreshes also produce completion capsules since 0.27.0. Secondary status/diff scans stay quiet; action reconciliation keeps the original action timer.

The capsule fades in over 180 ms without restarting on each tick. At completion the capsule turns green for success, amber for conflict or failed refresh, red for failure, or neutral for cancellation, with a corresponding symbol and explicit outcome text. It holds for three seconds then fades over two; Windows animation preference/high contrast removes the fade. The caption, errors and retained Operation/commit results remain available after the capsule disappears. A new attempt replaces the old animation; switching repositories clears transient feedback instead of replaying it. Long captions/durations truncate within their slots with full tooltips/accessibility help. Details (ellipsis) and Cancel (cross) remain in reserved top-right space inside the panel.

## Workspace toolbar and appearance (0.24.0)

Repository tabs share the entire strip equally (one fills it, two split it, etc.); long names truncate with full-path tooltips. Existing keyboard selection, reorder/close menus and middle-click close remain.

Top-right **Open in** offers File Explorer, Rider and VS Code; **Console** opens Git Bash in the selected repository (also Ctrl+Alt+T; Explorer Ctrl+Alt+O). **Appearance** switches Dark/Light immediately and remembers it. Native title bars follow the palette where supported; Windows high contrast takes precedence. No Work/environment button is added.

Opening these menus performs no Git, tool discovery or filesystem preparation. Selecting a tool captures that repository, discovers a supported executable off-thread, then hands it the folder/project using literal arguments. Rider prefers a single root-level `.uproject`, then `.slnx`, `.sln`, `.csproj`; ambiguous/no matches open the folder. Nested projects are not searched. A missing tool prompts for its `.exe`, remembered in the profile; no dependency is installed. Loading/failure appears in the top-center caption without clearing history. External tools control their own lifetime; Shovel reports launch dispatch, not successful project loading, and never kills them on exit. Refresh/activation observes subsequent repository changes through the existing workflow.

## Repository sidebar (0.23.0)

**Rust selected submodules (2026-11-10):** the cached sidebar shows local branch tracking details and indexed submodule paths after history loads. Selecting a submodule or choosing Open opens its initialized child repository; an unavailable child reports the error in Activity. Update initializes/checks out the indexed commit; Sync updates the selected module URL from .gitmodules. Native Git preserves dirty-file protection and hooks. There is no force, recursive update, remote-latest selection, automatic staging or rollback. Accepted work survives tab closure; affected parent/child tabs refresh or become stale for their next activation. [Evidence and limits](rust-rewrite.md#selected-submodules-and-sidebar-data-2026-11-10).

**Rust interaction checkpoint (2026-11-10):** local branch rows receive keyboard focus on selection. Enter or double-click opens the existing captured-target checkout review; confirmation executes through the repository-owned queue. Remote context Fetch uses exactly the clicked configured remote, without inheriting or changing remembered toolbar flags. Same-target queued clicks coalesce; different remote targets remain distinct requests. Opening menus performs no preparation. [Evidence and remaining sidebar scope](rust-rewrite.md#sidebar-fetch-and-activation-2026-11-10).


Expandable **Branches**, **Remotes**, **Tags**, **Stashes** and **Submodules** use local snapshots. Lists refresh after first history, on stale activation or explicit Refresh; auto-fetch updates remote refs as described above, without inactive history preload. Empty groups are honest empty states; pending/failure text is explicit and failed refresh retains cached entries. Menus open from available data without preparation. The sidebar scrolls vertically; long labels ellipsize and reveal their full name on hover. Its splitter has no fixed maximum width, retaining 180 DIP for the workspace. The duplicate repository title and Local Changes entry are removed; Commit remains in the toolbar.

- **Branches:** current checkmark and local upstream counts (↑ ahead / ↓ behind). Single click locates its commit; double click or Enter switches. Right-click offers Switch, Show in history, Delete, Set upstream and Unset upstream. Existing clean-state/worktree/deletion protections apply. Counts reflect fetched local refs, not live server state; no upstream has no count, pending shows an ellipsis and removed upstream is identified.
- **Remotes:** configured remotes and their fetched remote-tracking branches. Click a branch to locate it; remote context menu Fetch performs the explicit fetch. Repository → Add remote (also the Remotes group menu) saves a name and URL/local path without contacting it. Choose Fetch explicitly, then Repository → Set upstream to select an existing fetched branch; Unset upstream is there too. Edit/delete remain deferred.
- **Tags:** click to locate the tagged commit, including older pages; no checkout or filtering. Tags pointing to non-commit objects have no history row and are omitted.
- **Stashes:** inline saved messages and selectors. Click a standard stash to select its gray commit marker in history. Click an unusual entry to select it in the Stashes inspector. Right-click opens Apply, Pop, or Drop. Repository → Stashes offers inspection, Create, and Restore staged state.
- **Submodules:** indexed gitlinks, including uninitialized ones. Click opens an initialized child as another repository tab. Right-click **Initialize / Update** checks out its recorded commit (may download); **Sync URL** copies configured URL changes. No force, recursive update, implicit stage or commit. Missing/uninitialized paths explain how to initialize; dirty collisions/active child operations fail with retained output. Add/remove/deinit/recursive/remote-latest management is deferred.

Navigation retains useful history while locating an uncached commit asynchronously, selects it and scrolls into view. All Commits returns to the first page after a jump. Read/time limits report failure rather than silently omit data; [architecture](architecture.md#repository-sidebar-0230) owns limits, including the current 256-saved-stash bound. A jump starts a fresh graph lane layout for that page; normal Older paging carries it forward.

## Committed changes (0.15.0)

Select a history commit and open the lower **Changes** tab. Its file list and colored/numbered unified diff load asynchronously, starting with the first file. The selected commit's metadata remains in **Commit**. Compare with parent 1 by default; merge commits offer each parent explicitly. Initial commits compare with the empty tree, while incomplete/shallow ancestry reports a limitation rather than pretending to be an initial commit. Empty commits show zero changed files. Binary files show stored old/new byte sizes; submodules remain pointer-only.

Amber **M**, green **+**, red **−** mark modified, added and deleted files here and in Local Changes; rename arrows and tooltips expose original names. Selection uses normal selection text; high contrast uses system colors and retains symbols/accessibility labels. Working files/index do not supply committed content. Raw patches/errors remain in the output expander. Changed commit/parent/tab cancels obsolete reads; same-comparison refresh failure retains useful content with an error. No preload/polling or startup history delay. Resize the lower panel/file-list divider; Changes reserves usable space at minimum window size.

## New local repository (0.21.0)

File or Repository → **New repository…** opens a fixed-size, close-only dialog immediately. Enter an absolute destination or Browse to an existing folder, and optionally enter the initial branch. Blank uses Git's default. Opening/editing options performs no Git or filesystem preparation; Create closes the dialog and starts validation/execution with top-center progress, Cancel and retained Operation output.

Create supports missing or populated ordinary folders, preserving files without staging, committing or adding a remote. The created worktree opens automatically with an honest no-commits state and subsequent local file count. An existing worktree root opens unchanged; the initial-branch option does not rename it. Failure retains the previous tab and explains the cause. Cancellation/partial failure keeps created files and opens the result only when fresh inspection confirms it is usable; it is not rollback. [Supported destinations and limits](architecture.md#local-repository-initialization-0210).

## Local Changes / Commit (0.13.0)

**Confirmed:** the toolbar's **Commit (count)** and sidebar Local changes open the same resizable owned modal, leaving history/page/selection visible behind it. A partially staged path counts once. Count is a local snapshot, read only for the selected tab after history is published, then refreshed with history or after actions; it can become stale after external edits. A pending/failed count is unknown, never a fabricated zero. No polling or inactive-tab preload. This replaces the embedded Local Changes workspace and its no-startup-status rule.

Left: unstaged/untracked/conflicted files above staged files, each with one action button. Select files (Ctrl/Shift multiselect) for **Stage** or **Unstage**; hold Shift while activating those same buttons for **Stage all** / **Unstage all**. Ignored files are excluded; force-add is unavailable; Discard is in the file menu. Partially staged files appear in both lists with independent diffs. Rename origins and exact paths remain in help; control characters are escaped in visible rows.

Right: numbered colored unified diff above subject/description and **Amend**. Added/removed markers and accessible descriptions supplement colors; selection retains normal styling. Ignore whitespace, bounded whole-file context and previous/next hunk navigation are real read options. Binary files show old/new byte sizes; submodules show pointers only. Oversized, non-UTF-8, linked paths, nested directories, unchanged content and missing objects have explicit notices; no implicit network retrieval. Image previews and general text side-by-side diffs remain deferred; conflicts use the dedicated editor above. Automatic reads suppress filters/external diff/textconv; filter/LFS output can differ from normal Git. Explicit whole-file staging honors configured clean filters.

**Selected hunks (0.14.0):** select any line inside a change block, or Ctrl/Shift-select several blocks, then use the single **Stage hunk(s)** / **Unstage hunk(s)** button beside the diff. This selects complete blocks, not individual lines; accessible row descriptions identify each block. Ordinary tracked text modifications are supported with normal diff options; unavailable types/options explain why and retain whole-file actions. The command preserves working files, unrelated index edits, draft and selected file. It clears block selection after refresh; stale previews fail visibly and reinspect without retrying. [Architecture](architecture.md#selected-hunks-0140) owns exact restrictions and race limits.

**Commit** records the staged index with the entered message. **Amend** can preload the previous message when the draft is empty; execution confirms the actual branch/hash because it rewrites that tip. Hold Shift for **Commit and Push**, using the attached branch's configured upstream; a missing upstream disables that variant with a reason. No force push. Push failure retains the new commit and reports the two outcomes separately. Conflicted index entries block commit; after resolving and staging files in the conflict editor, a pending merge can be committed here. Other sequence recovery uses the sidebar/Repository controls described below.

Opening binds cached rows/draft immediately, then reads after layout; it never fetches. First load, clean lists, active reads/actions, stale rows, failures and conflicts remain distinct. Refresh/Cancel is one modal control. Failed/cancelled status reads keep useful rows but disable writes until a fresh context is available. New selection cancels obsolete diff work. Static action results and retained output stay in the modal; command duration stays at top center. Closing cancels/drains/reinspects, without claiming undo. History refreshes after the modal closes following a mutation.

**0.16.0 binary comparison:** old/new cards show file extension, a generic file icon and size below in binary units plus exact bytes. Added/deleted sides say “No file,” distinct from an empty file. LFS labels and logical asset sizes come from bounded local pointer metadata; no asset download or helper is needed. Text files keep the normal numbered diff; in-app image preview remains deferred. The same cards serve historical Changes.

**0.16.0 file-action feedback:** file Stage/Unstage updates affected rows from real Git status before a wider background scan. Keep selection on the same path when its side changes. A short trailing delay coalesces successive actions; cached rows remain usable, newer generations supersede old reads and a failed full refresh visibly marks retained rows stale. Bottom activity bars and the ticking commit footer are removed. Static results/errors, Refresh/Cancel, in-memory phase timings and command-only top-center duration remain. Ordinary background work adds no throbber or polling.

File selection and last output remain session-only. Draft persistence in 0.22.0 supersedes the old session-only draft policy; successful commit clears the submitted draft, failed commit retains it. Since 0.27.1, temporary file-sharing/lock failures get short background retries without delaying modal opening. Persistent failures retain the save/load problem and editor text; a competing profile's newer draft is preserved, with this window's text in its own recovery copy when storage permits. [Storage and recovery limits](architecture.md#integrated-branch-management-and-drafts-0220).

## Local Changes file menus (0.19.0)

Right-click a staged or unstaged/untracked/conflicted row for **Stage/Unstage**, **Stage all/Unstage all**, **Open**, **Show in File Explorer**, **Copy path** and **Copy full path**. A selected row keeps its multiselection; a different row becomes the single target. Blank space has no file menu. The menu captures its targets, so refresh cannot silently redirect a command; reopen a stale menu. Opening starts no Git/filesystem preparation. A right-click selection's diff waits until the menu closes; existing useful content remains visible.

Stage/Unstage operates on the captured selection; the explicit All entry uses all rows on that side. Shift does not expand these menu commands. In a file grid, **Enter** stages/unstages selected files, **Ctrl+Shift+Alt+S** acts on all listed files, **Ctrl+C / Ctrl+Shift+C** copies relative/full paths, and **Ctrl+Shift+Alt+O** opens one file. **Shift+F10 / Menu key** uses the native context menu; Enter inside the popup activates its highlighted item. Shortcuts are scoped to file grids/menus, leaving message editing and diff selection alone.

Open/Explorer require one selected row. Open uses the **current working file** and its Windows default application, even from the staged list; it does not export staged content. A deleted row explains why Open is unavailable; Explorer selects an existing file or opens the nearest existing containing folder. Copies preserve exact paths, one per line. Clipboard/default-app/permission failures are localized without logging contents. File handoff is asynchronous and bounded, but an already sent Windows request cannot be retracted. External application lifetime is not tracked; refresh after editing.

### Selected-file actions (0.20.0)

**Discard changes…** (Delete in a file grid) opens immediately with the repository, HEAD and exact selected paths/rename endpoints. Cancel is the default. Unstaged tracked files restore from the index, preserving staged content; staged selections restore **both index and working files to HEAD**, including unstaged edits at those paths. Selected untracked files and unborn staged additions are permanently removed, without a recycle bin or promise of undo. Conflicted files, submodule directories and linked paths are excluded. Submission rechecks state; cancellation/failure can leave partial results, which are reinspected without automatic cleanup.

**Stash selected files…** shows the selected paths and optional message. It saves both staged and unstaged content for those paths, plus selected untracked files; unrelated index/worktree content stays in place. Inspect/apply/pop/drop the result in Stashes. Git can reject applying into a dirty index. A stash saved before cancellation remains available; partial index cleanup is reported separately, never retried automatically.

**External Diff** runs the configured Git diff tool for one file and the selected staged/unstaged side; an untracked file compares against empty content. Missing configuration and tool failures are explained after submission. The command remains tracked until its process exits or is cancelled; a tool that detaches itself cannot be tracked afterward.

**History… / Blame / Timeline…** opens a resizable window before reading. History follows the captured HEAD's **first-parent file ancestry and renames**, with 200-row pages and commit metadata/real changed-file diffs; it is distinct from main-window All Commits. Blame shows line, author, date, hash and committed text at that tip, excluding working edits. Refresh rereads the captured tip; reopen for a new HEAD. Loading retains existing rows; no history, missing objects, unsupported/binary blame and bounded-read failures are explicit. No automatic fetch.

**Ignore** offers literal selected paths or their extensions throughout the repository, for untracked files only. It appends root `.gitignore` rules without removing files or untracking content; nested overrides are reported. **LFS** adds exact-path tracking/reset rules to root `.gitattributes`, preserving other rules. Tracking needs existing Git LFS/filter setup; neither action installs hooks, migrates history, downloads or restages content. Review/stage the rule file and affected files yourself; more-specific attribute overrides are reported.

**Save as Patch…** exports selected staged or unstaged/untracked changes, including binary patches, through a save picker with overwrite confirmation. It never stages/discards source files; failed/cancelled writes preserve an existing destination. Limits and configured-filter differences are described in [architecture](architecture.md#selected-file-actions-0200). Menu actions retain captured targets and Shift does not expand their scope.

## Stashes (0.18.0)

Repository → **Stashes** opens a resizable owned window over retained history; the sidebar now lists entries directly. Opening uses the tab's cached list/message immediately, then refreshes local stashes in the background; no remote queries, initial Git prerequisite or polling. Select an entry for its full hash/message and stored files/diffs: all tracked changes, saved staged changes, saved unstaged changes, or saved untracked files. Text/binary/LFS views are shared with historical Changes; current working files never supply saved content.

**Create stash** accepts an optional message and unchecked **Include untracked files**. It saves staged/unstaged changes and removes those saved changes from the worktree; ignored files and submodule contents are excluded. **Apply** restores the selected entry and keeps it. **Pop** applies first and removes that entry only after successful application with no detected conflicts and an unchanged stash list. Unchecked **Restore staged state** controls both Apply and Pop. **Drop** confirms the exact repository, stash selector/hash/message and loss of the saved entry; it does not change working files and offers no guaranteed undo.

Empty lists, loading, stale refresh failures and command results are explicit. Selection follows the saved hash across refreshed ordinal numbers; useful list rows/draft survive failures and modal reopening during the session. Failed list reads disable selected-entry writes until refresh succeeds. Commands expose top-center duration/Cancel and retained in-memory output in the modal. Close cancels/drains work; history/counts refresh afterward. No automatic retry or rollback.

Conflicts or incomplete restoration keep the stash; partial Pop success explicitly says when changes were applied but removal was not confirmed. Do not blindly apply again. Resolve and stage files in Local Changes; stash conflicts have no Continue/Skip/Abort sequence. [Architecture](architecture.md#stashes-0180) owns limits and external-client races.

## Conflict recovery (0.17.0)

Detected merge, rebase, cherry-pick and revert operations expose **Continue**, **Abort**, and **Skip** when a current replayed commit is known. Controls appear in the sidebar and Repository → Recovery from the cached snapshot; opening them performs no Git or filesystem work. Reopening a repository rediscovers Git's state rather than replaying a saved action.

Open **Local Changes**, use Resolve conflict for each file and stage the resolutions, then close that modal and choose **Continue**. Continue uses Git's existing message; it refuses unresolved index entries. A subsequent conflict keeps recovery controls available. Abort confirms the repository, branch and observed original tip; Skip also identifies the current commit and warns that resolution edits will be discarded. Git may fail to restore all earlier uncommitted changes. Neither action promises complete undo.

Commands use top-center progress/Cancel and retained Operation output. Existing history remains visible. Failures/cancellation re-read state; no automatic abort, stash deletion, lock cleanup or retry. A conflict while restoring an auto-stash remains a conflict even after the sequence ends: use Local Changes and inspect the preserved entry in Stashes. Mailbox (`git am`), ambiguous/oversized state and interactive todo/message editing remain unsupported. Hooks, signing and existing rebase exec steps remain enabled; unsupported input still requires existing tools. Sequence recovery remains separate from the per-file conflict editor.

## Explicit branch and remote workflows (0.8.0)

Branch split button defaults to New branch (name, start reference, optional checkout); arrow lists local branches for switching. Start points bind observed commits. New branches do not inherit tracking; Push can set upstream. The commit editor can create an initial commit in an unborn repository.

**Confirmed 2026-10-28:** operation dialogs open fully editable from the tab's local snapshot, with no Git queries, remote checks or preparation on opening. Pull, Fetch, Push and branch options are fixed-size, with only Close in the title bar (no resizing/minimize/maximize); long content scrolls. Remote names include configured but unfetched remotes; branch choices reflect locally known refs. Use explicit Fetch to discover new remote branches, or Refresh after external local configuration changes. Target help explains that execution uses the named remote's current configuration. Fetch chooses one/all remotes; Push chooses source, remote and destination with unchecked all-tags/set-upstream options.

Ordinary UI interactions must respond promptly, without a loading prerequisite. Necessary command validation/execution runs after submission with visible progress. Explain and discuss any unavoidable new UI wait rather than silently introducing one. Pull still fetches its selected branch before integrating; merely opening any dialog never fetches.

**Confirmed 2026-10-28:** Pull defaults to **Rebase**, with **Merge** as the alternative. Rebase replays local commits and changes their hashes; Merge preserves them and creates a merge commit for divergence. An initially unchecked **Automatically stash and reapply local changes** checkbox uses Git's tracked-file auto-stash. Untracked files remain in place; staged content can return unstaged. Git protects ordinary collisions/dirty state; Shovel no longer rejects all untracked files. Conflicts retain Git recovery state and original output, with in-app Continue/Skip/Abort and retained output; a conflict during stash restoration must not appear as successful completion. See Conflict recovery above; conflict editing remains deferred.

Pull preserves existing sparse-checkout patterns and only updates superproject references to submodules. Submodule contents are neither updated nor included in auto-stash; use existing tools for those workflows. Branch switching in these repository modes remains deferred.

Normal action buttons execute without an additional trust checkbox. **Submitting Pull options closes the options modal immediately**; the same shared flow applies to Fetch/Push/branch actions. The main window shows the actual phase (checking targets, fetching, checking fetched commit, updating local branch), elapsed time and indeterminate progress at top center. Existing history stays visible/selectable. Cancel is available there and in Repository; cancellation is unavailable during fresh inspection. Missing targets/dependencies disable actions with localized help.

Operation details opens below with the repository, full result explanation and bounded original/redacted Git output. Success/failure/cancellation persists at top center and in details after reinspection. A failed refresh is distinct from Git success. One last result per repository is kept in memory, shown on its repository tab; cancelling a later options dialog preserves it. No percentage is invented. Authentication prompts are owned by the main window after options close. After options close, execution/reconciliation permits tab navigation and work in independent repositories. Closing while a user operation runs reveals its owning tab and operation details; background fetch is cancelled and drained. Cancellation stops owned work and reinspects; it does not undo changes. Related caches become stale after every attempt; retry uses fresh targets. No automatic retries of user mutations, abort or lock removal; auto-stash occurs only when selected for Pull.

Badges distinguish local/tag/remote refs with original drawings. Check marks current tip, including detached HEAD. Only a local branch and its configured same-tip upstream share a local-name badge with remote icon; unrelated remotes stay separate. Full refs and relationship appear in help/accessibility. Remote icons describe local tracking tips.

## Authentication prompts (0.9.1)

Explicit Fetch/Pull/Push can open owned Git authentication prompts through Git/bundled OpenSSH askpass. Show operation/repository, plain request and Waiting for authentication input. Replies are masked, including usernames/host-key answers; host acceptance is explicit after fingerprint verification. OpenSSH confirmation has Approve request; Enter defaults to Cancel. Informational prompts last until helper exit/cancel.

Closing/cancelling stops and reconciles the operation; timeout is two minutes, with bounded requests and connection failures shown. Shovel saves no credentials/prompts; configured Git helpers may store credentials and OpenSSH may save accepted keys. Browser/GCM sign-in, signing, custom SSH and interactive hooks still need existing tools. Live provider/focus/input behavior is unverified. History never authenticates.

## Interface and remaining workflows

**Confirmed 2026-10-28:** default dark client area inspired by the supplied screenshot: distinct chrome, repository tabs, sidebar, history and details surfaces. Shared hover/pressed/disabled/selection/focus states extend to existing dialogs; lower tabs use an orange underline. [Theme](theme.md) owns colors and conventions. Shovel title bars now match the dark chrome through native Windows styling, with system high-contrast fallback; pickers/message boxes remain OS-owned. 0.24.0 adds live Dark/Light selection and matching native chrome; further polish remains deferred.

Current frame: File/View/Repository/Window/Help; Open/Commit/Fetch/Pull/Push; repository/branch/operation timer and Branch menu; repository tabs; Local changes modal entry/All Commits sidebar; history; resizable details. Repository owns secondary actions, Git selection and Diagnostics. Icon: selected front-facing silver shovel, cropped shaft, blue circle.

Unfinished Explorer/Terminal/Editor/Tools buttons, sidebar destinations and force options are omitted. Stashes is available in the sidebar and Repository menu. Historical file-tree browsing, other mutations/tools remain pending. Conflict editing is delivered above. Future controls ship with functionality. Filtering is revisited only when requested.

**Proposed refinements:** context menus target the clicked object while preserving a containing multiselection; shared commands serve menus/toolbar/shortcuts. Large rebase/merge editors show real plans/context. Dragging proposes an operation, never rewrites immediately. The previously proposed separate embedded Changes workspace is superseded by the confirmed modal design above.

| Target workflow | Behavior and failure states |
| --- | --- |
| Open/init/clone | Path/remote choice; async progress/cancel; distinct missing Git/invalid path/empty state. Preserve partial clone destinations for explicit recovery. |
| History/files/diffs | Incremental real metadata/tree/content; distinguish no matches, shallow/missing objects, binary and oversized content from errors. |
| Stage/commit/amend | Real file/hunk/index changes; preserve draft/selection; show stale-hunk, lock, hook/signing failures with current Git state. |
| Branch/network/stash | Concrete refs/remotes/scope; explain divergence, rejection, auth/network failure/conflicts; no destructive retry. |
| Conflict/sequence | Persistent context banner; valid resolve/continue/skip/abort. Reopen reconstructs observed state; dismissing a dialog never ends/replays a sequence. |
| External tools | Track sessions, reconcile edits and retain selection; launcher exit alone may not mean editor completion. |
| Close/tray | Optional explicit close-versus-exit setting; no surprise autostart; hidden does not mean idle. |

Reference: original attachment unavailable; 2026-10-25 screenshot confirmed headerless history. [Fork research](research/fork-ui-observations.md) separates old official screenshots/animations from inference. No proprietary assets or broader parity claim.

## Update experience (confirmed)

**0.35.0:** choose **Stable — tested releases** or **Beta — latest builds for testing** in Help → Shovel updates. Stable is the default; the saved choice controls both launch and manual checks. Changing it clears a staged update and requires a fresh check, with the selector disabled during checking/installing. Switching to Stable from a newer Beta waits for a newer Stable rather than downgrading. Each task produces Beta; Stable publication follows explicit owner approval. 0.35.0 starts both channels at the same version.

**Update behavior:** [0.39.0 approved updates](#side-by-side-diffs-and-approved-updates-0390) supersedes automatic launch download/restart. Public MIT source and signed feeds use GlebHmarsky/Shovel; [distribution](distribution.md) owns installation/recovery.

States: checking, current, available, downloading, verifying, ready, postponed, blocked by work, installing, failed, recovered. [Update requirements](requirements.md#updates-and-distribution) owns install/authenticity/failure acceptance.
