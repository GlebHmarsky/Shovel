#requires -Version 7.4
# Stage, unstage and discard timing on disposable fixtures (Task 17, step 1); compare releases with its output.
# Runs two ignored measurements, each building a generated normal repository and a generated
# Git LFS repository (local bare remote, no server) under an isolated Git configuration
# (set by the tests on every Git request):
#  - core: Shovel's Git calls per action, split into validation, the Git command, reconciliation
#    and the follow-up full scan, beside Git alone; LFS filter starts and re-hashing in status.
#  - desktop: headless Local Changes, from the click to the frame showing the moved row and until
#    it settles, with the repository watcher as the workspace runs it; external changes.
# Optimized build, like the shipped app. No network, no desktop window; fixtures are deleted
# afterwards (they live in the test's temporary directory). Writes Build/file-operations.json.
# -Trace prints every Git process with its start, admission wait and run time, between MARK lines.
# -Only core|desktop runs one half. Size: -Files, -LfsFiles, -LfsMegabytes, -TargetMegabytes.
[CmdletBinding()]
param(
    [int]$Samples = 5,
    [switch]$Trace,
    [ValidateSet('core', 'desktop', 'both')][string]$Only = 'both',
    [int]$Files = 5000,
    [int]$LfsFiles = 100,
    [int]$LfsMegabytes = 400,
    [int]$TargetMegabytes = 32
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
if (!(Get-Command git-lfs -ErrorAction SilentlyContinue)) { throw 'git-lfs is required for the LFS fixture.' }
$names = 'SHOVEL_FILEOPS_SAMPLES', 'SHOVEL_FILEOPS_FILES', 'SHOVEL_FILEOPS_LFS_FILES', 'SHOVEL_FILEOPS_LFS_MB', 'SHOVEL_FILEOPS_TARGET_MB', 'SHOVEL_TRACE_PROCESSES'
$env:SHOVEL_FILEOPS_SAMPLES = "$Samples"
$env:SHOVEL_FILEOPS_FILES = "$Files"
$env:SHOVEL_FILEOPS_LFS_FILES = "$LfsFiles"
$env:SHOVEL_FILEOPS_LFS_MB = "$LfsMegabytes"
$env:SHOVEL_FILEOPS_TARGET_MB = "$TargetMegabytes"
if ($Trace) { $env:SHOVEL_TRACE_PROCESSES = '1' }
$log = @()
Push-Location $root
try {
    if ($Only -ne 'desktop') {
        $log += & cargo test --release --locked -p shovel-core --test file_operation_timings -- --ignored --exact measure_file_operations --nocapture 2>&1 | ForEach-Object { "$_" }
        if ($LASTEXITCODE -ne 0) { $log | Select-Object -Last 30 | Write-Host; throw 'Core measurement failed.' }
    }
    if ($Only -ne 'core') {
        & cargo build --locked -p shovel-askpass
        if ($LASTEXITCODE -ne 0) { throw 'Askpass build failed.' }
        # Alone and exact: it counts every Git process Shovel starts.
        $log += & cargo test --release --locked -p shovel-desktop --bin Shovel commit::queue_tests::file_timing_tests::measure_file_operation_latency -- --ignored --exact --nocapture 2>&1 | ForEach-Object { "$_" }
        if ($LASTEXITCODE -ne 0) { $log | Select-Object -Last 30 | Write-Host; throw 'Desktop measurement failed.' }
    }
} finally {
    Pop-Location
    foreach ($name in $names) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
}
if ($Trace) { $log | Where-Object { $_ -like 'TRACE*' -or $_ -like 'MARK*' } | Write-Output }
$log | Where-Object { $_ -like 'LFS filter starts*' } | Write-Output
$measurements = @($log | Where-Object { $_.StartsWith('MEASURE ') } | ForEach-Object { $_.Substring(8) | ConvertFrom-Json })
if (!$measurements) { throw 'The measurements printed nothing.' }
$median = { param($values) $sorted = @($values | Sort-Object); $sorted[[int][Math]::Floor($sorted.Count / 2)] }
$core = $measurements | Where-Object test -EQ 'core' | Group-Object repository, metric | ForEach-Object {
    [pscustomobject]@{
        Repository   = $_.Group[0].repository
        Metric       = $_.Group[0].metric
        Milliseconds = [Math]::Round((& $median $_.Group.milliseconds), 0)
        Processes    = & $median $_.Group.processes
    }
}
$desktop = $measurements | Where-Object test -EQ 'desktop' | Group-Object repository, action | ForEach-Object {
    [pscustomobject]@{
        Repository      = $_.Group[0].repository
        Action          = $_.Group[0].action
        RowMs           = [Math]::Round((& $median $_.Group.to_row_ms), 0)
        RowProcesses    = & $median $_.Group.processes_to_row
        SettledMs       = [Math]::Round((& $median $_.Group.to_settled_ms), 0)
        SettledProcesses = & $median $_.Group.processes_to_settled
        Notifications   = & $median $_.Group.watch_notifications
        FullScans       = & $median $_.Group.full_scans
    }
}
if ($core) { $core | Format-Table -AutoSize | Out-String -Width 200 | Write-Output }
if ($desktop) { $desktop | Format-Table -AutoSize | Out-String -Width 200 | Write-Output }
$output = Join-Path $root 'Build'
New-Item -ItemType Directory -Path $output -Force | Out-Null
[ordered]@{
    Commit = (& git -C $root rev-parse HEAD)
    Measured = (Get-Date).ToUniversalTime().ToString('o')
    Samples = $Samples
    Core = $core
    Desktop = $desktop
    Measurements = $measurements
} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $output 'file-operations.json') -Encoding utf8NoBOM
