# Updates, releases and signing

- [ ] **P0 (owner)** Back up `~/.shovel-signing/shovel-update.key` offline. See [../releases.md](../releases.md#update-signing-key).
- [ ] **P1** Installed update edge cases, to cover in the next Stable acceptance run: update blocked by running work, interrupted download, failed apply, repair, uninstall (with and without keeping data).
- [ ] **P1** Decide on code signing (owner). Recommended: apply to SignPath Foundation (free) and sign Stable installers only; fallback is Certum Open Source (about €49). Then add the signing step to the Stable promotion.
- [ ] **P1** Next Beta ships the compact release page (installer, package, `release-metadata.zip`); add a CHANGELOG line and confirm `Test-PublicBeta.ps1` passes on it. Stable promotion now needs a Beta published in this layout. Done when that Beta verifies.
- [ ] **P2** Plan a key rotation: how a new public key would reach installed copies (one release signed by the old key that ships the new public key).
