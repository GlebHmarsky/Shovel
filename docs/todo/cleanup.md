# Cleanup: Shovel only

Goal: no C# code paths, tests or docs; user-facing text says "Shovel Beta" or "Shovel Stable"; the local disk holds no dead builds. The C# branch on GitHub (`codex/csharp-archive-0.47.0`) stays.

## Code

- [ ] **P2** Delete the unused `CloneTimedOut` string (clones have no time limit by design).
- [ ] **P2** Internal identifiers that still contain "rust": package ID `ShovelRust`, profile `%LOCALAPPDATA%\ShovelRust`, channels `win-rust-beta`/`win-rust-stable`, feed tags `rust-beta`/`rust-stable`, release tags `rust-v*`. Installed copies poll these names, so renaming needs a bridge: one release publishes to both old and new feeds and moves the profile folder, and only later ones use the new names. Users never see these names, so this is low value; do it only with the owner's agreement.

## Disk (owner's computer, not Git)

- [ ] **P1 (owner)** Old Codex worktrees under `~/.codex/worktrees/` (`codex/task-1..3`, from October) and `artifacts/windows-installer-updates` predate the Rust rewrite. Check them for uncommitted work, then remove the worktrees and their local branches. The local C# archive branch is already gone; the GitHub one stays.
