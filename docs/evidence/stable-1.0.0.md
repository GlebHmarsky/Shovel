# Stable acceptance: 1.0.0

- Version: 1.0.0 (Beta `rust-v1.0.0-win-rust-beta`, CI run 49225867337)
- Source commit: `0b75b3d79104167129ca0ac3d8af83edea537bda`
- Beta package SHA-256: `239593713B976BF874462E0164C6A7C3BB26F5F776BA7F55BA3A44B1B3BBAD36`
- Date: 2026-12-14

## Automated

- PASS Clippy `-D warnings`, `git diff --check`, `Test-ReleasePolicy.ps1`.
- PASS Slow tier with smoke: 803 of 804 tests in 7.7 minutes; the one failure is below, and it passes after the fix.
- PASS `Test-PublicBeta.ps1`: assets, package signature and live Beta feed verified.

## Desktop

Not run: the owner asked for scripted testing only.

## Defects found and fixed before promotion

- `divergence::tests::published_history_drives_real_pull_push_badges_without_using_push_destination` failed: since 0.96.3, History ref chips lay their text out once with a placeholder color and paint it with the chip's color, so the test's check of the layout color saw the placeholder. The painted colors were right. The test now reads the painted color. Test-only change, in 1.0.0.
