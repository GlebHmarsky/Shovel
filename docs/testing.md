# Testing

There are three levels. Every change and every Beta gets level 1, which takes about 1–2 minutes after the build. The full suite and level 3 run only before a Stable release.

## Time budget

Testing time is a cost the owner pays on every change, so it is capped. Do not add tests by count.

- Level 1 (focused tests plus smoke) stays under 2 minutes after the build. Smoke alone stays under 90 s.
- The full desktop suite stays under 10 minutes; it is about 16 now ([todo/testing.md](todo/testing.md)).
- A new behavior gets one test, two at most. Extend an existing test when it already sets up the same fixture.
- A test slower than about 5 s needs a reason in a comment. Delete a test when a newer one covers the same behavior.

## 1. Every change and every Beta (automated, no desktop)

Run these on the owner's computer or in CI, from the repository root, in PowerShell 7.4+ (`pwsh`). Cargo is not on the owner's PATH: dot-source `scripts/Use-RustToolchain.ps1` first, which uses the pinned toolchain in the ignored `artifacts/rust-tools/`.

```powershell
. ./scripts/Use-RustToolchain.ps1
cargo test --locked -p <crate> <focused filter> -- --test-threads=1   # tests for what you changed
cargo clippy --locked --workspace --all-targets -- -D warnings
git diff --check
./scripts/Test-RustReleasePolicy.ps1
./scripts/Test-RustSmoke.ps1        # once, on the final source
```

- Smoke limits: at most 30 checks, 90 s in total. Each test binary runs once with all its checks. Never hide a slow check by raising a deadline or removing it.
- Network, clone and submodule tests need the helper: run `cargo build --locked -p shovel-askpass` first, also after `cargo clean`.

### Full suite (before Stable, or after shared changes)

`cargo test --locked -p shovel-desktop -- --test-threads=1` and `cargo test --locked -p shovel-core`. Run them before every Stable and after changes to shared infrastructure (scheduler, history cache, workspace layout, the test harnesses). CI does not run them. Fix or delete failures you find; never leave a known-failing test.
- Tests use disposable repositories and isolated Git configuration. Never touch the owner's real repositories or global Git config.
- Desktop tests are headless egui input tests and do not open visible windows. Some clone and hook fixtures need a normal shell, not a sandbox. If one is blocked, say so instead of skipping it silently.

## 2. Beta (automated only)

- Pushing a new version to master publishes a Beta to the tester group. CI runs release policy, focused regressions, Clippy and smoke before packaging.
- Afterwards, `scripts/Test-RustPublicBeta.ps1` can verify the published assets (see [releases.md](releases.md)).
- No desktop takeover for Beta. The owner's computer must stay usable.

## 3. Stable acceptance run (owner asks, agent performs)

This starts only when the owner says a Beta is ready for Stable. First run the full suite above on the candidate commit. Tell the owner before the desktop part starts; the desktop is needed for a while. Use one isolated profile (`--data-directory`) and disposable repositories, including a local bare remote for network actions.

1. **Install and update:** install the current Stable, then update in-app to the candidate. Settings, drafts and tabs must be kept. Also check repair and uninstall.
2. **History:** open small and merge-heavy fixtures; use paging, Home, arrows, stash lane, incoming commits and sidebar navigation.
3. **Local Changes:** stage and unstage files and hunks, discard, commit, amend, Commit+Push, draft survival across restart.
4. **Network:** Fetch, Pull (rebase and merge with auto-stash), Push, first-use dialogs, automatic fetch.
5. **Branches and history actions:** create, checkout with dirty files, delete, upstream, reset (all modes), revert, cherry-pick, undo last commit.
6. **Recovery:** a conflicting merge and rebase; resolve by side, by merge tool and by editor; Continue; Abort.
7. **Stashes and files:** stash inspector actions, File History windows, Blame, historical file actions.
8. **Look and input:** Light and Dark, accent colors, scale 100% and 150%, keyboard-only use of the main dialogs, Escape and the close button, a second monitor if present. Start once with `WGPU_BACKEND=metal`: Shovel must open, and Activity must show the Graphics fallback entry.
9. **Diff viewer:** text, binary and LFS cards, and long files.

Write the result to `docs/evidence/stable-<version>.md`: the version, source commit, a pass or fail line per step and any defects found. Defects block the release until they are fixed or the owner accepts them. The owner then gives the final go-ahead ([releases.md](releases.md#stable)).
