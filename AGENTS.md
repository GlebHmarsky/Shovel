# Agent guide

Shovel is a native Windows Git client written in Rust. Start with [docs/README.md](docs/README.md); it says which short doc to open for each kind of work. Do not read whole folders.

## Rules

- **Shovel only.** C# is gone. Its source survives only on the GitHub branch `codex/csharp-archive-0.47.0`; never restore it or add compatibility with it. Say "Shovel Beta" and "Shovel Stable" in user-facing text, not "Rust Beta".
- **Work tracking.** Open work lives in [docs/todo/](docs/todo/README.md), one short file per area. Tick or delete rows as you finish them. Keep every doc short; move detail into code comments or tests, not prose.
- **UI.** Read [docs/style-guide.md](docs/style-guide.md) before changing windows, dialogs or controls.
- **Threads.** Git, process and filesystem work never runs on the UI thread. Menus use cached state. Ship working behavior with real progress and errors, never placeholders.
- **Command lifetime.** Accepted commands finish even after their tab or view closes. Refuse app exit while accepted work remains. Only waiting requests and automatic fetch can be cancelled. Preserve failed drafts and index state, Git hooks, filters and authentication.
- **No extra gates.** No repository-trust dialogs or approval layers for ordinary Git. Confirm genuinely destructive actions and show their actual targets.
- **Tests.** Use disposable repositories and isolated Git configuration. Follow [docs/testing.md](docs/testing.md).
- **Releases.** Follow [docs/releases.md](docs/releases.md). Every pushed delivery bumps the Cargo version and CHANGELOG; never overwrite a published version. Commit titles describe behavior. The owner allows pushing to master whenever checks pass. Stable releases happen only when the owner asks.
- **Owner's computer.** Scripts and shell commands are allowed. Avoid taking over the screen; reserve desktop interaction for Stable acceptance runs and say beforehand when you will use it.
- **Secrets.** Never print, commit or replace the update signing key (`RUST_UPDATE_PRIVATE_KEY`, `~/.shovel-signing/`).
