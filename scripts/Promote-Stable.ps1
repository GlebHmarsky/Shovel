#requires -Version 7.4
# Promote an owner-approved Beta to Stable without rebuilding the application.
# Without -Publish everything stays local in Build/stable-promotion-<version>.
# See docs/releases.md#stable. Never overwrites a published Stable version.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$')][string]$Version,
    [string]$VerifierPath,
    [string]$PrivateKeyPath=(Join-Path $env:USERPROFILE '.shovel-signing/shovel-update.key'),
    [switch]$Publish
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Get-ReleasePlan.ps1')
. (Join-Path $PSScriptRoot 'Assert-ReleaseArtifacts.ps1')
Add-Type -AssemblyName System.IO.Compression.FileSystem

$approval=Get-StableApproval (Join-Path $root "distribution/rust-stable-$Version-approval.json") $Version
$source=$approval.SourceCommit
if($Publish){
    $dirty=git -C $root status --porcelain
    if($LASTEXITCODE -ne 0){throw 'Could not read the working tree state.'}
    if($dirty){throw 'Commit the approval and promotion tooling before publishing.'}
}
$repository='GlebHmarsky/Shovel'
$beta=Get-RustReleasePlan -Channel win-rust-beta -Version $Version -SourceCommit $source -SourceBranch master
$stable=Get-RustReleasePlan -Channel win-rust-stable -Version $Version -SourceCommit $source -SourceBranch master -StableApproval $approval.OwnerApproval
$work=Join-Path $root "Build/stable-promotion-$Version"
$inputDirectory=Join-Path $work 'input';$app=Join-Path $work 'app';$output=Join-Path $work 'stable'

if(!$VerifierPath){
    . (Join-Path $PSScriptRoot 'Use-Toolchain.ps1')
    cargo build --locked --manifest-path (Join-Path $root 'Cargo.toml') -p shovel-core --example verify_update_bundle --release
    if($LASTEXITCODE -ne 0){throw 'Could not build the update verifier.'}
    # Use-Toolchain moves the build into CARGO_TARGET_DIR inside agent worktrees.
    $targetDirectory=if($env:CARGO_TARGET_DIR){$env:CARGO_TARGET_DIR}else{Join-Path $root 'target'}
    $VerifierPath=Join-Path $targetDirectory 'release/examples/verify_update_bundle.exe'
}

# 1. The approved Beta bytes, checked against the approval and the production verifier.
New-Item -ItemType Directory -Force $inputDirectory | Out-Null
$betaNames=@($beta.Package,$RustMetadataArchive)
foreach($name in $betaNames){
    $file=Join-Path $inputDirectory $name
    if(!(Test-Path -LiteralPath $file)){
        Invoke-WebRequest "https://github.com/$repository/releases/download/$($beta.Tag)/$name" -OutFile $file -TimeoutSec 300
    }
}
Expand-RustReleaseMetadata $inputDirectory $beta
$betaPackage=Join-Path $inputDirectory $beta.Package
if((Get-FileHash -LiteralPath $betaPackage).Hash -ne $approval.BetaPackageSHA256.ToUpperInvariant()){throw 'The Beta package differs from the owner-approved one.'}
& $VerifierPath $beta.Channel $Version $source (Join-Path $inputDirectory $beta.Feed) (Join-Path $inputDirectory "$($beta.Feed).sig") $betaPackage
if($LASTEXITCODE -ne 0){throw 'The production verifier rejected the Beta release.'}

# Application files only; Velopack regenerates its own launcher files per package.
function Get-PayloadHashes([string]$package){
    $zip=[IO.Compression.ZipFile]::OpenRead($package);$hashes=@{}
    try{foreach($entry in $zip.Entries){
        if(!$entry.FullName.StartsWith('lib/app/') -or !$entry.Name){continue}
        $name=$entry.FullName.Substring(8)
        if($name -in @('sq.version','Squirrel.exe') -or $name -like '*_ExecutionStub.exe'){continue}
        if($hashes.ContainsKey($name)){throw "Duplicate package path: $name"}
        $stream=$entry.Open();try{$hashes[$name]=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream))}finally{$stream.Dispose()}
    }}finally{$zip.Dispose()}
    if(!$hashes.ContainsKey($stable.Executable) -or !$hashes.ContainsKey('ShovelAskPass.exe')){throw 'The package lacks Shovel.exe or ShovelAskPass.exe.'}
    return $hashes
}
$expected=Get-PayloadHashes $betaPackage

