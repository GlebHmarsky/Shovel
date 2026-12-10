# Stable acceptance: 0.92.7

- Version: 0.92.7 (Beta `rust-v0.92.7-win-rust-beta`, CI run 48545467317)
- Source commit: `c6f0b5a4722ee333c1e1581be29cae0c64e24c29`
- Beta package SHA-256: `CE9507E974DFAFAEDE0C9AE7129E7A8D3F33DFF04874BF92DDA1E2650146F421`
- Date: 2026-12-10

## Automated

- PASS Clippy `-D warnings`, `git diff --check`, `Test-ReleasePolicy.ps1`.
- PASS Smoke: 392 tests in 55 s.
- PASS Slow tier: 756 tests in 7.2 minutes.
- PASS `Test-PublicBeta.ps1`: assets, package signature and live Beta feed verified.

## Desktop

Not run: the owner asked for scripted testing only, without screen control.

## Defects found and fixed before promotion

The slow tier on 0.92.6 failed two tests, so 0.92.6 was not promoted:

- The commit SHA in History details had no screen-reader name beyond the bare hash (from the 2026-12-09 details redesign). Fixed in 0.92.7: it reads "SHA <hash>".
- A layout test still looked for the commit-placement option on the first Settings page; it moved to Local Changes in 0.92.5. Test updated.
- The cherry-pick test then matched the new SHA name instead of the History row; it now picks the row.
