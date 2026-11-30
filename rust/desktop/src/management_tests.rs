//! Tag and worktree management: the reviews' targets and keyboard contract, then
//! the sidebar menus against disposable repositories and a local bare remote.
use super::*;
use crate::{
    dialog_keyboard_tests::{assert_keyboard_path, focused, tap},
    workspace_interaction_tests::{RepositoryFixture, accessibility, frame, sidebar_click, until, workspace},
};
use eframe::egui::{Key, Modifiers, PointerButton};
use std::time::{Duration, Instant};

/// Accessible labels and values after a settling frame, which a new window spends sizing itself.
fn labels(ctx: &egui::Context, app: &mut Workspace) -> Vec<String> {
    frame(ctx, app, vec![]).drop_without_applying_deltas();
    accessibility(ctx, app, vec![])
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
        .collect()
}

fn snapshot(remotes: &[&str]) -> Snapshot {
    serde_json::from_value(serde_json::json!({
        "identity": {"root": "C:/repo", "git": "C:/repo/.git", "common": "C:/repo/.git", "fingerprint": "f"},
        "worktree": "C:/repo", "git_directory": "C:/repo/.git", "common_directory": "C:/repo/.git",
        "branch": "main", "head": "a".repeat(40), "upstream": null, "remotes": remotes,
        "operations": [], "shallow": false, "fingerprint": "f", "references": [],
    }))
    .unwrap()
}

#[test]
fn reviews_name_their_targets_start_on_cancel_and_cancel_runs_nothing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let (close, cancel) = (text("WindowClose"), text("ActionCancel"));
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let tag = Reference { name: "refs/tags/v1.0".into(), hash: hash.into(), upstream: None, date: 0 };
    let repository = snapshot(&["origin", "mirror"]);
    let review = Review::delete_tag(&repository, tag, None);
    app.repository_dialog = Some(repository_menu::Dialog::review(repository, review));
    let order = [close.clone(), text("TagDeleteAlsoRemote"), text("TagDeleteConfirm"), cancel.clone()];
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_keyboard_path(&mut render, &cancel, &order.each_ref().map(String::as_str));
    // Tab from Cancel wraps to the close button, then the remote choice.
    tap(&mut render, Key::Tab, Modifiers::NONE);
    tap(&mut render, Key::Tab, Modifiers::NONE);
    assert_eq!(focused(&mut render).unwrap().name, order[1]);
    tap(&mut render, Key::Space, Modifiers::NONE);
    drop(render);
    let shown = labels(&ctx, &mut app);
    for expected in [
        strings::format("TagDeleteConfirmation", &["v1.0", "01234567"]),
        strings::format("TagDeleteRemoteTarget", &["v1.0", "origin"]),
        strings::format("TagDeleteEverywhere", &["origin"]),
    ] {
        assert!(shown.contains(&expected), "missing {expected}: {shown:?}");
    }
    let mut render = |events| frame(&ctx, &mut app, events);
    tap(&mut render, Key::Escape, Modifiers::NONE);
    drop(render);
    assert!(app.repository_dialog.is_none(), "Escape cancels the review");

    let worktree = Worktree {
        path: "C:/work/linked".into(),
        head: Some(hash.into()),
        branch: Some("refs/heads/feature".into()),
        bare: false,
        locked: None,
        prunable: None,
        main: false,
    };
    let review = Review::RemoveWorktree { worktree, force: false, open_tab: true };
    app.repository_dialog = Some(repository_menu::Dialog::review(snapshot(&[]), review));
    let order = [close, text("WorktreeRemoveForce"), text("WorktreeRemoveConfirm"), cancel.clone()];
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_keyboard_path(&mut render, &cancel, &order.each_ref().map(String::as_str));
    tap(&mut render, Key::Tab, Modifiers::NONE);
    tap(&mut render, Key::Tab, Modifiers::NONE);
    tap(&mut render, Key::Space, Modifiers::NONE);
    drop(render);
    let shown = labels(&ctx, &mut app);
    for expected in [
        strings::format("WorktreeRemoveConfirmation", &["C:/work/linked"]),
        strings::format("WorktreeRemoveBranch", &["feature"]),
        text("WorktreeRemoveOpenTab"),
        text("WorktreeRemoveForceWarning"),
        text("WorktreeRemoveForceConfirm"),
    ] {
        assert!(shown.contains(&expected), "missing {expected}: {shown:?}");
    }
    let mut render = |events| frame(&ctx, &mut app, events);
    tap(&mut render, Key::Escape, Modifiers::NONE);
    drop(render);
    assert!(app.repository_dialog.is_none());
    assert!(!app.scheduler.has_accepted_work(), "cancelled reviews run no Git");
}

