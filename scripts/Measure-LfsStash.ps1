#requires -Version 7.4
# Stash push and apply of many small Git LFS files (the owner's colleague: about 160 dialogue
# assets), through the headless workspace with Local Changes open and the repository watcher on.
# Prints, per action (medians of -Samples): total time from submission until the workspace
# settled, Git starts, status and history reads started meanwhile; the worst frame and frames of
# 50 ms or more over all samples; and the header lines shown.
# Optimized build; isolated Git configuration; the fixture lives in the test's temporary
# directory. No desktop window. Needs git-lfs.
[CmdletBinding()]
param(
    [int]$Files = 160,
    [int]$Bytes = 20000,
    [int]$Samples = 3,
    # Reads a saved test log instead of running the test.
    [string]$FromLog
)
$ErrorActionPreference = 'Stop'
if ($FromLog) { $log = Get-Content -LiteralPath $FromLog } else {
    $root = Split-Path -Parent $PSScriptRoot
    . (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
    if (!(Get-Command git-lfs -ErrorAction SilentlyContinue)) { throw 'git-lfs is required for the LFS fixture.' }
    $env:SHOVEL_LFS_STASH_FILES = "$Files"
    $env:SHOVEL_LFS_STASH_BYTES = "$Bytes"
    $env:SHOVEL_LFS_STASH_SAMPLES = "$Samples"
    $env:SHOVEL_TRACE_PROCESSES = '1'
    Push-Location $root
    try {
        $log = & cargo test --release --locked -p shovel-desktop --bin Shovel --features slow-tests `
            -- --exact stashes::lfs_tests::stash_of_many_lfs_files_keeps_frames_short_and_shows_progress --nocapture 2>&1 |
            ForEach-Object { "$_" }
        if ($LASTEXITCODE -ne 0) { $log | Select-Object -Last 30 | Write-Host; throw 'The measurement failed.' }
    } finally {
        Pop-Location
        'SHOVEL_LFS_STASH_FILES', 'SHOVEL_LFS_STASH_BYTES', 'SHOVEL_LFS_STASH_SAMPLES', 'SHOVEL_TRACE_PROCESSES' | ForEach-Object { Remove-Item "Env:$_" -ErrorAction SilentlyContinue }
    }
}
# Git commands by kind between each action's MARK lines ("stash push #2 start").
$reads = @{}
$current = $null
foreach ($line in $log) {
    if ($line -match '^MARK (.+) start$') { $current = $Matches[1]; $reads[$current] = @{ Status = 0; History = 0 } }
    elseif ($line -match '^MARK .+ end$') { $current = $null }
    elseif ($current -and $line -like 'TRACE*') {
        if ($line -match ' status ') { $reads[$current].Status++ }
        if ($line -match ' log ') { $reads[$current].History++ }
    }
}
$measured = @($log | Where-Object { $_.StartsWith('MEASURE ') } | ForEach-Object {
    $m = $_.Substring(8) | ConvertFrom-Json
    $marked = $reads["$($m.action) #$($m.sample)"]
    [pscustomobject]@{
        Action       = $m.action
        TotalMs      = $m.total_ms
        GitStarts    = $m.git_starts
        StatusReads  = $marked.Status
        HistoryReads = $marked.History
        WorstFrameMs = $m.worst_frame_ms
        SlowFrames   = $m.slow_frames
        Header       = ($m.header -join ' / ')
    }
})
if (!$measured) { throw 'The measurement printed nothing.' }
$median = { param($values) $sorted = @($values | Sort-Object); $sorted[[int][Math]::Floor($sorted.Count / 2)] }
$measured | Group-Object Action | ForEach-Object {
    $group = $_.Group
    [pscustomobject]@{
        Action        = $_.Name
        Samples       = $group.Count
        TotalMs       = [Math]::Round((& $median $group.TotalMs))
        GitStarts     = & $median $group.GitStarts
        StatusReads   = & $median $group.StatusReads
        HistoryReads  = & $median $group.HistoryReads
        WorstFrameMs  = [Math]::Round(($group.WorstFrameMs | Measure-Object -Maximum).Maximum, 1)
        SlowFrames    = ($group.SlowFrames | Measure-Object -Sum).Sum
    }
} | Format-Table -AutoSize | Out-String -Width 200 | Write-Output
"Header while the last sample ran:"
$measured | Group-Object Action | ForEach-Object { "  $($_.Name): $($_.Group[-1].Header)" }
