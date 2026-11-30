//! New branch and checkout requests queued while a repository initializes.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_new_branch_keeps_owner_and_submission_order_through_checkout_review() {
    let (_temp, git, snapshot) = fixture();
    let index = command(&git, &snapshot.worktree, &["ls-files", "--stage", "-z"]);
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.operations = controller();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    app.open(snapshot.worktree.clone(), &ctx);
    let owner = app.tabs[0].id;
    for _ in 0..2 {
        click_label(&ctx, &mut app, &text("BranchToolbar"));
    }
    assert_eq!(app.operations.pending.len(), 1);
    assert_eq!(app.operations.pending[0].action, RequestKind::NewBranch);
    // Submitted after the options request but before initialization resolves.
    app.operations.defer_network(
        Kind::Push,
        &snapshot.worktree,
        &app.settings,
        &app.scheduler,
        &ctx,
    );
    app.close_tab(owner, &ctx);
    wait(|| {
        app.receive(&ctx);
        !app.operations.ready_options.is_empty()
    });
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    assert!(app.branches.is_open());
    assert!(app.tabs.is_empty());
    assert_eq!(
        command(&git, &snapshot.worktree, &["branch", "--show-current"]),
        "main"
    );
    assert_eq!(
        command(
            &git,
            &snapshot.worktree,
            &["for-each-ref", "--format=%(refname)", "refs/heads"]
        ),
        "refs/heads/main"
    );
    enter_branch_name(&ctx, &mut app, "queued-branch");
    let (review_started, interrupt) =
        crate::history_cache::tests::hold_failed_read(snapshot.worktree.clone());
    click_label(&ctx, &mut app, &text("ActionTitleNewBranch"));
    wait(|| {
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        review_started.try_recv().is_ok()
    });
    interrupt.send(()).unwrap();
    wait(|| {
        let output = frame(&ctx, &mut app, vec![]);
        let retry = output
            .platform_output
            .accesskit_update
            .as_ref()
            .is_some_and(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == egui::Role::Button
                        && node.label() == Some(text("CheckoutRetry").as_str())
                        && !node.is_disabled()
                })
            });
        output.drop_without_applying_deltas();
        retry
    });
    let active = app.scheduler.active_records();
    let push = active
        .iter()
        .find(|record| record.key.starts_with("network:Push"))
        .expect("later Push remains queued");
    assert!(!push.running);
    click_label(&ctx, &mut app, &text("CheckoutRetry"));
    // Creating with checkout first opens real clean/dirty review.
    wait(|| {
        app.receive(&ctx);
        let output = frame(&ctx, &mut app, vec![]);
        let ready = output
            .platform_output
            .accesskit_update
            .as_ref()
            .is_some_and(|u| {
                u.nodes.iter().any(|(_, n)| {
                    n.role() == egui::Role::Button
                        && n.label() == Some(text("ActionTitleSwitchBranch").as_str())
                        && !n.is_disabled()
                })
            });
        output.drop_without_applying_deltas();
        ready
    });
    assert_eq!(
        command(&git, &snapshot.worktree, &["branch", "--show-current"]),
        "main"
    );
    click_label(&ctx, &mut app, &text("ActionTitleSwitchBranch"));
    assert!(!app.branches.is_open());
    wait(|| {
        app.receive(&ctx);
        !app.scheduler.has_accepted_work()
    });
    app.receive(&ctx);
    assert_eq!(
        command(&git, &snapshot.worktree, &["branch", "--show-current"]),
        "queued-branch"
    );
    assert_eq!(
        command(&git, &snapshot.worktree, &["rev-parse", "HEAD"]),
        snapshot.head.unwrap()
    );
    assert_eq!(
        command(&git, &snapshot.worktree, &["ls-files", "--stage", "-z"]),
        index
    );
    // Branch command inherited the dialog's earlier place. The later Push
    // sees branch drift and refuses; it must never have published main first.
    assert_eq!(app.operations.runs[1].status, text("ActionFailedShort"));
    assert!(
        app.operations.runs[1]
            .output
            .contains(&text("ActionChanged"))
    );
    assert_eq!(
        app.operations.runs[2].status,
        text("ActionCompletedShort"),
        "{}",
        app.operations.runs[2].output
    );
    assert_eq!(
        command(
            &git,
            &snapshot.worktree.join("remote.git"),
            &["for-each-ref", "--format=%(refname)", "refs/heads"]
        ),
        ""
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_branch_preparation_keeps_earlier_options_and_stops_later_work() {
    let (temp, git, snapshot) = fixture();
    let linked = temp.path().join("linked");
    command(
        &git,
        &snapshot.worktree,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
    );
    let linked = git.inspect(&linked, &Cancellation::default()).unwrap();
    assert_eq!(snapshot.common_directory, linked.common_directory);
    fs::write(
        snapshot.git_directory.join("MERGE_HEAD"),
        format!("{}\n", snapshot.head.as_deref().unwrap()),
    )
    .unwrap();
    let snapshot = git
        .inspect(&snapshot.worktree, &Cancellation::default())
        .unwrap();
    assert!(!snapshot.operations.is_empty());
    let mut ops = controller();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    let settings = Settings::default();
    let (hold, _) = scheduler.reserve(
        linked.identity.fingerprint,
        shovel_core::case::path_key(&linked.common_directory),
        "hold".into(),
        Lane::Exclusive,
        |_| {},
    );
    for action in [
        RequestKind::Options(Kind::Fetch),
        RequestKind::NewBranch,
        RequestKind::Options(Kind::Push),
    ] {
        ops.defer(action, &snapshot.worktree, &settings, &scheduler, &ctx);
    }
    ops.resolve_initialization(&snapshot.worktree, Ok(&snapshot), &git, &scheduler, &ctx);
    ops.poll(&ctx);
    assert!(ops.runs.iter().all(|run| !run.done));
    assert!(ops.ready_options.is_empty());
    assert!(scheduler.remove_waiting(hold));

    wait(|| {
        ops.poll(&ctx);
        !ops.ready_options.is_empty()
    });
    let first = ops.ready_options.pop_front().unwrap();
    assert_eq!(first.options.as_ref().unwrap().kind, Kind::Fetch);
    assert!(ops.runs.iter().all(|run| !run.done));
    drop(first);
    wait(|| {
        ops.poll(&ctx);
        ops.runs.iter().all(|run| run.done) && !scheduler.has_accepted_work()
    });
    assert!(ops.ready_options.is_empty());
    assert_eq!(ops.runs[0].status, text("RustOptionsClosed"));
    assert_eq!(ops.runs[1].status, text("ActionFailedShort"));
    assert_eq!(ops.runs[1].output, text("ActionSequence"));
    assert_eq!(ops.runs[2].status, text("ActionStoppedShort"));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initializing_new_branch_removal_sequence_failure_and_cancel_do_not_mutate() {
    let (_temp, git, snapshot) = fixture();
    let mut ops = controller();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    let settings = Settings::default();
    ops.defer_new_branch(&snapshot.worktree, &settings, &scheduler, &ctx);
    assert!(scheduler.remove_waiting(ops.pending[0].request));
    ops.resolve_initialization(&snapshot.worktree, Ok(&snapshot), &git, &scheduler, &ctx);
    ops.poll(&ctx);
    assert!(ops.ready_options.is_empty());
    ops.defer_new_branch(&snapshot.worktree, &settings, &scheduler, &ctx);
    let mut sequence = snapshot.clone();
    sequence.operations.push("merge".into());
    ops.resolve_initialization(&snapshot.worktree, Ok(&sequence), &git, &scheduler, &ctx);
    wait(|| {
        ops.poll(&ctx);
        ops.runs[1].done && !scheduler.has_accepted_work()
    });
    assert_eq!(ops.runs[1].status, text("ActionFailedShort"));
    assert_eq!(ops.runs[1].output, text("ActionSequence"));
    assert!(ops.ready_options.is_empty());

    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git.clone());
    app.operations = ops;
    app.scheduler = scheduler;
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    app.operations
        .defer_new_branch(&snapshot.worktree, &settings, &app.scheduler, &ctx);
    app.operations.resolve_initialization(
        &snapshot.worktree,
        Ok(&snapshot),
        &git,
        &app.scheduler,
        &ctx,
    );
    wait(|| {
        app.operations.poll(&ctx);
        !app.operations.ready_options.is_empty()
    });
    // A ready dialog must not disable an already open remote editor.
    app.remotes.add(&snapshot);
    click_label(&ctx, &mut app, &text("ActionCancel"));
    assert!(!app.remotes.is_open());
    // Branch now opens. An independent ready Fetch must not disable it either.
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    assert!(app.branches.is_open());
    let (_other_temp, other_git, other) = fixture();
    app.operations.defer(
        RequestKind::Options(Kind::Fetch),
        &other.worktree,
        &settings,
        &app.scheduler,
        &ctx,
    );
    app.operations.resolve_initialization(
        &other.worktree,
        Ok(&other),
        &other_git,
        &app.scheduler,
        &ctx,
    );
    wait(|| {
        app.operations.poll(&ctx);
        !app.operations.ready_options.is_empty()
    });
    click_label(&ctx, &mut app, &text("ActionCancel"));
    assert!(!app.branches.is_open());
    click_label(&ctx, &mut app, &text("CancelOperation"));
    wait(|| {
        app.operations.poll(&ctx);
        !app.scheduler.has_accepted_work()
    });
    assert!(!app.branches.is_open());
    assert_eq!(
        command(
            &git,
            &snapshot.worktree,
            &["for-each-ref", "--format=%(refname)", "refs/heads"]
        ),
        "refs/heads/main"
    );
}
