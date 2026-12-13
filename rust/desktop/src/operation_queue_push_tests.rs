//! Queued and initializing pushes: coalescing, lost results, owners, removal and native changes.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interrupted_initialization_finishes_queued_push_after_tab_closure_and_allows_reopen() {
    let (_temp, git, snapshot) = fixture();
    let ctx = egui::Context::default();
    let (started, fail) = crate::history_cache::tests::hold_failed_read(snapshot.worktree.clone());
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    app.open(snapshot.worktree.clone(), &ctx);
    started.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let owner = app.tabs[0].id;
    app.operations.defer_network(Kind::Push, &snapshot.worktree, &app.settings, &app.scheduler, &ctx);
    let request = app.operations.pending[0].request;
    app.close_tab(owner, &ctx);
    assert!(app.tabs.is_empty() && app.scheduler.has_accepted_work());
    fail.send(()).unwrap();
    wait(|| {
        app.receive(&ctx);
        !app.scheduler.has_accepted_work() && app.operations.runs[0].done
    });
    let record = app.scheduler.records().into_iter().find(|record| record.id == request).unwrap();
    assert_eq!(record.outcome, Some(Outcome::Failed));
    assert_eq!(app.operations.runs[0].output, text("RustHistoryWorkerFailed"));
    let retained = app.retained_tabs.iter().find(|tab| tab.id == owner).unwrap();
    assert!(!retained.loading && retained.history.is_none());
    assert!(command(&git, &snapshot.worktree.join("remote.git"), &["for-each-ref", "refs/heads"]).is_empty());

    app.open(snapshot.worktree.clone(), &ctx);
    wait(|| {
        app.receive(&ctx);
        !app.tabs[0].loading
    });
    assert_eq!(app.tabs[0].id, owner);
    assert!(app.tabs[0].history.is_some());
    assert!(command(&git, &snapshot.worktree.join("remote.git"), &["for-each-ref", "refs/heads"]).is_empty());
}

