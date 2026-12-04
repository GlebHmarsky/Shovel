# Task 1 and 4: Fetch: options dropdown instead of opening the modal directly

**Priority:** P1 · **Size:** M · **Depends on:** none

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `network_forms.rs` (`toolbar`, `network_clicked`, `options_dialog`), `workspace_style.rs` (`options_button`, `options_menu`), `sync_button.rs`, `branches.rs`, `context_menu.rs`, `toolbar.rs`, `operation_submission.rs`, `operation_admission.rs`, `strings.json`; tests `operation_queue_options_tests`, `operations_tests`, `sync_button_tests`.

- Only the Fetch, Pull and Push chevrons open a modal. Sync and Branch already open dropdowns.
- Saved options, pre-fill, save on change even when cancelled, restart persistence and the dialog's own run button all exist. They are saved per repository and action in `NetworkActions`.
- **Contradiction:** the first main-button click in a repository still opens the dialog (product.md), so one click is not always one click today.
- **Risk:** `NetworkActions` keeps 60 entries, so with many repositories saved options can be lost silently. Raise the limit here.
- Missing: Fetch All, and proven arrow-key and Enter navigation. Sync and Branch menus use raw buttons instead of the shared `context_menu` items.
- Manual fetches have no concurrency cap: Fetch All needs one, and it must skip repositories without remotes.

## Open questions

- [ ] Keep the first-click dialog for a repository whose options were never confirmed? Recommended: remove it and use the defaults.
- [ ] Fetch All failures: one summary (recommended) or one window per repository?
- [ ] Fetch All when a tab was never loaded: fetch it too (recommended)?

## Requirements (owner, 2026-12-04)

**Task 1: Fetch: options dropdown instead of opening the modal directly**

### Current behavior

The options toggle (chevron) on the Fetch button opens the fetch options modal immediately.

### Desired behavior

- Clicking the chevron opens a small dropdown menu anchored to the button, not the modal.
- The dropdown contains two items:
  - Fetch All Open Repositories — immediately fetches every repository that has a tab open in the tab bar, using the saved fetch settings.
  - Fetch Options… (the ellipsis signals that a dialog follows).
- Choosing Fetch Options… opens the existing fetch options modal.
- The modal has its own Fetch button: the user adjusts the settings, then runs the fetch from there.
- Settings chosen in the modal are saved and reused by future fetches, both from the modal and from the main Fetch button, and survive an app restart.
- Clicking the main part of the Fetch button keeps working as now: one-click fetch, using the saved settings.

### Acceptance criteria

- Chevron opens a dropdown; the modal never opens directly from the chevron.
- Dropdown closes on Esc, on outside click, and after an item is chosen.
- "Fetch Options…" opens the modal with the last saved settings pre-filled.
- The Fetch button inside the modal saves the settings, closes the modal and starts the fetch.
- Closing the modal without fetching does not run a fetch, but the changed settings are still saved.
- Saved settings persist across app restarts.
- The main Fetch button behaves as before, using the saved settings.
- Keyboard navigation works in the dropdown (arrow keys, Enter).
- "Fetch All Open Repositories" fetches every repo open in the tab bar, not just the active tab; progress and per-repo errors are visible, and one failing repo does not stop the others.

**Task 4: Toolbar: every chevron opens a dropdown, never a modal directly**

Generalizes task 1 to all toolbar split buttons: Fetch, Sync, Pull, Push, Branch (and any other button with a chevron that currently opens a modal).

### Desired behavior

- Any button that looks like a dropdown (has a chevron) opens a dropdown menu, never a modal directly.
- Each dropdown has at least one item, <Action> Options… (e.g. Pull Options…, Push Options…, Sync Options…), which opens that action's existing options modal. A single-item dropdown is fine.
- Extra quick actions go into the dropdown where they make sense (e.g. Fetch All Open Repositories from task 1).
- Each options modal follows the task 1 pattern: settings are pre-filled from the last saved values, saved on close (with or without running), persist across restarts, and are used by the button's one-click action. The modal has its own button to run the action.
- The main part of each button keeps its one-click behavior.
- Branch: if its chevron already opens a list (not a modal), keep it; only replace a modal opened directly from the chevron.

### Acceptance criteria

- No toolbar chevron opens a modal directly.
- Every dropdown has an "<Action> Options…" item that opens the matching modal.
- Dropdowns look and behave the same everywhere (position, Esc / outside click to close, keyboard navigation).
- Options for every action persist across restarts and are used by the one-click action.