/// Clicks the menu entry `label` that lies furthest right: a submenu opens beside
/// its menu, right of sidebar rows with the same name.
fn menu_click(ctx: &egui::Context, app: &mut Workspace, label: &str) {
    frame(ctx, app, vec![]).drop_without_applying_deltas();
    let point = accessibility(ctx, app, vec![])
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some(label) && node.bounds().is_some())
        .max_by(|(_, a), (_, b)| a.bounds().unwrap().x0.total_cmp(&b.bounds().unwrap().x0))
        .map(|(_, node)| {
            let r = node.bounds().unwrap();
            egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32)
        })
        .unwrap_or_else(|| panic!("Missing {label}"));
    frame(ctx, app, vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        let event = egui::Event::PointerButton { pos: point, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        frame(ctx, app, vec![event]).drop_without_applying_deltas();
    }
}

/// Waits until accepted work, history and sidebar reads have all finished.
fn settle(app: &mut Workspace, ctx: &egui::Context) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        app.receive(ctx);
        if !app.scheduler.has_accepted_work()
            && app.tabs.iter().all(|tab| !tab.loading && !tab.sidebar.pending() && tab.sidebar.value.is_some())
        {
            break;
        }
        assert!(Instant::now() < end, "work did not settle");
        thread::sleep(Duration::from_millis(5));
    }
}

fn opened(f: &RepositoryFixture, ctx: &egui::Context) -> Workspace {
    let mut app = f.workspace();
    app.operations.set_authentication_helper(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/ShovelAskPass.exe"),
    );
    app.open(f.root.clone(), ctx);
    settle(&mut app, ctx);
    app
}

