# Updates, releases and signing

- [ ] **P0 (owner)** Back up `~/.shovel-signing/shovel-update.key` offline. See [../releases.md](../releases.md#update-signing-key).
- [ ] **P1** Replace the per-version Stable scripts with one committed `scripts/Promote-Stable.ps1 -Version <v>`. It reads `distribution/rust-stable-<v>-approval.json`, verifies the Beta package hash, repackages, signs, publishes and marks GitHub Latest. Do this before the next Stable.
- [ ] **P1** Installed update edge cases, to cover in the next Stable acceptance run: update blocked by running work, interrupted download, failed apply, repair, uninstall (with and without keeping data).
- [ ] **P1** Decide on code signing (owner). Recommended: apply to SignPath Foundation (free) and sign Stable installers only; fallback is Certum Open Source (about €49). Then add the signing step to the Stable promotion.
- [ ] **P2** Plan a key rotation: how a new public key would reach installed copies (one release signed by the old key that ships the new public key).
