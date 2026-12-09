use super::*;
use crate::{
    Workspace,
    workspace_interaction_tests::{accessibility, frame, sidebar_click, until, workspace},
};
use shovel_core::{
    process::{self, Lifetime},
    scheduler::Outcome,
    settings::LFS_ALWAYS_SHOW,
};
use std::fs;

/// The bar appears past the 30 % rule with its warning icon; below it only with "Always show
/// LFS status", without the icon; never without local LFS objects. Prune is greyed while one
/// waits or runs, or when nothing would be freed.
#[test]
fn bar_shows_past_thirty_percent_or_always_with_the_option() {
    let path = Path::new("C:\\work\\assets");
    let mut settings = Settings::default();
    assert_eq!(bar(&settings, path, None), None, "never checked");
    let gib = 1 << 30;
    let record = |on_disk: u64, reclaimable: u64| LfsCheckRecord { checked: 1, on_disk, reclaimable, objects: 3 };
    settings.set_repository_lfs_check(path, record(130 * gib, 30 * gib));
    let warned = bar(&settings, path, None).unwrap();
    assert!(warned.warn && warned.refusal.is_none());
    assert_eq!(bar(&settings, path, Some("LfsPruneRunning")).unwrap().refusal, Some("LfsPruneRunning"));
    settings.set_repository_lfs_check(path, record(130 * gib, 10 * gib));
    assert_eq!(bar(&settings, path, None), None, "below the rule");
    settings.set(LFS_ALWAYS_SHOW, serde_json::json!(true));
    let quiet = bar(&settings, path, None).unwrap();
    assert!(!quiet.warn && quiet.refusal.is_none());
    settings.set_repository_lfs_check(path, record(0, 0));
    assert_eq!(bar(&settings, path, None), None, "no local LFS objects");
    // Regional separators: the expected text is formatted the same way.
    let tenths = strings::format("SizeValueTenths", &["1.2", &text("SizeGigabytes")]);
    assert_eq!((size(130 * gib), size(1_288_490_189), size(512)), ("130 GB".into(), tenths, "512 B".into()));
}

/// Git with an isolated configuration that has Git LFS's filter; `None` without git-lfs.
fn lfs_git(directory: &Path) -> Option<Git> {
    let config = directory.join("isolated.config");
    fs::write(
        &config,
        "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n\
         [filter \"lfs\"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge -- %f\nprocess = git-lfs filter-process\nrequired = true\n",
    )
    .unwrap();
    let mut git = crate::history_view::tests::discovered_git();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let probe = process::run(&git.request(directory, ["lfs", "version"], Lifetime::AcceptedCommand, 65536), &Cancellation::default(), None);
    probe.is_ok_and(|result| result.success()).then_some(git)
}

fn run(git: &Git, root: &Path, args: &[&str], date: Option<&str>) {
    let mut request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
    for key in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
        request.environment.insert(key.into(), date.map(Into::into));
    }
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
}

/// Random bytes, distinct per seed.
fn random(size: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut bytes = vec![0u8; size];
    for chunk in bytes.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
    }
    bytes
}

/// A repository whose `asset.bin` (Git LFS) had six versions in 2024, all pushed to a bare
/// `origin` beside it: prune may delete the five old ones and keeps the checked-out one.
fn lfs_repository(temp: &Path) -> Option<(Arc<Git>, PathBuf)> {
    let git = lfs_git(temp)?;
    let root = temp.join("assets");
    let remote = temp.join("origin.git");
    fs::create_dir_all(&root).unwrap();
    run(&git, temp, &["init", "--quiet", "--bare", remote.to_str().unwrap()], None);
    run(&git, &root, &["init", "--quiet", "--initial-branch=main"], None);
    run(&git, &root, &["remote", "add", "origin", remote.to_str().unwrap()], None);
    fs::write(root.join(".gitattributes"), "*.bin filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    for version in 1..=6u64 {
        fs::write(root.join("asset.bin"), random(300_000 + version as usize * 1000, version)).unwrap();
        run(&git, &root, &["add", "--all"], None);
        let date = format!("2024-01-0{version}T12:00:00Z");
        run(&git, &root, &["commit", "--quiet", "-m", &format!("Asset v{version}")], Some(&date));
    }
    run(&git, &root, &["push", "--quiet", "--set-upstream", "origin", "main"], None);
    Some((Arc::new(git), root))
}

fn store_bytes(root: &Path) -> u64 {
    shovel_core::lfs_prune::store_size(&root.join(".git/lfs/objects"), &Cancellation::default()).bytes
}

