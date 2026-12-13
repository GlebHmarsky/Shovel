//! Shared helpers for headless workspace tests: a three-tab workspace, frames,
//! accessibility lookups, sidebar clicks and disposable repository fixtures.
//! The tests live in the `workspace_*_tests` modules, one per feature.
use super::*;
use eframe::App;

pub(super) fn workspace() -> Workspace {
    let (sender, receiver) = mpsc::channel();
    let tabs = ["Alpha", "Bravo", "Charlie"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| Tab {
            qualified_name: None,
            id: i as u64 + 1,
            path: PathBuf::from(name),
            local_changes: false,
            history: None,
            owner_snapshot: None,
            divergence: Default::default(),
            remotes: Default::default(),
            sidebar: Default::default(),
            rows: None,
            selected: None,
            view: Default::default(),
            loading: false,
            refresh_again: false,
            locating: None,
            scroll_selected: false,
            error: None,
            comparison: None,
        })
        .collect();
    // Workspace tests drive the separate Pull and Push buttons; Sync has its own tests.
    let mut settings = Settings::default();
    settings.set(
        shovel_core::settings::NETWORK_BUTTONS,
        serde_json::json!(shovel_core::settings::SEPARATE_BUTTONS),
    );
    Workspace {
        settings,
        store: None,
        git: None,
        git_selection: Default::default(),
        repository_picker: None,
        tabs,
        retained_tabs: vec![],
        restore_window_layout: false,
        main_geometry: Default::default(),
        startup_layout: None,
        selected: 1,
        next_id: 4,
        sender,
        receiver,
        notice: None,
        errors: Default::default(),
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
        parked_rebase_editors: vec![],
        remotes: Default::default(),
        initialization: Default::default(),
        stash_views: vec![],
        reflog_views: vec![],
        history_menu: None,
        reference_menu: None,
        deferred_history: Default::default(),
        tab_markers: Default::default(),
    }
}
pub(super) fn frame(
    ctx: &egui::Context,
    app: &mut Workspace,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900., 620.),
            )),
            events,
            ..Default::default()
        },
        |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
    );
    // Headless frames apply no textures. Without pending deltas, a frame still alive
    // when an assertion fails unwinds instead of panicking again and aborting the run.
    output.textures_delta.clear();
    output
}
/// Closes the failed command's dialog with Escape, as the user does before going on: like any
/// dialog it greys and blocks the workspace behind it.
pub(super) fn dismiss_failure(ctx: &egui::Context, app: &mut Workspace) {
    assert!(app.operations.failure_path().is_some(), "a failure dialog is waiting");
    frame(ctx, app, vec![]).drop_without_applying_deltas();
    for pressed in [true, false] {
        let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(ctx, app, vec![escape]).drop_without_applying_deltas();
    }
    assert!(app.operations.failure_path().is_none(), "Escape closes the failure dialog");
}
/// Answers the error dialog with Enter on its OK, as the user does before going on: like any
/// dialog it blocks the workspace behind it.
pub(super) fn dismiss_error(ctx: &egui::Context, app: &mut Workspace) {
    assert!(app.errors.is_open(), "an error dialog is waiting");
    for _ in 0..2 {
        frame(ctx, app, vec![]).drop_without_applying_deltas();
    }
    for pressed in [true, false] {
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(ctx, app, vec![enter]).drop_without_applying_deltas();
    }
    assert!(!app.errors.is_open(), "Enter answers the error dialog");
}
/// The accessibility tree of one frame, taken out and the frame released before the
/// caller reads nodes or asserts on them.
pub(super) fn accessibility(
    ctx: &egui::Context,
    app: &mut Workspace,
    events: Vec<egui::Event>,
) -> egui::accesskit::TreeUpdate {
    let mut output = frame(ctx, app, events);
    let tree = output.platform_output.accesskit_update.take();
    output.drop_without_applying_deltas();
    tree.expect("accessibility is enabled on the context")
}
/// One frame's paint and platform output, taken out and the frame released before
/// the caller reads accessibility nodes or asserts on what it painted.
pub(super) struct Released {
    pub(super) platform_output: egui::PlatformOutput,
    pub(super) shapes: Vec<egui::epaint::ClippedShape>,
}
pub(super) fn released(mut output: egui::FullOutput) -> Released {
    let released = Released {
        platform_output: std::mem::take(&mut output.platform_output),
        shapes: std::mem::take(&mut output.shapes),
    };
    output.drop_without_applying_deltas();
    released
}
pub(super) fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(super) struct RepositoryFixture {
    pub(super) _temp: tempfile::TempDir,
    pub(super) root: PathBuf,
    pub(super) git: Arc<Git>,
}

