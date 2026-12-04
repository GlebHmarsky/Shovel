# Task 3: Tab bar: fix height mismatch and use rounded tab highlights

**Priority:** P2 · **Size:** S · **Depends on:** none

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `tab_strip.rs`; tests in it, `workspace_tabs_tests`, `workspace_layout_tests`; style guide tab rule.

- The dark strip is a deliberate 3 px top margin (`STRIP_TOP`): strip 24 px, tabs 21 px. There is no gap below.
- Hover already fills the tab but is square. The selected tab already has rounded top corners and does not change on hover.
- **Contradiction:** the owner rule of 2026-11-30 (style guide, and a test) says only the selected tab is rounded, top corners only, and it flows into the workspace.

## Open questions

- [ ] Rounded corners: top two only, so the selected tab still flows into the workspace (recommended), or all four?
- [ ] Make the strip 21 px (recommended, thinner) or the tabs 24 px?

## Requirements (owner, 2026-12-04)

### Current behavior

- The horizontal tab bar (open repository tabs) is slightly taller than the tabs inside it, so a dark strip is visible above the tabs.
- Hover and selected highlights on tabs have square corners.

### Desired behavior

- The tab bar height matches the tabs exactly: no visible gap or dark strip above or below them.
- A hovered or selected tab's highlight fills the full height of the bar, touching its top and bottom edges.
- Hover and selected highlights have rounded corners. The selected tab shows its rounded highlight by default, without hovering.

### Acceptance criteria

- No dark strip or gap above or below the tabs, at any window width and with any number of tabs.
- Hover highlight spans the full bar height and has rounded corners.
- Selected tab highlight spans the full bar height and has rounded corners, always visible.
- Hovering the selected tab does not change its shape or size.
- Check light and dark themes, if both exist.