# 2. Repackage the same files for Stable and sign its feed with the existing key.
$package=Join-Path $output $stable.Package;$feed=Join-Path $output $stable.Feed
if(!(Test-Path -LiteralPath $output)){
    if(Test-Path -LiteralPath $app){Remove-Item -LiteralPath $app -Recurse -Force}
    New-Item -ItemType Directory $app | Out-Null
    $zip=[IO.Compression.ZipFile]::OpenRead($betaPackage)
    try{foreach($entry in $zip.Entries){
        if(!$entry.FullName.StartsWith('lib/app/') -or !$expected.ContainsKey($entry.FullName.Substring(8))){continue}
        $destination=[IO.Path]::GetFullPath((Join-Path $app $entry.FullName.Substring(8)))
        if(!$destination.StartsWith($app+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)){throw 'Unsafe package path.'}
        New-Item -ItemType Directory -Force (Split-Path -Parent $destination) | Out-Null
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$destination,$true)
    }}finally{$zip.Dispose()}
    if(!(Test-Path -LiteralPath $PrivateKeyPath)){throw 'The existing signing key is required. Do not create a replacement.'}
    New-Item -ItemType Directory $output | Out-Null
    $notes=Join-Path $output 'release-notes.md'
    Copy-Item -LiteralPath (Join-Path $inputDirectory 'release-notes.md') -Destination $notes
    Push-Location $root
    try{
        dotnet tool restore;if($LASTEXITCODE -ne 0){throw 'Pinned Velopack tool restore failed.'}
        dotnet vpk pack --packId $stable.Product --packVersion $Version --packDir $app --mainExe $stable.Executable --packTitle 'Shovel' --packAuthors 'Shovel contributors' --channel $stable.Channel --runtime win-x64 --delta None --icon (Join-Path $root 'rust/assets/Shovel.ico') --outputDir $output --releaseNotes $notes
        if($LASTEXITCODE -ne 0){throw 'Stable packaging failed.'}
    }finally{Pop-Location}
    $setups=@(Get-ChildItem -LiteralPath $output -Filter '*Setup.exe' -File)
    if($setups.Count -ne 1){throw 'Expected one installer.'}
    if($setups[0].Name -cne $stable.Installer){Move-Item -LiteralPath $setups[0].FullName -Destination (Join-Path $output $stable.Installer)}
    $assets=@((Get-Content -LiteralPath $feed -Raw | ConvertFrom-Json).Assets | Where-Object {$_.Type -eq 'Full' -and $_.Version -eq $Version -and $_.PackageId -eq $stable.Product})
    if($assets.Count -ne 1 -or $assets[0].FileName -cne $stable.Package){throw 'Unexpected Stable package identity.'}
    [ordered]@{SchemaVersion=1;Product=$stable.Product;Channel=$stable.Channel;Architecture='win-x64';SourceCommit=$source;Assets=$assets} |
        ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $feed -Encoding utf8NoBOM
    $key=[Security.Cryptography.RSA]::Create()
    try{
        $key.ImportFromPem([IO.File]::ReadAllText($PrivateKeyPath))
        $signingKey=Get-UpdateSigningKeyName $key (Join-Path $root 'distribution')
        Write-Host "Signing the Stable feed with the key in distribution/$signingKey."
        [IO.File]::WriteAllBytes("$feed.sig",$key.SignData([IO.File]::ReadAllBytes($feed),[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pss))
    }finally{$key.Dispose()}
    [ordered]@{Version=$Version;Product=$stable.Product;Channel=$stable.Channel;SourceCommit=$source;PromotionCommit=(git -C $root rev-parse HEAD);OwnerApproval=$approval.OwnerApproval;BetaPackageSHA256=$approval.BetaPackageSHA256.ToLowerInvariant();Authenticode=$false} |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $output 'release-info.json') -Encoding utf8NoBOM
}
$actual=Get-PayloadHashes $package
if($actual.Count -ne $expected.Count){throw 'The application file count changed during repackaging.'}
foreach($name in $expected.Keys){if($actual[$name] -cne $expected[$name]){throw "An application file changed during repackaging: $name"}}
& $VerifierPath $stable.Channel $Version $source $feed "$feed.sig" $package
if($LASTEXITCODE -ne 0){throw 'The production verifier rejected the Stable package.'}
$names=@($stable.Installer,$stable.Package,$stable.Feed,"$($stable.Feed).sig",'release-info.json','release-notes.md')
$names | ForEach-Object {(Get-FileHash -LiteralPath (Join-Path $output $_)).Hash.ToLowerInvariant()+'  '+$_} |
    Set-Content -LiteralPath (Join-Path $output 'SHA256SUMS.txt') -Encoding utf8NoBOM
if(Test-Path -LiteralPath (Join-Path $output $RustMetadataArchive)){Expand-RustReleaseMetadata $output $stable}else{New-RustReleaseMetadata $output $stable}
Write-Host "Verified $($expected.Count) unchanged application files and the signed Stable feed for $Version."
if(!$Publish){Write-Output $output;return}