impl RepositoryFixture {
    /// `main` with one commit of `file` ("base\n").
    pub(super) fn new() -> Self {
        Self::from("workspace-base", |_, _| {})
    }
    /// [`Self::new`] with a bare clone beside it, `remote.git`, as `origin`.
    pub(super) fn with_remote() -> Self {
        Self::from("workspace-remote", |fixture, dir| {
            let remote = dir.join("remote.git");
            fixture.command(&["clone", "--bare", ".", remote.to_str().unwrap()]);
            fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()]);
        })
    }
    /// [`Self::new`] then `extend(fixture, directory)`, built once as template `name`.
    /// `directory` stands for `_temp`, the parent of `root`: put siblings there.
    pub(super) fn from(name: &str, extend: impl FnOnce(&Self, &std::path::Path)) -> Self {
        let temp = tempfile::tempdir().unwrap();
        crate::history_view::tests::from_template(name, temp.path(), |dir| {
            let fixture = Self::configured(tempfile::tempdir().unwrap(), dir.join("repo"));
            std::fs::create_dir(&fixture.root).unwrap();
            fixture.command(&["init", "-b", "main"]);
            std::fs::write(fixture.root.join("file"), b"base\n").unwrap();
            fixture.command(&["add", "file"]);
            fixture.command(&["-c", "commit.gpgsign=false", "commit", "-m", "base"]);
            extend(&fixture, dir);
        });
        let root = temp.path().join("repo");
        Self::configured(temp, root)
    }
    pub(super) fn configured(temp: tempfile::TempDir, root: PathBuf) -> Self {
        let mut git = crate::history_view::tests::discovered_git();
        for (key, value) in [
            ("GIT_CONFIG_GLOBAL", "NUL"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_AUTHOR_NAME", "Fixture"),
            ("GIT_COMMITTER_NAME", "Fixture"),
            ("GIT_AUTHOR_EMAIL", "fixture@example.invalid"),
            ("GIT_COMMITTER_EMAIL", "fixture@example.invalid"),
        ] {
            git.environment.insert(key.into(), Some(value.into()));
        }
        Self {
            _temp: temp,
            root,
            git: Arc::new(git),
        }
    }
    pub(super) fn command(&self, args: &[&str]) -> Vec<u8> {
        let result = shovel_core::process::run(
            &self.git.request(
                &self.root,
                args.iter().copied(),
                shovel_core::process::Lifetime::AcceptedCommand,
                1024 * 1024,
            ),
            &Cancellation::default(),
            None,
        )
        .unwrap();
        assert!(result.success(), "{result:?}");
        result.stdout
    }
    /// The output `extend` saved under `name` with [`record`] while building the template.
    pub(super) fn recorded(&self, name: &str) -> Vec<u8> {
        std::fs::read(self._temp.path().join(name)).unwrap()
    }
    pub(super) fn workspace(&self) -> Workspace {
        let mut app = workspace();
        app.tabs.clear();
        app.git = Some(self.git.clone());
        app.settings
            .set("AutoFetchEnabled", serde_json::json!(false));
        app
    }
}
/// Saves Git output in a template directory for [`RepositoryFixture::recorded`].
pub(super) fn record(directory: &std::path::Path, name: &str, output: &[u8]) {
    std::fs::write(directory.join(name), output).unwrap();
}
/// Opens the sidebar sections that start collapsed in every open tab, as clicking their
/// headers does, for tests that use their rows.
pub(super) fn expand_sidebar(app: &mut Workspace) {
    for tab in &app.tabs {
        for section in ["Remotes", "Tags", "Submodules", "Worktrees"] {
            app.settings.set_sidebar_section_open(&tab.path, section, true);
        }
    }
}
pub(super) fn until(app: &mut Workspace, ctx: &egui::Context, ready: impl Fn(&Workspace) -> bool) {
    let start = std::time::Instant::now();
    while !ready(app) {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "hang guard");
        app.receive(ctx);
        thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The first accessible label `matches` accepts, read from a frame released before
/// the caller can assert on it.
pub(super) fn visible_label(
    ctx: &egui::Context,
    app: &mut Workspace,
    matches: impl Fn(&egui::accesskit::Node, &str) -> bool,
) -> Option<String> {
    accessibility(ctx, app, vec![])
        .nodes
        .iter()
        .find_map(|(_, node)| node.label().filter(|label| matches(node, label)))
        .map(str::to_owned)
}
pub(super) fn sidebar_point(
    ctx: &egui::Context,
    app: &mut Workspace,
    label: &str,
) -> Option<(egui::Pos2, bool)> {
    accessibility(ctx, app, vec![])
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.label() == Some(label) && n.bounds().is_some() && n.role() != egui::Role::Window
        })
        // Toolbar and sidebar actions may share the same localized label.
        .max_by(|(_, a), (_, b)| a.bounds().unwrap().y0.total_cmp(&b.bounds().unwrap().y0))
        .map(|(_, n)| {
            let r = n.bounds().unwrap();
            (
                egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32),
                n.is_disabled(),
            )
        })
}
pub(super) fn sidebar_click(
    ctx: &egui::Context,
    app: &mut Workspace,
    label: &str,
    button: egui::PointerButton,
) {
    frame(ctx, app, vec![]).drop_without_applying_deltas();
    let (p, disabled) = sidebar_point(ctx, app, label).unwrap_or_else(|| panic!("Missing {label}"));
    assert!(!disabled, "Disabled {label}");
    frame(ctx, app, vec![egui::Event::PointerMoved(p)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        frame(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos: p,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
    }
}
