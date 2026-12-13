use super::*;
use shovel_core::process::{self, Lifetime};
use crate::workspace_interaction_tests::{Released, released};
use std::{fs, path::Path};

fn command(git: &Git, root: &Path, args: &[&str]) -> process::Result {
    process::run(
        &git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 65536),
        &Cancellation::default(),
        None,
    )
    .unwrap()
}
fn ok(git: &Git, root: &Path, args: &[&str]) {
    let result = command(git, root, args);
    assert!(result.success(), "{result:?}");
}
struct Harness {
    _temp: tempfile::TempDir,
    ctx: egui::Context,
    editor: Editor,
}
impl Harness {
    fn new() -> Self {
        Self::with_files("", [b"base\n", b"incoming\n", b"current\n"])
    }
    /// The same clean `main` and `side` branches before `git merge` runs.
    fn before_merge() -> Self {
        Self::build("", [b"base\n", b"incoming\n", b"current\n"], false)
    }
    /// `contents` are the base, incoming and current blob bytes of `conflict.txt`
    /// (what Git stores, before any `working-tree-encoding` conversion).
    fn with_files(attributes: &str, contents: [&[u8]; 3]) -> Self {
        Self::build(attributes, contents, true)
    }
    fn build(attributes: &str, contents: [&[u8]; 3], merge: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config, "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        ok(&git, &root, &["init", "--initial-branch=main"]);
        // One fast-import stream writes base, side ("incoming") and main ("current")
        // instead of six add/commit/switch processes; checkout and merge stay native.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut stream = Vec::new();
        let data = |stream: &mut Vec<u8>, bytes: &[u8]| {
            stream.extend_from_slice(format!("data {}\n", bytes.len()).as_bytes());
            stream.extend_from_slice(bytes);
            stream.push(b'\n');
        };
        let commit = |stream: &mut Vec<u8>, branch: &str, message: &str, from: Option<&str>| {
            let signature = format!("Fixture <fixture@example.invalid> {now} +0000");
            stream.extend_from_slice(
                format!("commit refs/heads/{branch}\nauthor {signature}\ncommitter {signature}\n")
                    .as_bytes(),
            );
            data(stream, format!("{message}\n").as_bytes());
            if let Some(parent) = from {
                stream.extend_from_slice(format!("from refs/heads/{parent}\n").as_bytes());
            }
        };
        let file = |stream: &mut Vec<u8>, path: &str, bytes: &[u8]| {
            stream.extend_from_slice(format!("M 100644 inline {path}\n").as_bytes());
            data(stream, bytes);
        };
        commit(&mut stream, "main", "base", None);
        if !attributes.is_empty() {
            file(&mut stream, ".gitattributes", attributes.as_bytes());
        }
        file(&mut stream, "conflict.txt", contents[0]);
        file(&mut stream, "other.txt", b"keep\n");
        commit(&mut stream, "side", "incoming", Some("main"));
        file(&mut stream, "conflict.txt", contents[1]);
        commit(&mut stream, "main", "current", None);
        file(&mut stream, "conflict.txt", contents[2]);
        stream.extend_from_slice(b"done\n");
        let mut import = git.request(
            &root,
            ["-c", "fastimport.unpackLimit=0", "fast-import", "--done", "--quiet"],
            Lifetime::AcceptedCommand,
            65536,
        );
        import.input = stream;
        let imported = process::run(&import, &Cancellation::default(), None).unwrap();
        assert!(imported.success(), "{imported:?}");
        ok(&git, &root, &["reset", "--hard", "--quiet"]);
        if merge {
            assert!(!command(&git, &root, &["merge", "--no-edit", "side"]).success());
            fs::write(root.join("other.txt"), "keep changed\n").unwrap();
        }
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(true);
        let editor = Editor::new(
            root,
            Arc::new(git),
            Scheduler::default(),
            drafts::Store {
                directory: temp.path().join("drafts"),
            },
        );
        Self {
            _temp: temp,
            ctx,
            editor,
        }
    }
    fn render(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = self.ctx.clone();
        self.editor.poll(&ctx);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 1000.),
                )),
                events,
                ..Default::default()
            },
            |_| self.editor.show(&ctx, true, None::<fn(&egui::Context)>),
        );
        output.textures_delta.clear();
        output
    }
    fn until(&mut self, ready: impl Fn(&Editor) -> bool) {
        let start = Instant::now();
        loop {
            self.render(vec![]).drop_without_applying_deltas();
            if ready(&self.editor) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "{:?} / {:?}",
                self.editor.status,
                self.editor.conflict.as_ref().map(|p| &p.status)
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn point(&mut self, predicate: impl Fn(&egui::accesskit::Node) -> bool) -> egui::Pos2 {
        let output = released(self.render(vec![]));
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let point = nodes
            .iter()
            .find(|(_, n)| n.bounds().is_some() && predicate(n))
            .map(|(_, node)| {
                let rect = node.bounds().unwrap();
                egui::pos2(
                    (rect.x0 + rect.x1) as f32 / 2.,
                    (rect.y0 + rect.y1) as f32 / 2.,
                )
            })
            .ok_or_else(|| {
                format!(
                    "missing control: {:?}",
                    nodes
                        .iter()
                        .map(|(_, n)| (n.role(), n.label(), n.value()))
                        .collect::<Vec<_>>()
                )
            });
        point.unwrap_or_else(|missing| panic!("{missing}"))
    }
    fn at(&mut self, point: egui::Pos2) {
        self.render(vec![egui::Event::PointerMoved(point)])
            .drop_without_applying_deltas();
        for pressed in [true, false] {
            self.render(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }])
            .drop_without_applying_deltas();
        }
    }
    fn click(&mut self, label: &str) {
        let point = self.point(|n| {
            n.label() == Some(label)
                && matches!(n.role(), egui::Role::Button | egui::Role::CheckBox)
        });
        self.at(point);
    }
    fn open(&mut self) {
        self.until(|e| e.draft_loaded && e.context.is_some() && !e.loading);
        self.click("Conflicted · Unmerged · conflict.txt");
        assert!(self.editor.conflict.is_some());
        self.until(|e| {
            e.conflict
                .as_ref()
                .is_some_and(|p| !p.busy && p.status == text("ConflictChoose"))
        });
    }
    fn edit(&mut self, value: &str) {
        self.click(&text("ConflictShowEditor"));
        self.replace("<<<<<<<", value);
    }
    /// Replaces the shown editor text that contains `current`.
    fn replace(&mut self, current: &str, value: &str) {
        let point = self.point(|n| {
            n.role() == egui::Role::MultilineTextInput
                && n.value().is_some_and(|v| v.contains(current))
        });
        self.at(point);
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        self.render(vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: ctrl,
        }])
        .drop_without_applying_deltas();
        self.render(vec![egui::Event::Text(value.into())])
            .drop_without_applying_deltas();
        assert!(self.editor.unsaved_conflict());
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn accepted_stash_apply_supplies_the_exact_stash_card_and_author() {
    use shovel_core::stashes::{Action, Target};
    let mut h = Harness::before_merge();
    let root = h.editor.path.clone();
    let git = h.editor.git.clone();
    fs::write(root.join("conflict.txt"), "stash content\n").unwrap();
    ok(&git, &root, &["-c", "user.name=Stash Author", "stash", "push", "-m", "Known stash source"]);
    fs::write(root.join("conflict.txt"), "checkout content\n").unwrap();
    ok(&git, &root, &["-c", "user.name=Checkout Author", "commit", "-am", "Changes after stash"]);
    // The repository keeps the checkout author, as `git config user.name` would leave it.
    let mut config = fs::read_to_string(root.join(".git/config")).unwrap();
    config.push_str("[user]\n\tname = Checkout Author\n");
    fs::write(root.join(".git/config"), config).unwrap();
    let cancel = Cancellation::default();
    let snapshot = git.inspect(&root, &cancel).unwrap();
    let list = git.stashes(&snapshot, &cancel).unwrap();
    let mut operations = crate::operations::Controller::default();
    let target = Target::reviewed(&list, &list.entries[0]);
    assert!(
        operations
            .submit_stash(
                "ActionTitleStashApply",
                Action::Apply {
                    target,
                    restore_index: false,
                    pop: false
                },
                &snapshot,
                git,
                &h.editor.scheduler,
                &h.ctx,
            )
            .is_some()
    );
    let started = Instant::now();
    while operations.stash_conflict(&root).is_none() || h.editor.scheduler.has_accepted_work() {
        operations.poll(&h.ctx);
        assert!(started.elapsed() < Duration::from_secs(25));
        thread::sleep(Duration::from_millis(5));
    }
    h.editor
        .observe_stash_conflict(operations.stash_conflict(&root));
    h.open();
    let out = released(h.render(vec![]));
    let labels = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(label) => Some(label.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(labels.iter().any(|label| label == "stash@{0}"));
    assert!(
        labels
            .iter()
            .any(|label| label.starts_with("Stash Author · "))
    );
    assert!(
        labels
            .iter()
            .any(|label| label.starts_with("Checkout Author · "))
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn summary_and_checkboxes_only_preview_then_explicit_resolution_stages_and_reconciles() {
    let mut h = Harness::new();
    // Only the sizing pass: the growing description discards it and egui lays the
    // frame out again at once, and that second, displayed pass may start the reads.
    let passes = h.ctx.options(|o| o.max_passes);
    h.ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::MIN);
    h.render(vec![]).drop_without_applying_deltas();
    h.ctx.options_mut(|o| o.max_passes = passes);
    assert!(
        !h.editor.initialized,
        "the invisible sizing pass must not start reads"
    );
    h.open();
    let before = fs::read(h.editor.path.join("conflict.txt")).unwrap();
    let index = h.editor.context.as_ref().unwrap().index_stamp.clone();
    // The summary shows verified sources and only the selected sides' connector paths.
    let palette = crate::workspace_style::Palette::for_mode(h.ctx.global_style().visuals.dark_mode);
    let focus_paths = |output: &Released| {
        output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, egui::Shape::Path(path)
                    if path.points.len() == 3 && matches!(path.stroke.color,
                        egui::epaint::ColorMode::Solid(color) if color == palette.focus)
                )
            })
            .count()
    };
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    let file_label = nodes
        .iter()
        .any(|(_, node)| node.label() == Some("conflict.txt"));
    let merge_disabled = nodes.iter().any(|(_, node)| {
        node.label() == Some(text("ConflictMergeAction").as_str()) && node.is_disabled()
    });
    let markers_shown = nodes
        .iter()
        .any(|(_, node)| node.value().is_some_and(|value| value.contains("<<<<<<<")));
    let labels = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(label) => Some(label.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let both_focused = focus_paths(&out);
    assert!(file_label && merge_disabled && !markers_shown);
    for branch in ["main", "side"] {
        assert!(labels.iter().any(|label| label == branch));
    }
    assert_eq!(
        labels
            .iter()
            .filter(|label| label.starts_with("Fixture · "))
            .count(),
        2
    );
    assert_eq!(both_focused, 2);

    h.click(&text("ConflictCurrentSide"));
    let out = released(h.render(vec![]));
    let one_focused = focus_paths(&out);
    assert_eq!(one_focused, 1);
    let incoming = h.point(|node| node.label() == Some(text("ConflictIncomingSide").as_str()));
    let select = h.point(|node| node.label() == Some(text("ConflictUseTheirs").as_str()));
    assert!(incoming.y < select.y);
    assert_eq!(
        fs::read(h.editor.path.join("conflict.txt")).unwrap(),
        before
    );
    assert_eq!(h.editor.context.as_ref().unwrap().index_stamp, index);
    assert!(!h.editor.scheduler.has_accepted_work());
    assert!(!h.editor.unsaved_conflict());
    h.click(&text("ConflictUseTheirs"));
    h.until(|e| e.conflict.is_none());
    assert_eq!(
        fs::read_to_string(h.editor.path.join("conflict.txt")).unwrap(),
        "incoming\n"
    );
    assert_eq!(h.editor.status, Some(text("ConflictResolved")));
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.path == "conflict.txt" && e.group == Group::Staged)
    );
    assert_eq!(h.editor.focused.as_ref().unwrap().group, Group::Staged);
    assert!(h.editor.path.join(".git/MERGE_HEAD").is_file());
    assert_eq!(
        fs::read_to_string(h.editor.path.join("other.txt")).unwrap(),
        "keep changed\n"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn legacy_encoded_result_shows_code_page_refuses_unrepresentable_text_and_saves_exact_bytes() {
    // Git keeps UTF-8 in the index; working-tree-encoding checks the files out
    // as Windows-1251.
    let mut h = Harness::with_files(
        "conflict.txt working-tree-encoding=cp1251\n",
        ["база\n".as_bytes(), "входящий\n".as_bytes(), "текущий\n".as_bytes()],
    );
    h.open();
    let conflicted = fs::read(h.editor.path.join("conflict.txt")).unwrap();
    for side in [&b"\xf2\xe5\xea\xf3\xf9\xe8\xe9\n"[..], b"\xe2\xf5\xee\xe4\xff\xf9\xe8\xe9\n"] {
        assert!(conflicted.windows(side.len()).any(|bytes| bytes == side));
    }
    h.edit("решено 日本\n");
    let label = strings::format("ConflictResultEncoding", &["Windows-1251"]);
    h.point(|n| n.role() == egui::Role::Label && n.value() == Some(label.as_str()));
    h.click(&text("ConflictStageEdited"));
    h.until(|e| {
        e.conflict
            .as_ref()
            .is_some_and(|p| !p.busy && p.status == text("ConflictEncodingUnrepresentable"))
    });
    assert_eq!(fs::read(h.editor.path.join("conflict.txt")).unwrap(), conflicted);
    h.replace("日本", "решено\r\n");
    h.click(&text("ConflictStageEdited"));
    h.until(|e| e.conflict.is_none());
    assert_eq!(h.editor.status, Some(text("ConflictResolved")));
    assert_eq!(
        fs::read(h.editor.path.join("conflict.txt")).unwrap(),
        b"\xf0\xe5\xf8\xe5\xed\xee\r\n"
    );
    let staged = command(&h.editor.git, &h.editor.path, &["show", ":conflict.txt"]);
    assert_eq!(staged.stdout, "решено\r\n".as_bytes());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stage_all_skips_conflicted_file_and_unchecking_both_sides_restores_base() {
    let mut h = Harness::new();
    h.open();
    let original_index = command(&h.editor.git, &h.editor.path, &["ls-files", "--unmerged"]).stdout;
    h.editor.stage(false, false, &h.ctx);
    assert!(!h.editor.scheduler.has_accepted_work());
    h.editor.stage(false, true, &h.ctx);
    h.until(|e| {
        e.current_context().is_some_and(|context| context.change(Group::Staged, "other.txt").is_some())
            && !e.loading
            && !e.action_busy()
            && e.conflict.as_ref().is_some_and(|p| !p.busy && p.status == text("ConflictChoose"))
    });
    assert_eq!(
        command(&h.editor.git, &h.editor.path, &["ls-files", "--unmerged"]).stdout,
        original_index
    );
    h.click(&text("ConflictCurrentSide"));
    h.click(&text("ConflictIncomingSide"));
    h.click(&text("ConflictBaseAction"));
    h.until(|e| e.conflict.is_none());
    assert_eq!(fs::read_to_string(h.editor.path.join("conflict.txt")).unwrap(), "base\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_controls_appear_below_tabs_after_rebase_pauses() {
    use crate::workspace_interaction_tests::{sidebar_point, workspace};
    let h = Harness::before_merge();
    let git = &h.editor.git;
    let path = &h.editor.path;
    assert!(!command(git, path, &["rebase", "side"]).success());
    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git.clone());
    app.open(path.clone(), &h.ctx);
    crate::history_view::tests::wait(&mut app, &h.ctx);
    let snapshot = &app.tabs[0].history.as_ref().unwrap().snapshot;
    let (release, held) = mpsc::channel();
    let (started, running) = mpsc::channel();
    app.scheduler.submit(
        snapshot.identity.fingerprint.clone(),
        shovel_core::case::path_key(&snapshot.common_directory),
        "fixture-rebase".into(),
        Lane::Exclusive,
        move || {
            let _ = started.send(());
            let _ = held.recv();
            Outcome::Succeeded
        },
        |_| {},
    );
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    let label = text("ActionTitleAbort");
    assert!(sidebar_point(&h.ctx, &mut app, &label).unwrap().1);
    assert!(sidebar_point(&h.ctx, &mut app, &text("ActionTitleContinue")).is_none());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while app.scheduler.has_accepted_work() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    let (banner, disabled) = sidebar_point(&h.ctx, &mut app, &label).unwrap();
    assert!(!disabled);
    let name = app.tabs[0].name().into_owned();
    let (tab, _) = sidebar_point(&h.ctx, &mut app, &name).unwrap();
    assert!(banner.y > tab.y);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn typed_text_survives_cancelled_navigation_failed_stage_and_exit_confirmation() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    use egui::{Key, Modifiers};
    let mut h = Harness::new();
    h.until(|e| e.draft_loaded && e.context.is_some() && !e.loading);
    h.click("Unstaged · Modified · other.txt");
    h.until(|e| e.diff_current);
    h.open();
    assert!(
        h.editor.diff.is_some(),
        "the comparison behind the resolver is retained"
    );
    h.edit("resolved by editor\n");
    h.click("Unstaged · Modified · other.txt");
    assert!(h.editor.leave.is_some());
    // The prompt starts on Discard; Escape keeps the typed text.
    let order = ["WindowClose", "RustDiscardConflictText", "ActionCancel"].map(text);
    let mut render = |e| h.render(e);
    assert_keyboard_path(&mut render, &order[1], &order.each_ref().map(String::as_str));
    tap(&mut render, Key::Escape, Modifiers::NONE);
    drop(render);
    assert!(h.editor.leave.is_none() && h.editor.unsaved_conflict());
    assert_eq!(h.editor.focused.as_ref().unwrap().path, "conflict.txt");
    fs::write(
        h.editor.path.join(".git/index.lock"),
        "external fixture lock",
    )
    .unwrap();
    h.click(&text("ConflictStageEdited"));
    h.until(|e| !e.action_busy());
    assert!(h.editor.unsaved_conflict());
    assert!(h.editor.output.contains("index.lock"));
    assert_eq!(
        fs::read_to_string(h.editor.path.join("conflict.txt")).unwrap(),
        "resolved by editor\n"
    );
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.group == Group::Conflicted)
    );
    fs::remove_file(h.editor.path.join(".git/index.lock")).unwrap();
    h.editor.confirm_exit(&h.ctx);
    assert!(h.editor.exit_prompt_open());
    h.render(vec![]).drop_without_applying_deltas();
    tap(&mut |e| h.render(e), Key::Escape, Modifiers::NONE);
    assert!(h.editor.take_exit_cancelled());
    assert!(h.editor.open && h.editor.unsaved_conflict());
    h.editor.confirm_exit(&h.ctx);
    h.click(&text("RustDiscardConflictText"));
    assert!(!h.editor.open && !h.editor.unsaved_conflict());
    assert_eq!(
        fs::read_to_string(h.editor.path.join("conflict.txt")).unwrap(),
        "resolved by editor\n"
    );
    h.editor.activate();
    h.open();
    assert!(!h.editor.unsaved_conflict());

    // Refreshing after an external resolution removes the retained conflict diff.
    ok(&h.editor.git, &h.editor.path, &["merge", "--abort"]);
    h.editor.refresh(&h.ctx);
    // The resolved file leaves its list, so focus moves to the next file and its diff.
    h.until(|e| !e.loading && e.focused.as_ref().is_some_and(|f| f.path == "other.txt"));
    assert!(h.editor.conflict.is_none());
    assert!(h.editor.displayed_file.as_ref().is_none_or(|(_, p)| p == "other.txt"));
    assert!(h.editor.path.join("conflict.txt").is_file());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn accepted_external_merge_finishes_after_commit_window_closes() {
    let mut h = Harness::new();
    h.editor.external_merge_tool = shovel_core::conflicts::ToolSettings {
        mode: 2, command: "touch tool-started\nwhile test ! -f tool-release; do sleep .05; done\ncp -- \"$REMOTE\" \"$MERGED\"".into(), ..Default::default()
    };
    h.open();
    h.click(&text("ConflictMergeAction"));
    h.until(|e| e.path.join("tool-started").exists());
    assert!(h.editor.scheduler.has_accepted_work());
    h.editor.request_leave(Leave::Close, &h.ctx);
    assert!(!h.editor.open && h.editor.blocks_exit());
    assert!(h.editor.conflict.as_ref().unwrap().mutating);
    fs::write(h.editor.path.join("tool-release"), "").unwrap();
    h.until(|e| !e.action_busy());
    assert!(!h.editor.open);
    assert_eq!(h.editor.status, Some(text("ConflictResolved")));
    assert_eq!(
        fs::read_to_string(h.editor.path.join("conflict.txt")).unwrap(),
        "incoming\n"
    );
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .all(|e| e.group != Group::Conflicted)
    );
    h.editor.activate();
    assert!(h.editor.open && h.editor.conflict.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn app_exit_waits_for_unsaved_conflict_choice_and_resumes_settings_save() {
    let mut h = Harness::new();
    h.open();
    h.edit("text only in the editor\n");
    let mut store = shovel_core::settings::SettingsStore::new(h._temp.path().join("profile"));
    let settings = store.load().unwrap();
    let (sender, receiver) = mpsc::channel();
    let mut workspace = crate::Workspace {
        settings,
        store: Some(store),
        git: Some(h.editor.git.clone()),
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
        scheduler: h.editor.scheduler.clone(),
        editors: vec![h.editor],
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
    };
    workspace.updater.restart_requested = true;
    workspace.close(&h.ctx);
    assert!(workspace.pending_exit && !workspace.closing && !workspace.exit_ready);
    assert!(workspace.editors[0].exit_prompt_open());
    workspace.editors[0].answer_leave(false, &h.ctx);
    workspace.receive(&h.ctx);
    assert!(!workspace.pending_exit && !workspace.closing && !workspace.exit_ready);
    assert!(workspace.editors[0].unsaved_conflict());
    assert!(!workspace.updater.restart_requested);
    workspace.close(&h.ctx);
    workspace.editors[0].answer_leave(true, &h.ctx);
    workspace.receive(&h.ctx);
    assert!(workspace.closing && !workspace.pending_exit);
    let start = Instant::now();
    while !workspace.exit_ready {
        workspace.receive(&h.ctx);
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        fs::read_to_string(workspace.editors[0].path.join("conflict.txt"))
            .unwrap()
            .contains("<<<<<<<")
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shutdown_waits_for_removed_conflict_preview_without_resolving_files() {
    let mut h = Harness::new();
    h.until(|e| e.draft_loaded && e.context.is_some() && !e.loading);
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.git = Some(h.editor.git.clone());
    app.scheduler = h.editor.scheduler.clone();
    let mut profile = crate::SettingsStore::new(h._temp.path().join("profile"));
    app.settings = profile.load().unwrap();
    app.store = Some(profile);
    h.editor.read_workers = app.read_workers.clone();
    let change = h
        .editor
        .context
        .as_ref()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.group == Group::Conflicted)
        .unwrap()
        .clone();
    let before = fs::read(h.editor.path.join(&change.path)).unwrap();
    let index = command(
        &h.editor.git,
        &h.editor.path,
        &["ls-files", "--stage", "-z"],
    )
    .stdout;
    h.editor.focused = Some(change);
    h.editor.open_conflict();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.render(vec![]).drop_without_applying_deltas();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    h.editor.conflict = None;
    app.editors.push(h.editor);
    app.close(&h.ctx);
    assert!(app.pending_exit && !app.exit_ready);
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app.exit_ready {
        app.receive(&h.ctx);
        assert!(Instant::now() < deadline, "{:?} {:?}", app.notice, app.errors.current());
        thread::sleep(Duration::from_millis(3));
    }
    let editor = &app.editors[0];
    assert_eq!(fs::read(editor.path.join("conflict.txt")).unwrap(), before);
    assert_eq!(
        command(&editor.git, &editor.path, &["ls-files", "--stage", "-z"]).stdout,
        index
    );
    assert!(app.read_workers.cancel_and_drained());
}
