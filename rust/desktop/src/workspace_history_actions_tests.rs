//! History and repository menu actions: stash apply, pop and drop, undo last commit, cherry-pick.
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
    let commit_row = visible_label(&ctx, &mut app, |_, label| label.contains(source.trim())).unwrap();
    sidebar_click(&ctx, &mut app, &commit_row, egui::PointerButton::Secondary);
    let cherry_pick = strings::text("HistoryCherryPick");
    sidebar_click(&ctx, &mut app, &cherry_pick, egui::PointerButton::Primary);
    assert!(app.branches.is_open());
    assert!(!app.scheduler.has_accepted_work());
    assert!(!fixture.root.join("picked").exists());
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
