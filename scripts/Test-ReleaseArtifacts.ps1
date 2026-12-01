# Offline packaging regressions. Only disposable paths and local Git refs are used.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'Assert-ReleaseArtifacts.ps1')
. (Join-Path $PSScriptRoot 'Assert-PublicationAssets.ps1')
. (Join-Path $PSScriptRoot 'Get-ReleaseTag.ps1')
. (Join-Path $PSScriptRoot 'Get-ReleasePlan.ps1')
function Assert-Refusal([scriptblock]$Action, [string]$Expected) {
    try { & $Action } catch {
        if ($_.Exception.Message -like $Expected) { return }
        throw
    }
    throw "Expected release refusal: $Expected"
}
$fixture = [IO.Directory]::CreateTempSubdirectory('shovel-release-test-').FullName
$priorGlobal = $env:GIT_CONFIG_GLOBAL
$priorNoSystem = $env:GIT_CONFIG_NOSYSTEM
try {
    $env:GIT_CONFIG_GLOBAL = Join-Path $fixture 'isolated.gitconfig'
    $env:GIT_CONFIG_NOSYSTEM = '1'
    git -C $fixture init --quiet --initial-branch=master
    if ($LASTEXITCODE) { throw 'Cannot initialize release fixture.' }
    git -C $fixture -c user.name=Fixture -c user.email=local@example.invalid commit -q --allow-empty -m fixture
    if ($LASTEXITCODE) { throw 'Cannot create release fixture commit.' }
    $commit = git -C $fixture rev-parse HEAD
    $plan = Get-RustReleasePlan -Channel win-rust-beta -Version '0.1.0' -SourceCommit $commit -SourceBranch master
    if (Get-RustReleaseTag $fixture . $plan) { throw 'Unexpected fixture tag.' }
    git -C $fixture tag $plan.Tag HEAD
    if ((Get-RustReleaseTag $fixture . $plan) -ne $commit) { throw 'Missing lightweight tag.' }
    git -C $fixture -c user.name=Fixture -c user.email=local@example.invalid tag -fa $plan.Tag -m fixture HEAD
    if ((Get-RustReleaseTag $fixture . $plan) -ne $commit) { throw 'Missing annotated tag.' }
    $other = Get-RustReleasePlan -Channel win-rust-beta -Version '0.1.0' -SourceCommit ('a'*40) -SourceBranch master
    Assert-Refusal { Get-RustReleaseTag $fixture . $other } '*different source commit*'

    $app = [IO.Directory]::CreateDirectory((Join-Path $fixture 'app')).FullName
    $verifier = Join-Path $fixture 'verify_update_bundle.exe'
    [IO.File]::WriteAllText($verifier,'fixture only')
    $files = foreach ($name in @('Shovel.exe','ShovelAskPass.exe')) {
        $path = Join-Path $app $name
        [IO.File]::WriteAllText($path,'fixture')
        @{Name=$name;Size=(Get-Item -LiteralPath $path).Length;SHA256=(Get-FileHash -LiteralPath $path).Hash}
    }
    $fingerprint = 'B'*64
    $receipt = @{Product=$plan.Product;Version=$plan.Version;SourceCommit=$commit;SourceFingerprint=$fingerprint;
        Dirty=$false;SmokeVerified=$true;Files=$files;VerifierSHA256=(Get-FileHash -LiteralPath $verifier).Hash}
    $receipt | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $fixture 'VERIFICATION.json')
    Assert-RustPayload $fixture $plan $fingerprint
    Assert-Refusal { Assert-RustPayload $fixture $other $fingerprint } '*matching source commit*'
    Assert-Refusal { Assert-RustPayload $fixture $plan ('C'*64) } '*matching source commit*'
    $foreign = Get-RustReleasePlan -Channel win-rust-stable -Version $plan.Version -SourceCommit $commit -SourceBranch master -StableApproval fixture
    $foreign | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $fixture 'release-info.json')
    Assert-Refusal { Get-VerifiedRustReleaseHashes $fixture $fixture $plan $fingerprint } '*release plan: Channel'
    [IO.File]::AppendAllText($verifier,'changed')
    Assert-Refusal { Assert-RustPayload $fixture $plan $fingerprint } 'Package verifier changed.'
    [IO.File]::WriteAllText((Join-Path $app 'Shovel.exe'),'changed')
    Assert-Refusal { Assert-RustPayload $fixture $plan $fingerprint } '*differs from receipt: Shovel.exe'
    [IO.File]::WriteAllText((Join-Path $app 'other.dll'),'unlisted')
    Assert-Refusal { Assert-RustPayload $fixture $plan $fingerprint } '*recorded inventory*'

    $installer = [IO.Directory]::CreateDirectory((Join-Path $fixture 'installer')).FullName
    $checksums = Join-Path $installer 'SHA256SUMS.txt'
    $names = @($plan.Installer, $plan.Package) + @(Get-RustMetadataNames $plan | Where-Object { $_ -cne 'SHA256SUMS.txt' }) +
        @("assets.$($plan.Channel).json", "RELEASES-$($plan.Channel)", "$($plan.Product)-$($plan.Channel)-Portable.zip")
    $lines = foreach ($name in $names) {
        $path = Join-Path $installer $name
        [IO.File]::WriteAllText($path, "fixture $name")
        (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant() + '  ' + $name
    }
    $lines | Set-Content -LiteralPath $checksums
    Assert-Refusal { Get-RustInstallerHashes $installer $plan } 'Missing verified artifact: release-metadata.zip'
    New-RustReleaseMetadata $installer $plan
    $verified = Get-RustInstallerHashes $installer $plan
    if ($verified.Count -ne 9) { throw 'Expected all installer and pinned Velopack outputs.' }
    if ((Get-RustPublicAssetNames $plan).Count -ne 3) { throw 'The release page should list only the installer, package and metadata archive.' }
    # A public download holds only the three assets; the archive restores the rest byte for byte.
    $download = [IO.Directory]::CreateDirectory((Join-Path $fixture 'download')).FullName
    foreach ($name in Get-RustPublicAssetNames $plan) { Copy-Item -LiteralPath (Join-Path $installer $name) -Destination $download }
    Expand-RustReleaseMetadata $download $plan
    foreach ($name in Get-RustMetadataNames $plan) {
        if ((Get-FileHash -LiteralPath (Join-Path $download $name)).Hash -ne (Get-FileHash -LiteralPath (Join-Path $installer $name)).Hash) { throw "Metadata archive changed $name." }
    }
    [IO.File]::WriteAllText((Join-Path $download 'release-notes.md'), 'tampered')
    Assert-Refusal { Expand-RustReleaseMetadata $download $plan } 'Release metadata archive differs from release-notes.md.'
    $assets = @(foreach ($name in Get-RustPublicAssetNames $plan) {
        $file = Get-Item -LiteralPath (Join-Path $installer $name)
        @{name=$name; state='uploaded'; size=$file.Length; digest=('sha256:' + (Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())}
    })
    $draft = @{tag_name=$plan.Tag; target_commitish=$commit; prerelease=$true; draft=$true; assets=$assets[0..1]}
    $missing = @(Get-RustDraftRepairs $draft $plan $installer)
    if ($missing.Count -ne $assets.Count - 2 -or $assets[0].name -in $missing.Name -or $assets[1].name -in $missing.Name) { throw 'Draft resume did not retain existing assets.' }
    $starter = $assets[0].Clone()
    $starter.state='starter'; $starter.size=0; $starter.id=99; $starter.digest=$null
    $draft.assets=@($starter) + $assets[1..($assets.Count-1)]
    $missing = @(Get-RustDraftRepairs $draft $plan $installer)
    if ($missing.Count -ne 1 -or $missing[0].EmptyUploadId -ne 99 -or $missing[0].Name -cne $starter.name) { throw 'Interrupted empty draft upload recovery failed.' }
    $draft.assets=$assets
    $feedAssets = @(foreach ($name in @($plan.Feed, "$($plan.Feed).sig")) {
        $file = Get-Item -LiteralPath (Join-Path $installer $name)
        @{name=$name; state='uploaded'; size=$file.Length; digest=('sha256:' + (Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())}
    })
    $feedAsset=$feedAssets[0]
    $feedAsset.id=100
    $sigAsset=$feedAssets[1]
    $sigAsset.id=101
    $alias=@{tag_name=$plan.FeedTag; prerelease=$true; assets=@($feedAsset,$sigAsset)}
    if (@(Get-RustFeedRepairs $alias $plan $installer).Count) { throw 'Matching public feed should not be touched.' }
    $alias.assets=@($feedAsset)
    $repair=@(Get-RustFeedRepairs $alias $plan $installer)
    if ($repair.Count -ne 1 -or $repair[0].Name -cne $sigAsset.name -or $repair[0].Existing) { throw 'Missing feed signature recovery failed.' }
    $sigAsset.digest='sha256:' + ('0'*64)
    $alias.assets=@($feedAsset,$sigAsset)
    $repair=@(Get-RustFeedRepairs $alias $plan $installer)
    if ($repair.Count -ne 1 -or $repair[0].Existing.id -ne 101) { throw 'Feed repair did not identify the single stale asset.' }
    $alias.tag_name='beta'
    Assert-Refusal { Get-RustFeedRepairs $alias $plan $installer } 'Unexpected Rust feed identity.'
    $alias.tag_name=$plan.FeedTag
    $alias.assets=@($feedAsset,$feedAsset)
    Assert-Refusal { Get-RustFeedRepairs $alias $plan $installer } 'Unexpected asset in Rust feed alias.'
    if (@(Get-RustDraftRepairs $draft $plan $installer).Count) { throw 'Complete matching draft should not receive uploads.' }
    $public=$draft.Clone()
    $public.draft=$false
    $assetMap=Get-RustReleaseAssetMap $public $plan
    if ($assetMap.Count -ne $assets.Count) { throw 'Invalid published release inventory.' }
    Assert-Refusal { Get-RustDraftRepairs $public $plan $installer } 'Cannot upload to a public*'
    $public.assets=$assets[0..1]
    Assert-Refusal { Get-RustReleaseAssetMap $public $plan } 'Incomplete public release*'
    $draft.target_commitish='c'*40
    Assert-Refusal { Get-RustDraftRepairs $draft $plan $installer } '*requested source and channel*'
    $draft.target_commitish=$commit
    $draft.assets=@($assets + $assets[0])
    Assert-Refusal { Get-RustDraftRepairs $draft $plan $installer } 'Unexpected or incomplete*'
    $draft.assets=$assets
    $lines[0..($lines.Count - 2)] | Set-Content -LiteralPath $checksums
    Assert-Refusal { Get-RustInstallerHashes $installer $plan } 'Missing verified artifact:*'
    @($lines + $lines[0]) | Set-Content -LiteralPath $checksums
    Assert-Refusal { Get-RustInstallerHashes $installer $plan } 'Unexpected release checksum entry.'
    $lines | Set-Content -LiteralPath $checksums
    $unexpected = Join-Path $installer 'unrelated.txt'
    [IO.File]::WriteAllText($unexpected, 'unrelated')
    Assert-Refusal { Get-RustInstallerHashes $installer $plan } 'Unexpected file or directory*'
    Remove-Item -LiteralPath $unexpected
    $unexpected = [IO.Directory]::CreateDirectory((Join-Path $installer 'nested')).FullName
    Assert-Refusal { Get-RustInstallerHashes $installer $plan } 'Unexpected file or directory*'
    [IO.Directory]::Delete($unexpected)
    [IO.File]::AppendAllText((Join-Path $installer $plan.Installer), 'changed')
    Assert-Refusal { Get-RustInstallerHashes $installer $plan } 'Changed release artifact:*'
    Assert-Refusal { Get-RustDraftRepairs $draft $plan $installer } '*original Windows build artifact*'
    $history = @(
        '## Rust 0.1.10 - 2026-11-18', '', '- A different version.', '',
        '## Rust 0.1.0 Stable promotion - 2026-11-18', '', 'Promotion only.', '',
        '## Rust 0.1.0 - 2026-11-17', '', '- First change.', '- Second change.', '',
        '## Rust 0.0.9 - 2026-11-15', '', '- Older.'
    ) -join [Environment]::NewLine
    $notes = Get-RustChangelogNotes $history '0.1.0'
    if ($notes -cne ('- First change.' + [Environment]::NewLine + '- Second change.')) { throw 'Incorrect versioned release notes.' }
    Assert-Refusal { Get-RustChangelogNotes $history '0.2.0' } 'Expected one nonempty*'
    Assert-Refusal { Get-RustChangelogNotes ($history + [Environment]::NewLine + $history) '0.1.0' } 'Expected one nonempty*'
    Assert-Refusal { Get-RustChangelogNotes ("## Rust 0.1.0 - 2026-11-18" + [Environment]::NewLine) '0.1.0' } 'Expected one nonempty*'
    # Signing key choice during a rotation: current or next key signs, a retired or unknown key never does.
    $keys = [IO.Directory]::CreateDirectory((Join-Path $fixture 'keys')).FullName
    $current = [Security.Cryptography.RSA]::Create(2048); $next = [Security.Cryptography.RSA]::Create(2048); $stranger = [Security.Cryptography.RSA]::Create(2048)
    try {
        [IO.File]::WriteAllText((Join-Path $keys 'update-public.pem'), $current.ExportSubjectPublicKeyInfoPem())
        if ((Get-UpdateSigningKeyName $current $keys) -cne 'update-public.pem') { throw 'Current update key was not accepted for signing.' }
        Assert-Refusal { Get-UpdateSigningKeyName $next $keys } 'Signing key does not match*'
        [IO.File]::WriteAllText((Join-Path $keys 'update-public-retired-1.pem'), $next.ExportSubjectPublicKeyInfoPem())
        Assert-Refusal { Get-UpdateSigningKeyName $next $keys } 'Signing key does not match*'
        [IO.File]::WriteAllText((Join-Path $keys 'update-public-next.pem'), '')
        if ((Get-UpdateSigningKeyName $current $keys) -cne 'update-public.pem') { throw 'An empty next key blocked the current key.' }
        Assert-Refusal { Get-UpdateSigningKeyName $next $keys } 'Signing key does not match*'
        [IO.File]::WriteAllText((Join-Path $keys 'update-public-next.pem'), $next.ExportSubjectPublicKeyInfoPem())
        if ((Get-UpdateSigningKeyName $next $keys) -cne 'update-public-next.pem') { throw 'Next update key was not accepted for signing.' }
        Assert-Refusal { Get-UpdateSigningKeyName $stranger $keys } 'Signing key does not match*'
    } finally { $current.Dispose(); $next.Dispose(); $stranger.Dispose() }
    & (Join-Path $PSScriptRoot 'Test-WorkflowPublication.ps1') -Fixture $fixture -Plan $plan
    Write-Output 'PASS release provenance, update signing key choice, installer inventory, versioned changelog, draft recovery, immutable public assets and tag fixtures.'
} finally {
    $env:GIT_CONFIG_GLOBAL = $priorGlobal
    $env:GIT_CONFIG_NOSYSTEM = $priorNoSystem
    # Only the directory created for this invocation, directly under the OS temp root.
    $directory = Get-Item -LiteralPath $fixture
    if ($directory.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        $directory.Name.StartsWith('shovel-release-test-')) { Remove-Item -LiteralPath $directory.FullName -Recurse -Force }
}
