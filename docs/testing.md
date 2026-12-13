# Testing

There are two test tiers and one desktop run:

- **Smoke** (every change and every Beta): every test not marked slow, in parallel. About 420 tests in about 50 s on the owner's computer once built (0.96.3).
- **Slow tier** (before Stable): about 400 long end-to-end Git scenarios behind the `slow-tests` feature. `Test-Slow.ps1` runs it with smoke, about 820 tests, in roughly 9 minutes at 6 jobs.
- **Stable acceptance run** (level 3 below): the desktop checks by hand.

## Time budget

Testing time is a cost the owner pays on every change, so it is capped. Do not add tests by count.

- Smoke stays under 90 s (`Test-Smoke.ps1` fails above it). A test that takes 2 s or more goes in the slow tier: put `#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]` under its `#[test]`.
- A new behavior gets one test, two at most. Extend an existing test when it already sets up the same fixture. Delete a test when a newer one covers the same behavior.
- Smoke runs four threads because tests share Shovel's process-wide Git limits (2 reads, 4 commands). Polling deadlines are hang guards, not speed checks: 60 s for scenarios that start many Git processes, 20 s at least anywhere. Agents run every `cargo test` under a hard timeout (Git Bash `timeout 900 cargo test …`) and never wait on a test's output file: a test without a guard once hung for 10 hours.
- Release the egui frame (`drop_without_applying_deltas`) before asserting on what it painted. A failed assert with the frame alive panics again in its destructor and aborts the whole run with no result.

## 1. Every change and every Beta (automated, no desktop)

From the repository root, in PowerShell 7.4+ (`pwsh`). Cargo is not on the owner's PATH: dot-source `scripts/Use-Toolchain.ps1` first, which uses the pinned toolchain in the ignored `artifacts/rust-tools/`. Inside an agent worktree (`.claude/worktrees/<name>`) it also points `CARGO_TARGET_DIR` at `<root>/target/<name>`, with the root taken from the ignored `artifacts/agent-root.txt` (the owner's is `Q:\ShovelAgents`), and `TMP`/`TEMP` at `<root>/tmp/<name>` so tests that hard-link into TEMP stay on the build drive; agents dot-source the main checkout's copy. Remove merged agent worktrees and their target folders after each batch.

```powershell
. ./scripts/Use-Toolchain.ps1
cargo clippy --locked --workspace --all-targets -- -D warnings
./scripts/Test-Smoke.ps1        # builds askpass, then the whole smoke tier
git diff --check
./scripts/Test-ReleasePolicy.ps1
```

While working, run a single test with `cargo test --locked -p <crate> <filter>`; add `--features slow-tests` when it is in the slow tier.

### Slow tier (before Stable)

`./scripts/Test-Slow.ps1` (add `-Filter <text>` for part of it). Each test runs in its own process, six at a time, longest first by the times it saved last run in `Build/slow-test-times.json`. Separate processes matter: tests in one process share Shovel's process-wide Git limits and starve each other's background work. Run it before every Stable and after changes to shared infrastructure (scheduler, process limits, history cache, test harnesses). Fix or delete failures you find; never leave a known-failing test.
- Tests use disposable repositories and isolated Git configuration. Never touch the owner's real repositories or global Git config.
- Desktop tests are headless egui input tests and do not open visible windows. Some clone and hook fixtures need a normal shell, not a sandbox. If one is blocked, say so instead of skipping it silently.

### Measurements

`scripts/Measure-Performance.ps1` times History navigation; `scripts/Measure-FileOperations.ps1 [-Trace]` times stage, unstage and discard (click to row, Git starts) on generated normal and LFS fixtures. `scripts/Measure-LfsStash.ps1 [-Samples n]` times stash push and apply of 160 small LFS files through the headless workspace. All use isolated Git configuration and a release build; compare releases on one quiet machine.

### Screenshots

`./scripts/Test-Screenshots.ps1 [-Filter <name>] [-Out <dir>]` renders Shovel screens offscreen to PNG files, without a window: each scene in Light and Dark at 100 % and Dark at 150 %, into the ignored `artifacts/screenshots/<timestamp>/` by default. It prints the folder and the files.
- `-Filter hc` renders scenes under simulated Windows high contrast (Aquatic, Desert).
- Scenes are code in `rust/desktop/src/screenshot_scenes.rs`: a disposable repository with fixed names and dates, reached through menus and buttons. Adding one is a function and a line in `SCENES`.
- The renderer is egui-wgpu on WARP (or a GPU) and fails clearly without an adapter. Smoke renders one scene; it says SKIPPED, not failed, when no adapter exists.

## 2. Beta (automated only)

- Pushing a new version to master publishes a Beta to the tester group. CI runs release policy, Clippy and smoke before packaging.
- Afterwards, `scripts/Test-PublicBeta.ps1` can verify the published assets (see [releases.md](releases.md)).
- No desktop takeover for Beta. The owner's computer must stay usable.

## 3. Stable acceptance run (owner asks, agent performs)

This starts only when the owner says a Beta is ready for Stable. First run the slow tier above on the candidate commit. Tell the owner before the desktop part starts; the desktop is needed for a while. Use one isolated profile (`--data-directory`) and disposable repositories, including a local bare remote for network actions.

1. **Install and update:** install the current Stable, then update in-app to the candidate. Settings, drafts and tabs must be kept. Also check repair and uninstall.
2. **History:** open small and merge-heavy fixtures; scroll the whole list (drag the scrollbar to the oldest commit), Home, arrows, switch tabs after 5 minutes away, stash lane, incoming commits and sidebar navigation.
3. **Local Changes:** stage and unstage files and hunks, discard, commit, amend, Commit+Push, draft survival across restart.
4. **Network:** Fetch, Pull (rebase and merge with auto-stash), Push, Sync, a refused push then force push with lease, first-use dialogs, automatic fetch.
5. **Branches and history actions:** create, checkout with dirty files, delete, upstream, reset (all modes), revert, cherry-pick, undo last commit.
6. **Recovery:** an interactive rebase from History (reorder, reword, squash, an edit stop; look at the editor in Light, Dark and 150%), a conflicting merge and rebase; resolve by side, by merge tool and by editor; Continue; Abort.
7. **Stashes and files:** submodule add, deinit, remove and recursive update, Ignore to each target, stash inspector actions, File History windows, Blame, historical file actions.
8. **Look and input:** Light and Dark, accent colors, scale 100% and 150%, keyboard-only use of the main dialogs, Escape and the close button, a second monitor if present. Start once with `WGPU_BACKEND=metal`: Shovel must open, and Activity must show the Graphics fallback entry.
9. **Diff viewer:** text, binary and LFS cards, image previews (Light and Dark, 150%), and long files.

Write the result to `docs/evidence/stable-<version>.md`: the version, source commit, a pass or fail line per step and any defects found. Defects block the release until they are fixed or the owner accepts them. The owner then gives the final go-ahead ([releases.md](releases.md#stable)).