# 3. Publish: versioned release (GitHub Latest) first, then the rust-stable feed installed copies poll.
$priorPrompt=$env:GIT_TERMINAL_PROMPT;$priorInteractive=$env:GCM_INTERACTIVE
$env:GIT_TERMINAL_PROMPT='0';$env:GCM_INTERACTIVE='Never'
try{
    if($env:GH_TOKEN){$token=$env:GH_TOKEN}else{
        $credential=("protocol=https"+[char]10+"host=github.com"+[char]10+[char]10 | git credential fill)
        if($LASTEXITCODE -ne 0){throw 'Configured GitHub login unavailable.'}
        $token=@($credential | Where-Object {$_.StartsWith('password=')})[0].Substring(9)
    }
    $headers=@{Authorization="Bearer $token";Accept='application/vnd.github+json';'X-GitHub-Api-Version'='2022-11-28'}
    $api="https://api.github.com/repos/$repository"
    function Get-OptionalRelease([string]$tag){
        try{Invoke-RestMethod "$api/releases/tags/$tag" -Headers $headers}catch{if([int]$_.Exception.Response.StatusCode -ne 404){throw}}
    }
    function Send-Asset($release,[string]$name){
        Invoke-RestMethod "https://uploads.github.com/repos/$repository/releases/$($release.id)/assets?name=$name" -Headers $headers -Method Post -ContentType application/octet-stream -InFile (Join-Path $output $name) | Out-Null
    }
    function Test-Anonymous([string]$tag,[string[]]$files,[string]$probe){
        New-Item -ItemType Directory -Force $probe | Out-Null
        foreach($name in $files){
            $deadline=[DateTime]::UtcNow.AddSeconds(90)
            while($true){
                Invoke-WebRequest "https://github.com/$repository/releases/download/$tag/$name" -OutFile (Join-Path $probe $name) -TimeoutSec 300
                if((Get-FileHash (Join-Path $probe $name)).Hash -eq (Get-FileHash (Join-Path $output $name)).Hash){break}
                if([DateTime]::UtcNow -gt $deadline){throw "Anonymous download of $tag/$name differs from the promoted file."}
                Start-Sleep -Seconds 10
            }
        }
    }
    if(Get-OptionalRelease $stable.Tag){throw "$($stable.Tag) already exists. Published versions are never overwritten; delete a leftover draft yourself if one exists."}
    $alias=Get-OptionalRelease $stable.FeedTag
    $current=$alias.assets | Where-Object name -ceq $stable.Feed
    if($current){
        $offered=(Invoke-RestMethod $current.browser_download_url).Assets[0].Version
        if([version]$offered -ge [version]$Version){throw "The Stable feed already offers $offered; promote a newer version."}
    }
    git -C $root push origin "${source}:refs/heads/$($stable.ReleaseBranch)"
    if($LASTEXITCODE -ne 0){throw 'Could not fast-forward the Stable release branch to the approved commit.'}
    $body=Get-Content -LiteralPath (Join-Path $output 'release-notes.md') -Raw
    $release=Invoke-RestMethod "$api/releases" -Headers $headers -Method Post -ContentType application/json -Body (@{tag_name=$stable.Tag;target_commitish=$source;name="Shovel $Version – Stable";body=$body;draft=$true;prerelease=$false;make_latest='false'} | ConvertTo-Json)
    foreach($name in Get-RustPublicAssetNames $stable){Send-Asset $release $name}
    Invoke-RestMethod "$api/releases/$($release.id)" -Headers $headers -Method Patch -ContentType application/json -Body '{"draft":false,"prerelease":false,"make_latest":"true"}' | Out-Null
    $probe=Join-Path $work 'anonymous'
    Test-Anonymous $stable.Tag @(Get-RustPublicAssetNames $stable) $probe
    Expand-RustReleaseMetadata $probe $stable
    & $VerifierPath $stable.Channel $Version $source (Join-Path $probe $stable.Feed) (Join-Path $probe "$($stable.Feed).sig") (Join-Path $probe $stable.Package)
    if($LASTEXITCODE -ne 0){throw 'The anonymously downloaded Stable release failed verification.'}
    if(!$alias){
        $alias=Invoke-RestMethod "$api/releases" -Headers $headers -Method Post -ContentType application/json -Body (@{tag_name=$stable.FeedTag;target_commitish=$source;name='Shovel Stable update feed';body='Signed Stable update metadata. See the versioned release for notes.';draft=$false;prerelease=$true;make_latest='false'} | ConvertTo-Json)
    }
    foreach($name in @($stable.Feed,"$($stable.Feed).sig")){
        foreach($old in @($alias.assets | Where-Object name -ceq $name)){Invoke-RestMethod "$api/releases/assets/$($old.id)" -Headers $headers -Method Delete | Out-Null}
        Send-Asset $alias $name
    }
    Test-Anonymous $stable.FeedTag @($stable.Feed,"$($stable.Feed).sig") (Join-Path $work 'feed')
    & $VerifierPath $stable.Channel $Version $source (Join-Path $work "feed/$($stable.Feed)") (Join-Path $work "feed/$($stable.Feed).sig") (Join-Path $probe $stable.Package)
    if($LASTEXITCODE -ne 0){throw 'The anonymous Stable feed failed verification.'}
    [ordered]@{Published=$true;Version=$Version;SourceCommit=$source;Tag=$stable.Tag;Latest=$true;ApplicationFilesUnchanged=$expected.Count;AnonymousReleaseVerified=$true;AnonymousFeedVerified=$true} |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $work 'PUBLICATION.json') -Encoding utf8NoBOM
    Write-Output "Published https://github.com/$repository/releases/tag/$($stable.Tag)"
}finally{
    $headers=$null;$token=$null;$credential=$null
    $env:GIT_TERMINAL_PROMPT=$priorPrompt;$env:GCM_INTERACTIVE=$priorInteractive
}
