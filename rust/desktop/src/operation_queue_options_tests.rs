//! Toolbar network buttons and dropdowns, and network options while a repository initializes.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn network_options_display_the_configured_destination_with_a_custom_tracking_ref() {
    let (_temp, git, first) = fixture();
    command(
        &git,
        &first.worktree,
        &[
            "remote",
            "add",
            "mirror",
            first.worktree.join("remote.git").to_str().unwrap(),
        ],
    );
    command(
        &git,
        &first.worktree,
        &[
            "config",
            "remote.mirror.fetch",
            "+refs/heads/*:refs/tracking/mirror/*",
        ],
    );
    command(
        &git,
        &first.worktree,
        &["config", "branch.main.remote", "mirror"],
    );
    command(
        &git,
        &first.worktree,
        &["config", "branch.main.merge", "refs/heads/integration"],
    );
    let snapshot = git
        .inspect(&first.worktree, &Cancellation::default())
        .unwrap();
    for kind in [Kind::Pull, Kind::Push] {
        let options = Options::load(&Settings::default(), &snapshot, kind);
        assert_eq!(
            (&*options.remote, &*options.branch),
            ("mirror", "integration")
        );
        assert!(!options.explicit);
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn toolbar_buttons_run_at_once_and_their_dropdowns_open_the_saved_options() {
    // `origin` and a second bare remote, `spare`, both have `review`; the
    // tracking refs the pushes recorded are cleared below.
    let (temp, git, snapshot) = super::tests::fixture_from("operations-spare", |git, path| {
        let spare = path.join("spare.git");
        command(git, path, &["init", "--bare", spare.to_str().unwrap()]);
        command(
            git,
            path,
            &["remote", "add", "spare", spare.to_str().unwrap()],
        );
        for remote in ["origin", "spare"] {
            command(git, path, &["push", remote, "HEAD:refs/heads/review"]);
            command(git, path, &["update-ref", "-d", &format!("refs/remotes/{remote}/review")]);
        }
    });
    let (_other, _, other) = fixture();
    let path = &snapshot.worktree;
    let clear_tracking_refs = |git: &Git| {
        for reference in ["refs/remotes/origin/review", "refs/remotes/spare/review"] {
            command(git, path, &["update-ref", "-d", reference]);
        }
    };
    let tracking_refs = |git: &Git| {
        command(
            git,
            path,
            &["for-each-ref", "--format=%(refname)", "refs/remotes"],
        )
    };
    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    // Saved by an older version, which also required a confirmation first.
    app.settings.set(
        "NetworkActions",
        serde_json::json!([
            { "Path": path, "Action": Kind::Fetch.number(), "AllRemotes": true, "Confirmed": false }
        ]),
    );
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.open(path.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    let menu = |kind: Kind| strings::format("NetworkMenu", &[&text(kind.key())]);

    // The main button runs at once with the saved options: both remotes.
    click_label(&ctx, &mut app, &text("Fetch"));
    assert!(!app.operations.modal_open());
    wait(|| {
        app.receive(&ctx);
        app.operations.runs[0].done
    });
    assert_eq!(
        tracking_refs(&git),
        "refs/remotes/origin/review\nrefs/remotes/spare/review",
        "{}",
        app.operations.runs[0].output
    );
    clear_tracking_refs(&git);

    // Fetch options… shows them; a change is saved without running and survives a reload.
    choose(&ctx, &mut app, &menu(Kind::Fetch), &text("FetchOptions"));
    assert!(app.operations.options.as_ref().unwrap().0.all_remotes);
    click_label(&ctx, &mut app, &text("ActionAllRemotes"));
    click_label(&ctx, &mut app, &text("CancelOperation"));
    assert!(!app.operations.modal_open() && app.operations.runs.len() == 1);
    let profile = temp.path().join("profile");
    let mut store = shovel_core::settings::SettingsStore::new(profile.clone());
    store.load().unwrap();
    store.save(&app.settings).unwrap();
    app.settings = shovel_core::settings::SettingsStore::new(profile)
        .load()
        .unwrap();
    choose(&ctx, &mut app, &menu(Kind::Fetch), &text("FetchOptions"));
    assert!(!app.operations.options.as_ref().unwrap().0.all_remotes);
    click_label(&ctx, &mut app, &text("CancelOperation"));
    click_label(&ctx, &mut app, &text("Fetch"));
    assert!(!app.operations.modal_open());
    wait(|| {
        app.receive(&ctx);
        app.operations.runs[1].done
    });
    assert_eq!(
        tracking_refs(&git),
        "refs/remotes/origin/review",
        "{}",
        app.operations.runs[1].output
    );

    // Pull and Push options… open their own forms; nothing runs.
    for kind in [Kind::Pull, Kind::Push] {
        choose(&ctx, &mut app, &menu(kind), &text(kind.options_key()));
        assert_eq!(app.operations.options.as_ref().unwrap().0.kind, kind);
        click_label(&ctx, &mut app, &text("CancelOperation"));
    }
    assert_eq!(app.operations.runs.len(), 2);
    // A repository with nothing saved runs with the defaults, no form first.
    app.open(other.worktree.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    click_label(&ctx, &mut app, &text("Fetch"));
    assert!(!app.operations.modal_open());
    wait(|| {
        app.receive(&ctx);
        app.operations.runs.len() == 3 && app.operations.runs[2].done
    });
    assert_eq!(app.operations.runs[2].path, other.worktree);
    assert_eq!(app.operations.runs[2].status, text("ActionCompletedShort"), "{}", app.operations.runs[2].output);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_main_fetch_runs_once_for_the_original_worktree_after_its_tab_closes() {
    let (_temp, git, snapshot) = fixture();
    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git);
    app.operations = controller();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.open(snapshot.worktree.clone(), &ctx);
    let owner = app.tabs[0].id;
    click_label(&ctx, &mut app, &text("Fetch"));
    // A second Fetch is refused while the first waits for the repository to load.
    assert!(app.operations.busy(crate::operations::NetworkAction::Fetch, &snapshot.worktree));
    let settings = app.settings.clone();
    app.operations.defer_network(Kind::Fetch, &snapshot.worktree, &settings, &app.scheduler, &ctx);
    assert_eq!(app.operations.pending.len(), 1);
    app.close_tab(owner, &ctx);
    wait(|| {
        app.receive(&ctx);
        !app.scheduler.has_accepted_work() && app.operations.pending.is_empty()
    });
    assert!(!app.operations.modal_open());
    assert_eq!(app.operations.runs.len(), 1);
    assert_eq!(app.operations.runs[0].path, snapshot.worktree);
    assert_eq!(app.operations.runs[0].status, text("ActionCompletedShort"), "{}", app.operations.runs[0].output);
    assert!(snapshot.git_directory.join("FETCH_HEAD").exists());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_fetch_options_survive_closure_save_without_fetch_and_hold_queue_order() {
    let (_temp, git, snapshot) = fixture();
    // FETCH_HEAD does not exist until a real fetch runs.
    let before_config = fs::read(snapshot.git_directory.join("config")).unwrap();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.open(snapshot.worktree.clone(), &ctx);
    let owner = app.tabs[0].id;
    for _ in 0..2 {
        choose(&ctx, &mut app, &strings::format("NetworkMenu", &[&text("Fetch")]), &text("FetchOptions"));
    }
    assert_eq!(app.operations.pending.len(), 1);
    assert_eq!(app.operations.runs.len(), 1);
    assert_eq!(
        app.operations.pending[0].action,
        RequestKind::Options(Kind::Fetch)
    );
    assert!(app.operations.options.is_none());
    app.close_tab(owner, &ctx);
    wait(|| {
        app.receive(&ctx);
        !app.operations.ready_options.is_empty()
    });
    assert!(app.tabs.is_empty());
    assert_eq!(app.retained_tabs[0].id, owner);
    assert!(app.scheduler.has_accepted_work());
    click_label(&ctx, &mut app, &text("ActionAllRemotes"));
    assert!(app.operations.options.as_ref().unwrap().0.all_remotes);
    assert_eq!(
        app.operations.options.as_ref().unwrap().1.worktree,
        snapshot.worktree
    );
    assert!(!snapshot.git_directory.join("FETCH_HEAD").exists());
    assert_eq!(
        fs::read(snapshot.git_directory.join("config")).unwrap(),
        before_config
    );

    // An accepted later fetch cannot overtake this options editor.
    app.operations.submit(
        Options::load(&app.settings, &snapshot, Kind::Fetch),
        &snapshot,
        git.clone(),
        &app.scheduler,
        &ctx,
    );
    let fetch = app.operations.runs.last().unwrap().request;
    assert!(
        app.scheduler
            .records()
            .iter()
            .any(|r| r.id == fetch && !r.running && r.outcome.is_none())
    );
    click_label(&ctx, &mut app, &text("CancelOperation"));
    wait(|| {
        app.receive(&ctx);
        !app.scheduler.has_accepted_work()
    });
    app.receive(&ctx);
    assert!(Options::load(&app.settings, &snapshot, Kind::Fetch).all_remotes);
    assert_eq!(app.operations.runs[0].status, text("RustOptionsClosed"));
    assert_eq!(
        app.operations.runs[1].status,
        text("ActionCompletedShort"),
        "{}",
        app.operations.runs[1].output
    );
    assert!(snapshot.git_directory.join("FETCH_HEAD").exists());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_pull_and_push_options_keep_their_order_and_original_repository() {
    let (_temp, git, snapshot) = fixture();
    let remote = snapshot.worktree.join("remote.git");
    command(&git, &snapshot.worktree, &["tag", "from-options"]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    app.open(snapshot.worktree.clone(), &ctx);
    let owner = app.tabs[0].id;
    for kind in [Kind::Pull, Kind::Push, Kind::Pull, Kind::Push] {
        choose(
            &ctx,
            &mut app,
            &strings::format("NetworkMenu", &[&text(kind.key())]),
            &text(kind.options_key()),
        );
    }
    assert_eq!(app.operations.pending.len(), 2);
    app.close_tab(owner, &ctx);
    wait(|| {
        app.receive(&ctx);
        !app.operations.ready_options.is_empty()
    });
    click_label(&ctx, &mut app, &text("ActionAutoStash"));
    assert_eq!(
        app.operations.options.as_ref().unwrap().1.worktree,
        snapshot.worktree
    );
    click_label(&ctx, &mut app, &text("CancelOperation"));
    assert!(!Options::load(&app.settings, &snapshot, Kind::Pull).auto_stash);
    assert!(!snapshot.git_directory.join("FETCH_HEAD").exists());
    wait(|| {
        app.receive(&ctx);
        !app.operations.ready_options.is_empty()
    });
    assert!(command(&git, &remote, &["for-each-ref"]).is_empty());
    click_label(&ctx, &mut app, &text("ActionAllTags"));
    click_label(&ctx, &mut app, &text("Push"));
    wait(|| {
        app.receive(&ctx);
        !app.scheduler.has_accepted_work()
    });
    assert!(Options::load(&app.settings, &snapshot, Kind::Push).all_tags);
    assert_eq!(
        command(&git, &remote, &["rev-parse", "main"]),
        snapshot.head.clone().unwrap()
    );
    assert_eq!(
        command(&git, &remote, &["rev-parse", "refs/tags/from-options"]),
        snapshot.head.unwrap()
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_fetch_options_removal_failure_and_multiple_owners_are_scoped() {
    let (_a, git_a, a) = fixture();
    let (_b, git_b, b) = fixture();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    let settings = Settings::default();
    let mut ops = controller();
    ops.defer(
        RequestKind::Options(Kind::Fetch),
        &a.worktree,
        &settings,
        &scheduler,
        &ctx,
    );
    let removed = ops.pending[0].request;
    assert!(scheduler.remove_waiting(removed));
    // Resolve before consuming the removal event: activation must still fail.
    ops.resolve_initialization(&a.worktree, Ok(&a), &git_a, &scheduler, &ctx);
    ops.poll(&ctx);
    assert!(ops.ready_options.is_empty());
    ops.defer(
        RequestKind::Options(Kind::Fetch),
        &a.worktree,
        &settings,
        &scheduler,
        &ctx,
    );
    ops.defer(
        RequestKind::Options(Kind::Fetch),
        &b.worktree,
        &settings,
        &scheduler,
        &ctx,
    );
    ops.resolve_initialization(&a.worktree, Err("fixture failed"), &git_a, &scheduler, &ctx);
    ops.resolve_initialization(&b.worktree, Ok(&b), &git_b, &scheduler, &ctx);
    wait(|| {
        ops.poll(&ctx);
        ops.ready_options.len() == 1
    });
    assert_eq!(ops.runs[0].status, text("QueuedRequestCancelled"));
    assert_eq!(ops.runs[1].status, text("ActionFailedShort"));
    assert_eq!(ops.runs[1].output, "fixture failed");
    assert_eq!(ops.ready_options[0].snapshot.worktree, b.worktree);
    // A configured remote can legally be named "options"; its action must
    // remain distinct from the options editor's scheduler key.
    let before = ops.runs.len();
    ops.fetch_remote("options", &b, git_b.clone(), &scheduler, &ctx);
    assert_eq!(ops.runs.len(), before + 1);
    assert!(scheduler.remove_waiting(ops.runs.last().unwrap().request));
    ops.poll(&ctx);

    // Independent completions queue their dialogs rather than overwriting one another.
    ops.defer(
        RequestKind::Options(Kind::Fetch),
        &a.worktree,
        &settings,
        &scheduler,
        &ctx,
    );
    ops.resolve_initialization(&a.worktree, Ok(&a), &git_a, &scheduler, &ctx);
    wait(|| {
        ops.poll(&ctx);
        ops.ready_options.len() == 2
    });
    assert_eq!(ops.ready_options[0].snapshot.worktree, b.worktree);
    assert_eq!(ops.ready_options[1].snapshot.worktree, a.worktree);
    ops.ready_options.clear(); // Equivalent to both dialogs dismissing their ownership.
    wait(|| {
        ops.poll(&ctx);
        !scheduler.has_accepted_work()
    });
    assert!(!a.git_directory.join("FETCH_HEAD").exists());
    assert!(!b.git_directory.join("FETCH_HEAD").exists());
    assert!(ops.runs.iter().all(|r| r.done));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn fetch_all_open_repositories_fetches_every_tab_three_at_a_time_and_sums_up_failures() {
    // Every remote serves its fetch only once `release` exists, so the started fetches stay
    // running until the cap has been seen.
    let gate_dir = tempfile::tempdir().unwrap();
    let release = gate_dir.path().join("release");
    let gate = gate_dir.path().join("gate.sh");
    let unix = |path: &std::path::Path| path.to_string_lossy().replace('\\', "/");
    fs::write(&gate, format!("#!/bin/sh\nwhile [ ! -f '{}' ]; do sleep 0.05; done\nexec git-upload-pack \"$@\"\n", unix(&release))).unwrap();
    let gated = |git: &Git, path: &std::path::Path, remote: &str| {
        command(git, path, &["config", &format!("remote.{remote}.uploadpack"), &format!("sh '{}'", unix(&gate))]);
    };
    // `spared` saved Fetch from all remotes; `broken` points at no repository; `loose` has
    // no remote; `idle` and `bare` are tabs never loaded in this session.
    let (_spared_dir, git, spared) = super::tests::fixture_from("operations-spare", |git, path| {
        let spare = path.join("spare.git");
        command(git, path, &["init", "--bare", spare.to_str().unwrap()]);
        command(git, path, &["remote", "add", "spare", spare.to_str().unwrap()]);
        for remote in ["origin", "spare"] {
            command(git, path, &["push", remote, "HEAD:refs/heads/review"]);
            command(git, path, &["update-ref", "-d", &format!("refs/remotes/{remote}/review")]);
        }
    });
    let (_plain_dirs, plain): (Vec<_>, Vec<_>) = (0..2).map(|_| { let (dir, _, s) = fixture(); (dir, s) }).unzip();
    let (_broken_dir, _, broken) = fixture();
    let (_idle_dir, _, idle) = fixture();
    let (_loose_dir, _, loose) = fixture();
    for remote in ["origin", "spare"] {
        gated(&git, &spared.worktree, remote);
    }
    for snapshot in plain.iter().chain([&idle]) {
        gated(&git, &snapshot.worktree, "origin");
    }
    let missing = broken.worktree.join("missing.git");
    command(&git, &broken.worktree, &["remote", "set-url", "origin", missing.to_str().unwrap()]);
    command(&git, &loose.worktree, &["remote", "remove", "origin"]);

    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    let mut all = Options::load(&app.settings, &spared, Kind::Fetch);
    all.all_remotes = true;
    all.save(&mut app.settings, &spared);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    // The first three in tab order are gated; `broken` waits behind them.
    for snapshot in [&spared, &plain[0], &plain[1], &broken] {
        app.open(snapshot.worktree.clone(), &ctx);
        crate::history_view::tests::wait(&mut app, &ctx);
    }
    for snapshot in [&idle, &loose] {
        app.ensure_tab(snapshot.worktree.clone());
    }
    let unloaded = |app: &crate::Workspace, path: &Path| app.tabs.iter().any(|tab| tab.matches_path(path) && tab.history.is_none());
    assert!(unloaded(&app, &idle.worktree) && unloaded(&app, &loose.worktree));

    choose(&ctx, &mut app, &strings::format("NetworkMenu", &[&text("Fetch")]), &text("FetchAllOpen"));
    // All six are accepted at once; three fetches start, the others wait their turn.
    let fetching = |app: &crate::Workspace| {
        app.scheduler.active_records().iter().filter(|r| r.running && r.lane == Lane::Fetch).count()
    };
    assert_eq!(app.operations.runs.len(), 6);
    wait(|| {
        app.receive(&ctx);
        fetching(&app) == 3 && app.operations.runs.iter().filter(|run| run.done).count() == 1
    });
    for _ in 0..10 {
        app.receive(&ctx);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(fetching(&app), 3);
    }
    // `loose` loaded meanwhile and was skipped without a fetch.
    let entry = |app: &crate::Workspace, path: &Path| {
        app.operations.runs.iter().find(|run| crate::Workspace::same_path(&run.path, path)).map(|run| (run.status.clone(), run.done))
    };
    assert_eq!(entry(&app, &loose.worktree), Some((text("FetchAllSkipped"), true)));
    fs::write(&release, "").unwrap();
    wait(|| {
        app.receive(&ctx);
        assert!(fetching(&app) <= 3);
        !app.scheduler.has_accepted_work() && app.operations.runs.iter().all(|run| run.done)
    });
    app.receive(&ctx);

    // Each fetched with its own saved options, the unloaded tab too; one failure stopped nothing.
    for snapshot in plain.iter().chain([&idle, &spared]) {
        assert_eq!(entry(&app, &snapshot.worktree).unwrap().0, text("ActionCompletedShort"), "{:?}", snapshot.worktree);
        assert!(snapshot.git_directory.join("FETCH_HEAD").exists());
    }
    assert_eq!(
        command(&git, &spared.worktree, &["for-each-ref", "--format=%(refname)", "refs/remotes"]),
        "refs/remotes/origin/review\nrefs/remotes/spare/review"
    );
    assert_eq!(entry(&app, &broken.worktree).unwrap().0, text("ActionFailedShort"));
    // One summary instead of a window per repository.
    let summary = strings::plural("FetchAllFailed", 1, &["1"]);
    assert_eq!(app.operations.failures(), [text("FetchAllOpen")]);
    let last = app.operations.runs.last().unwrap();
    assert_eq!(last.status, summary);
    assert!(last.output.contains(&*broken.worktree.to_string_lossy()), "{}", last.output);
    assert!(app.operations.fetch_all.is_none());
}