/// The bar's Prune, or `None` while the bar is hidden; its second value is whether it is greyed.
fn prune_button(ctx: &egui::Context, app: &mut Workspace) -> Option<bool> {
    let summary_prefix = text("LfsBarSummary");
    let summary_prefix = summary_prefix.split("{0}").next().unwrap().to_owned();
    let tree = accessibility(ctx, app, vec![]);
    // A label's text is its accessible value.
    let shown = tree.nodes.iter().any(|(_, node)| node.label().or(node.value()).is_some_and(|label| label.starts_with(&summary_prefix)));
    let prune = tree.nodes.iter().find(|(_, node)| node.label() == Some(text("LfsBarPrune").as_str()) && node.role() == egui::Role::Button);
    assert_eq!(shown, prune.is_some(), "the bar and its button show together");
    prune.map(|(_, node)| node.is_disabled())
}

/// The whole flow on a disposable repository: the background check's dry-run numbers match
/// what a prune then frees; the bar shows past 30 %; checks are rate-limited to a day; Prune
/// from the bar waits behind a running pull and never runs beside it; afterwards the store is
/// checked again and the bar goes away.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn check_estimates_prune_waits_behind_a_pull_and_the_check_is_rate_limited() {
    let temp = tempfile::tempdir().unwrap();
    let Some((git, root)) = lfs_repository(temp.path()) else {
        eprintln!("SKIPPED: git-lfs is not installed");
        return;
    };
    // Prune starts the authentication helper (a user's prune may verify against the remote);
    // without it the prune fails before Git LFS runs.
    let askpass = crate::test_askpass();
    assert!(askpass.is_file(), "build shovel-askpass before this test (Test-Slow.ps1 does)");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git.clone());
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    app.operations.set_authentication_helper(askpass);
    app.lfs.grace = Duration::ZERO;
    app.open(root.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);

    // The check: one, in the background, recorded per repository.
    until(&mut app, &ctx, |app| app.settings.repository_lfs_check(&root).is_some() && !app.lfs.running());
    let record = app.settings.repository_lfs_check(&root).unwrap();
    assert_eq!(app.lfs.checks, 1);
    assert_eq!(record.objects, 5, "{record:?}");
    assert_eq!(record.on_disk, store_bytes(&root));
    assert!(record.reclaimable * 10 >= (record.on_disk - record.reclaimable) * 3, "{record:?}");
    assert_eq!(prune_button(&ctx, &mut app), Some(false), "past 30 %: the bar with Prune");

    // Rate-limited: more frames start no check until the last one is a day old.
    for _ in 0..20 {
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        app.receive(&ctx);
    }
    assert_eq!(app.lfs.checks, 1);
    let day_old = LfsCheckRecord { checked: record.checked - INTERVAL_SECONDS, ..record };
    app.settings.set_repository_lfs_check(&root, day_old);
    until(&mut app, &ctx, |app| app.lfs.checks == 2 && !app.lfs.running());
    assert_eq!(app.settings.repository_lfs_check(&root).map(|r| r.reclaimable), Some(record.reclaimable));

    // A pull holds the repository: Prune waits behind it and the check never starts beside it.
    let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
    let (release, held) = std::sync::mpsc::channel::<()>();
    app.scheduler.submit(
        snapshot.identity.fingerprint.clone(),
        shovel_core::case::path_key(&snapshot.common_directory),
        "pull:held".into(),
        Lane::Exclusive,
        move || {
            let _ = held.recv();
            Outcome::Succeeded
        },
        |_| {},
    );
    let before = store_bytes(&root);
    sidebar_click(&ctx, &mut app, &text("LfsBarPrune"), egui::PointerButton::Primary);
    assert!(app.operations.lfs_pruning(&root));
    app.lfs.due_now(root.clone());
    for _ in 0..40 {
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        app.receive(&ctx);
        std::thread::sleep(Duration::from_millis(10));
    }
    let records = app.scheduler.active_records();
    assert!(records.iter().any(|r| r.key.starts_with("repository:") && !r.running), "Prune waits: {records:?}");
    assert_eq!(store_bytes(&root), before, "nothing pruned beside the pull");
    assert_eq!(app.lfs.checks, 2, "no check beside the pull");
    assert_eq!(prune_button(&ctx, &mut app), Some(true), "Prune greyed while it waits");

    // The pull ends; Prune runs and frees what the dry run said, to the byte.
    release.send(()).unwrap();
    until(&mut app, &ctx, |app| !app.scheduler.has_accepted_work() && !app.operations.lfs_pruning(&root));
    // Its Activity line first: a prune that failed says why instead of freeing nothing.
    let (label, result) = app.operations.last_result().unwrap();
    assert_eq!(label, "RepositoryLfsPrune");
    let freed = strings::plural("ActivityLfsFreed", 5, &[&size(record.reclaimable), "5"]);
    assert_eq!(result, Some(freed.as_str()));
    let after = store_bytes(&root);
    assert_eq!(before - after, record.reclaimable, "dry run against the real prune");

    // Checked again at once: nothing left to prune, so the bar goes away.
    until(&mut app, &ctx, |app| app.lfs.checks == 3 && !app.lfs.running());
    let rechecked = app.settings.repository_lfs_check(&root).unwrap();
    assert_eq!((rechecked.reclaimable, rechecked.on_disk), (0, after));
    assert_eq!(prune_button(&ctx, &mut app), None);
}
