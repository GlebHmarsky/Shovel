# Cleanup: Shovel only

Goal: no C# code paths, tests or docs; user-facing text says "Shovel Beta" or "Shovel Stable"; the local disk holds no dead builds. The C# branch on GitHub (`codex/csharp-archive-0.47.0`) stays.

## Docs (from the 2026-11-29 restructure)

- [ ] **P0** Remove the Stable "parity" check that greps `TODO.md` for `R` rows: `Build-RustRelease.ps1` line 18 and `Publish-RustRelease.ps1` line 19. Stable is gated by the acceptance run and approval file instead. Only after that, `git rm TODO.md`.
- [ ] **P0** `git rm` the superseded stubs: `docs/roadmap.md`, `docs/requirements.md`, `docs/rust-rewrite.md`, `docs/distribution.md`, `docs/theme.md`, `docs/local-installer-test.md`, `docs/rust-source-inventory.json`, `docs/handoffs/`, `docs/research/`, `scripts/Export-RustParityInventory.ps1`. Then commit the new docs.
- [ ] **P1** Trim C#-era entries in `CHANGELOG.md` (0.47.0 and older) to one line pointing to [../archive.md](../archive.md).

## Code

- [ ] **P1** Remove the C# settings import: `SettingsStore::load_or_import` and its `GitGui/Foundation` path in `desktop/main.rs`, the import tests in `core/settings.rs`, the `Approvals` legacy key handling, and the C# channel guard.
- [ ] **P1** Remove C#-only update tests and fixtures (`core/tests/fixtures/csharp.json*`) and the "never read C# `beta`/`latest`" comments. Keep the product, channel and signature checks.
- [ ] **P1** Reword the C# references in `case.rs`, `drafts.rs`, `lib.rs` and `identity.rs`. Keep the lock-name casing behavior so running Shovel versions agree.
- [ ] **P1** User-visible text: change "Rust Beta", "Rust Stable" and "Rust releases" to "Beta", "Stable" and "Shovel releases" in `strings.json` and Settings → Updates.
- [ ] **P1** Release scripts: drop the C# isolation checks (C# Latest, `win-beta`, archive-branch source) from `Test-RustReleasePolicy.ps1`, `Publish-RustRelease.ps1` and the asset assertions; rename `*-Rust*.ps1` scripts to plain names; update the workflow and docs. Stable releases may be GitHub Latest.
- [ ] **P2** Internal identifiers that still contain "rust": package ID `ShovelRust`, profile `%LOCALAPPDATA%\ShovelRust`, channels `win-rust-beta`/`win-rust-stable`, feed tags `rust-beta`/`rust-stable`, release tags `rust-v*`. Installed copies poll these names, so renaming needs a bridge: one release publishes to both old and new feeds and moves the profile folder, and only later ones use the new names. Users never see these names, so this is low value; do it only with the owner's agreement.

## Disk (owner's computer, not Git)

- [ ] **P0** Delete leftover C# build output under `src/` (`GitGui.*` `bin/` and `obj/`).
- [ ] **P0** Clear `Build/` except the newest release verification folder: old payloads, `.exe` copies, logs, fixtures, one-off promotion scripts and `shovel-accidental-format.patch`. The 0.51.8 and 0.54.0 approval records are now in `distribution/`.
- [ ] **P1** Prune local C# branches and refs (`git branch -D`, `git remote prune`) and leave the GitHub branch alone. Check `artifacts/` and `target/` size; `cargo clean` if large.
