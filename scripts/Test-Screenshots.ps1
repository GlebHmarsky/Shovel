#requires -Version 7.4
# Renders Shovel screens offscreen to PNG files: each scene in Light and Dark at 100 %
# and Dark at 150 %. No window opens; the renderer is WARP or a GPU, through wgpu.
# Scenes are code in rust/desktop/src/screenshot_scenes.rs. -Filter keeps the scenes
# whose name contains it; -Filter hc renders Windows high contrast (Aquatic and Desert,
# simulated in-process). The default folder is artifacts/screenshots/<timestamp>.
[CmdletBinding()]
param([string]$Filter = '', [string]$Out = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
if (-not $Out) { $Out = Join-Path $root ('artifacts/screenshots/' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
$Out = [IO.Path]::GetFullPath($Out, (Get-Location).Path)
New-Item -ItemType Directory -Path $Out -Force | Out-Null
$env:SHOVEL_SCREENSHOT_OUT = $Out
$env:SHOVEL_SCREENSHOT_FILTER = $Filter
Push-Location $root
try {
    # The force push scene fetches through the askpass helper beside the test binaries.
    & cargo build --locked -p shovel-askpass
    if ($LASTEXITCODE -ne 0) { throw 'Askpass build failed.' }
    & cargo test --locked -p shovel-desktop screenshots::tests::render_scenes -- --ignored --exact --nocapture --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw 'Screenshot rendering failed.' }
} finally {
    Pop-Location
    Remove-Item Env:SHOVEL_SCREENSHOT_OUT, Env:SHOVEL_SCREENSHOT_FILTER -ErrorAction SilentlyContinue
}
Write-Output "Screenshots in $Out"
Get-ChildItem -LiteralPath $Out -Filter '*.png' | Sort-Object Name | ForEach-Object { Write-Output "  $($_.Name)" }
