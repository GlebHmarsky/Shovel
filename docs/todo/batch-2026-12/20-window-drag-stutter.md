# Task 20: Bug: window stutters when dragged (about 5 fps)

**Priority:** P1 bug · **Size:** M · **Depends on:** none

## Status (0.81.0)

- Confirmed by reading: the drag is Windows' own move loop and the position is saved only on close. eframe repaints on every position change, so a paint's wall time limits how often the window follows the mouse.
- Headless frames (debug, 22k commits): ui 6.9 ms median, +1.3 ms with AccessKit. Shovel's own frame cost is far below the 200 ms that 5 fps implies.
- Suspects, in order: swap-chain/GPU wait (AutoVsync, frame latency 2, HighPerformance adapter on a hybrid laptop); extra native windows presenting each frame; AccessKit with a UI Automation client; very large histories.
- [ ] The owner runs Shovel with `SHOVEL_FRAME_LOG` set to a folder, drags and resizes, and sends `shovel-frames-<pid>.log`. Headless comparison: `cargo test --locked -p shovel-desktop --features slow-tests frame_time_over -- --nocapture`.

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** Probe first: `caption.rs`, `renderer.rs`, `window_geometry.rs`; new headless frame-time test.

- **Ruled out by reading the code:** the drag is already Windows' own, and window position is saved only on close, not while moving.
- Likely: every move event repaints the whole window on the UI thread. Suspects, unproven: heavier frames since Continuous History (0.70.0), spinner repaints (0.71.0), restored placement across monitors (0.69.0), GPU present mode.
- Plan: headless frame-time comparison between releases, then one probe build you drag once and whose log you send. A hidden window cannot reproduce it.

## Open questions

- [ ] Which version still dragged smoothly, and does it stutter with Activity and other windows closed?
- [ ] Monitors (count, Hz, scale), and the graphics line in Activity?

## Requirements (owner, 2026-12-04)

### Current behavior

Dragging the Shovel window quickly drops to roughly 5 fps: the window lags behind the mouse and looks bad. Other apps on the same machine, including other Rust apps, drag smoothly. This started recently.

### Investigate (likely causes, check in this order)

- Custom title bar: if the window is moved by our own code on every mouse-move event, switch to the OS-native drag (hand the drag to the window manager) so the OS moves the window.
- Work on move events: anything that runs on every window move or resize event, e.g. saving window position/size to disk, re-layout, re-render of the whole UI, sending state to other parts of the app. Debounce it or run it only when the drag ends.
- Redraw cost: whether every frame repaints the full window (large diff, history graph) during a move; check frame time while dragging.
- Event loop blocking: a background task (auto-fetch, file watcher, status refresh) holding the UI thread or a lock during the drag.
- Use git history to find what changed around when this started; check the latest builds for move/resize or title-bar changes.

### Acceptance criteria

- Dragging the window is as smooth as other apps (no visible lag behind the cursor) on the user's machine.
- Same for resizing.
- Root cause written down here.
