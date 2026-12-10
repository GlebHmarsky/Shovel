//! History and repository menu actions: stash apply, pop and drop, undo last commit, cherry-pick,
//! and the branch submenus of a commit.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, accessibility, record, sidebar_click, sidebar_point, until, visible_label};

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_stash_menu_applies_pops_and_confirms_drop_for_the_clicked_stash() {
    use crate::history_view::tests::wait;
    // Two stashes of `file`: "older stash" under "newer stash".
    let fixture = RepositoryFixture::from("workspace-two-stashes", |fixture, dir| {
        let file = fixture.root.join("file");
        for name in ["older", "newer"] {
            std::fs::write(&file, format!("{name} stash\n")).unwrap();
            fixture.command(&["stash", "push", "-m", &format!("{name} stash")]);
            record(dir, name, &fixture.command(&["rev-parse", "refs/stash"]));
        }
    });
    let file = fixture.root.join("file");
    let output = |args: &[&str]| {
        String::from_utf8(fixture.command(args))
            .unwrap()
            .trim_end()
            .to_owned()
    };
    let recorded = |name| String::from_utf8(fixture.recorded(name)).unwrap().trim_end().to_owned();
    let (older, newer) = (recorded("older"), recorded("newer"));

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    wait(&mut app, &ctx);
    let open_menu = |app: &mut Workspace, hash: &str, selector: &str| {
        let row = visible_label(&ctx, app, |node, label| {
            node.role() == egui::Role::Button && label.contains(hash)
        })
        .unwrap();
        sidebar_click(&ctx, app, &row, egui::PointerButton::Secondary);
        let menu = app.history_menu.as_ref().unwrap();
        assert_eq!(menu.commit.hash, hash);
        assert_eq!(menu.stash.as_ref().unwrap().name, selector);
        for action in [
            "ActionTitleStashApply",
            "ActionTitleStashPop",
            "ActionTitleStashDrop",
        ] {
            assert!(
                sidebar_point(&ctx, app, &strings::text(action))
                    .is_some_and(|(_, disabled)| !disabled)
            );
        }
        assert!(sidebar_point(&ctx, app, &strings::text("HistoryCopySha")).is_none());
    };
    let finish = |app: &mut Workspace| {
        until(app, &ctx, |app| {
            !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
        });
        app.receive(&ctx);
        wait(app, &ctx);
    };

    open_menu(&mut app, &older, "stash@{1}");
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleStashApply"),
        egui::PointerButton::Primary,
    );
    finish(&mut app);
    assert_eq!(std::fs::read(&file).unwrap(), b"older stash\n");
    assert_eq!(
        output(&["stash", "list", "--format=%H"]),
        format!("{newer}\n{older}")
    );

    fixture.command(&["restore", "--", "file"]);
    open_menu(&mut app, &older, "stash@{1}");
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleStashPop"),
        egui::PointerButton::Primary,
    );
    finish(&mut app);
    assert_eq!(std::fs::read(&file).unwrap(), b"older stash\n");
    assert_eq!(output(&["stash", "list", "--format=%H"]), newer);

    open_menu(&mut app, &newer, "stash@{0}");
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleStashDrop"),
        egui::PointerButton::Primary,
    );
    assert!(app.branches.is_open());
    assert_eq!(output(&["stash", "list", "--format=%H"]), newer);
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("RustConfirmStashDrop"),
        egui::PointerButton::Primary,
    );
    finish(&mut app);
    assert!(output(&["stash", "list", "--format=%H"]).is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), b"older stash\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn undo_last_commit_requires_review_and_keeps_the_index_and_worktree() {
    // A second commit, then a staged and a different unstaged change to `file`.
    let fixture = RepositoryFixture::from("workspace-undo", |fixture, dir| {
        let file = fixture.root.join("file");
        record(dir, "base", &fixture.command(&["rev-parse", "HEAD"]));
        std::fs::write(&file, b"committed\n").unwrap();
        fixture.command(&["commit", "-am", "last commit"]);
        record(dir, "tip", &fixture.command(&["rev-parse", "HEAD"]));
        std::fs::write(&file, b"staged\n").unwrap();
        fixture.command(&["add", "file"]);
        std::fs::write(&file, b"worktree\n").unwrap();
    });
    let file = fixture.root.join("file");
    let (base, tip) = (fixture.recorded("base"), fixture.recorded("tip"));
    let index = std::fs::read(fixture.root.join(".git/index")).unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    let open = |app: &mut Workspace| {
        sidebar_click(
            &ctx,
            app,
            &strings::text("RepositoryMenu"),
            egui::PointerButton::Primary,
        );
        let tree = accessibility(&ctx, app, vec![]);
        let node_y = |label: &str| {
            tree.nodes
                .iter()
                .find_map(|(_, node)| {
                    node.label()
                        .filter(|name| name.starts_with(label))
                        .and_then(|_| node.bounds())
                        .map(|bounds| bounds.y0)
                })
        };
        let undo_below_refresh = node_y(&strings::text("HistoryUndoLastCommit"))
            .zip(node_y(&strings::text("RefreshRepository")))
            .is_some_and(|(undo, refresh)| undo > refresh);
        assert!(undo_below_refresh);
        sidebar_click(
            &ctx,
            app,
            &strings::text("HistoryUndoLastCommit"),
            egui::PointerButton::Primary,
        );
        assert!(app.branches.is_open());
        // The review opens once its read ends, or after a short wait.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while sidebar_point(&ctx, app, &strings::text("CancelOperation")).is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    open(&mut app);
    assert!(!app.scheduler.has_accepted_work());
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), tip);
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("CancelOperation"),
        egui::PointerButton::Primary,
    );
    assert!(!app.branches.is_open());
    open(&mut app);
    let submit = strings::text("HistoryUndoSubmit");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sidebar_point(&ctx, &mut app, &submit).is_some_and(|(_, disabled)| !disabled) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), tip);
    sidebar_click(&ctx, &mut app, &submit, egui::PointerButton::Primary);
    until(&mut app, &ctx, |app| {
        !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
    });
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), base);
    assert_eq!(
        std::fs::read(fixture.root.join(".git/index")).unwrap(),
        index
    );
    assert_eq!(std::fs::read(file).unwrap(), b"worktree\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_cherry_pick_opens_review_and_can_apply_without_committing() {
    // `source` adds `picked` on top of `main`, which is checked out.
    let fixture = RepositoryFixture::from("workspace-cherry-pick", |fixture, dir| {
        record(dir, "head", &fixture.command(&["rev-parse", "HEAD"]));
        fixture.command(&["switch", "-c", "source"]);
        std::fs::write(fixture.root.join("picked"), b"picked\n").unwrap();
        fixture.command(&["add", "picked"]);
        fixture.command(&["commit", "-m", "source change"]);
        record(dir, "source", &fixture.command(&["rev-parse", "HEAD"]));
        fixture.command(&["switch", "main"]);
    });
    let head = fixture.recorded("head");
    let source = String::from_utf8(fixture.recorded("source")).unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    let commit_row = visible_label(&ctx, &mut app, |node, label| node.role() == egui::Role::Button && label.contains(source.trim())).unwrap();
    sidebar_click(&ctx, &mut app, &commit_row, egui::PointerButton::Secondary);
    let cherry_pick = strings::text("HistoryCherryPick");
    sidebar_click(&ctx, &mut app, &cherry_pick, egui::PointerButton::Primary);
    assert!(app.branches.is_open());
    assert!(!app.scheduler.has_accepted_work());
    assert!(!fixture.root.join("picked").exists());
    // The review opens once its preview is read, or after a short wait.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while sidebar_point(&ctx, &mut app, &strings::text("CherryPickCommitChanges")).is_none() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("CherryPickCommitChanges"),
        egui::PointerButton::Primary,
    );
    assert!(
        sidebar_point(&ctx, &mut app, &strings::text("CherryPickAppendOrigin"))
            .is_some_and(|(_, disabled)| disabled)
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sidebar_point(&ctx, &mut app, &cherry_pick).is_some_and(|(_, disabled)| !disabled) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), head);
    assert!(!fixture.root.join("picked").exists());
    sidebar_click(&ctx, &mut app, &cherry_pick, egui::PointerButton::Primary);
    until(&mut app, &ctx, |app| {
        !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
    });
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), head);
    assert_eq!(fixture.command(&["show", ":picked"]), b"picked\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_menu_has_a_submenu_per_branch_and_checks_out_remote_branches() {
    use crate::history_view::tests::wait;
    // `main` and `origin/main` on `base`; `origin/topic` alone on a later commit.
    let fixture = RepositoryFixture::from("workspace-branch-submenus", |fixture, dir| {
        record(dir, "base", &fixture.command(&["rev-parse", "HEAD"]));
        fixture.command(&["remote", "add", "origin", "https://example.invalid/origin.git"]);
        fixture.command(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        fixture.command(&["branch", "--set-upstream-to=origin/main", "main"]);
        fixture.command(&["switch", "-c", "topic"]);
        fixture.command(&["-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", "topic change"]);
        record(dir, "topic", &fixture.command(&["rev-parse", "HEAD"]));
        fixture.command(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
        fixture.command(&["switch", "main"]);
        fixture.command(&["branch", "-D", "topic"]);
    });
    let recorded = |name| String::from_utf8(fixture.recorded(name)).unwrap().trim_end().to_owned();
    let (base, topic) = (recorded("base"), recorded("topic"));
    let head = || String::from_utf8(fixture.command(&["symbolic-ref", "--short", "HEAD"])).unwrap().trim_end().to_owned();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    wait(&mut app, &ctx);
    let open_menu = |app: &mut Workspace, hash: &str| {
        let row = visible_label(&ctx, app, |node, label| node.role() == egui::Role::Button && label.contains(hash)).unwrap();
        sidebar_click(&ctx, app, &row, egui::PointerButton::Secondary);
    };
    // Checking out runs through the reviewed Switch branch dialog.
    let switch = |app: &mut Workspace| {
        assert!(app.branches.is_open());
        let confirm = strings::text("ActionTitleSwitchBranch");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while sidebar_point(&ctx, app, &confirm).is_none_or(|(_, disabled)| disabled) {
            app.receive(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        sidebar_click(&ctx, app, &confirm, egui::PointerButton::Primary);
        until(app, &ctx, |app| !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root));
        app.receive(&ctx);
        wait(app, &ctx);
    };

    // Both branches on `base` read as both being there: main (current), then origin/main,
    // above the commit's own actions.
    open_menu(&mut app, &base);
    let current = strings::format("HistoryBranchCurrentLabel", &["main"]);
    let y = |app: &mut Workspace, label: &str| sidebar_point(&ctx, app, label).unwrap_or_else(|| panic!("Missing {label}")).0.y;
    let (local, remote, checkout) = (
        y(&mut app, &current),
        y(&mut app, "origin/main"),
        y(&mut app, &strings::text("HistoryMenuCheckoutCommit")),
    );
    assert!(local < remote && remote < checkout, "{local} {remote} {checkout}");
    sidebar_click(&ctx, &mut app, "origin/main", egui::PointerButton::Primary);
    assert!(sidebar_point(&ctx, &mut app, &strings::format("HistoryBranchSwitch", &["main"])).is_some_and(|(_, disabled)| disabled));
    sidebar_click(&ctx, &mut app, &current, egui::PointerButton::Primary);
    for key in ["RepositoryPull", "RepositoryPush", "Sync"] {
        assert!(sidebar_point(&ctx, &mut app, &strings::text(key)).is_some_and(|(_, disabled)| !disabled), "{key}");
    }

    // A remote branch with no local one creates it tracking the remote branch and switches to it.
    open_menu(&mut app, &topic);
    sidebar_click(&ctx, &mut app, "origin/topic", egui::PointerButton::Primary);
    sidebar_click(&ctx, &mut app, &strings::format("HistoryRemoteCheckout", &["topic"]), egui::PointerButton::Primary);
    switch(&mut app);
    assert_eq!(head(), "topic");
    assert_eq!(String::from_utf8(fixture.command(&["rev-parse", "--abbrev-ref", "topic@{upstream}"])).unwrap().trim_end(), "origin/topic");
    assert_eq!(String::from_utf8(fixture.command(&["rev-parse", "HEAD"])).unwrap().trim_end(), topic);

    // origin/main switches to main, the local branch tracking it.
    open_menu(&mut app, &base);
    sidebar_click(&ctx, &mut app, "origin/main", egui::PointerButton::Primary);
    sidebar_click(&ctx, &mut app, &strings::format("HistoryBranchSwitch", &["main"]), egui::PointerButton::Primary);
    switch(&mut app);
    assert_eq!(head(), "main");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_remote_branch_menu_deletes_the_branch_on_its_server_after_review() {
    use crate::history_view::tests::wait;
    // `origin` (bare `remote.git`) has `topic` on its own commit; only origin/topic shows it here.
    let fixture = RepositoryFixture::from("workspace-delete-remote-branch", |fixture, dir| {
        let remote = dir.join("remote.git");
        fixture.command(&["clone", "--bare", ".", remote.to_str().unwrap()]);
        fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()]);
        fixture.command(&["fetch", "origin"]);
        fixture.command(&["switch", "-c", "topic"]);
        fixture.command(&["-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", "topic change"]);
        record(dir, "topic", &fixture.command(&["rev-parse", "HEAD"]));
        fixture.command(&["push", "origin", "topic"]);
        fixture.command(&["switch", "main"]);
        fixture.command(&["branch", "-D", "topic"]);
    });
    let topic = String::from_utf8(fixture.recorded("topic")).unwrap().trim_end().to_owned();
    let remote = fixture._temp.path().join("remote.git");
    let on_server = || {
        let listed = fixture.command(&["--git-dir", remote.to_str().unwrap(), "branch", "--list", "topic"]);
        !listed.is_empty()
    };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.operations.set_authentication_helper(crate::test_askpass());
    app.open(fixture.root.clone(), &ctx);
    wait(&mut app, &ctx);
    let review = |app: &mut Workspace| {
        let row = visible_label(&ctx, app, |node, label| node.role() == egui::Role::Button && label.contains(&topic)).unwrap();
        sidebar_click(&ctx, app, &row, egui::PointerButton::Secondary);
        sidebar_click(&ctx, app, "origin/topic", egui::PointerButton::Primary);
        sidebar_click(&ctx, app, &strings::text("RemoteBranchDeleteMenu"), egui::PointerButton::Primary);
        assert!(app.remotes.is_open());
        // The review names the branch and the server it is deleted on.
        let question = strings::format("RemoteBranchDeleteConfirmation", &["topic", "origin"]);
        let texts: Vec<String> = accessibility(&ctx, app, vec![]).nodes.iter().filter_map(|(_, n)| n.value().map(str::to_owned)).collect();
        assert!(texts.contains(&question), "{texts:?}");
        let server = strings::format("RemoteBranchDeleteServer", &[&remote.to_string_lossy()]);
        assert!(texts.contains(&server), "{server} {texts:?}");
    };
    review(&mut app);
    sidebar_click(&ctx, &mut app, &strings::text("Cancel"), egui::PointerButton::Primary);
    assert!(!app.remotes.is_open());
    assert!(!app.scheduler.has_accepted_work());
    assert!(on_server());

    review(&mut app);
    sidebar_click(&ctx, &mut app, &strings::text("RemoteBranchDeleteConfirm"), egui::PointerButton::Primary);
    assert!(!app.remotes.is_open());
    let tracking = "refs/remotes/origin/topic";
    until(&mut app, &ctx, |app| {
        !app.scheduler.has_accepted_work()
            && app.tabs[0].history.as_ref().is_some_and(|h| !h.snapshot.references.iter().any(|r| r.name == tracking))
    });
    assert!(!on_server());
    assert!(fixture.command(&["for-each-ref", tracking]).is_empty());
}
