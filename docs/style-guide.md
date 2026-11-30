# Shovel UI style guide

Use the Fetch, Pull and Push dialogs as the reference for new Shovel forms. Reuse the controls and semantic palette in [workspace_style.rs](../rust/desktop/src/workspace_style.rs). User-visible behavior belongs in [product.md](product.md), open work in [todo/](todo/README.md), and live checks in [testing.md](testing.md).

## Windows, dialogs and popups

- Open blocking forms, approvals and destructive reviews in the Shovel viewport that launched them. Center them in the owner's visible client area and dim that owner. A review launched from the separate Commit window belongs inside that window. Use `show_dialog`, `dialog_body`, `dialog_footer` and `dialog_initial_focus` where they fit.
- While a modal is open, keep pointer and keyboard input inside it. Block the owner's repository selector and tabs, history, sidebar, shortcuts and caption actions along with other background controls. Close stale owner menus on entry and restore valid owner focus on dismissal. In a stack of dialogs, only the top one receives input. Retain the original repository and target throughout the review and execution.
- Activity is a light-dismiss popup (`show_light_dismiss_window`): no × button; a click outside it or Escape closes it, and moving or resizing it does not. Its size stays as saved whatever the tab or content.
- Activity, Help, File History, Blame and the Stashes inspector are modeless for browsing. A confirmation opened within an inspector blocks interaction with its owner. Let menus and dropdowns consume their own keyboard input before the owning dialog handles it.
- Use [native window placement](../rust/desktop/src/native_windows.rs) for separate app viewports. Place them over their launcher, using the launcher's monitor work area and Windows DPI. Keep saved inspector sizes when they fit. Preserve the separate Commit window's resizable, close-only native caption. Use Windows' own controls and ownership for system file and folder choosers.

## Heading, body and footer

- Put a clear task name on one line. Anchor the **close button to the right edge of the dialog header**, inside the frame inset. Allocate its position before laying out the title so changes to title length, localization and body width cannot put it beside the title. Reserve room for the full hit target and truncate the title if necessary.
- Give the close control a visible resting target, distinct hover and pressed feedback, a keyboard focus outline and a localized accessible name. Keep the painted button and hit target aligned. When dismissal is blocked, X and Cancel cannot activate. Use Escape to dismiss when allowed, with an open dropdown taking Escape first. Clicking a modal backdrop leaves the review open.
- Fit short bodies to their content. Cap long bodies to the available viewport height and scroll the contents while keeping the heading and footer reachable. Avoid stretching a short form just to match another window. Use the same spacing rhythm in Settings and short forms such as Manage Remotes. Align related fields and show a brief useful empty or unavailable state.
- Put typical action rows horizontally at the bottom right. In Fetch, Pull and Push, the visual order is the named primary action, then **Cancel**. Use a concrete action label. Differentiate the primary action from secondary controls and keyboard focus from hover.
- Tab and Shift+Tab should follow the form's logical order. Enter activates the focused control. Give the primary network action initial focus when actionable; other forms start on their first field, and destructive or history-rewriting reviews start on Cancel so Enter never confirms them unprompted. A text field, checkbox or open dropdown retains its own keyboard behavior. High-impact actions need a deliberate confirmation that shows the actual target and its consequences.

## Forms, palette and feedback

- Show scope before options. In network forms, put the remote and applicable source or destination first, with related labels and fields aligned. Pull reads top to bottom as **Remote**, **Branch**, **Into**, then integration options. Keep dropdown selection and editable branch entry available where supported. Use cached data when presenting options.
- Use the shared `dialog_checkbox` for these forms. Checked options and primary network actions share the Appearance accent with the current History branch. Orange is the default, with Blue, Teal and Purple presets available. Use the palette's contrasting text and tick colors. Preserve a visible hit target, label and distinct checked, focus and disabled states. Pair semantic colors with text or symbols. Keep status, destructive action and stash colors independent of presets. Honor Windows high contrast and verify legibility in Light and Dark.
- Pull-specific default: automatic stash starts checked when no choice is saved. An explicit saved choice wins, including off. Opening or dismissing a network form can retain choices without running Git. Only submitting executes the action. The [network form implementation](../rust/desktop/src/operations.rs) owns these behaviors.
- Use short, localized copy. Name the branch, remote, repository or paths affected. Add a concrete consequence when the target and action alone do not explain it. Keep full identifiers, supplemental explanations and verbose operation output in tooltips, details or bounded reading areas as appropriate.

## Layout stability and messages

- Messages never shift or resize the layout: no layout jumps, and no animation. Show something new that needs attention in a modal (`show_dialog` with the close button, Escape and OK), never as inline text that pushes other controls.
- Two animations are allowed. The header's idle/busy roll stays inside its fixed, clipped block, so nothing else moves. The History filter bar, opened only on request (Ctrl+F, Repository → Filter), slides down and pushes the list. Both honor Windows "reduce animations".

## Tabs, type, radius, spacing, tooltips and icons

Owner rules from 2026-11-30. Define each scale once in [workspace_style.rs](../rust/desktop/src/workspace_style.rs) and use it everywhere; no one-off values.