fn output(git: &shovel_core::git::Git, directory: &std::path::Path, args: &[&str]) -> String {
    crate::history_view::tests::run_git(git, directory, args, &[]).trim().to_owned()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_tags_push_one_tag_and_delete_locally_or_also_on_the_remote() {
    let f = RepositoryFixture::from("workspace-tags-mirror", |fixture, dir| {
        let mirror = dir.join("mirror.git");
        fixture.command(&["init", "--bare", mirror.to_str().unwrap()]);
        fixture.command(&["remote", "add", "mirror", mirror.to_str().unwrap()]);
        fixture.command(&["push", "mirror", "main"]);
        fixture.command(&["tag", "-a", "-m", "release", "release-1"]);
        fixture.command(&["tag", "local-only"]);
    });
    let mirror = f._temp.path().join("mirror.git");
    let remote_tags = |f: &RepositoryFixture| output(&f.git, &mirror, &["tag", "--list"]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = opened(&f, &ctx);

    sidebar_click(&ctx, &mut app, "release-1", PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("TagPushTo"));
    menu_click(&ctx, &mut app, "mirror");
    until(&mut app, &ctx, |_| remote_tags(&f) == "release-1");
    settle(&mut app, &ctx);
    assert!(
        app.operations.titles().contains(&strings::format(
            "ActivityLabelTarget",
            &[&text("TagPushActivity"), &strings::format("TagPushTarget", &["release-1", "mirror"])],
        )),
        "{:?}",
        app.operations.titles()
    );

    let commit = output(&f.git, &f.root, &["rev-parse", "release-1^{commit}"]);
    sidebar_click(&ctx, &mut app, "release-1", PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("TagDeleteMenu"));
    let shown = labels(&ctx, &mut app);
    assert!(
        shown.contains(&strings::format("TagDeleteConfirmation", &["release-1", &commit[..8]])),
        "the review names the tag and its commit: {shown:?}"
    );
    {
        let mut render = |events| frame(&ctx, &mut app, events);
        assert_eq!(focused(&mut render).unwrap().name, text("ActionCancel"));
    }
    sidebar_click(&ctx, &mut app, &text("TagDeleteAlsoRemote"), PointerButton::Primary);
    sidebar_click(&ctx, &mut app, &strings::format("TagDeleteEverywhere", &["mirror"]), PointerButton::Primary);
    until(&mut app, &ctx, |_| remote_tags(&f).is_empty());
    settle(&mut app, &ctx);
    assert_eq!(output(&f.git, &f.root, &["tag", "--list"]), "local-only");

    sidebar_click(&ctx, &mut app, "local-only", PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("TagDeleteMenu"));
    sidebar_click(&ctx, &mut app, &text("TagDeleteConfirm"), PointerButton::Primary);
    until(&mut app, &ctx, |_| output(&f.git, &f.root, &["tag", "--list"]).is_empty());
    settle(&mut app, &ctx);
    assert!(app.operations.failures().is_empty(), "{:?}", app.operations.failures());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_worktrees_show_states_open_as_tabs_remove_and_prune() {
    let f = RepositoryFixture::new();
    let dir = f._temp.path();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    f.command(&["worktree", "add", "-b", "feature", &path("linked")]);
    f.command(&["worktree", "add", "--detach", &path("detached"), "HEAD"]);
    f.command(&["worktree", "add", "-b", "portable", &path("usb")]);
    f.command(&["worktree", "lock", "--reason", "on a USB drive", &path("usb")]);
    f.command(&["worktree", "add", "-b", "old", &path("gone")]);
    std::fs::remove_dir_all(dir.join("gone")).unwrap();
    let head = output(&f.git, &f.root, &["rev-parse", "HEAD"]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = opened(&f, &ctx);

    let shown = labels(&ctx, &mut app);
    let state = |key: &str| text(key);
    for expected in [
        format!("repo  main · {}", state("WorktreeMain")),
        "linked  feature".to_owned(),
        format!("detached  {}", strings::format("WorktreeDetached", &[&head[..8]])),
        format!("usb  portable · {}", state("WorktreeLocked")),
        format!("gone  old · {}", state("WorktreePrunable")),
    ] {
        assert!(shown.contains(&expected), "missing {expected}: {shown:?}");
    }
    let listed = |app: &Workspace, name: &str| {
        app.tabs[0].sidebar.value.as_ref().unwrap().worktrees.iter().find(|w| w.name() == name).cloned()
    };
    let linked = listed(&app, "linked").unwrap();

    sidebar_click(&ctx, &mut app, "linked  feature", PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("WorktreeOpen"));
    settle(&mut app, &ctx);
    assert_eq!(app.tabs.len(), 2);
    assert!(app.tabs[app.selected].matches_path(&linked.path));
    app.select_tab(0, &ctx);
    settle(&mut app, &ctx);

    // Git refuses to remove a worktree with changes and its message is shown.
    std::fs::write(dir.join("linked/untracked.txt"), "keep me\n").unwrap();
    sidebar_click(&ctx, &mut app, "linked  feature", PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("WorktreeRemoveMenu"));
    let shown = labels(&ctx, &mut app);
    let display = linked.path.to_string_lossy().into_owned();
    for expected in [
        strings::format("WorktreeRemoveConfirmation", &[&display]),
        text("WorktreeRemoveOpenTab"),
        text("WorktreeRemoveRefusal"),
    ] {
        assert!(shown.contains(&expected), "missing {expected}: {shown:?}");
    }
    sidebar_click(&ctx, &mut app, &text("WorktreeRemoveConfirm"), PointerButton::Primary);
    until(&mut app, &ctx, |app| !app.operations.failures().is_empty());
    settle(&mut app, &ctx);
    assert!(dir.join("linked/untracked.txt").exists());
    assert_eq!(app.tabs.len(), 2, "a refused removal keeps the tab");
    let shown = labels(&ctx, &mut app);
    assert!(shown.iter().any(|label| label.contains("--force")), "Git's refusal is shown: {shown:?}");
    sidebar_click(&ctx, &mut app, &text("OperationAttentionDismiss"), PointerButton::Primary);

    sidebar_click(&ctx, &mut app, "linked  feature", PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("WorktreeRemoveMenu"));
    sidebar_click(&ctx, &mut app, &text("WorktreeRemoveForce"), PointerButton::Primary);
    sidebar_click(&ctx, &mut app, &text("WorktreeRemoveForceConfirm"), PointerButton::Primary);
    until(&mut app, &ctx, |app| app.tabs.len() == 1);
    settle(&mut app, &ctx);
    assert!(!dir.join("linked").exists());
    assert!(!app.retained_tabs.iter().any(|tab| tab.matches_path(&linked.path)));
    assert!(listed(&app, "linked").is_none());
    assert!(app.tabs[0].error.is_none());

    sidebar_click(&ctx, &mut app, &format!("gone  old · {}", state("WorktreePrunable")), PointerButton::Secondary);
    menu_click(&ctx, &mut app, &text("RepositoryPruneWorktrees"));
    let gone = listed(&app, "gone").unwrap().path.to_string_lossy().into_owned();
    assert!(labels(&ctx, &mut app).contains(&gone), "the review lists what is pruned");
    sidebar_click(&ctx, &mut app, &text("WorktreePruneConfirm"), PointerButton::Primary);
    until(&mut app, &ctx, |app| app.tabs[0].sidebar.value.as_ref().is_some_and(|v| v.worktrees.len() == 3));
    settle(&mut app, &ctx);
    let names: Vec<_> = app.tabs[0].sidebar.value.as_ref().unwrap().worktrees.iter().map(|w| w.name()).collect();
    assert_eq!(names, ["repo", "detached", "usb"]);
    assert!(app.operations.failures().is_empty(), "{:?}", app.operations.failures());
}