/// A first read that fails ends the request waiting on it, so nothing asks to read the
/// repository again: the failure stays shown until something changes.
#[test]
fn a_failed_first_read_ends_its_waiting_request_and_reads_no_more() {
    let (_temp, git, snapshot) = fixture();
    let ctx = egui::Context::default();
    let (started, fail) = crate::history_cache::tests::hold_failed_read(snapshot.worktree.clone());
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    app.open(snapshot.worktree.clone(), &ctx);
    started.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    app.operations.defer_network(Kind::Push, &snapshot.worktree, &app.settings, &app.scheduler, &ctx);
    let request = app.operations.pending[0].request;
    let reads = app.read_workers.started();
    fail.send(()).unwrap();
    wait(|| {
        app.receive(&ctx);
        !app.tabs[0].loading
    });
    for _ in 0..20 {
        app.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    eprintln!("reads after the failure: {}", app.read_workers.started() - reads);
    assert_eq!(app.read_workers.started(), reads, "the waiting request read the repository again");
    assert!(app.tabs[0].history.is_none() && app.tabs[0].error.is_some());
    assert!(app.operations.pending.is_empty() && !app.scheduler.has_accepted_work());
    let record = app.scheduler.records().into_iter().find(|record| record.id == request).unwrap();
    assert_eq!(record.outcome, Some(Outcome::Failed));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn lost_worker_result_finishes_its_activity_and_requests_a_fresh_read() {
    let (_temp, git, snapshot) = fixture();
    let ctx = egui::Context::default();
    let scheduler = Scheduler::default();
    let mut ops = controller();
    let common = shovel_core::case::path_key(&snapshot.common_directory);
    let (request, _) = ops
        .reserve_run(
            RequestKind::Network(Kind::Push),
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            "fixture failing worker".into(),
            &scheduler,
            &ctx,
        )
        .unwrap();
    assert!(scheduler.activate(request, || panic!("fixture worker unwind")));
    let mut refreshed = Vec::new();
    wait(|| {
        refreshed.extend(ops.poll(&ctx));
        ops.runs[0].done && !scheduler.has_accepted_work()
    });
    assert_eq!(refreshed.as_slice(), std::slice::from_ref(&snapshot.worktree));
    assert_eq!(ops.failure_path(), Some(snapshot.worktree.as_path()));
    assert_eq!(ops.runs[0].status, text("ActionWorkerFailed"));
    assert_eq!(
        command(&git, &snapshot.worktree, &["rev-parse", "HEAD"]),
        snapshot.head.as_deref().unwrap()
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_waiting_push_refuses_another_push_from_any_path_until_it_ends() {
    let (_temp, git, snapshot) = fixture();
    let ctx = egui::Context::default();
    let scheduler = Scheduler::default();
    let mut ops = controller();
    let mut settings = Settings::default();
    let mut first = Options::load(&settings, &snapshot, Kind::Push);
    first.explicit = true;
    first.branch = "review/alpha".into();
    first.save(&mut settings, &snapshot);
    let mut second = first.clone();
    second.branch = "review/beta".into();
    let (hold, _) = scheduler.reserve(
        "hold".into(),
        shovel_core::case::path_key(&snapshot.common_directory),
        "hold".into(),
        Lane::Exclusive,
        |_| {},
    );
    ops.defer_network(Kind::Push, &snapshot.worktree, &settings, &scheduler, &ctx);
    let pending = ops.pending[0].request;
    // The same Push, or one with another target, is refused while the first waits.
    assert!(ops.submit(first.clone(), &snapshot, git.clone(), &scheduler, &ctx).is_none());
    assert!(ops.submit(second.clone(), &snapshot, git.clone(), &scheduler, &ctx).is_none());
    ops.resolve_initialization(&snapshot.worktree, Ok(&snapshot), &git, &scheduler, &ctx);
    assert!(ops.submit(first, &snapshot, git.clone(), &scheduler, &ctx).is_none());
    assert_eq!(ops.runs.len(), 1);
    assert!(scheduler.remove_waiting(hold));
    let done = |ops: &mut Controller| {
        wait(|| {
            ops.poll(&ctx);
            ops.runs.iter().all(|r| r.done) && !scheduler.has_accepted_work()
        });
    };
    done(&mut ops);
    let outcome = |id| scheduler.records().iter().find(|r| r.id == id).unwrap().outcome;
    assert_eq!(outcome(pending), Some(Outcome::Succeeded));
    // Once it ended, the other target runs.
    let distinct = ops.submit(second, &snapshot, git.clone(), &scheduler, &ctx).expect("Push is idle again");
    done(&mut ops);
    assert_eq!(outcome(distinct), Some(Outcome::Succeeded));
    for branch in ["review/alpha", "review/beta"] {
        assert_eq!(
            command(
                &git,
                &snapshot.worktree.join("remote.git"),
                &["rev-parse", branch]
            ),
            snapshot.head.as_deref().unwrap()
        );
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn pending_push_bound_by_local_changes_rejects_a_different_history_owner() {
    let (_temp, git, first) = fixture();
    let (_other_temp, _, other) = fixture();
    let ctx = egui::Context::default();
    let scheduler = Scheduler::default();
    let mut ops = controller();
    ops.defer_network(
        Kind::Push,
        &first.worktree,
        &Settings::default(),
        &scheduler,
        &ctx,
    );
    ops.bind_initialization(&first.worktree, &first, &scheduler);
    ops.resolve_initialization(&first.worktree, Ok(&other), &git, &scheduler, &ctx);
    wait(|| {
        ops.poll(&ctx);
        ops.runs[0].done && !scheduler.has_accepted_work()
    });
    assert_eq!(scheduler.records()[0].outcome, Some(Outcome::Failed));
    assert_eq!(ops.runs[0].output, text("ActionChanged"));
    for snapshot in [first, other] {
        assert!(
            command(
                &git,
                &snapshot.worktree.join("remote.git"),
                &["for-each-ref", "refs/heads"]
            )
            .is_empty()
        );
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_toolbar_push_coalesces_and_finishes_after_all_tabs_close() {
    let (_temp, git, snapshot) = fixture();
    command(&git, &snapshot.worktree, &["tag", "remembered-tag"]);
    let before_index = command(&git, &snapshot.worktree, &["ls-files", "--stage", "-z"]);
    let before_config = fs::read(snapshot.git_directory.join("config")).unwrap();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let mut saved = Options::load(&app.settings, &snapshot, Kind::Push);
    saved.all_tags = true;
    saved.save(&mut app.settings, &snapshot);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.open(snapshot.worktree.clone(), &ctx);
    let owner = app.tabs[0].id;
    let output = frame(&ctx, &mut app, vec![]);
    let push = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Push"))
        .map(|(_, node)| (node.is_disabled(), node.bounds()));
    output.drop_without_applying_deltas();
    let (disabled, bounds) = push.expect("Push in the toolbar");
    assert!(
        !disabled,
        "initialization must not disable the requested action"
    );
    let bounds = bounds.unwrap();
    let pos = egui::pos2(
        (bounds.x0 + bounds.x1) as f32 / 2.,
        (bounds.y0 + bounds.y1) as f32 / 2.,
    );
    for _ in 0..2 {
        for events in [
            vec![egui::Event::PointerMoved(pos)],
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        ] {
            frame(&ctx, &mut app, events).drop_without_applying_deltas();
        }
    }
    assert!(
        app.tabs[0].loading,
        "initialization result has not yet been published"
    );
    assert_eq!(app.operations.pending.len(), 1);
    assert_eq!(app.operations.runs.len(), 1);
    assert!(app.scheduler.has_accepted_work());
    assert!(app.scheduler.records().iter().all(|r| !r.running));
    app.close_tab(owner, &ctx);
    app.close(&ctx);
    assert!(!app.exit_ready && !app.closing);
    assert!(app.tabs.is_empty());
    wait(|| {
        app.receive(&ctx);
        app.operations.runs[0].done && !app.scheduler.has_accepted_work()
    });
    assert_eq!(
        app.operations.runs[0].status,
        text("ActionCompletedShort"),
        "{}",
        app.operations.runs[0].output
    );
    assert!(app.operations.pending.is_empty());
    assert_eq!(app.retained_tabs[0].id, owner);
    assert!(app.retained_tabs[0].history.is_some());
    let remote = snapshot.worktree.join("remote.git");
    assert_eq!(
        command(&git, &remote, &["rev-parse", "main"]),
        snapshot.head.clone().unwrap()
    );
    assert_eq!(
        command(&git, &remote, &["rev-parse", "refs/tags/remembered-tag"]),
        snapshot.head.unwrap()
    );
    assert_eq!(
        command(&git, &snapshot.worktree, &["ls-files", "--stage", "-z"]),
        before_index
    );
    assert_eq!(
        fs::read(snapshot.git_directory.join("config")).unwrap(),
        before_config
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_removal_and_failure_are_scoped_and_never_start_native_git() {
    let (_a, git_a, a) = fixture();
    let (_b, git_b, b) = fixture();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    let settings = Settings::default();
    let mut ops = controller();
    ops.defer_network(Kind::Push, &a.worktree, &settings, &scheduler, &ctx);
    assert!(scheduler.remove_waiting(ops.pending[0].request));
    ops.poll(&ctx);
    assert!(ops.pending.is_empty());
    assert_eq!(ops.runs[0].status, text("QueuedRequestCancelled"));
    ops.defer_network(Kind::Push, &a.worktree, &settings, &scheduler, &ctx);
    // A Pull waits out the Push (its button is greyed); New branch queues behind it.
    ops.defer_network(Kind::Pull, &a.worktree, &settings, &scheduler, &ctx);
    assert_eq!(ops.runs.len(), 2);
    ops.defer_new_branch(&a.worktree, &settings, &scheduler, &ctx);
    ops.defer_network(Kind::Push, &b.worktree, &settings, &scheduler, &ctx);
    ops.resolve_initialization(
        &a.worktree,
        Err("fixture initialization failed"),
        &git_a,
        &scheduler,
        &ctx,
    );
    ops.poll(&ctx);
    assert_eq!(ops.runs[1].status, text("ActionFailedShort"));
    assert!(ops.runs[1].output.contains("fixture initialization failed"));
    assert_eq!(ops.runs[2].status, text("ActionStoppedShort"));
    assert_eq!(ops.pending.len(), 1);
    assert!(scheduler.has_accepted_work());
    assert_eq!(
        command(
            &git_a,
            &a.worktree.join("remote.git"),
            &["for-each-ref", "--format=%(refname)", "refs/heads"]
        ),
        ""
    );
    ops.resolve_initialization(&b.worktree, Ok(&b), &git_b, &scheduler, &ctx);
    wait(|| {
        ops.poll(&ctx);
        ops.runs[3].done && !scheduler.has_accepted_work()
    });
    assert_eq!(
        ops.runs[3].status,
        text("ActionCompletedShort"),
        "{}",
        ops.runs[3].output
    );
    assert_eq!(
        command(
            &git_b,
            &b.worktree.join("remote.git"),
            &["rev-parse", "main"]
        ),
        b.head.unwrap()
    );
}

fn queue_after_native_change(change_branch: bool) {
    let (_temp, git, snapshot) = fixture();
    let ctx = egui::Context::default();
    let scheduler = Scheduler::default();
    let mut ops = controller();
    let (release, held) = mpsc::channel();
    let (entered, started) = mpsc::channel();
    let native_git = git.clone();
    let root = snapshot.worktree.clone();
    scheduler.submit(
        snapshot.identity.fingerprint.clone(),
        shovel_core::case::path_key(&snapshot.common_directory),
        "fixture accepted local work".into(),
        Lane::WorkingCopy,
        move || {
            entered.send(()).unwrap();
            held.recv_timeout(Duration::from_secs(10)).unwrap();
            if change_branch {
                command(&native_git, &root, &["checkout", "-b", "replacement"]);
            } else {
                fs::write(root.join("file"), b"next accepted commit\n").unwrap();
                command(&native_git, &root, &["add", "--", "file"]);
                command(
                    &native_git,
                    &root,
                    &["commit", "-m", "accepted before queued push"],
                );
            }
            Outcome::Succeeded
        },
        |_| panic!("accepted command removed"),
    );
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    ops.submit(
        Options::load(&Settings::default(), &snapshot, Kind::Push),
        &snapshot,
        git.clone(),
        &scheduler,
        &ctx,
    );
    assert_eq!(
        scheduler
            .records()
            .iter()
            .filter(|r| !r.running && r.outcome.is_none())
            .count(),
        1
    );
    release.send(()).unwrap();
    wait(|| {
        ops.poll(&ctx);
        ops.runs[0].done && !scheduler.has_accepted_work()
    });
    let remote = snapshot.worktree.join("remote.git");
    if change_branch {
        assert_eq!(ops.runs[0].status, text("ActionFailedShort"));
        assert!(ops.runs[0].output.contains(&text("ActionChanged")));
        assert_eq!(
            command(
                &git,
                &remote,
                &["for-each-ref", "--format=%(refname)", "refs/heads"]
            ),
            ""
        );
    } else {
        assert_eq!(
            ops.runs[0].status,
            text("ActionCompletedShort"),
            "{}",
            ops.runs[0].output
        );
        let current = command(&git, &snapshot.worktree, &["rev-parse", "HEAD"]);
        assert_ne!(Some(&current), snapshot.head.as_ref());
        assert_eq!(command(&git, &remote, &["rev-parse", "main"]), current);
        assert_eq!(
            command(&git, &snapshot.worktree, &["show", "HEAD:file"]),
            "next accepted commit"
        );
        assert_eq!(
            command(&git, &snapshot.worktree, &["diff", "--", "file"]),
            ""
        );
        assert_eq!(
            command(
                &git,
                &snapshot.worktree,
                &["diff", "--cached", "--", "file"]
            ),
            ""
        );
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn queued_push_uses_the_tip_after_an_accepted_commit() {
    queue_after_native_change(false);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn queued_push_rejects_changed_branch_instead_of_retargeting() {
    queue_after_native_change(true);
}
