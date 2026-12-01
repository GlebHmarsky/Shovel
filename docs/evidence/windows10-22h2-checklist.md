# Windows 10 22H2 checklist (static audit 2026-12-01)

A static audit found nothing that breaks on build 19045; `windows10_tests` refuses load-time DLL imports that Windows 10 22H2 lacks. The binary needs Windows 10 1703+ (icuuc.dll, PerMonitorV2). Check on a real Windows 10 machine:

1. Install from the Beta Setup, then one in-app update.
2. Start: no DLL or entry-point dialog; Activity's graphics line names DX12 (WARP or OpenGL in a VM or over Remote Desktop).
3. Title bar: top edge resizes, empty strip drags, double-click maximizes, Win+Arrow snaps, own min/max/close work, a maximized window is not cut off and does not cover the taskbar. Windows 10 draws no 1 px top border.
4. Dark and Light app mode: dialog captions follow Shovel's theme. Square corners are expected.
5. Switch 100% ↔ 150% while running; drag between monitors with different scaling; restart reopens on the same monitor, maximized if it was.
6. High Contrast Black and White: text, icons and focus rings stay readable and follow the theme live.
7. Segoe UI text; Hebrew/Arabic, CJK and emoji paths display correctly; dates and numbers follow the regional format.
8. Local Changes refreshes after outside edits; Show in Explorer selects the file; file pickers work; a commit with a hook and a push that asks for credentials complete; Shovel refuses to exit with running work and leaves no git.exe behind.
9. Narrator reads buttons and list rows.

Optional: pack with `--runtime win10.0.15063-x64` so Setup refuses Windows older than 1703 with a clear message.
