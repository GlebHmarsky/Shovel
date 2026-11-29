# Testing

There are three levels. Every change gets level 1. CI repeats it on every master push. Level 3 runs only before a Stable release.

## 1. Every change (automated, no desktop)

Run these on the owner's computer or in CI, from the repository root, in PowerShell 7.4+:

```powershell
cargo test --locked -p <crate> <focused filter> -- --test-threads=1   # tests for what you changed
cargo clippy --locked --workspace --all-targets -- -D warnings
git diff --check
./scripts/Test-RustReleasePolicy.ps1
./scripts/Test-RustSmoke.ps1        # once, on the final source
```

- Smoke limits: at most 30 checks, 180 s in total and 30 s per check (currently 18 checks, about 32 s). Never hide a slow check by raising a deadline or removing it.
- Tests use disposable repositories and isolated Git configuration. Never touch the owner's real repositories or global Git config.
- Desktop tests are headless egui input tests and do not open visible windows. Some clone and hook fixtures need a normal shell, not a sandbox. If one is blocked, say so instead of skipping it silently.

## 2. Beta (automated only)

- Pushing a new version to master publishes a Beta to the tester group. CI runs release policy, focused regressions, Clippy and smoke before packaging.
- Afterwards, `scripts/Test-RustPublicBeta.ps1` can verify the published assets (see [releases.md](releases.md)).
- No desktop takeover for Beta. The owner's computer must stay usable.

## 3. Stable acceptance run (owner asks, agent performs)

This starts only when the owner says a Beta is ready for Stable. Tell the owner before it starts; the desktop is needed for a while. Use one isolated profile (`--data-directory`) and disposable repositories, including a local bare remote for network actions.

1. **Install and update:** install the current Stable, then update in-app to the candidate. Settings, drafts and tabs must be kept. Also check repair and uninstall.
2. **History:** open small and merge-heavy fixtures; use paging, Home, arrows, stash lane, incoming commits and sidebar navigation.
3. **Local Changes:** stage and unstage files and hunks, discard, commit, amend, Commit+Push, draft survival across restart.
4. **Network:** Fetch, Pull (rebase and merge with auto-stash), Push, first-use dialogs, automatic fetch.
5. **Branches and history actions:** create, checkout with dirty files, delete, upstream, reset (all modes), revert, cherry-pick, undo last commit.
6. **Recovery:** a conflicting merge and rebase; resolve by side, by merge tool and by editor; Continue; Abort.
7. **Stashes and files:** stash inspector actions, File History windows, Blame, historical file actions.
8. **Look and input:** Light and Dark, accent colors, scale 100% and 150%, keyboard-only use of the main dialogs, Escape and the close button, a second monitor if present.
9. **Diff viewer:** text, binary and LFS cards, and long files.

Write the result to `docs/evidence/stable-<version>.md`: the version, source commit, a pass or fail line per step and any defects found. Defects block the release until they are fixed or the owner accepts them. The owner then gives the final go-ahead ([releases.md](releases.md#stable)).
