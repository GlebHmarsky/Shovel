use super::*;
use eframe::App;
#[test]
fn option_saves_coalesce_without_closing_or_losing_later_edits() {
    let temporary = tempfile::tempdir().unwrap();
    let mut store = SettingsStore::new(temporary.path().into());
    let settings = store.load().unwrap();
    let (sender, receiver) = mpsc::channel();
    let mut workspace = Workspace {
        settings,
        store: Some(store),
        git: None,
        git_selection: Default::default(),
        repository_picker: None,
        tabs: vec![],
        retained_tabs: vec![],
        restore_window_layout: false,
        main_geometry: Default::default(),
        startup_layout: None,
        selected: 0,
        next_id: 1,
        sender,
        receiver,
        notice: None,
        tool_error: None,
        initialized: true,
        saving: false,
        preferences_dirty: false,
        closing: false,
        pending_exit: false,
        discard_settings_on_exit: false,
        read_workers: Default::default(),
        exit_ready: false,
        confirm_exit_without_save: false,
        activity_open: false,
        activity_all: false,
        auto_fetch: Default::default(),
        lfs: Default::default(),
        settings_dialog: None,
        workspaces_dialog: None,
        window_title: String::new(),
        repository_settings: None,
        updater: Default::default(),
        external_tools_opened: false,
        tab_drag: None,
        scheduler: Default::default(),
        editors: vec![],
        file_windows: vec![],
        draft_store: None,
        operations: Default::default(),
        branches: Default::default(),
        repository_dialog: None,
        rebase_editor: None,
        remotes: Default::default(),
        initialization: Default::default(),
        stash_views: vec![],
        reflog_views: vec![],
        history_menu: None,
        reference_menu: None,
        deferred_history: Default::default(),
        tab_markers: Default::default(),
    };
    let ctx = egui::Context::default();
    workspace
        .settings
        .set("Fixture", serde_json::json!("first"));
    workspace.save_preferences(&ctx);
    workspace
        .settings
        .set("Fixture", serde_json::json!("later"));
    workspace.preferences_dirty = true;
    workspace.save_preferences(&ctx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while workspace.saving || workspace.preferences_dirty {
        assert!(std::time::Instant::now() < deadline);
        workspace.receive(&ctx);
        thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!workspace.exit_ready);
    assert!(!workspace.closing);
    assert!(workspace.notice.is_none());
    let reloaded = SettingsStore::new(temporary.path().into()).load().unwrap();
    assert_eq!(
        reloaded.get("Fixture").and_then(serde_json::Value::as_str),
        Some("later")
    );
}
#[test]
fn pointer_activation_opens_the_real_commit_view_without_waiting_for_history() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("repo");
    std::fs::create_dir_all(path.join(".git")).unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    // Isolated from the owner's Git configuration.
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some("NUL".into()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let (sender, receiver) = mpsc::channel();
    let mut workspace = Workspace {
        settings: Settings::default(),
        store: None,
        git: Some(Arc::new(git)),
        git_selection: Default::default(),
        repository_picker: None,
        tabs: vec![Tab {
            qualified_name: None,
            id: 1,
            path: path.clone(),
            local_changes: false,
            history: None,
            owner_snapshot: None,
            divergence: Default::default(),
            remotes: Default::default(),
            sidebar: Default::default(),
            rows: None,
            selected: None,
            view: Default::default(),
            loading: true,
            refresh_again: false,
            locating: None,
            scroll_selected: false,
            error: None,
            comparison: None,
        }],
        retained_tabs: vec![],
        restore_window_layout: false,
        main_geometry: Default::default(),
        startup_layout: None,
        selected: 0,
        next_id: 2,
        sender,
        receiver,
        notice: None,
        tool_error: None,
        initialized: true,
        saving: false,
        preferences_dirty: false,
        closing: false,
        pending_exit: false,
        discard_settings_on_exit: false,
        read_workers: Default::default(),
        exit_ready: false,
        confirm_exit_without_save: false,
        activity_open: false,
        activity_all: false,
        auto_fetch: Default::default(),
        lfs: Default::default(),
        settings_dialog: None,
        workspaces_dialog: None,
        window_title: String::new(),
        repository_settings: None,
        updater: Default::default(),
        external_tools_opened: false,
        tab_drag: None,
        scheduler: Default::default(),
        editors: vec![],
        file_windows: vec![],
        draft_store: Some(shovel_core::drafts::Store {
            directory: temporary.path().join("drafts"),
        }),
        operations: Default::default(),
        branches: Default::default(),
        repository_dialog: None,
        rebase_editor: None,
        remotes: Default::default(),
        initialization: Default::default(),
        stash_views: vec![],
        reflog_views: vec![],
        history_menu: None,
        reference_menu: None,
        deferred_history: Default::default(),
        tab_markers: Default::default(),
    };
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 800.));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| workspace.ui(ui, &mut frame));
    let update = output.platform_output.accesskit_update.take();
    output.drop_without_applying_deltas();
    let update = update.unwrap();
    let node = update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Commit"))
        .expect("Commit accessibility control");
    let bounds = node.1.bounds().unwrap();
    let position = egui::pos2(
        (bounds.x0 + bounds.x1) as f32 / 2.,
        (bounds.y0 + bounds.y1) as f32 / 2.,
    );
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(position)],
            ..Default::default()
        },
        |ui| workspace.ui(ui, &mut frame),
    )
    .drop_without_applying_deltas();
    for pressed in [true, false] {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| workspace.ui(ui, &mut frame))
            .drop_without_applying_deltas();
    }
    assert_eq!(workspace.editors.len(), 1);
    assert!(workspace.editors[0].open);
    assert_eq!(workspace.editors[0].path, path);
    assert!(
        workspace.tabs[0].loading,
        "Commit must not cancel history initialization"
    );
}

#[test]
fn tool_launch_errors_open_a_modal_with_a_way_to_tools_settings() {
    use crate::workspace_interaction_tests::{frame, workspace};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    let missing = strings::text("RustToolMissing");
    app.sender.send(Event::ToolFinished(Err(missing.clone()))).unwrap();
    app.receive(&ctx);
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    let output = frame(&ctx, &mut app, vec![]);
    let labels: Vec<String> = output.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
        .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned)).collect();
    output.drop_without_applying_deltas();
    assert!(app.notice.is_none(), "tool errors never become header text");
    for expected in [strings::text("ToolErrorTitle"), missing, strings::text("OK"), strings::text("ToolErrorOpenSettings")] {
        assert!(labels.contains(&expected), "{expected} missing from {labels:?}");
    }
    crate::history_view::tests::click_label(&mut app, &ctx, &strings::text("ToolErrorOpenSettings"));
    assert!(app.tool_error.is_none());
    assert!(app.settings_dialog.as_ref().is_some_and(|dialog| dialog.on_tools_page()));
}
