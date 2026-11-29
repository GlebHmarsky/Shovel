# Pure release identity/policy; no Git, credentials, network or mutation here.
function Get-RustChangelogNotes([string]$Changelog, [string]$Version) {
    $heading = [regex]::Escape("## Rust $Version - ")
    $sections = [regex]::Matches($Changelog, "(?ms)^${heading}[^\r\n]+\r?\n(?<notes>.*?)(?=^## |\z)")
    if ($sections.Count -ne 1 -or [string]::IsNullOrWhiteSpace($sections[0].Groups['notes'].Value)) {
        throw "Expected one nonempty Rust $Version changelog section for the release notes."
    }
    return $sections[0].Groups['notes'].Value.Trim()
}

# Owner approval for one Stable promotion, recorded as distribution/rust-stable-<version>-approval.json.
function Get-StableApproval([string]$Path, [string]$Version) {
    if (!(Test-Path -LiteralPath $Path)) { throw "No owner approval is recorded for $Version at $Path." }
    $approval = Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json
    if ($approval.Version -cne $Version) { throw 'The approval names a different version.' }
    if ($approval.SourceCommit -cnotmatch '^[0-9a-f]{40}$') { throw 'The approval needs the exact 40-character source commit.' }
    if ($approval.BetaPackageSHA256 -notmatch '^[0-9a-fA-F]{64}$') { throw 'The approval needs the approved Beta package SHA-256.' }
    if ([string]::IsNullOrWhiteSpace($approval.OwnerApproval)) { throw "The approval must quote the owner's go-ahead." }
    return $approval
}

function Get-RustReleasePlan {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][ValidateSet('win-rust-beta','win-rust-stable')][string]$Channel,
        [Parameter(Mandatory)][string]$Version,
        [Parameter(Mandatory)][string]$SourceCommit,
        [Parameter(Mandatory)][string]$SourceBranch,
        [string]$StableApproval
    )
    if ($Version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') { throw 'Rust release version must be three canonical numeric components.' }
    if ($SourceCommit -notmatch '^([a-f0-9]{40}|[a-f0-9]{64})$') { throw 'An exact source commit is required.' }
    if ($SourceBranch -notin @('master','codex/rust-rewrite')) { throw 'Rust releases require master or the Rust development worktree.' }
    if ($Channel -eq 'win-rust-stable' -and [string]::IsNullOrWhiteSpace($StableApproval)) { throw 'Rust Stable requires explicit owner approval for this version; record that approval before publication.' }
    $suffix=if ($Channel -eq 'win-rust-beta') {'beta'} else {'stable'}
    [pscustomobject]@{
        Product='ShovelRust'; Repository='GlebHmarsky/Shovel'; Architecture='win-x64'
        Channel=$Channel; Version=$Version; SourceCommit=$SourceCommit; SourceBranch=$SourceBranch
        ReleaseBranch="codex/rust-$suffix"; FeedTag="rust-$suffix"
        Tag="rust-v$Version-$Channel"; Feed="releases.$Channel.json"
        Package="ShovelRust-$Version-$Channel-full.nupkg"; Installer='Shovel-Setup.exe'
        Executable='Shovel.exe'; GitHubPrerelease=($Channel -eq 'win-rust-beta'); MakeLatest='false'
        StableApproval=$(if ($Channel -eq 'win-rust-stable') {$StableApproval} else {$null})
    }
}
