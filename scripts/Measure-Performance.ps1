#requires -Version 7.4
# Repository navigation benchmark on disposable fixtures; compare releases with its output.
# Builds Small (500 commits), Merge-20k (20,000 commits, a merge every 10) and Repository-C
# with an isolated Git configuration, runs the ignored `measure_repository_navigation` test,
# prints the median time and Git process count per event and writes Build/performance.json.
# Optimized build, like the shipped app. No network, no desktop window; fixtures are deleted afterwards.
# -Trace prints every Git process with its start time, admission wait and run time.
# -Load runs `measure_opening_under_load` instead: first rows beside a second open, an
# automatic fetch or a status read, and staging and commit latency while History loads.
[CmdletBinding()]
param([int]$Samples = 7, [switch]$Trace, [switch]$Load)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
$fixtures = Join-Path ([IO.Path]::GetTempPath()) "shovel-performance-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $fixtures | Out-Null
$config = Join-Path $fixtures 'gitconfig'
Set-Content -LiteralPath $config -Encoding utf8NoBOM -Value "[user]`n`tname = Fixture`n`temail = fixture@example.invalid`n[commit]`n`tgpgsign = false`n[core]`n`tautocrlf = false"
# The isolation lasts only while the script runs: run from a terminal, it would otherwise leave
# every later `git` there reading a deleted configuration (no identity, no credential helper).
$isolation = 'GIT_CONFIG_GLOBAL', 'GIT_CONFIG_NOSYSTEM', 'SHOVEL_NAVIGATION_FIXTURES', 'SHOVEL_NAVIGATION_SAMPLES', 'SHOVEL_TRACE_PROCESSES'
$previous = @{}
foreach ($name in $isolation) { $previous[$name] = [Environment]::GetEnvironmentVariable($name) }
$env:GIT_CONFIG_GLOBAL = $config
$env:GIT_CONFIG_NOSYSTEM = '1'

# A fast-import stream: commits touch one of 50 files; with $MergeEvery, odd-even commits
# alternate between main and topic and every $MergeEvery-th commit merges topic into main.
function New-Fixture([string]$Name, [int]$Count, [int]$MergeEvery) {
    $path = Join-Path $fixtures $Name
    & git init --quiet --initial-branch=main $path
    if ($LASTEXITCODE -ne 0) { throw "git init failed for $Name" }
    $stream = [Text.StringBuilder]::new()
    $main = 0; $topic = 0
    for ($i = 1; $i -le $Count; $i++) {
        $branch = 'main'; $from = $main; $merge = 0
        if ($MergeEvery -gt 0 -and $i -gt 2) {
            if ($i % $MergeEvery -eq 0 -and $topic) { $merge = $topic }
            elseif ($i % 2 -eq 0) { $branch = 'topic'; $from = if ($topic) { $topic } else { $main } }
        }
        $message = "Commit $i"
        $content = "revision $i`n"
        [void]$stream.Append("commit refs/heads/$branch`nmark :$i`ncommitter Fixture <fixture@example.invalid> $(1600000000 + $i) +0000`ndata $($message.Length)`n$message`n")
        if ($from) { [void]$stream.Append("from :$from`n") }
        if ($merge) { [void]$stream.Append("merge :$merge`n") }
        [void]$stream.Append("M 644 inline src/file$($i % 50).txt`ndata $($content.Length)`n$content`n")
        if ($branch -eq 'main') { $main = $i } else { $topic = $i }
    }
    [void]$stream.Append("done`n")
    $stream.ToString() | & git -C $path fast-import --quiet --done
    if ($LASTEXITCODE -ne 0) { throw "fast-import failed for $Name" }
    & git -C $path reset --quiet --hard main
    if ($LASTEXITCODE -ne 0) { throw "checkout failed for $Name" }
}

try {
    New-Fixture 'Small' 500 0
    New-Fixture 'Merge-20k' 20000 10
    New-Fixture 'Repository-C' 250 0
    Push-Location $root
    try {
        $env:SHOVEL_NAVIGATION_FIXTURES = $fixtures
        $env:SHOVEL_NAVIGATION_SAMPLES = "$Samples"
        if ($Trace) { $env:SHOVEL_TRACE_PROCESSES = '1' }
        & cargo build --locked -p shovel-askpass
        if ($LASTEXITCODE -ne 0) { throw 'Askpass build failed.' }
        $test = if ($Load) { 'measure_opening_under_load' } else { 'measure_repository_navigation' }
        $log = & cargo test --release --locked -p shovel-desktop --bin Shovel "history_view::refresh_tests::$test" -- --ignored --exact --nocapture 2>&1 | ForEach-Object { "$_" }
        if ($LASTEXITCODE -ne 0) { $log | Select-Object -Last 30 | Write-Host; throw 'Benchmark failed.' }
    } finally { Pop-Location }
    if ($Trace) { $log | Where-Object { $_ -like 'TRACE*' -or $_ -like 'MARK*' } | Write-Output }
    $json = $log | Where-Object { $_.StartsWith('[{') } | Select-Object -Last 1
    if (!$json) { throw 'Benchmark printed no measurements.' }
    $measurements = $json | ConvertFrom-Json
    $median = { param($values) $sorted = @($values | Sort-Object); $sorted[[int][Math]::Floor($sorted.Count / 2)] }
    $rows = $measurements | Group-Object scenario, repository, event | ForEach-Object {
        [pscustomobject]@{
            Scenario     = $_.Group[0].scenario
            Repository   = $_.Group[0].repository
            Event        = $_.Group[0].event
            Milliseconds = [Math]::Round((& $median $_.Group.milliseconds), 0)
            Processes    = & $median $_.Group.processes
        }
    }
    $rows | Format-Table -AutoSize | Out-String | Write-Output
    $output = Join-Path $root 'Build'
    New-Item -ItemType Directory -Path $output -Force | Out-Null
    [ordered]@{
        Commit = (& git -C $root rev-parse HEAD)
        Measured = (Get-Date).ToUniversalTime().ToString('o')
        Samples = $Samples
        Medians = $rows
        Measurements = $measurements
    } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $output $(if ($Load) { 'performance-load.json' } else { 'performance.json' })) -Encoding utf8NoBOM
} finally {
    foreach ($name in $isolation) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
    Remove-Item -LiteralPath $fixtures -Recurse -Force -ErrorAction SilentlyContinue
}
