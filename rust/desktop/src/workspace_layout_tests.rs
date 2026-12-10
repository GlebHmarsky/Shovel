//! Workspace layout: the details splitter and the Commit layout setting.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, accessibility, button, frame, sidebar_click, sidebar_point, until, workspace};

#[test]
fn details_splitter_reserves_history_and_saves_drag_proportion() {
    let mut app = workspace();
    // The pane starts 180 high, so its grip is at a known place.
    app.settings.set("DetailsHeight", serde_json::json!(180.));
    let ctx = egui::Context::default();
    let send =
        |app: &mut Workspace, events| frame(&ctx, app, events).drop_without_applying_deltas();
    send(&mut app, vec![]);
    let grip = egui::pos2(550., 442.);
    let moved = grip + egui::vec2(0., 30.);
    for events in [
        vec![egui::Event::PointerMoved(grip)],
        vec![button(grip, true)],
        vec![egui::Event::PointerMoved(moved)],
        vec![button(moved, false)],
    ] {
        send(&mut app, events);
    }
    let size = app
        .settings
        .get("DetailsHeight")
        .and_then(|v| v.as_f64())
        .unwrap();
    assert!((145.0..155.0).contains(&size), "details height {size}");
    let ratio = app
        .settings
        .get("RustDetailsRatio")
        .and_then(|v| v.as_f64())
        .unwrap();
    assert!(ratio > 0.27 && ratio < 0.34);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_layout_setting_switches_sidebar_view_and_preserves_the_commit_editor() {
    let repo = RepositoryFixture::new();
    let other = RepositoryFixture::new();
    std::fs::write(repo.root.join("file"), b"updated\n").unwrap();
    repo.command(&["add", "file"]);
    let mut app = repo.workspace();
    let profile = repo._temp.path().join("profile");
    let mut store = SettingsStore::new(profile.clone());
    app.settings = store.load().unwrap();
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    app.store = Some(store);
    app.draft_store = Some(shovel_core::drafts::Store {
        directory: profile.join("CommitDrafts"),
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    app.open(repo.root.clone(), &ctx);
    until(&mut app, &ctx, |app| {
        app.tabs[0].history.is_some() && !app.saving && !app.preferences_dirty
    });

    let find = |app: &mut Workspace, test: &dyn Fn(&egui::accesskit::Node) -> bool| {
        accessibility(&ctx, app, vec![])
            .nodes
            .iter()
            .filter_map(|(_, node)| {
                (test(node) && !node.is_disabled())
                    .then(|| node.bounds())
                    .flatten()
            })
            .map(|r| egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32))
            .next()
    };
    let toolbar_commit = |node: &egui::accesskit::Node| {
        node.label() == Some("Commit") && node.bounds().is_some_and(|r| r.y0 < 100.)
    };
    let click_at = |app: &mut Workspace, pos| {
        frame(&ctx, app, vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            frame(&ctx, app, vec![button(pos, pressed)]).drop_without_applying_deltas();
        }
    };
    let save_layout = |app: &mut Workspace, key: &str| {
        until(app, &ctx, |app| !app.saving && !app.preferences_dirty);
        app.settings_dialog = Some(settings_ui::Dialog::new(&app.settings));
        for key in ["SettingsPageLocalChanges", key, "SettingsSave"] {
            sidebar_click(&ctx, app, &strings::text(key), egui::PointerButton::Primary);
        }
        until(app, &ctx, |app| {
            app.settings_dialog.is_none() && !app.saving
        });
    };
    assert!(find(&mut app, &toolbar_commit).is_some());
    assert!(sidebar_point(&ctx, &mut app, "Local Changes").is_none());
    save_layout(&mut app, "SettingsCommitSidebar");
    assert!(
        SettingsStore::new(profile.clone())
            .load()
            .unwrap()
            .commit_in_workspace()
    );
    assert!(find(&mut app, &toolbar_commit).is_none());

    let local_changes = |node: &egui::accesskit::Node| {
        node.label()
            .is_some_and(|label| label.starts_with("Local Changes"))
    };
    let right_side = egui::vec2(65., 0.);
    let point = find(&mut app, &local_changes).unwrap();
    click_at(&mut app, point + right_side);
    assert!(app.inline_editor().is_some());
    until(&mut app, &ctx, |app| {
        !app.editors[0].blocks_exit() && app.editors[0].context.is_some()
    });
    let filter = strings::text("CommitFilterName");
    let subject = find(&mut app, &|node| node.role() == egui::Role::TextInput && node.label() != Some(filter.as_str()))
        .expect("inline commit subject input");
    click_at(&mut app, subject);
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Text("Inline commit".into())],
    )
    .drop_without_applying_deltas();

    let history = find(&mut app, &|node| node.label() == Some("History")).unwrap();
    click_at(&mut app, history + right_side);
    assert!(app.inline_editor().is_none());
    assert!(sidebar_point(&ctx, &mut app, "Commit subject").is_none());
    let point = find(&mut app, &local_changes).unwrap();
    click_at(&mut app, point + right_side);
    app.open(other.root.clone(), &ctx);
    assert!(app.inline_editor().is_none());
    app.select_tab(0, &ctx);
    assert!(app.inline_editor().is_some());
    assert_eq!(app.editors.len(), 1);
    until(&mut app, &ctx, |app| !app.editors[0].blocks_exit());
    assert!(find(&mut app, &|node| node.value() == Some("Inline commit")).is_some());

    let start = std::time::Instant::now();
    let commit = loop {
        if let Some(point) = find(&mut app, &|node| node.label() == Some("Commit")) {
            break point;
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(60));
        app.receive(&ctx);
        thread::sleep(std::time::Duration::from_millis(5));
    };
    let snapshot = &app.editors[0].context.as_ref().unwrap().repository;
    let (release, waiting) = mpsc::channel::<()>();
    let (_, accepted) = app.scheduler.submit(
        snapshot.identity.fingerprint.clone(),
        shovel_core::case::path_key(&snapshot.common_directory),
        "fixture:hold-working-copy".into(),
        shovel_core::scheduler::Lane::WorkingCopy,
        move || {
            let _ = waiting.recv();
            shovel_core::scheduler::Outcome::Succeeded
        },
        |_| {},
    );
    assert!(accepted);
    click_at(&mut app, commit);
    assert!(app.editors[0].busy && app.inline_editor().is_some());
    app.receive(&ctx);
    assert_eq!(
        app.operations.progress(&repo.root, &app.scheduler).as_deref(),
        Some("Queued: Commit")
    );
    // The header names the queued run by its button word and marks it as waiting.
    let waiting = crate::strings::text("HeaderWaiting");
    assert!(find(&mut app, &|node| {
        node.label().or_else(|| node.value()).is_some_and(|text| text.contains(waiting.as_str()))
    }).is_some());
    for top in [true, false] {
        assert_eq!(
            find(&mut app, &|node| {
                node.role() == egui::Role::ProgressIndicator
                    && node
                        .bounds()
                        .is_some_and(|r| if top { r.y0 < 100. } else { r.y0 > 350. })
            })
            .is_some(),
            top,
            "progress belongs only in the top repository header"
        );
    }
    let full_path = repo.root.to_string_lossy();
    let spoken = path_text::PathText::new(&ctx, &full_path);
    let tab = find(&mut app, &|node| {
        node.role() == egui::Role::Tab && node.description() == Some(spoken.spoken())
    })
    .expect("the selected repository tab exposes its full path");
    assert!(
        tab.y <= 108.,
        "active toolbar pushed the tab strip to {tab:?}"
    );
    drop(release);
    until(&mut app, &ctx, |app| !app.editors[0].busy);
    assert!(app.inline_editor().is_some());
    assert_eq!(
        repo.command(&["log", "-1", "--format=%s"]),
        b"Inline commit\n"
    );
    until(&mut app, &ctx, |app| {
        app.editors[0].progress().is_none() && !app.tabs[0].loading && !app.tabs[0].refresh_again
    });
    // The header holds busy at least 0.5 s, then rolls back to idle; each frame is 1/60 s.
    let start = std::time::Instant::now();
    while find(&mut app, &|node| node.role() == egui::Role::ProgressIndicator).is_some() {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "hang guard");
        app.receive(&ctx);
    }

    save_layout(&mut app, "SettingsCommitWindow");
    assert!(
        !SettingsStore::new(profile)
            .load()
            .unwrap()
            .commit_in_workspace()
    );
    assert!(app.inline_editor().is_none());
    assert!(sidebar_point(&ctx, &mut app, "Local Changes").is_none());
    let point = find(&mut app, &toolbar_commit).expect("toolbar Commit after switching back");
    click_at(&mut app, point);
    assert!(app.editors[0].open && !app.editors[0].inline);
    assert_eq!(app.editors.len(), 1);
}
