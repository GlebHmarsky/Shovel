$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'Get-ReleasePlan.ps1')
$arguments=@{Version='0.48.0';SourceCommit=('a'*40);SourceBranch='master'}
$beta=Get-RustReleasePlan @arguments -Channel win-rust-beta
if ($beta.FeedTag -ne 'rust-beta' -or $beta.ReleaseBranch -ne 'codex/rust-beta' -or $beta.Product -ne 'ShovelRust' -or !$beta.GitHubPrerelease -or $beta.MakeLatest -ne 'false') {throw 'Rust Beta identity isolation failed'}
$stable=Get-RustReleasePlan @arguments -Channel win-rust-stable -StableApproval 'TEST ONLY: no publication is performed'
if ($stable.FeedTag -ne 'rust-stable' -or $stable.ReleaseBranch -ne 'codex/rust-stable' -or $stable.GitHubPrerelease -or $stable.MakeLatest -ne 'false') {throw 'Stable publication identity failed'}
foreach ($case in @('stable-without-approval','unknown-channel','foreign-source','invalid-version','invalid-commit')) {
    $inputArguments=$arguments.Clone(); $inputArguments.Channel='win-rust-beta'
    switch ($case) {
        'stable-without-approval' {$inputArguments.Channel='win-rust-stable'}
        'unknown-channel' {$inputArguments.Channel='win-beta'}
        'foreign-source' {$inputArguments.SourceBranch='feature/unreviewed'}
        'invalid-version' {$inputArguments.Version='0.48.0/../other'}
        'invalid-commit' {$inputArguments.SourceCommit='master'}
    }
    $rejected=$false
    try {Get-RustReleasePlan @inputArguments | Out-Null} catch {$rejected=$true}
    if (!$rejected) {throw "Release policy admitted $case"}
}
$config=Get-Content (Join-Path $PSScriptRoot '../distribution/rust-channels.json') -Raw | ConvertFrom-Json
if ($config.Product -ne $beta.Product -or $config.Executable -cne 'Shovel.exe' -or $config.Executable -cne $beta.Executable -or $beta.Installer -cne 'Shovel-Setup.exe') {throw 'Windows installer naming or package identity differs from release policy'}
foreach ($plan in @($beta,$stable)) {
    $entry=@($config.Channels | Where-Object Channel -eq $plan.Channel)
    if ($entry.Count -ne 1 -or $entry[0].Branch -ne $plan.ReleaseBranch -or $entry[0].FeedTag -ne $plan.FeedTag -or $entry[0].Feed -ne $plan.Feed -or $entry[0].GitHubPrerelease -ne $plan.GitHubPrerelease -or $entry[0].MakeLatest) {throw 'Channel manifest differs from release policy'}
}
foreach ($file in Get-ChildItem (Join-Path $PSScriptRoot '../distribution') -Filter 'rust-stable-*-approval.json') {
    $version = $file.Name -replace '^rust-stable-(.+)-approval\.json$','$1'
    $null = Get-StableApproval $file.FullName $version
}
$valid = [ordered]@{Version='0.48.0'; SourceCommit=('a'*40); BetaPackageSHA256=('B'*64); OwnerApproval='TEST ONLY'}
$approvalCases = @{ 'other-version'=@{Version='0.48.1'}; 'short-commit'=@{SourceCommit='abc123'}; 'missing-hash'=@{BetaPackageSHA256=''}; 'no-owner-words'=@{OwnerApproval=' '} }
$approvalFile = Join-Path ([IO.Path]::GetTempPath()) ('stable-approval-'+[guid]::NewGuid().ToString('N')+'.json')
try {
    foreach ($case in $approvalCases.Keys) {
        $candidate = [ordered]@{} + $valid; foreach ($field in $approvalCases[$case].Keys) { $candidate[$field] = $approvalCases[$case][$field] }
        $candidate | ConvertTo-Json | Set-Content -LiteralPath $approvalFile -Encoding utf8NoBOM
        $rejected = $false; try { Get-StableApproval $approvalFile '0.48.0' | Out-Null } catch { $rejected = $true }
        if (!$rejected) { throw "Stable approval check admitted $case" }
    }
    $valid | ConvertTo-Json | Set-Content -LiteralPath $approvalFile -Encoding utf8NoBOM
    $null = Get-StableApproval $approvalFile '0.48.0'
    $missing = $false; try { Get-StableApproval (Join-Path ([IO.Path]::GetTempPath()) 'no-such-approval.json') '0.48.0' | Out-Null } catch { $missing = $true }
    if (!$missing) { throw 'Stable approval check admitted a missing file' }
} finally { Remove-Item -LiteralPath $approvalFile -ErrorAction SilentlyContinue }
Write-Output 'PASS Rust release identity, Beta/Stable branch policy, Stable approval requirement and records, and channel isolation (14 checks). No publication.'
& (Join-Path $PSScriptRoot 'Test-ReleaseArtifacts.ps1')
