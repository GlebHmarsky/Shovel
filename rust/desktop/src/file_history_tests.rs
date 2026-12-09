use super::*;
use shovel_core::process::{self, Lifetime};
use std::{
    fs,
    time::{Duration, Instant},
};
struct Harness {
    temp: tempfile::TempDir,
    ctx: egui::Context,
    view: Inspector,
}
impl Harness {
    /// The accessibility tree of one 1400 x 1000 frame, read after the frame is released.
    fn tree(&mut self) -> egui::accesskit::TreeUpdate {
        let mut out = self.render(vec![], egui::vec2(1400., 1000.));
        let tree = out.platform_output.accesskit_update.take();
        out.drop_without_applying_deltas();
        tree.unwrap()
    }
    fn revision_menu(&mut self, subject: &str) -> Vec<String> {
        let bounds = self.tree().nodes.iter()
            .filter(|(_, n)| n.label() == Some(subject)).filter_map(|(_, n)| n.bounds())
            .max_by(|a,b| a.y0.total_cmp(&b.y0)).unwrap();
        let point = egui::pos2((bounds.x0 + bounds.x1) as f32 / 2., (bounds.y0 + bounds.y1) as f32 / 2.);
        for pressed in [true, false] {
            self.render(vec![egui::Event::PointerMoved(point), egui::Event::PointerButton { pos: point, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() }], egui::vec2(1400., 1000.)).drop_without_applying_deltas();
        }
        self.tree().nodes.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
    }
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config,"[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let cmd = |args: &[&str]| {
            let r = process::run(
                &git.request(
                    &root,
                    args.iter().copied(),
                    Lifetime::AcceptedCommand,
                    65536,
                ),
                &Cancellation::default(),
                None,
            )
            .unwrap();
            assert!(r.success(), "{r:?}");
        };
        cmd(&["init", "--initial-branch=main"]);
        fs::write(root.join("a-other.txt"), "other base\n").unwrap();
        fs::write(root.join("tracked.txt"), "original line\n").unwrap();
        cmd(&["add", "a-other.txt", "tracked.txt"]);
        cmd(&["commit", "-m", "root"]);
        fs::write(root.join("a-other.txt"), "unrelated commit content\n").unwrap();
        fs::write(root.join("tracked.txt"), "intended committed content\n").unwrap();
        cmd(&["commit", "-am", "change both files"]);
        fs::write(root.join("tracked.txt"), "uncommitted edit\n").unwrap();
        let context = Arc::new(git.working_copy(&root, &Cancellation::default()).unwrap());
        let entry = context
            .entries
            .iter()
            .find(|e| e.path == "tracked.txt")
            .unwrap()
            .clone();
        let view = Inspector::new(context, entry, Arc::new(git), false);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(true);
        Self { temp, ctx, view }
    }
    fn render(&mut self, events: Vec<egui::Event>, size: egui::Vec2) -> egui::FullOutput {
        let ctx = self.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |_| self.view.show(&ctx, std::ptr::null_mut(), true),
        );
        out.textures_delta.clear();
        out
    }
    fn until(&mut self, ready: impl Fn(&Inspector) -> bool) {
        let start = Instant::now();
        loop {
            self.render(vec![], egui::vec2(1400., 1000.))
                .drop_without_applying_deltas();
            if ready(&self.view) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "{}",
                self.view.status
            );
            thread::sleep(Duration::from_millis(15));
        }
    }
    fn click(&mut self, label: &str) {
        let tree = self.tree();
        let node = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::Role::Button && n.label() == Some(label))
            .unwrap_or_else(|| panic!("missing {label}"));
        let r = node.1.bounds().unwrap();
        let point = egui::pos2((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.);
        self.render(
            vec![egui::Event::PointerMoved(point)],
            egui::vec2(1400., 1000.),
        )
        .drop_without_applying_deltas();
        for pressed in [true, false] {
            self.render(
                vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
                egui::vec2(1400., 1000.),
            )
            .drop_without_applying_deltas();
        }
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn revision_menu_opens_independent_history_and_restores_only_the_reviewed_working_file() {
    let mut h = Harness::new();
    h.until(|v| v.end.is_some() && !v.busy && !v.comparison.is_loading());
    let labels = h.revision_menu("change both files");
    for key in ["HistoricalSeparate", "HistoricalReveal", "FileMenuOpen", "FileMenuExplorer", "HistoricalRestoreAt", "HistoricalSave", "HistoryCopySha", "HistoryCopyInfo"] {
        assert!(labels.contains(&text(key)), "missing {key}: {labels:?}");
    }
    h.click(&text("HistoricalSeparate"));
    h.until(|v| !v.comparison.actions.windows.is_empty());
    let child = &h.view.comparison.actions.windows[0];
    assert!(child.open && h.view.open && child.id != h.view.id);
    assert_eq!(child.context.repository.head, h.view.selected);
    h.view.comparison.actions.windows.clear();
    h.render(vec![], egui::vec2(1400., 1000.)).drop_without_applying_deltas();
    h.revision_menu("change both files");
    h.click(&text("HistoricalRestoreAt"));
    h.until(|v| v.comparison.actions.modal());
    let root = h.view.context.repository.worktree.clone();
    let index = fs::read(root.join(".git/index")).unwrap();
    // Restoring starts on its action; Escape keeps the working file.
    let order = ["WindowClose", "HistoricalRestoreButton", "ActionCancel"].map(text);
    let mut render = |e| h.render(e, egui::vec2(1400., 1000.));
    crate::dialog_keyboard_tests::assert_keyboard_path(&mut render, &order[1], &order.each_ref().map(String::as_str));
    crate::dialog_keyboard_tests::tap(&mut render, egui::Key::Escape, egui::Modifiers::NONE);
    drop(render);
    assert!(!h.view.comparison.actions.modal());
    assert_eq!(fs::read(root.join("tracked.txt")).unwrap(), b"uncommitted edit\n");
    h.revision_menu("change both files"); h.click(&text("HistoricalRestoreAt"));
    h.until(|v| v.comparison.actions.modal());
    h.click(&text("HistoricalRestoreButton"));
    h.until(|v| v.comparison.actions.busy == 0 && !v.comparison.actions.modal());
    assert_eq!(fs::read(root.join("tracked.txt")).unwrap(), b"intended committed content\n");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
}
#[test]
fn inspector_windows_restore_independent_sizes_and_keep_normal_bounds() {
    use crate::{
        SettingsStore,
        commit::Editor,
        window_geometry::{fixture_input, saved_layout},
        workspace_interaction_tests::workspace,
    };
    let h = Harness::new();
    let profile = h.temp.path().join("profile");
    let mut store = SettingsStore::new(profile.clone());
    let mut settings = store.load().unwrap();
    settings.set(
        "WindowLayouts",
        serde_json::json!([
            {"Key":"FileHistoryWindow","Width":1170,"Height":720,"Maximized":false,
             "Panes":[{"Key":"history.pane"}],"Imported":7},
            {"Key":"StashWindow","Width":990,"Height":670,"Maximized":false,"Panes":[]}
        ]),
    );
    store.save(&settings).unwrap();
    let mut app = workspace();
    app.tabs.clear();
    app.settings = store.load().unwrap();
    app.store = Some(store);
    let snapshot = h.view.context.repository.clone();
    let git = h.view.git.clone();
    let mut editor = Editor::new(
        snapshot.worktree.clone(),
        git.clone(),
        app.scheduler.clone(),
        shovel_core::drafts::Store {
            directory: profile.join("drafts"),
        },
    );
    editor.open = false;
    editor.inspector = Some(h.view);
    app.editors.push(editor);
    app.stash_views
        .push(crate::stashes::View::new(snapshot, git));
    app.sync_inspector_layouts(false);
    let ctx = egui::Context::default();
    ctx.set_zoom_factor(2.);
    let native = egui::vec2(1300., 820.);
    let stash_native = egui::vec2(1100., 700.);
    let observe = |layout: &mut crate::window_geometry::InspectorLayout, size, maximized, class| {
        ctx.run_ui(fixture_input(size, 1.5, maximized), |ui| {
            layout.observe(ui.ctx(), class)
        })
        .drop_without_applying_deltas();
    };
    let history = app.editors[0].inspector.as_mut().unwrap();
    observe(
        &mut history.layout,
        native / 2.,
        false,
        egui::ViewportClass::Immediate,
    );
    assert_eq!(
        history.layout.builder(&ctx).inner_size,
        Some(egui::vec2(585., 360.))
    );
    assert_eq!(
        app.stash_views[0].layout.builder(&ctx).inner_size,
        Some(egui::vec2(495., 335.))
    );
    observe(
        &mut history.layout,
        native / 2.,
        false,
        egui::ViewportClass::Immediate,
    );
    observe(
        &mut history.layout,
        egui::vec2(980., 580.),
        true,
        egui::ViewportClass::Immediate,
    );
    observe(
        &mut history.layout,
        egui::vec2(350., 220.),
        false,
        egui::ViewportClass::EmbeddedWindow,
    );
    assert_eq!(history.layout.builder(&ctx).inner_size, Some(native / 2.));
    assert_eq!(history.layout.builder(&ctx).maximized, Some(true));
    for _ in 0..2 {
        observe(
            &mut app.stash_views[0].layout,
            stash_native / 2.,
            false,
            egui::ViewportClass::Immediate,
        );
    }
    app.editors[0].inspector.as_mut().unwrap().close();
    app.receive(&ctx);
    assert_eq!(
        saved_layout(&app.settings, "FileHistoryWindow").unwrap()["Width"],
        1300.
    );
    assert_eq!(
        saved_layout(&app.settings, "StashWindow").unwrap()["Width"],
        990
    );
    let start = Instant::now();
    while app.saving {
        app.receive(&ctx);
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(5));
    }
    app.close(&ctx);
    while !app.exit_ready {
        app.receive(&ctx);
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(5));
    }
    let settings = SettingsStore::new(profile).load().unwrap();
    let history = saved_layout(&settings, "FileHistoryWindow").unwrap();
    assert_eq!(history["Height"], 820.);
    assert_eq!(history["Maximized"], true);
    assert_eq!(history["Panes"][0]["Key"], "history.pane");
    assert_eq!(history["Imported"], 7);
    let stash = saved_layout(&settings, "StashWindow").unwrap();
    assert_eq!(stash["Width"], 1100.);
    assert_eq!(stash["Height"], 700.);
    assert_eq!(stash["Maximized"], false);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn file_history_opens_after_layout_and_compares_the_requested_file_then_shows_committed_blame() {
    let mut h = Harness::new();
    assert!(!h.view.initialized && !h.view.busy && h.view.end.is_none());
    h.until(|v| v.end.is_some() && !v.busy && !v.comparison.is_loading());
    assert_eq!(h.view.rows.len(), 2);
    assert!(
        h.tree()
            .nodes
            .iter()
            .any(|(_, n)| n
                .value()
                .is_some_and(|s| s.contains("intended committed content")))
    );
    h.click(&text("FileBlameTab"));
    h.until(|v| !v.busy && !v.blame.is_empty());
    assert_eq!(h.view.blame[0].text, "intended committed content");
    assert!(!h.view.blame.iter().any(|l| l.text.contains("uncommitted")));
    h.render(vec![], egui::vec2(900., 620.))
        .drop_without_applying_deltas();
    h.click(&text("FileHistoryTab"));
    h.until(|v| !v.busy);
    assert_eq!(h.view.rows.len(), 2);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn file_history_failed_refresh_retains_rows_and_cancelled_or_closed_generations_cannot_replace_them()
 {
    let mut h = Harness::new();
    h.until(|v| v.end.is_some() && !v.busy && !v.comparison.is_loading());
    let hashes = h.view.rows.iter()
        .map(|e| e.commit.hash.clone())
        .collect::<Vec<_>>();
    let original = h.view.git.clone();
    let mut missing = (*original).clone();
    missing.executable = h.temp.path().join("missing-git.exe");
    h.view.git = Arc::new(missing);
    h.click(&text("RefreshRepository"));
    h.until(|v| !v.busy);
    assert_eq!(h.view.status, text("ActionReadFailed"));
    assert_eq!(
        h.view.rows.iter()
            .map(|e| e.commit.hash.clone())
            .collect::<Vec<_>>(),
        hashes
    );
    h.view.git = original;
    let obsolete = h.view.generation;
    h.view.cancel_reads();
    let late = || Event {
        generation: obsolete,
        mode: Mode::History,
        result: Ok(ResultData::Listed(End::Complete)),
    };
    h.view.sender.send(late()).unwrap();
    h.view.poll(&h.ctx);
    assert_eq!(h.view.rows.len(), 2);
    assert_eq!(h.view.status, text("ActionResultCancelled"));
    h.view.close();
    h.view.sender.send(late()).unwrap();
    h.view.poll(&h.ctx);
    assert!(!h.view.open);
    assert_eq!(h.view.rows.len(), 2);
}

/// A long file history is one list: every revision streams in without pages, only
/// the visible rows are painted, End reaches the oldest, and closing cancels the read.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn long_file_history_is_one_list_without_pages_and_closing_cancels_its_read() {
    let mut h = Harness::new();
    let root = h.view.context.repository.worktree.clone();
    let head = h.view.context.repository.head.clone().unwrap();
    let mut stream = String::new();
    for i in 1..=600 {
        let (message, content) = (format!("revision {i}\n"), format!("line {i}\n"));
        let from = if i == 1 { head.clone() } else { format!(":{}", i - 1) };
        stream.push_str(&format!(
            "commit refs/heads/main\nmark :{i}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}from {from}\nM 100644 inline tracked.txt\ndata {}\n{content}\n",
            1700000000 + i,
            message.len(),
            content.len()
        ));
    }
    stream.push_str("done\n");
    let command = |args: &[&str], input: &[u8]| {
        let mut request = h.view.git.request(&root, args.iter().copied(), Lifetime::AcceptedCommand, 65536);
        request.input = input.to_vec();
        let r = process::run(&request, &Cancellation::default(), None).unwrap();
        assert!(r.success(), "{r:?}");
    };
    command(&["fast-import", "--quiet"], stream.as_bytes());
    command(&["reset", "--hard", "HEAD"], &[]);
    fs::write(root.join("tracked.txt"), "working\n").unwrap();
    let git = h.view.git.clone();
    let context = Arc::new(git.working_copy(&root, &Cancellation::default()).unwrap());
    let entry = context.entries.iter().find(|e| e.path == "tracked.txt").unwrap().clone();
    h.view = Inspector::new(context.clone(), entry.clone(), git.clone(), false);
    h.until(|v| v.end.is_some() && !v.busy);
    assert_eq!(h.view.end, Some(End::Complete));
    assert_eq!(h.view.rows.len(), 602);
    assert_eq!(h.view.status, strings::plural("FileHistoryListed", 602, &["602"]));
    assert_eq!(h.view.rows[0].commit.subject(), "revision 600");
    assert_eq!(h.view.selected_index, Some(0));
    let labels = |h: &mut Harness| h.tree().nodes.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect::<Vec<_>>();
    let shown = labels(&mut h);
    assert!(shown.contains(&"revision 600".to_owned()) && !shown.contains(&"root".to_owned()));
    assert!(!shown.iter().any(|label| label.contains("revision 300")), "only visible rows are painted");
    let mut render = |events| h.render(events, egui::vec2(1400., 1000.));
    crate::dialog_keyboard_tests::tap(&mut render, egui::Key::End, egui::Modifiers::NONE);
    crate::dialog_keyboard_tests::tap(&mut render, egui::Key::ArrowUp, egui::Modifiers::NONE);
    drop(render);
    assert_eq!(h.view.selected_index, Some(600));
    assert_eq!(h.view.selected.as_deref(), Some(h.view.rows[600].commit.hash.as_str()));
    let shown = labels(&mut h);
    assert!(shown.contains(&"root".to_owned()) && !shown.contains(&"revision 600".to_owned()), "{shown:?}");

    // Closing while the listing runs cancels it; nothing it read arrives afterwards.
    h.view = Inspector::new(context, entry, git, false);
    for _ in 0..5 {
        if !h.view.initialized {
            h.render(vec![], egui::vec2(1400., 1000.)).drop_without_applying_deltas();
        }
    }
    assert!(h.view.busy);
    let cancel = h.view.cancel.clone();
    h.view.close();
    assert!(cancel.is_cancelled() && !h.view.busy);
    let start = Instant::now();
    while !h.view.read_workers.idle() {
        assert!(start.elapsed() < Duration::from_secs(20), "the read kept running after close");
        thread::sleep(Duration::from_millis(5));
    }
    h.view.poll(&h.ctx);
    assert!(h.view.rows.is_empty() && h.view.end.is_none());
    assert_eq!(h.view.status, text("ActionResultCancelled"));
}