- **One tab style for horizontal tab rows** (details pane Commit / Changed Files, Activity All / User / Background, and any future row): one shared component, `accent_tab` in `workspace_style.rs`. Text labels sit on the plain background with no button boxes; the active tab's text is in the Appearance accent with an accent underline, inactive tabs are muted. Never a hard-coded color. The sidebar's stacked History / Local Changes switches are modes, not tabs, and keep their full-row highlight. Repository tabs are their own strip: only the selected tab is rounded (top corners) and flows into the workspace.
- **One type scale:** body, small/secondary and section header. Apply it to the sidebar, toolbar buttons, menus, History rows, the details pane and dialogs. Only the central header block keeps its own two fonts.
- **One corner-radius scale:** small for chips, badges and buttons; medium for selections and panels. The window, the central header block, buttons, selected rows and the selected repository tab use it.
- **Compact spacing:** list rows touch with no gap between them, so a multi-selection reads as one block; a little inner padding keeps labels readable. Button inner padding is one compact value. Avoid extra space between sections.
- **Short, human tooltips:** at most about 10 words (fewer is better), saying what the control does or what the item is, for a normal user. No hashes, UTC offsets, ref paths or Git jargon, and never a repeat of the visible label or of counts the control already shows. Full technical detail belongs in the details pane or Activity.
- **Icons:** Phosphor icons used as-is, one style across the UI; no hand-drawn substitutes. An icon is one shape (or flattened) so a translucent or gray color renders evenly with no darker overlaps. Check normal, disabled/gray and accent at 100% and 150%.

## File status badges

- Every file list uses the one shared badge: a small rounded square with a centered glyph, the same size and baseline everywhere, centered at 100% and 150%, with an accessible name ("Modified").
- Badges are vector shapes (or Phosphor icons) aligned to the pixel grid, never text glyphs, so they stay crisp at every scale, including fractional ones like 125% and 130%.
- Modified `M` yellow, Added `+` green, Deleted `−` red, Renamed `R` and Copied `C` blue, Type change `T` gray. Conflict is a different shape, an orange warning triangle with `!`. Badge colors are fixed status colors, independent of the Appearance accent.

## Commit targets and destructive actions

- For a commit review, show the subject and about eight characters of the SHA, plus the shared author picture or initials and author name when available. Include the date when it distinguishes results. Keep the exact SHA in the captured request and expose it on demand. Leave the body for commit details unless it is essential to the decision. Use the [shared avatar presentation](../rust/desktop/src/avatars.rs).
- Keep fetched author pictures. For generated avatars use bold, near-white initials on a vertical gradient with the lighter shade at the bottom. Keep the initials legible over both shades. Use the same normalized author identity for color across repositories, falling back to the name when email is absent.
- Open one **Reset Branch to Here** review for the captured branch and target commit. Show **Soft**, **Mixed** and **Hard** together, with Mixed selected initially. Use green, amber and red accents with labels and a visible selection. Soft keeps the current index and working files. Mixed resets the index and keeps working files. Hard discards affected tracked changes and may remove untracked paths that obstruct writing tracked files. Require explicit confirmation for the chosen mode. **Undo Last Commit** is a distinct Soft review of the captured first parent.
- Opening an action menu uses cached state. Load missing review data off the UI thread and revalidate the captured repository and target through the regular Git mutation path at submission. Closing or switching views does not cancel accepted Git work. Use the existing [history review](../rust/desktop/src/history_review.rs) and [reset flow](../rust/desktop/src/branches.rs).

## History and conflict resolution

- Keep History keyboard commands local to its focused list. Up and Down select a commit and immediately refresh its details. Left and Right switch adjacent repository tabs while preserving History context. Home moves to the newest page. Respect text fields and other focused controls.
- Keep verified incoming-only commit markers and text muted gray, including on hover and selection. Apply the Appearance accent to the current branch's graph line only, never to ref labels. Local branch labels, including the current one, are green; remote branch labels have a red outline; tags use a muted blue-violet; stashes a neutral gray. Classify against the configured upstream and local branch ancestry after Fetch while retaining the current selection and scroll position.
- Show a reachable stash as a distinct gray graph point attached to its actual base, normally on a full-width side lane. A sole stash on the newest base extends its lane vertically. Older bases and multiple stashes keep independent leaves. The History context menu applies to the exact selected stash. Sidebar-only stashes stay available in the inspector.
- Place the recovery banner above History inside the central workspace, outside the repository sidebar. With unresolved conflicts, emphasize **Resolve**, opening the configured Local Changes view or Commit window. If conflict state is unknown, show that it is being checked. Once verified clear, offer the operation-specific **Continue** in the banner and Commit footer. Keep Abort's separate confirmation. Skip appears in the banner only for a paused rebase. A standalone Stash Apply or Pop does not create a Continue action.
- In the conflict summary, show the file path and two compact cards with verified source identities and available commit metadata. Preserve meaningful roles across rebase and stash. Put a checkbox at the inward edge of each card and highlight only the selected connector paths toward the action. One side offers its corresponding resolution, and both sides offer Merge with the configured external tool when available. Keep file contents, conflict markers and the optional internal editor out of the summary. See [conflict presentation](../rust/desktop/src/conflict.rs) and [recovery presentation](../rust/desktop/src/recovery_ui.rs).

## Review the actual interaction

- Check compact and normal owner sizes in Light and Dark, with narrow layouts or long labels as appropriate. Verify placement relative to the final dialog frame: X is at the top right with its real hover and hit bounds, the footer fits at the lower right, and overflow scrolls inside the body.
- Test real focus and input transitions. Confirm the dimmed owner cannot activate tabs or shortcuts, the modal's controls receive Tab and Enter, dropdowns handle Escape before dismissal, and closing restores owner focus. For blocked dialogs verify both keyboard and pointer cannot activate disabled dismissal.
- Exercise actual affected targets and cancellation in disposable Git repositories. Relevant examples are in the [network dialog tests](../rust/desktop/src/operations.rs), [shared close-control tests](../rust/desktop/src/workspace_style.rs), [workspace interaction tests](../rust/desktop/src/workspace_interaction_tests.rs) and [conflict interaction tests](../rust/desktop/src/commit_conflict_tests.rs).
- Record which checks used headless input or hidden native windows. Physical mixed-DPI placement, screen readers, visible input and installed acceptance belong to the Stable acceptance run in [testing.md](testing.md).
