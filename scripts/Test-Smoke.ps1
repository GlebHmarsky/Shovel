#requires -Version 7.4
# Smoke tier: every test not marked slow (`--features slow-tests`), run in parallel.
# Disposable repositories only; no desktop windows, network or installation.
# Budget: 90 s for the test run on the owner's computer (build excluded), 300 s on CI runners.
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
. (Join-Path $PSScriptRoot 'Get-SourceFingerprint.ps1')
$fingerprint=Get-RustSourceFingerprint $root
$budget=if($env:GITHUB_ACTIONS){300}else{90}
Push-Location $root
try{
    # Network and clone tests need the askpass helper next to the test binaries.
    & cargo build --locked -p shovel-askpass
    if($LASTEXITCODE -ne 0){throw 'Askpass build failed.'}
    & cargo test --locked --workspace --no-run
    if($LASTEXITCODE -ne 0){throw 'Smoke test compilation failed.'}
    # Four threads: tests share Shovel's process-wide Git limits (2 reads, 4 commands).
    $suite=[Diagnostics.Stopwatch]::StartNew()
    $log=& cargo test --locked --workspace -- --test-threads=4 2>&1 | ForEach-Object {"$_"}
    $exit=$LASTEXITCODE
    $seconds=$suite.Elapsed.TotalSeconds
    $passed=($log | Select-String 'test result: ok\. (\d+) passed' -AllMatches | ForEach-Object {[int]$_.Matches[0].Groups[1].Value} | Measure-Object -Sum).Sum
    if($exit -ne 0){
        $log | Select-String '\.\.\. FAILED|panicked at|^failures:|error: test failed' | ForEach-Object {Write-Host "$_"}
        # CI logs need a sign-in; annotations are public, so failures stay readable without one.
        if($env:GITHUB_ACTIONS){
            $log | Select-String '\.\.\. FAILED|panicked at' -Context 0,3 | Select-Object -First 10 | ForEach-Object {
                $text=(@($_.Line)+$_.Context.PostContext) -join ' | '
                Write-Host "::error title=Smoke test failed::$($text -replace '%','%25' -replace "`r",'' -replace "`n",' ')"
            }
        }
        throw 'Smoke tests failed.'
    }
    if($seconds -gt $budget){throw "Smoke tests took $([Math]::Round($seconds,1)) s, over the $budget s budget. Move the slowest tests to the slow tier."}
    if((Get-RustSourceFingerprint $root) -ne $fingerprint){throw 'Source changed during smoke checks.'}
    $directory=Join-Path $root 'Build';New-Item -ItemType Directory -Path $directory -Force | Out-Null
    [ordered]@{SourceFingerprint=$fingerprint;Passed=$true;Count=$passed;Seconds=$seconds;DesktopVerified=$false;InstalledUpdatesVerified=$false} |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $directory 'rust-smoke.json') -Encoding utf8NoBOM
    Write-Output "PASS $passed smoke tests in $([Math]::Round($seconds,1)) seconds."
}finally{Pop-Location}
