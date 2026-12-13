use super::*;
use crate::workspace_interaction_tests::{expand_sidebar, frame, sidebar_click};

fn submodule_fixture(
    ctx: &egui::Context,
) -> (
    crate::history_view::tests::Fixture,
    Workspace,
    PathBuf,
    String,
) {
    use crate::history_view::tests::{from_template, run_git};
    use std::fs;
    let f = crate::history_view::tests::Fixture::new();
    let source = f._temp.path().join("child-source");
    // The child's own history starts as one commit of `file`; it holds no paths, so
    // it is copied, while `submodule add` below records this test's actual paths.
    from_template("submodule-child", &source, |source| {
        run_git(&f.git, source, &["init", "--initial-branch=main"], &[]);
        fs::write(source.join("file"), "one\n").unwrap();
        run_git(&f.git, source, &["add", "file"], &[]);
        run_git(&f.git, source, &["commit", "-m", "one"], &[]);
    });
    let source_arg = source.to_str().unwrap();
    f.command(
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--",
            source_arg,
            "modules/child",
        ],
        &[],
    );
    f.command(&["commit", "-am", "child"], &[]);
    fs::write(source.join("file"), "two\n").unwrap();
    f.command(&["-C", source_arg, "commit", "-am", "two"], &[]);
    let tip = f.command(&["-C", source_arg, "rev-parse", "HEAD"], &[]);
    let mut app = f.app(ctx);
    app.operations.set_authentication_helper(
        crate::test_askpass(),
    );
    settle_submodule(&mut app, ctx);
    expand_sidebar(&mut app);
    let child = f.root.join("modules/child");
    (f, app, child, tip)
}
fn settle_submodule(app: &mut Workspace, ctx: &egui::Context) {
    use std::time::{Duration, Instant};
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        app.receive(ctx);
        if !app.scheduler.has_accepted_work()
            && app
                .tabs
                .iter()
                .chain(app.retained_tabs.iter())
                .all(|t| !t.loading && !t.sidebar.pending() && !app.operations.has_pending(&t.path))
        {
            break;
        }
        assert!(Instant::now() < end, "submodule work did not settle");
        thread::sleep(Duration::from_millis(5));
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_submodule_open_update_and_sync_use_actual_child_and_reconcile_both_tabs() {
    use std::{
        fs,
        time::{Duration, Instant},
    };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let (f, mut app, child, tip) = submodule_fixture(&ctx);
    let parent_head = f.command(&["rev-parse", "HEAD"], &[]);
    f.command(
        &["submodule", "deinit", "--force", "--", "modules/child"],
        &[],
    );
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Primary,
    );
    let end = Instant::now() + Duration::from_secs(60);
    while !app.errors.is_open() {
        app.receive(&ctx);
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        app.errors.current(),
        Some(strings::text("SidebarSubmoduleUnavailable").as_str())
    );
    crate::workspace_interaction_tests::dismiss_error(&ctx, &mut app);
    assert_eq!(app.tabs.len(), 1);
    let config = fs::read(f.root.join(".git/config")).unwrap();
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Secondary,
    );
    assert_eq!(fs::read(f.root.join(".git/config")).unwrap(), config);
    assert!(
        !app.scheduler.has_accepted_work(),
        "opening a menu cannot submit Git"
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleSubmoduleUpdate"),
        egui::PointerButton::Primary,
    );
    settle_submodule(&mut app, &ctx);
    assert!(child.join(".git").exists());
    assert!(
        app.scheduler
            .records()
            .iter()
            .any(|r| r.outcome == Some(shovel_core::scheduler::Outcome::Succeeded))
    );
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Secondary,
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("SidebarOpenSubmodule"),
        egui::PointerButton::Primary,
    );
    let end = Instant::now() + Duration::from_secs(60);
    while app.tabs.len() != 2 || app.tabs[app.selected].history.is_none() {
        app.receive(&ctx);
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(Workspace::same_path(&app.tabs[app.selected].path, &child));
    assert_eq!(app.tabs[app.selected].name(), "history :: child");
    let direct_ctx = egui::Context::default();
    let mut direct = crate::workspace_interaction_tests::workspace();
    direct.tabs.clear();
    direct.git = Some(Arc::new(f.git.clone()));
    direct.open(child.clone(), &direct_ctx);
    settle_submodule(&mut direct, &direct_ctx);
    assert_eq!(direct.tabs[0].name(), "history :: child");
    // The history read's own rev-parse found both answers; the sidebar started no Git for them.
    let superproject = |app: &Workspace, index: usize| {
        app.tabs[index].history.as_ref().unwrap().snapshot.superproject.clone()
    };
    let parent = superproject(&direct, 0).flatten().unwrap();
    assert!(Workspace::same_path(&parent, &f.root), "{parent:?}");
    assert_eq!(superproject(&app, 0), Some(None));
    let child_owner = app.tabs[app.selected].id;
    app.select_tab(0, &ctx);
    f.command(
        &[
            "update-index",
            "--cacheinfo",
            &format!("160000,{tip},modules/child"),
        ],
        &[],
    );
    app.refresh(&ctx);
    settle_submodule(&mut app, &ctx);
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Secondary,
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleSubmoduleUpdate"),
        egui::PointerButton::Primary,
    );
    settle_submodule(&mut app, &ctx);
    assert_eq!(
        f.command(&["-C", child.to_str().unwrap(), "rev-parse", "HEAD"], &[]),
        tip
    );
    assert_eq!(f.command(&["rev-parse", "HEAD"], &[]), parent_head);
    let child_index = app.tabs.iter().position(|t| t.id == child_owner).unwrap();
    assert!(app.tabs[child_index].view.stale);
    app.select_tab(child_index, &ctx);
    settle_submodule(&mut app, &ctx);
    assert_eq!(
        app.tabs[child_index]
            .history
            .as_ref()
            .unwrap()
            .snapshot
            .head
            .as_deref(),
        Some(tip.as_str())
    );
    app.select_tab(0, &ctx);
    f.command(
        &[
            "config",
            "--file",
            ".gitmodules",
            "submodule.modules/child.url",
            "../new-child",
        ],
        &[],
    );
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Secondary,
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleSubmoduleSync"),
        egui::PointerButton::Primary,
    );
    settle_submodule(&mut app, &ctx);
    assert!(
        f.command(
            &["-C", child.to_str().unwrap(), "remote", "get-url", "origin"],
            &[]
        )
        .replace('\\', "/")
        .ends_with("/new-child")
    );
    assert!(app.tabs[child_index].view.stale);
    assert_eq!(app.selected, 0);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_submodule_accepted_update_survives_all_tabs_closing_and_retains_failure() {
    use std::{
        fs,
        time::{Duration, Instant},
    };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let (f, mut app, child, tip) = submodule_fixture(&ctx);
    f.command(
        &[
            "update-index",
            "--cacheinfo",
            &format!("160000,{tip},modules/child"),
        ],
        &[],
    );
    app.refresh(&ctx);
    settle_submodule(&mut app, &ctx);
    let identity = shovel_core::identity::read(&child).unwrap();
    fs::write(identity.git.join("hooks/post-checkout"),
        "#!/bin/sh\ntouch hook-started\nwhile test ! -f hook-release; do sleep .05; done\ntouch hook-finished\n").unwrap();
    struct Release(PathBuf);
    impl Drop for Release {
        fn drop(&mut self) {
            let _ = fs::write(&self.0, "");
        }
    }
    let release = Release(child.join("hook-release"));
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Secondary,
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleSubmoduleUpdate"),
        egui::PointerButton::Primary,
    );
    let end = Instant::now() + Duration::from_secs(60);
    while !child.join("hook-started").exists() {
        app.receive(&ctx);
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    let owner = app.tabs[0].id;
    app.close_tab(owner, &ctx);
    assert!(app.tabs.is_empty() && app.scheduler.has_accepted_work());
    app.close(&ctx);
    assert!(
        !app.exit_ready && !app.closing,
        "accepted work must block exit"
    );
    drop(release);
    settle_submodule(&mut app, &ctx);
    assert!(child.join("hook-finished").exists());
    app.open(f.root.clone(), &ctx);
    settle_submodule(&mut app, &ctx);
    assert_eq!(
        f.command(&["-C", child.to_str().unwrap(), "rev-parse", "HEAD"], &[]),
        tip
    );
    // A later dirty-child failure is retained through the same menu workflow.
    let first = f.command(&["-C", child.to_str().unwrap(), "rev-parse", "HEAD~"], &[]);
    f.command(
        &[
            "update-index",
            "--cacheinfo",
            &format!("160000,{first},modules/child"),
        ],
        &[],
    );
    fs::write(child.join("file"), "local child\n").unwrap();
    app.refresh(&ctx);
    settle_submodule(&mut app, &ctx);
    sidebar_click(
        &ctx,
        &mut app,
        "modules/child",
        egui::PointerButton::Secondary,
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("ActionTitleSubmoduleUpdate"),
        egui::PointerButton::Primary,
    );
    settle_submodule(&mut app, &ctx);
    assert_eq!(
        app.scheduler.records().last().unwrap().outcome,
        Some(shovel_core::scheduler::Outcome::Failed)
    );
    assert_eq!(
        fs::read_to_string(child.join("file")).unwrap(),
        "local child\n"
    );
    // Activity shows the selected command's output directly in its right pane.
    app.receive(&ctx);
    app.activity_open = true;
    app.activity_all = true;
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    let output = frame(&ctx, &mut app, vec![]);
    let visible = |needle: &str| {
        output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains(needle))
        })
    };
    let title = visible(&strings::text("ActivityTitle"));
    let failure = visible("overwritten") && visible("file");
    output.drop_without_applying_deltas();
    assert!(title);
    assert!(failure, "Activity did not expose the native dirty-file failure");
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_submodule_add_form_deinit_refusal_and_remove_review_stage_actual_targets() {
    use crate::workspace_interaction_tests::{released, sidebar_point};
    use std::{
        fs,
        time::{Duration, Instant},
    };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let (f, mut app, child, _) = submodule_fixture(&ctx);
    let head = f.command(&["rev-parse", "HEAD"], &[]);
    let source = f._temp.path().join("child-source");
    let primary = egui::PointerButton::Primary;
    // The text one frame painted, read after the frame is released.
    let painted = |app: &mut Workspace| -> Vec<String> {
        released(frame(&ctx, app, vec![]))
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    };
    // Frames until a review's worker read paints a line `matches` accepts.
    let shown = |app: &mut Workspace, matches: &dyn Fn(&str) -> bool| -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            app.receive(&ctx);
            let lines = painted(app);
            if lines.iter().any(|line| matches(line)) {
                // The window fits its new body over the next frames.
                for _ in 0..3 {
                    frame(&ctx, app, vec![]).drop_without_applying_deltas();
                }
                return painted(app);
            }
            assert!(Instant::now() < end, "review did not load: {lines:?}");
            thread::sleep(Duration::from_millis(5));
        }
    };

    // Add, from the section header: the form starts on its URL field.
    let header = format!("{}  1", strings::text("Submodules"));
    sidebar_click(&ctx, &mut app, &header, egui::PointerButton::Secondary);
    sidebar_click(&ctx, &mut app, &strings::text("SubmoduleAddMenu"), primary);
    assert!(!app.scheduler.has_accepted_work(), "opening the form runs no Git");
    let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    for events in [
        vec![egui::Event::Text(source.to_string_lossy().into_owned())],
        vec![key(egui::Key::Tab)],
        vec![egui::Event::Text("libs/other".into())],
    ] {
        frame(&ctx, &mut app, events).drop_without_applying_deltas();
    }
    sidebar_click(&ctx, &mut app, &strings::text("SubmoduleAddConfirm"), primary);
    settle_submodule(&mut app, &ctx);
    assert_eq!(
        f.command(&["diff", "--cached", "--name-status"], &[]),
        "M\t.gitmodules\nA\tlibs/other"
    );
    assert!(f.root.join("libs/other/file").is_file());
    assert_eq!(f.command(&["rev-parse", "HEAD"], &[]), head, "nothing is committed");

    // Deinit reviews the child first and refuses its local change.
    fs::write(child.join("file"), "local child\n").unwrap();
    sidebar_click(&ctx, &mut app, "modules/child", egui::PointerButton::Secondary);
    sidebar_click(&ctx, &mut app, &strings::text("SubmoduleDeinitMenu"), primary);
    let refusal = strings::text("SubmoduleDeinitDirtyReview");
    shown(&mut app, &|label| label == refusal);
    let confirm = sidebar_point(&ctx, &mut app, &strings::text("SubmoduleDeinitConfirm")).unwrap();
    assert!(confirm.1, "a dirty child cannot be deinitialized");
    sidebar_click(&ctx, &mut app, &strings::text("ActionCancel"), primary);
    assert!(app.repository_dialog.is_none() && !app.scheduler.has_accepted_work());
    assert_eq!(fs::read_to_string(child.join("file")).unwrap(), "local child\n");

    // Remove names the folder, the .gitmodules entry and .git/modules/<name>.
    sidebar_click(&ctx, &mut app, "modules/child", egui::PointerButton::Secondary);
    sidebar_click(&ctx, &mut app, &strings::text("SubmoduleRemoveMenu"), primary);
    let repository = strings::text("SubmoduleRemoveModules");
    let repository = repository.split("{0}").next().unwrap().to_owned();
    let lines = shown(&mut app, &|label| {
        label.starts_with(&repository) && label.replace('\\', "/").contains("/.git/modules/modules/child,")
    });
    for line in [
        strings::format("SubmoduleRemoveEntry", &["modules/child"]),
        strings::plural("SubmoduleRemoveChanges", 1, &["1"]),
        strings::text("SubmoduleRemoveStaged"),
    ] {
        assert!(lines.contains(&line), "{line} in {lines:?}");
    }
    sidebar_click(&ctx, &mut app, &strings::text("SubmoduleRemoveConfirm"), primary);
    settle_submodule(&mut app, &ctx);
    assert_eq!(
        f.command(&["diff", "--cached", "--name-status"], &[]),
        "M\t.gitmodules\nA\tlibs/other\nD\tmodules/child"
    );
    assert!(!child.exists() && !f.root.join(".git/modules/modules/child").exists());
    assert_eq!(f.command(&["rev-parse", "HEAD"], &[]), head);
}
