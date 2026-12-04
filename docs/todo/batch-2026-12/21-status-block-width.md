# Task 21: Top-center status block: 1.3× wider

**Priority:** P2 · **Size:** S · **Depends on:** after 1+4 (same file); best with 6

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `toolbar.rs` (`context_width`); `header_status_tests`, `workspace_layout_tests`.

- Width is clamped to 105 to 246 px; 1.3 times is 320 px. It shrinks already, and centers unless the buttons are in the way.
- It reserves room for the update card even without an update, which pushes it off center; check at the 900 px minimum width.

## Open questions

None.

## Requirements (owner, 2026-12-04)

- Make the top-center status block (the one that shows the current operation and log, see tasks 5 and 6) about 1.3 times wider than now.
- It stays centered and must not overlap the toolbar buttons; on narrow windows it shrinks back gracefully.
- Block is ~1.3× wider, centered, no overlap at any window width.
