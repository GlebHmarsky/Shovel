# Shovel

A fast, free Git client for Windows 10/11, written in Rust. MIT licensed.

**Download:** the newest [release](https://github.com/GlebHmarsky/Shovel/releases): run `Shovel-Setup.exe`. Shovel updates itself from the channel chosen in Settings → Updates (Beta or Stable). Windows may show a SmartScreen warning because the installer is not publisher-signed yet; choose **More info → Run anyway**.

Requirements: Windows 10/11 x64 and [Git for Windows](https://git-scm.com/download/win).

## Development

Prerequisites: Windows with MSVC build tools, Git for Windows, PowerShell 7.4+, the Rust toolchain from `rust-toolchain.toml` (rustup installs it automatically), and the .NET 10 SDK, used only by the Velopack packaging tool.

```powershell
cargo run -p shovel-desktop -- --data-directory "$PWD/Build/dev-profile"   # run with an isolated profile
./scripts/Test-RustSmoke.ps1                                               # bounded smoke checks
./scripts/Build-RustPayload.ps1 -OutputDirectory "$PWD/Build/local-test"   # optimized payload
./scripts/Build-Release.ps1 -PackageOnly                                   # signed installer, no publication
```

Pushing a new version to master publishes a Beta automatically through GitHub Actions. Documentation for contributors and agents starts at [docs/README.md](docs/README.md).
