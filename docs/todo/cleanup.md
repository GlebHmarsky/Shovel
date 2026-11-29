# Cleanup: Shovel only

Goal: no C# code paths, tests or docs; user-facing text says "Shovel Beta" or "Shovel Stable"; the local disk holds no dead builds. The C# branch on GitHub (`codex/csharp-archive-0.47.0`) stays.

## Docs (from the 2026-11-29 restructure)

- [ ] **P1** Trim C#-era entries in `CHANGELOG.md` (0.47.0 and older) to one line pointing to [../archive.md](../archive.md).

## Code

- [ ] **P1** User-visible text: change "Rust Beta", "Rust Stable" and "Rust releases" to "Beta", "Stable" and "Shovel releases" in `strings.json` and Settings → Updates.
- [ ] **P1** Release scripts: rename the `*-Rust*.ps1` scripts to plain names and update the workflow and docs, together with `Promote-Stable.ps1` ([updates.md](updates.md)). Stable releases may be GitHub Latest.
- [ ] **P2** Internal identifiers that still contain "rust": package ID `ShovelRust`, profile `%LOCALAPPDATA%\ShovelRust`, channels `win-rust-beta`/`win-rust-stable`, feed tags `rust-beta`/`rust-stable`, release tags `rust-v*`. Installed copies poll these names, so renaming needs a bridge: one release publishes to both old and new feeds and moves the profile folder, and only later ones use the new names. Users never see these names, so this is low value; do it only with the owner's agreement.

## Disk (owner's computer, not Git)

- [ ] **P1** Prune local C# branches and refs (`git branch -D`, `git remote prune`) and leave the GitHub branch alone.
