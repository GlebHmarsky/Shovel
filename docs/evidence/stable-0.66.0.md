# Stable acceptance: 0.66.0

- Version: 0.66.0 (Beta `rust-v0.66.0-win-rust-beta`, CI run 46440108440)
- Source commit: `c7e1843a0306c7dee63188e2e3e3eb5fbf0b04ea`
- Beta package SHA-256: `5E804730C085C8BFA4C64142738356BC3F9B9AA511D480791598D5AF0D5EE405`
- Date: 2026-11-30

## Automated

- PASS `Test-PublicBeta.ps1`: assets, package signature and live Beta feed verified.
- PASS Clippy `-D warnings`, `git diff --check`, `Test-ReleasePolicy.ps1`.
- PASS Smoke: 263 tests in 50.3 s.
- PASS Slow tier: 570 tests in 10 minutes (9 opt-in tests not in the tier).
- PASS opt-in: SSH commit signing, public GitHub avatar, native updater download of the public 0.66.0 Beta.
- Not run: native-viewport opt-in tests, navigation benchmarks, Local Changes latency fixture.

## Desktop (agent, partial; isolated profile and disposable repositories)

1. PASS Install Stable 0.54.0, update in-app to 0.66.0: tabs, settings and a commit draft kept. Repair and uninstall not run.
3. PASS Local Changes: line stage (keyboard and real Shift-click), line unstage from the context menu, line discard with confirmation naming file and count, file stage, commit, amend with confirmation. Automatic fetch showed the incoming commit.

The owner ran the remaining desktop checks and reported "all good".

## Notes

- Not a defect: synthetic Ctrl/Shift clicks from the agent's input tool do not reach egui; real OS input works in the diff and file lists.
- 0.54.0 imports `%LOCALAPPDATA%\GitGui\Foundation\settings.json` into an empty `--data-directory` profile; 0.66.0 no longer does.

No defects found.
