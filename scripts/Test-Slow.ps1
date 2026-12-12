#requires -Version 7.4
# Full test run before Stable: every test, smoke and slow tier (`--features slow-tests`).
# Each test runs in its own process, so it has Shovel's process-wide Git limits (2 reads,
# 4 commands) to itself, like a separate app window; -Jobs processes run at once, longest
# first by the times recorded in Build/slow-test-times.json. Disposable repositories only.
[CmdletBinding()]
param([int]$Jobs = 6, [string]$Filter = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
$timesPath = Join-Path $root 'Build/slow-test-times.json'
Push-Location $root
try {
    # Network and clone tests need the askpass helper next to the test binaries.
    & cargo build --locked -p shovel-askpass
    if ($LASTEXITCODE -ne 0) { throw 'Askpass build failed.' }
    $messages = & cargo test --locked --workspace --features slow-tests --no-run --message-format=json 2>$null |
        ForEach-Object { $_ | ConvertFrom-Json }
    if ($LASTEXITCODE -ne 0) {
        # The JSON stream carries the compiler's errors; stderr holds only Cargo's progress.
        $messages | Where-Object { $_.reason -eq 'compiler-message' -and $_.message.level -eq 'error' } |
            Select-Object -First 10 | ForEach-Object { Write-Host $_.message.rendered }
        throw 'Test compilation failed.'
    }
    $artifacts = $messages | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable }
} finally { Pop-Location }

$tests = foreach ($artifact in $artifacts) {
    $directory = Split-Path -Parent $artifact.manifest_path
    foreach ($line in (& $artifact.executable --list --format terse 2>$null)) {
        if ($line -match '^(.+): test$' -and $Matches[1] -like "*$Filter*") {
            [pscustomobject]@{ Binary = $artifact.target.name; Executable = $artifact.executable; Directory = $directory; Name = $Matches[1] }
        }
    }
}
$known = @{}
if (Test-Path -LiteralPath $timesPath) {
    (Get-Content -LiteralPath $timesPath -Raw | ConvertFrom-Json).PSObject.Properties | ForEach-Object { $known[$_.Name] = $_.Value }
}
# Unknown tests first (they may be long), then longest first.
$ordered = $tests | Sort-Object @{ Expression = { $k = "$($_.Binary)/$($_.Name)"; if ($known.ContainsKey($k)) { $known[$k] } else { [double]::MaxValue } }; Descending = $true }
Write-Output "Running $($tests.Count) tests in $Jobs processes at a time."

$suite = [Diagnostics.Stopwatch]::StartNew()
$results = $ordered | ForEach-Object -ThrottleLimit $Jobs -Parallel {
    $test = $_
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $env:CARGO_MANIFEST_DIR = $test.Directory
    Push-Location $test.Directory
    try { $output = & $test.Executable --exact $test.Name --test-threads=1 2>&1 | ForEach-Object { "$_" } }
    finally { Pop-Location }
    $text = $output -join "`n"
    [pscustomobject]@{
        Key     = "$($test.Binary)/$($test.Name)"
        Seconds = $watch.Elapsed.TotalSeconds
        Passed  = $LASTEXITCODE -eq 0
        Ignored = $text -match 'test result: ok\. 0 passed; 0 failed; 1 ignored'
        Output  = if ($LASTEXITCODE -ne 0) { $text } else { '' }
    }
}
$elapsed = $suite.Elapsed.TotalSeconds

# Keep the times of tests a filtered run skipped; a full run drops tests that no longer exist.
if (!$Filter) {
    $current = @{}
    foreach ($test in $tests) { $current["$($test.Binary)/$($test.Name)"] = $true }
    foreach ($key in @($known.Keys)) { if (!$current.ContainsKey($key)) { $known.Remove($key) } }
}
foreach ($result in $results) { $known[$result.Key] = [Math]::Round($result.Seconds, 2) }
$times = [ordered]@{}
foreach ($key in ($known.Keys | Sort-Object)) { $times[$key] = $known[$key] }
New-Item -ItemType Directory -Path (Split-Path -Parent $timesPath) -Force | Out-Null
$times | ConvertTo-Json | Set-Content -LiteralPath $timesPath -Encoding utf8NoBOM

$failed = @($results | Where-Object { !$_.Passed })
foreach ($failure in $failed) {
    Write-Host "---- FAILED $($failure.Key) ($([Math]::Round($failure.Seconds, 1)) s)"
    # Rust prints the panic message on the line after "panicked at"; keep it.
    $failure.Output -split "`n" | Select-String 'panicked at|assertion|Error|error:' -Context 0,1 | Select-Object -First 6 | ForEach-Object { Write-Host "  $($_.Line)"; $_.Context.PostContext | ForEach-Object { Write-Host "    $_" } }
}
$ran = @($results | Where-Object { !$_.Ignored }).Count
$slowest = $results | Sort-Object Seconds -Descending | Select-Object -First 5 | ForEach-Object { "$($_.Key) $([Math]::Round($_.Seconds, 0)) s" }
Write-Output "Slowest: $($slowest -join '; ')"
if ($failed.Count) { throw "$($failed.Count) of $ran tests failed in $([Math]::Round($elapsed / 60, 1)) minutes." }
Write-Output "PASS $ran tests in $([Math]::Round($elapsed / 60, 1)) minutes."
