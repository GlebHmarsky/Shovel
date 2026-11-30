# Dot-source this file. Prefer the isolated toolchain; otherwise use installed Cargo.
$rustRoot = Split-Path -Parent $PSScriptRoot
$localTools = Join-Path $rustRoot 'artifacts/rust-tools'
if (Test-Path -LiteralPath (Join-Path $localTools 'cargo/bin/cargo.exe')) {
    $env:CARGO_HOME = Join-Path $localTools 'cargo'
    $env:RUSTUP_HOME = Join-Path $localTools 'rustup'
    $env:PATH = (Join-Path $env:CARGO_HOME 'bin') + [IO.Path]::PathSeparator + $env:PATH
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'Rust 1.99.1 MSVC toolchain is required. See rust-toolchain.toml.' }
# Agent worktrees (.claude/worktrees/<name>) build into <agent root>/target/<name>, so their
# large build output stays off the system drive. The root is SHOVEL_AGENT_ROOT or the first
# line of the main checkout's ignored artifacts/agent-root.txt; without either nothing changes.
$agentRoot = $env:SHOVEL_AGENT_ROOT
$agentRootFile = Join-Path $rustRoot 'artifacts/agent-root.txt'
if (-not $agentRoot -and (Test-Path -LiteralPath $agentRootFile)) { $agentRoot = (Get-Content -LiteralPath $agentRootFile -TotalCount 1).Trim() }
if ($agentRoot -and (Get-Location).Path -match '[\\/]\.claude[\\/]worktrees[\\/]([^\\/]+)') {
    $env:CARGO_TARGET_DIR = Join-Path $agentRoot "target/$($Matches[1])"
    # Some tests hard-link their binary into TEMP, which needs the same drive as the build.
    $agentTemp = Join-Path $agentRoot "tmp/$($Matches[1])"
    New-Item -ItemType Directory -Force -Path $agentTemp | Out-Null
    $env:TMP = $agentTemp
    $env:TEMP = $agentTemp
}
