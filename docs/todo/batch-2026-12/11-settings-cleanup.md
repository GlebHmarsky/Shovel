# Task 11: Settings: visual cleanup and reorganization

**Priority:** P2 · **Size:** M · **Depends on:** your approval of the structure

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `settings_ui.rs`, `git_identity.rs`, `strings.json`; `settings_ui_tests`, `avatar_tests`; six new screenshot scenes.

- **The old return icon is found:** the text "Marker (↩ after the subject)" (`SettingsDescriptionMarker`), drawn by the system emoji font. No other such leftover was found in `strings.json`.
- Seven pages: Appearance, History & avatars, Diff, Git, Git identity, Tools, Updates. Problems: checkboxes miss the label column, radios mix wrapping and stacking, Tools is the only framed page, Sync/Pull/Push has no heading, commit placement sits under Appearance.
- The footer order (Cancel, Save) differs from every other form; it is the review-pass leftover in ui.md.
- Proposed structure to approve: **General** (theme, accent, scale) · **Local Changes** (placement, file view) · **History** (labels, description, avatars) · **Diff** · **Network** (auto-fetch, Sync or Pull/Push) · **Git identity** · **Tools** · **Updates**.

## Open questions

- [ ] Approve or change the structure above?
- [ ] Also fix the footer order (Save first)? Recommended: yes.

## Requirements (owner, 2026-12-04)

The Settings window feels scattered and inconsistent: sections look different from each other and are poorly organized. Some places still use outdated assets, e.g. the History / Avatar settings still show the old return/back icon that was replaced elsewhere in the app.

### Desired behavior

- One consistent layout for every settings page: same headings, spacing, label/control alignment, help-text style and control sizes.
- Logical grouping: related options sit together under clear section headings; nothing important is buried or duplicated.
- Every icon in Settings matches the current icon set; no leftovers from earlier versions.
- Visual changes only: keep all existing settings, their keys and saved values working.

### Process

- First, review all settings pages and propose a new structure (sections and which option goes where). Show it to the user before moving things.
- Then apply the layout and icon fixes.

### Acceptance criteria

- The old return/back icon in History / Avatar settings is replaced with the current one.
- A search of the codebase finds no other outdated icons still referenced (in Settings or anywhere else).
- All settings pages share the same layout and styles.
- Proposed structure approved by the user before reorganizing.
- Existing user settings load and save correctly after the change.
- Screenshots of every settings page sent to the user before shipping.
