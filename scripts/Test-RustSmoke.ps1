#requires -Version 7.4
# Explicit, bounded preview checks. No real repositories, desktop windows, network or installation.
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'Use-RustToolchain.ps1')
. (Join-Path $PSScriptRoot 'Get-RustSourceFingerprint.ps1')
$fingerprint=Get-RustSourceFingerprint $root
Push-Location $root
try{
    & cargo test -j 1 -p shovel-desktop -p shovel-core --lib --bins --test network --locked --no-run
    if($LASTEXITCODE -ne 0){throw 'Smoke test compilation failed.'}
    $checks=@(
        @('shovel-core','--lib','updates::tests::accepts_velopack_notes_html_spelling_without_ignoring_unknown_fields'),
        @('shovel-core','--lib','updates::tests::rust_urls_and_identifiers_are_separate'),
        @('shovel-core','--lib','updates::tests::verifies_powershell_pss_signature_and_exact_package'),
        @('shovel-core','--lib','updates::tests::rejects_modified_feed_wrong_key_and_swapped_channel'),
        @('shovel-core','--lib','updates::tests::rejects_validly_signed_foreign_product_and_unsafe_package'),
        @('shovel-core','--lib','settings::tests::saved_profile_roundtrips_known_and_unknown_preferences'),
        @('shovel-core','--lib','settings::tests::preserves_bad_or_newer_profiles_and_refuses_saves'),
        @('shovel-core','--lib','settings::tests::competing_writer_preserved_and_successful_save_keeps_backup'),
        @('shovel-core','--lib','settings::tests::explicit_fetch_interval_survives_and_unknown_channels_fall_back_to_beta'),
        @('shovel-core','--test=network','automatic_fetch_updates_refs_without_touching_worktree_and_honors_cancellation'),
        @('shovel-desktop','--bin=Shovel','workspace_interaction_tests::tab_drag_preserves_selection_restores_on_escape_and_saves_on_drop'),
        @('shovel-desktop','--bin=Shovel','workspace_interaction_tests::details_splitter_reserves_history_and_saves_drag_proportion'),
        @('shovel-desktop','--bin=Shovel','workspace_interaction_tests::reference_navigation_finds_old_tags_and_inspects_stashes_from_the_sidebar'),
        @('shovel-desktop','--bin=Shovel','operations::tests::network_options_are_modal_persist_on_close_and_do_not_execute'),
        @('shovel-desktop','--bin=Shovel','operations::activity_layout_test::retained_operation_output_does_not_push_down_repository_tabs'),
        @('shovel-desktop','--bin=Shovel','git_identity::tests::global_identity_preserves_other_config_and_rejects_stale_review'),
        @('shovel-desktop','--bin=Shovel','updater::tests::obsolete_update_events_cannot_restore_previous_channel_or_progress'),
        @('shovel-desktop','--bin=Shovel','caption::tests::hidden_window_extends_client_area_and_separates_drag_from_buttons')
    )
    if($checks.Count -gt 30){throw 'Smoke count exceeded.'}
    # One test process per binary: starting 18 separate cargo processes cost most of the time.
    # Budget: 90 s in total and 30 s per check on average within each binary.
    $suite=[Diagnostics.Stopwatch]::StartNew()
    $results=foreach($group in ($checks | Group-Object {"$($_[0]) $($_[1])"})){
        $package,$target=$group.Name -split ' '
        $names=@($group.Group | ForEach-Object {$_[2]})
        $remaining=90000-[int]$suite.ElapsedMilliseconds
        if($remaining -le 0){throw 'Smoke suite exceeded 90 seconds.'}
        $info=[Diagnostics.ProcessStartInfo]::new((Get-Command cargo).Source)
        $info.WorkingDirectory=$root;$info.UseShellExecute=$false;$info.CreateNoWindow=$true
        $info.RedirectStandardOutput=$true;$info.RedirectStandardError=$true
        foreach($argument in @('test','-j','1','-p',$package,$target,'--locked','--')+$names+@('--exact','--test-threads=1')){$info.ArgumentList.Add($argument)}
        $watch=[Diagnostics.Stopwatch]::StartNew()
        $process=[Diagnostics.Process]::Start($info)
        $stdout=$process.StandardOutput.ReadToEndAsync();$stderr=$process.StandardError.ReadToEndAsync()
        try{
            if(!$process.WaitForExit([Math]::Min(30000*$names.Count,$remaining))){$process.Kill($true);throw "Smoke deadline: $($group.Name)"}
            $log=$stdout.GetAwaiter().GetResult()+$stderr.GetAwaiter().GetResult()
            $missing=@($names | Where-Object {$log -notmatch "(?m)^test $([regex]::Escape($_)) \.\.\. ok\r?$"})
            if($process.ExitCode -ne 0 -or $missing.Count -or $log -notmatch "test result: ok\. $($names.Count) passed; 0 failed"){
                Write-Host $log;throw "Smoke checks failed or were not found: $($missing -join ', ')"
            }
            $names | ForEach-Object {Write-Host "PASS $_"}
            [ordered]@{Name=$group.Name;Checks=$names;Seconds=$watch.Elapsed.TotalSeconds}
        }finally{$process.Dispose()}
    }
    if((Get-RustSourceFingerprint $root) -ne $fingerprint){throw 'Source changed during smoke checks.'}
    $directory=Join-Path $root 'Build';New-Item -ItemType Directory -Path $directory -Force | Out-Null
    [ordered]@{SourceFingerprint=$fingerprint;Passed=$true;Count=$checks.Count;Seconds=$suite.Elapsed.TotalSeconds;Checks=@($results | Where-Object {$_ -is [Collections.IDictionary]});DesktopVerified=$false;InstalledUpdatesVerified=$false} |
        ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $directory 'rust-smoke.json') -Encoding utf8NoBOM
    Write-Output "PASS $($checks.Count) Rust smoke checks in $([Math]::Round($suite.Elapsed.TotalSeconds,2)) seconds."
}finally{Pop-Location}
