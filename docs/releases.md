# Releases

Shovel is published as free GitHub releases of `GlebHmarsky/Shovel`. Installed copies update in-app from a signed feed.

## Beta (automatic)

1. Finish the change and pass [testing level 1](testing.md).
2. Bump `version` in the root `Cargo.toml`, run `cargo update -w` so `Cargo.lock` matches, and add a CHANGELOG entry written for users. Choose the part from that entry: **patch** (0.x.Y) for fixes, performance, internal or tooling changes and wording; **minor** (0.X.0) only for a new feature, a new setting or a visible change in how something works.
3. Commit with a title that describes the behavior, then push to master.
4. The [Windows workflow](../.github/workflows/rust-windows.yml) builds, checks, packages, signs the feed and publishes `rust-v<version>-win-rust-beta` as a prerelease. Testers on Beta get the update within an hour.

- Each versioned release shows three files: `Shovel-Setup.exe`, the `.nupkg` (installed copies download it by that exact URL, so its name never changes) and `release-metadata.zip` (signed feed, signature, `release-info.json`, release notes, `SHA256SUMS.txt`). Installed copies read the feed from the `rust-beta`/`rust-stable` release, not from the zip. Releases up to 0.66.0 list those files separately.
- A push without a version bump only produces a build artifact.
- **Interrupted publication:** rerun the workflow on the same tagged commit. It restores the original installer and finishes the upload or feed.
- **Verify a published Beta** (optional): build the verifier with `cargo build --locked -p shovel-core --example verify_update_bundle`, then run `scripts/Test-PublicBeta.ps1` with the version, source commit, run ID and that verifier.

## Stable

Stable happens only when the owner asks for it in chat.

1. Run the [Stable acceptance run](testing.md#3-stable-acceptance-run-owner-asks-agent-performs) on the exact Beta build.
2. The owner gives the go-ahead. Record it as `distribution/rust-stable-<version>-approval.json` (version, source commit, Beta package SHA-256, the owner's words).
3. Promote with `./scripts/Promote-Stable.ps1 -Version <v>`. It reads the approval, downloads that Beta, checks the package hash and signature, repackages the unchanged binaries for the Stable channel, signs the Stable feed and proves the application files are unchanged. Everything stays in `Build/stable-promotion-<v>/` until you add `-Publish`, which publishes `rust-v<version>-win-rust-stable` as GitHub Latest, then replaces the `rust-stable` feed and verifies both anonymously. It never overwrites a published version or offers an older one. The Cargo version does not change.

Past Stable versions: 0.50.3, 0.51.8, 0.54.0, 0.66.0.

## Update signing key

The update key is an RSA key pair. The public half is built into every installed Shovel (`distribution/update-public.pem`). The private half signs each release feed. It exists only in `~/.shovel-signing/shovel-update.key` on the owner's PC and in the GitHub secret `RUST_UPDATE_PRIVATE_KEY`, which can't be read back.

An installed Shovel accepts an update only if its feed is signed by that exact private key. This keeps a fake update from reaching testers even if someone uploads files to the release page.

- **If the key is lost:** you can't sign new feeds, so every installed copy stops receiving updates. Users would have to download and install a new build manually; that build would carry a new public key.
- **If the key leaks:** someone could sign a malicious update. Rotate it at once and ship a new build manually.
- **Backup:** keep one offline copy (a USB stick or password-manager attachment). Never put it in Git, chat or logs.

## Code signing

Code signing is separate from the update key. A code-signing certificate puts a verified publisher name on `Shovel-Setup.exe`. Unsigned installers show the SmartScreen "Windows protected your PC" screen when downloaded. A signature does not remove that screen at once: since 2024, even signed files must build reputation through downloads. In-app updates are not affected.

| Option | Cost | Publisher shown | Notes |
| --- | --- | --- | --- |
| SignPath Foundation | Free (OSS) | SignPath Foundation | Needs an MIT/OSI license, CI builds and MFA; each signing request is approved manually. Fits Stable-only signing. |
| Certum Open Source | About €49 | "Open Source Developer, <name>" | Personal identity check; cloud signing through a phone app is hard to automate in CI |
| Azure Artifact Signing | $9.99/month | Your name | Individuals only in the USA and Canada |

Decision pending ([todo/updates.md](todo/updates.md)).
