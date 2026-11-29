# Platform and accessibility

- [ ] **P1** **Renderer fallback.** Shovel draws with wgpu (DirectX 12 or Vulkan). On old GPUs, some VMs and Remote Desktop it may fail to start. Enable eframe's `glow` (OpenGL) backend as well, fall back to it when wgpu cannot create a device, and record which renderer started in Activity. Done when a forced wgpu failure in a test still opens the window.
- [ ] **P1** **Idle CPU.** Measure Shovel's idle CPU and repaint rate over five minutes with a repository open. egui should repaint only on input, events or animations. Fix any steady repaint loop.
- [ ] **P2** Windows high contrast, mixed-DPI monitors (move a window between 100% and 150% screens) and screen-reader names (AccessKit) in the main window and dialogs.
- [ ] **P2** Windows 10 22H2 compatibility check (the testers may use it).
- [ ] **P2** Keyboard-only path through every dialog listed in [../style-guide.md](../style-guide.md).
