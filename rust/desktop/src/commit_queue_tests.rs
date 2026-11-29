use super::*;
use shovel_core::process::{self, Lifetime};
use std::{fs, path::Path};

fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let result = process::run(
        &git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 65536),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}
struct Harness {
    _temp: tempfile::TempDir,
    ctx: egui::Context,
    editor: Editor,
    activity: crate::operations::Controller,
    show_activity: bool,
    modifiers: egui::Modifiers,
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_message_fields_accept_pointer_input_and_ctrl_enter_commits_without_an_upstream() {
    let mut h = Harness::new();
    h.stage("one.txt");
    h.until(|e| !e.action_busy());
    let legacy_subject = "S".repeat(82);
    h.editor.draft.subject = legacy_subject.clone();
    let out = h.render(vec![]);
    assert_eq!(h.editor.draft.subject, legacy_subject);
    assert!(out.shapes.iter().any(
        |shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-10")
    ));
    let tree = out.platform_output.accesskit_update.as_ref().unwrap();
    let bounds = |role| {
        tree.nodes
            .iter()
            .find_map(|(_, node)| (node.role() == role).then(|| node.bounds()).flatten())
            .unwrap()
    };
    let subject = bounds(egui::Role::TextInput);
    let description = bounds(egui::Role::MultilineTextInput);
    let amend = bounds(egui::Role::CheckBox);
    assert!(subject.y1 <= description.y0 && description.y1 <= amend.y0);
    let point = egui::pos2(
        (subject.x0 + 15.) as f32,
        ((subject.y0 + subject.y1) / 2.) as f32,
    );
    out.drop_without_applying_deltas();
    h.render(vec![egui::Event::PointerMoved(point)])
        .drop_without_applying_deltas();
    for pressed in [true, false] {
        h.render(vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }])
        .drop_without_applying_deltas();
    }
    h.select_all();
    let out = h.render(vec![egui::Event::Text("S".repeat(82))]);
    assert_eq!(h.editor.draft.subject, "S".repeat(72));
    assert!(
        out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "0"))
    );
    out.drop_without_applying_deltas();
    h.select_all();
    h.render(vec![egui::Event::Paste("é".repeat(90))])
        .drop_without_applying_deltas();
    let title = "é".repeat(72);
    assert_eq!(h.editor.draft.subject, title);
    for pressed in [true, false] {
        h.render(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }])
        .drop_without_applying_deltas();
    }
    assert!(h.editor.draft.description.is_empty());
    let first_line = "B".repeat(93);
    let out = h.render(vec![egui::Event::Text(first_line.clone())]);
    assert!(
        !out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-21"))
    );
    out.drop_without_applying_deltas();
    let out = h.render(vec![egui::Event::Paste("\nTail".into())]);
    assert!(
        !out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "68"))
    );
    out.drop_without_applying_deltas();
    assert_eq!(h.editor.draft.subject, title);
    assert_eq!(h.editor.draft.description, format!("{first_line}\nTail"));
    h.select_all();
    let body = format!("{first_line}\n{}Tail", "More\n".repeat(30));
    h.render(vec![egui::Event::Paste(body.clone())])
        .drop_without_applying_deltas();
    assert_eq!(h.editor.draft.description, body);
    assert_eq!(h.editor.draft.subject, title);
    h.point(&text("Commit"));
    // Without an upstream, Shift disables only Commit and Push, and Ctrl+Shift+Enter
    // leaves the draft; Ctrl+Enter still commits.
    h.modifiers = egui::Modifiers::SHIFT;
    let frame = h.render(vec![]);
    let nodes = &frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    assert!(nodes.iter().any(
        |(_, node)| node.label() == Some(text("CommitAndPush").as_str()) && node.is_disabled()
    ));
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.value() == Some(text("CommitNoUpstream").as_str()))
    );
    frame.drop_without_applying_deltas();
    h.commit_shortcut(true, false);
    assert!(h.editor.open && !h.editor.busy);
    h.commit_shortcut(false, false);
    h.until(|e| !e.busy && e.draft.is_empty() && !e.draft_dirty && !e.draft_saving);
    assert_eq!(
        h.git(&["log", "-1", "--format=%B"]),
        format!("{title}\n\n{body}")
    );
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), title);
}

#[test]
fn inline_file_splitter_ends_at_the_fixed_commit_editor() {
    let mut h = Harness::new();
    h.editor.inline = true;
    for (size, zoom) in [(egui::vec2(1100., 680.), 1.), (egui::vec2(650., 310.), 2.)] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_zoom_factor(zoom);
        let render = |h: &mut Harness, events| {
            let mut output = ctx.run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            }, |ui| {
                h.editor.show_inline(ui, true);
            });
            output.textures_delta.clear();
            output
        };
        render(&mut h, vec![]).drop_without_applying_deltas();
        let output = render(&mut h, vec![]);
        // The editor is sized to its content: the Commit button ends within normal padding of its bottom.
        let editor = h.editor.message_height;
        assert!((100. ..200.).contains(&editor), "commit editor is {editor} px tall");
        let commit = output.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
            .find(|(_, node)| node.label() == Some(text("Commit").as_str()) && node.role() == egui::Role::Button)
            .and_then(|(_, node)| node.bounds()).expect("Commit button");
        let gap = size.y - commit.y1 as f32;
        assert!((0. ..=16.).contains(&gap), "{gap} px of empty space under the Commit button");
        let nodes = &output.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let mut splitters = nodes.iter().filter(|(_, node)| node.role() == egui::Role::Splitter);
        let bounds = splitters.next().unwrap().1.bounds().unwrap();
        assert!(splitters.next().is_none());
        let x = ((bounds.x0 + bounds.x1) / 2.) as f32;
        output.drop_without_applying_deltas();
        let mut render_at = |y| render(&mut h, vec![egui::Event::PointerMoved(egui::pos2(x, y))]);
        let boundary = size.y - editor;
        let above = render_at(boundary - 12.);
        assert_eq!(above.platform_output.cursor_icon, egui::CursorIcon::ResizeHorizontal);
        assert!(above.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::LineSegment { points, .. } if
                (points[0].x - x).abs() < 3. && points[0].x == points[1].x
                && points[1].y.min(shape.clip_rect.bottom()) <= boundary + 1.
                && points[1].y.min(shape.clip_rect.bottom()) >= boundary - 1.
        )));
        above.drop_without_applying_deltas();
        let below = render_at(boundary + 12.);
        assert_ne!(below.platform_output.cursor_icon, egui::CursorIcon::ResizeHorizontal);
        below.drop_without_applying_deltas();
        assert!(boundary > 0.);
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn local_changes_shows_added_markers_and_centers_binary_cards() {
    let mut h = Harness::new();
    let pointer = |size| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {size}\n",
            "a".repeat(64),
        )
    };
    let root = h.editor.path.clone();
    fs::write(root.join("existing.uasset"), pointer(5)).unwrap();
    h.git(&["add", "existing.uasset"]);
    h.git(&["commit", "-m", "Add an LFS asset"]);
    fs::write(root.join("existing.uasset"), pointer(7)).unwrap();
    fs::write(root.join("new.uasset"), pointer(9)).unwrap();
    fs::write(root.join("new.cpp"), "return 42;\n").unwrap();
    h.git(&["add", "new.cpp"]);
    h.refresh();
    h.until(|editor| !editor.loading);

    let out = h.render(vec![]);
    let added_markers = out
        .shapes
        .iter()
        .filter(|shape| {
            matches!(&shape.shape,
                egui::Shape::Text(label) if label.galley.text() == "+"
            )
        })
        .count();
    assert_eq!(added_markers, 2);
    out.drop_without_applying_deltas();

    for (row, tiles) in [
        ("Untracked · new.uasset", 1),
        ("Unstaged · Modified · existing.uasset", 2),
    ] {
        h.click(row);
        h.until(|editor| editor.diff_current);
        let out = h.render(vec![]);
        let mut preview_tiles = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.rect.height() == 105. => Some(rect.rect),
                _ => None,
            })
            .collect::<Vec<_>>();
        preview_tiles.dedup();
        assert_eq!(preview_tiles.len(), tiles);
        for (index, tile) in preview_tiles.iter().enumerate() {
            let side = text(if tiles == 2 && index == 0 {
                "DiffOldSide"
            } else {
                "DiffNewSide"
            });
            let heading = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(label)
                        if matches!(label.galley.text(), "LFS") || label.galley.text() == side =>
                    {
                        let rect = label.visual_bounding_rect();
                        (rect.bottom() < tile.top() && tile.x_range().contains(rect.center().x))
                            .then_some(rect)
                    }
                    _ => None,
                })
                .reduce(egui::Rect::union)
                .unwrap();
            assert!((heading.center().x - tile.center().x).abs() < 5.);
        }
        out.drop_without_applying_deltas();
    }
    h.click("Staged · Added · new.cpp");
    h.until(|editor| editor.diff_current);
    let out = h.render(vec![]);
    assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(label) if label.galley.text().ends_with("+ return 42;")
    )));
    out.drop_without_applying_deltas();
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn diff_remains_visible_during_selection_refresh_and_after_the_file_becomes_clean() {
    let mut h = Harness::new();
    h.click("Unstaged · Modified · one.txt");
    h.until(|editor| editor.diff_current);
    let assert_visible = |h: &mut Harness, line: &str| {
        let output = h.render(vec![]);
        let expected = format!(" + {line}");
        let y = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(label) if label.galley.text().ends_with(&expected) => {
                Some(label.visual_bounding_rect().top())
            }
            _ => None,
        }).unwrap_or_else(|| panic!("missing diff line {line}"));
        output.drop_without_applying_deltas();
        y
    };
    let before_selection = assert_visible(&mut h, "one");
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.click("Unstaged · Modified · two.txt");
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!h.editor.diff_current);
    assert_eq!(assert_visible(&mut h, "one"), before_selection);
    release.send(()).unwrap();
    h.until(|editor| editor.diff_current);
    let before_refresh = assert_visible(&mut h, "two");

    fs::write(h.editor.path.join("two.txt"), "updated\n").unwrap();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.refresh();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(assert_visible(&mut h, "two"), before_refresh);
    release.send(()).unwrap();
    h.until(|editor| editor.diff_current && editor.diff.as_ref().is_some_and(|diff| {
        diff.lines.iter().any(|line| line.text == "updated")
    }));
    assert_visible(&mut h, "updated");

    fs::write(h.editor.path.join("two.txt"), "base\n").unwrap();
    h.refresh();
    h.until(|editor| editor.focused.is_none() && !editor.loading);
    assert!(!h.editor.diff_current);
    assert_visible(&mut h, "updated");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn lfs_preview_shows_both_extensions_and_logical_sizes_without_text_controls() {
    let mut h = Harness::new();
    let relative = "nested/meter.uasset";
    let root = h.editor.path.clone();
    let path = root.join(relative);
    fs::create_dir(root.join("nested")).unwrap();
    let pointer = |size| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {size}\n",
            "a".repeat(64)
        )
    };
    fs::write(&path, pointer(131651)).unwrap();
    command(&h.editor.git, &root, &["add", "--", relative]);
    fs::write(&path, pointer(140650)).unwrap();
    h.refresh();
    h.until(|editor| !editor.loading && editor.working_ready());
    h.click("Unstaged · Modified · nested/meter.uasset");
    h.until(|editor| editor.diff_current);
    let output = h.render(vec![]);
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(label) => Some(label.galley.text()),
            _ => None,
        })
        .collect();
    for label in ["LFS", ".uasset"] {
        assert_eq!(labels.iter().filter(|value| **value == label).count(), 2);
    }
    for (compact, bytes) in [("128", "131651"), ("137", "140650")] {
        let size = strings::format("BinarySizeCompact", &[compact, &text("BinaryKiB"), bytes]);
        assert!(labels.contains(&size.as_str()));
    }
    for key in [
        "DiffIgnoreWhitespace",
        "DiffWholeFile",
        "DiffSideBySide",
        "CommitRefresh",
    ] {
        assert!(!labels.contains(&text(key).as_str()));
    }
    output.drop_without_applying_deltas();
}

impl Harness {
    fn refresh(&mut self) {
        for pressed in [true, false] {
            self.render(vec![egui::Event::Key {
                key: egui::Key::F5,
                physical_key: Some(egui::Key::F5),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }])
            .drop_without_applying_deltas();
        }
    }
    fn new() -> Self {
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
        for name in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
            git.environment
                .insert(name.into(), Some("2026-01-01T00:00:00+00:00".into()));
        }
        command(&git, &root, &["init", "--initial-branch=main"]);
        for name in ["one.txt", "two.txt", "other.txt"] {
            fs::write(root.join(name), "base\n").unwrap();
        }
        command(&git, &root, &["add", "."]);
        command(&git, &root, &["commit", "-m", "base"]);
        for (name, value) in [("one.txt", "one\n"), ("two.txt", "two\n")] {
            fs::write(root.join(name), value).unwrap();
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
        let mut h = Self {
            _temp: temp,
            ctx,
            editor,
            activity: Default::default(),
            show_activity: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.editor.initialize(&h.ctx);
        h.until(|e| e.draft_loaded && e.context.is_some() && !e.loading);
        h
    }
    fn render(&mut self, mut events: Vec<egui::Event>) -> egui::FullOutput {
        let focused = !events.iter().any(|event| matches!(event, egui::Event::WindowFocused(false)));
        events.insert(0, egui::Event::ModifiersChanged(self.modifiers));
        self.editor.poll(&self.ctx);
        for activity in self.editor.take_activity() {
            self.activity
                .record_owned(self.editor.path.clone(), activity);
        }
        let ctx = self.ctx.clone();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 1000.),
                )),
                events,
                focused,
                ..Default::default()
            },
            |ui| {
                if self.show_activity {
                    egui::CentralPanel::default().show(ui, |ui| {
                        self.activity.status(ui, None, &self.editor.scheduler)
                    });
                }
                self.editor.show(&ctx, true, |_| {});
            },
        );
        // Released at once: a failed assert while a frame is held must report,
        // not panic again in the texture delta's destructor.
        output.textures_delta.clear();
        output
    }
    fn until(&mut self, ready: impl Fn(&Editor) -> bool) {
        let started = Instant::now();
        loop {
            self.render(vec![]).drop_without_applying_deltas();
            if ready(&self.editor) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(25),
                "{:?}",
                self.editor.status
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn point(&mut self, label: &str) -> egui::Pos2 {
        let out = self.render(vec![]);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let node = &nodes
            .iter()
            .find(|(_, n)| {
                n.label() == Some(label) && n.role() == egui::Role::Button && n.bounds().is_some()
            })
            .unwrap_or_else(|| {
                panic!(
                    "missing {label}: {:?}",
                    nodes
                        .iter()
                        .map(|(_, n)| (n.label(), n.role()))
                        .collect::<Vec<_>>()
                )
            })
            .1;
        assert!(
            !node.is_disabled(),
            "{label} must stay available while another request runs"
        );
        let r = node.bounds().unwrap();
        let p = egui::pos2((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.);
        out.drop_without_applying_deltas();
        p
    }
    fn click(&mut self, label: &str) {
        let p = self.point(label);
        self.render(vec![egui::Event::PointerMoved(p)])
            .drop_without_applying_deltas();
        for pressed in [true, false] {
            self.render(vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: self.modifiers,
            }])
            .drop_without_applying_deltas();
        }
    }
    fn stage(&mut self, name: &str) {
        self.click(&format!("Unstaged · Modified · {name}"));
        self.click(&text("CommitStage"));
    }
    fn submit_commit(&mut self, subject: &str) {
        self.editor.draft.subject = subject.into();
        self.editor.edited();
        assert!(self.editor.commit_reason(false).is_none());
        self.click(&text("Commit"));
        assert!(!self.editor.open, "accepted Commit closes immediately");
        assert!(self.editor.blocks_exit());
    }
    fn git(&self, args: &[&str]) -> String {
        command(&self.editor.git, &self.editor.path, args)
    }
    fn upstream(&mut self) -> PathBuf {
        let remote = self._temp.path().join("upstream.git");
        self.git(&["init", "--bare", remote.to_str().unwrap()]);
        // What `git remote add team <remote>` writes, without another Git start.
        let config = self.editor.path.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "[remote \"team\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/team/*\n",
            remote.to_str().unwrap().replace('\\', "\\\\")
        ));
        fs::write(&config, text).unwrap();
        self.git(&["push", "-u", "team", "main:refs/heads/review/main"]);
        self.activity.set_authentication_helper(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/ShovelAskPass.exe"),
        );
        self.editor.authentication = Some(self.activity.external_authentication());
        self.editor.refresh(&self.ctx);
        self.until(|e| !e.loading && e.push_target().is_some());
        remote
    }
    fn commit_shortcut(&mut self, shift: bool, repeat: bool) {
        self.modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            shift,
            ..Default::default()
        };
        self.render(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat,
            modifiers: self.modifiers,
        }])
        .drop_without_applying_deltas();
        self.render(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: false,
            repeat: false,
            modifiers: self.modifiers,
        }])
        .drop_without_applying_deltas();
        self.modifiers = egui::Modifiers::NONE;
    }
    fn select_all(&mut self) {
        self.modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        for pressed in [true, false] {
            self.render(vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                pressed,
                repeat: false,
                modifiers: self.modifiers,
            }])
            .drop_without_applying_deltas();
        }
        self.modifiers = egui::Modifiers::NONE;
    }
    fn export(&self, scenario: &str) {
        let Some(directory) = std::env::var_os("SHOVEL_QUEUE_PARITY_OUTPUT") else {
            return;
        };
        let directory = PathBuf::from(directory);
        assert!(directory.is_absolute());
        fs::create_dir_all(&directory).unwrap();
        let hex = |bytes: Vec<u8>| bytes.iter().map(|b| format!("{b:02X}")).collect::<String>();
        let files = ["one.txt", "two.txt", "other.txt"]
            .into_iter()
            .map(|name| (name, hex(fs::read(self.editor.path.join(name)).unwrap())))
            .collect::<std::collections::BTreeMap<_, _>>();
        let state = serde_json::json!({
            "head": self.git(&["rev-parse", "HEAD"]),
            "index": self.git(&["ls-files", "--stage", "-z"]),
            "status": self.git(&["status", "--porcelain", "-z"]),
            "worktree": files,
            "config": hex(fs::read(self.editor.path.join(".git/config")).unwrap()),
        });
        fs::write(
            directory.join(format!("{scenario}.json")),
            serde_json::to_vec_pretty(&state).unwrap(),
        )
        .unwrap();
    }
    fn barrier(&self) -> std::sync::mpsc::Sender<()> {
        let context = self.editor.context.as_ref().unwrap();
        let (tx, rx) = mpsc::channel();
        self.editor.scheduler.submit(
            context.repository.identity.fingerprint.clone(),
            shovel_core::case::path_key(&context.repository.common_directory),
            "fixture-barrier".into(),
            Lane::WorkingCopy,
            move || {
                let _ = rx.recv();
                Outcome::Succeeded
            },
            |_| {},
        );
        tx
    }
}
struct HookRelease(PathBuf);
impl Drop for HookRelease {
    fn drop(&mut self) {
        let _ = fs::write(&self.0, "");
    }
}
fn hold_index(h: &Harness) -> HookRelease {
    fs::write(h.editor.path.join(".git/hooks/post-index-change"),
        "#!/bin/sh\nif test ! -f .git/queue-entered; then\n touch .git/queue-entered\n while test ! -f .git/queue-release; do sleep .05; done\nfi\n").unwrap();
    HookRelease(h.editor.path.join(".git/queue-release"))
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn ctrl_shift_enter_commits_and_pushes_the_reviewed_upstream_after_the_window_closes() {
    let mut h = Harness::new();
    let remote = h.upstream();
    h.stage("one.txt");
    h.until(|e| !e.busy);
    let before = h.git(&["rev-parse", "HEAD"]);
    let hook = h.editor.path.join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\ntouch .git/push-entered\nwhile test ! -f .git/push-release; do sleep .05; done\ngit add -- two.txt\n").unwrap();
    let release = HookRelease(h.editor.path.join(".git/push-release"));
    h.modifiers = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
    // Keep Enter held from a press with an empty draft. egui derives repeats
    // from its key-down set, just like the real window integration.
    h.render(vec![egui::Event::Key {
        key: egui::Key::Enter, physical_key: Some(egui::Key::Enter), pressed: true,
        repeat: false, modifiers: h.modifiers,
    }]).drop_without_applying_deltas();
    h.editor.draft.subject = "keyboard commit and push".into();
    h.editor.edited();
    h.commit_shortcut(true, true);
    assert!(h.editor.open && !h.editor.busy, "ignore key repeat");
    h.commit_shortcut(true, false);
    assert!(!h.editor.open && h.editor.blocks_exit());
    h.until(|e| e.path.join(".git/push-entered").exists());
    let created = h.git(&["rev-parse", "HEAD"]);
    assert_ne!(created, before);
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        before
    );
    assert_eq!(h.editor.status, Some(text("ActionStagePushing")));
    drop(release);
    h.until(|e| !e.busy && !e.draft_saving && !e.draft_dirty);
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        created
    );
    assert_eq!(h.git(&["rev-list", "--count", "HEAD"]), "2");
    assert!(h.editor.draft.is_empty() && !h.editor.failed_commit);
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .change(Group::Staged, "two.txt")
            .is_some()
    );
    assert!(
        h.activity
            .summary(&h.editor.path)
            .unwrap()
            .contains(&strings::format("CommitCreatedPushed", &[&created]))
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shift_click_preserves_new_draft_and_reports_a_non_fast_forward_separately() {
    let mut h = Harness::new();
    let remote = h.upstream();
    let external = h.git(&[
        "commit-tree",
        "HEAD^{tree}",
        "-p",
        "HEAD",
        "-m",
        "remote work",
    ]);
    h.git(&[
        "push",
        "team",
        &format!("{external}:refs/heads/review/main"),
    ]);
    h.stage("one.txt");
    h.until(|e| !e.busy);
    h.editor.draft.subject = "local work".into();
    h.editor.edited();
    let barrier = h.barrier();
    h.modifiers = egui::Modifiers::SHIFT;
    h.click(&text("CommitAndPush"));
    h.modifiers = egui::Modifiers::NONE;
    assert!(!h.editor.open && h.editor.blocks_exit());
    h.editor.draft.subject = "next draft".into();
    h.editor.edited();
    drop(barrier);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    let created = h.git(&["rev-parse", "HEAD"]);
    assert_eq!(h.git(&["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "local work");
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        external
    );
    assert_eq!(h.editor.draft.subject, "next draft");
    assert!(!h.editor.failed_commit);
    assert_eq!(h.activity.failure_path(), Some(h.editor.path.as_path()));
    assert!(h.editor.status.as_ref().unwrap().contains(&created));
    assert!(
        h.editor
            .status
            .as_ref()
            .unwrap()
            .contains("Use Push to retry")
    );
    assert!(h.editor.output.contains("[rejected]"));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn amend_confirmation_keeps_the_reviewed_head_and_destination_through_refresh() {
    let mut h = Harness::new();
    let remote = h.upstream();
    let original = h.git(&["rev-parse", "HEAD"]);
    h.editor.amend = true;
    h.editor.draft.subject = "reviewed replacement".into();
    h.editor.edited();
    h.commit_shortcut(true, false);
    assert!(h.editor.confirm_amend.is_some() && !h.editor.busy);
    h.git(&["commit", "--allow-empty", "-m", "external commit"]);
    let external = h.git(&["rev-parse", "HEAD"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| {
        !e.loading && e.context.as_ref().unwrap().repository.head.as_ref() == Some(&external)
    });
    let frame = h.render(vec![]);
    let nodes = &frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    assert!(
        nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|v| v.contains(&original[..8])))
    );
    assert!(nodes.iter().any(|(_, n)| n.value()
        == Some(strings::format("CommitPushTarget", &["team", "review/main"]).as_str())));
    frame.drop_without_applying_deltas();
    h.click(&text("CommitAmendReview"));
    h.until(|e| !e.busy);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), external);
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        original
    );
    assert!(h.editor.failed_commit);
    assert_eq!(h.editor.draft.subject, "reviewed replacement");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn confirmed_amend_and_merge_from_the_editor_preserve_native_parents() {
    let mut h = Harness::new();
    let first = h.git(&["rev-parse", "HEAD"]);
    h.editor.amend = true;
    h.editor.draft.subject = "amended base".into();
    h.editor.edited();
    h.commit_shortcut(false, false);
    assert!(h.editor.confirm_amend.is_some());
    h.click(&text("CommitAmendReview"));
    h.until(|e| !e.busy && !e.draft_saving && !e.draft_dirty);
    let amended = h.git(&["rev-parse", "HEAD"]);
    assert_ne!(first, amended);
    assert!(h.git(&["log", "-1", "--format=%P"]).is_empty());
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "amended base");

    h.git(&["switch", "-c", "side"]);
    fs::write(h.editor.path.join("side"), "side\n").unwrap();
    h.git(&["add", "side"]);
    h.git(&["commit", "-m", "side"]);
    let side = h.git(&["rev-parse", "HEAD"]);
    h.git(&["switch", "main"]);
    h.git(&["merge", "--no-ff", "--no-commit", "side"]);
    let merge_message = fs::read_to_string(h.editor.path.join(".git/MERGE_MSG")).unwrap();
    Arc::make_mut(&mut h.editor.git)
        .environment
        .insert("GIT_EDITOR".into(), Some("true".into()));
    h.editor.activate();
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().unwrap().repository.operations == ["merge"]);
    h.editor.draft.subject = "merge side".into();
    h.editor.draft.description = "reviewed in Local Changes".into();
    h.editor.edited();
    h.commit_shortcut(false, false);
    let review = h.editor.take_continue_request().unwrap();
    let mut operations = crate::operations::Controller::default();
    crate::recovery_ui::submit_continue(
        &mut operations,
        &review.repository,
        &h.editor.git,
        &h.editor.scheduler,
        &h.ctx,
    );
    h.until(|e| !e.scheduler.has_accepted_work());
    operations.poll(&h.ctx);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().unwrap().repository.operations.is_empty());
    assert_eq!(
        h.git(&["log", "-1", "--format=%P"]),
        format!("{amended} {side}")
    );
    assert_eq!(
        h.git(&["log", "-1", "--format=%B"]),
        merge_message.trim_end()
    );
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .repository
            .operations
            .is_empty()
    );
    assert_eq!(h.editor.draft.subject, "merge side");
    assert_eq!(
        fs::read_to_string(h.editor.path.join("one.txt")).unwrap(),
        "one\n"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refresh_reloads_a_draft_after_the_native_lock_is_released() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut h = Harness::new();
    let cancel = Cancellation::default();
    let owner = h.editor.identity.clone().unwrap();
    let text_on_disk = drafts::Text {
        subject: "saved before opening Local Changes".into(),
        description: "description".into(),
    };
    let store = h.editor.store.clone();
    let saved = store.save(&owner, None, &text_on_disk, &cancel).unwrap();
    let draft_path = store
        .directory
        .join(format!("{}.json", drafts::Store::key(&owner)));
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&draft_path)
        .unwrap();
    h.editor = Editor::new(
        h.editor.path.clone(),
        h.editor.git.clone(),
        h.editor.scheduler.clone(),
        store.clone(),
    );
    h.editor.initialize(&h.ctx);
    h.until(|e| e.draft_loaded && !e.loading);
    assert!(h.editor.draft_error.is_some());
    assert!(h.editor.draft.is_empty());
    h.editor.open = false;
    assert!(h.editor.can_retire());
    h.editor.activate();
    drop(lock);

    h.refresh();
    h.until(|e| !e.loading && e.draft_loaded);
    assert_eq!(h.editor.draft, text_on_disk);
    assert!(h.editor.draft_error.is_none());
    let unchanged = store.load(&owner, &cancel).unwrap();
    assert_eq!(unchanged.revision, saved.revision);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refresh_retries_a_failed_save_and_preserves_a_competing_draft() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut h = Harness::new();
    let cancel = Cancellation::default();
    let owner = h.editor.identity.clone().unwrap();
    let store = h.editor.store.clone();
    fs::create_dir_all(&store.directory).unwrap();
    let lock_path = store.directory.join(format!("{}.lock", drafts::Store::key(&owner)));
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(&lock_path)
        .unwrap();
    h.editor.draft.subject = "retry after locking".into();
    h.editor.edited();
    h.editor.flush(&h.ctx);
    h.until(|e| !e.draft_saving);
    assert!(h.editor.draft_dirty && h.editor.draft_error.is_some());
    drop(lock);

    h.refresh();
    h.until(|e| !e.loading && e.draft_loaded && !e.draft_saving);
    assert!(h.editor.draft_error.is_none());
    h.until(|e| !e.draft_dirty);
    let first = store.load(&owner, &cancel).unwrap();
    assert_eq!(first.text.subject, "retry after locking");

    let competing = drafts::Text {
        subject: "saved by a different editor".into(),
        description: String::new(),
    };
    let other = store
        .save(&owner, first.revision.as_deref(), &competing, &cancel)
        .unwrap();
    h.editor.draft.subject = "unsaved local text".into();
    h.editor.edited();
    h.editor.flush(&h.ctx);
    h.until(|e| !e.draft_saving);
    assert!(h.editor.draft_dirty && h.editor.draft_error.is_some());
    h.refresh();
    h.until(|e| !e.loading && e.draft_loaded && !e.draft_saving);
    assert!(h.editor.draft_dirty && h.editor.draft_error.is_some());
    assert_eq!(h.editor.draft.subject, "unsaved local text");
    let preserved = store.load(&owner, &cancel).unwrap();
    assert_eq!(preserved.revision, other.revision);
    assert_eq!(preserved.text, competing);
    assert!(preserved.has_recovery);
    assert!(lock_path.is_file());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn f5_recovers_a_draft_written_before_its_worker_lost_the_result() {
    let mut h = Harness::new();
    let owner = h.editor.identity.clone().unwrap();
    let store = h.editor.store.clone();
    let (written, release) = crate::history_cache::tests::hold_failed_read(store.directory.clone());
    h.editor.draft.subject = "saved exactly once".into();
    h.editor.edited();
    h.editor.flush(&h.ctx);
    written.recv_timeout(Duration::from_secs(5)).unwrap();
    let cancel = Cancellation::default();
    let saved = store.load(&owner, &cancel).unwrap();
    assert_eq!(saved.text, h.editor.draft);
    assert!(h.editor.blocks_exit());
    release.send(()).unwrap();

    h.until(|e| !e.draft_saving);
    assert!(h.editor.draft_dirty && h.editor.draft_error.is_some());
    for pressed in [true, false] {
        h.render(vec![egui::Event::Key {
            key: egui::Key::F5,
            physical_key: Some(egui::Key::F5),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }])
        .drop_without_applying_deltas();
    }
    h.until(|e| !e.loading && e.draft_loaded && !e.draft_dirty);
    assert!(h.editor.draft_error.is_none());
    assert!(!h.editor.blocks_exit());
    let durable = store.load(&owner, &cancel).unwrap();
    assert_eq!(durable.text, saved.text);
    assert_eq!(durable.revision, saved.revision);
    assert!(!durable.has_recovery);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn draft_read_finishing_after_replacement_keeps_typed_text_and_never_adopts_the_foreign_draft() {
    let h = Harness::new();
    let mut editor = Editor::new(
        h.editor.path.clone(),
        h.editor.git.clone(),
        h.editor.scheduler.clone(),
        h.editor.store.clone(),
    );
    editor.owner_fingerprint = h.editor.owner_fingerprint.clone();
    let (started, release) = crate::history_cache::tests::hold_read(editor.store.directory.clone());
    editor.initialize(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while editor.context.is_none() {
        editor.poll(&h.ctx);
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    editor.draft.subject = "typed before the draft load".into();
    editor.edited();
    fs::rename(&editor.path, h._temp.path().join("former")).unwrap();
    fs::create_dir(&editor.path).unwrap();
    h.git(&["init", "-b", "main"]);
    let foreign = identity::read(&editor.path).unwrap();
    let other_text = drafts::Text {
        subject: "foreign draft".into(),
        description: String::new(),
    };
    editor
        .store
        .save(&foreign, None, &other_text, &Cancellation::default())
        .unwrap();
    release.send(()).unwrap();
    while !editor.draft_loaded {
        editor.poll(&h.ctx);
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(editor.draft_dirty && editor.draft_error.is_some());
    assert!(editor.current_context().is_none() && editor.identity.is_none());
    assert_eq!(editor.draft.subject, "typed before the draft load");
    assert_eq!(
        editor
            .store
            .load(&foreign, &Cancellation::default())
            .unwrap()
            .text,
        other_text
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn replacing_the_open_worktree_cannot_send_its_draft_or_stage_request_to_the_new_owner() {
    let mut h = Harness::new();
    let root = h.editor.path.clone();
    let old = h.editor.identity.clone().unwrap();
    h.editor.draft.subject = "Only for the first repository".into();
    h.editor.edited();
    h.editor.flush(&h.ctx);
    h.until(|e| !e.draft_dirty && !e.draft_saving);
    let old_file = h
        .editor
        .store
        .directory
        .join(format!("{}.json", drafts::Store::key(&old)));
    let saved = fs::read(&old_file).unwrap();
    fs::rename(&root, h._temp.path().join("former")).unwrap();
    fs::create_dir(&root).unwrap();
    h.git(&["init", "-b", "main"]);
    fs::write(root.join("different"), b"replacement\n").unwrap();
    h.git(&["add", "different"]);
    let before = h.git(&["ls-files", "--stage"]);
    let fresh = identity::read(&root).unwrap();
    assert_ne!(old, fresh);
    let replacement_draft = drafts::Text {
        subject: "Only for the replacement".into(),
        description: String::new(),
    };
    h.editor
        .store
        .save(&fresh, None, &replacement_draft, &Cancellation::default())
        .unwrap();
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.snapshot_error.is_some());
    assert_eq!(
        h.editor.snapshot_error.as_deref(),
        Some(text("IdentityChanged").as_str())
    );
    assert_eq!(h.editor.context.as_ref().unwrap().repository.identity, old);
    assert_eq!(h.editor.draft.subject, "Only for the first repository");
    h.editor.request_commit(false, &h.ctx);
    h.editor.stage(false, true, &h.ctx);
    assert!(h.editor.scheduler.records().is_empty());
    assert_eq!(h.git(&["ls-files", "--stage"]), before);
    h.editor.draft.description = "unsaved recovery text".into();
    h.editor.edited();

    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.git = Some(h.editor.git.clone());
    app.draft_store = Some(h.editor.store.clone());
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    h.editor.inline = true;
    app.editors.push(h.editor);
    app.open(root, &h.ctx);
    let start = Instant::now();
    while app.tabs[0].loading {
        app.receive(&h.ctx);
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(5));
    }
    app.open_commit();
    assert_eq!(app.editors.len(), 2);
    assert!(
        app.editors[0].open && !app.editors[0].inline && app.editors[0].current_context().is_none()
    );
    assert_eq!(app.editors[0].draft.description, "unsaved recovery text");
    app.editors[1].initialize(&h.ctx);
    while !app.editors[1].draft_loaded || app.editors[1].loading {
        app.receive(&h.ctx);
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.editors[1].draft, replacement_draft);
    assert_eq!(
        app.editors[1]
            .current_context()
            .unwrap()
            .repository
            .identity,
        fresh
    );
    assert_ne!(app.editors[0].recovery_id, app.editors[1].recovery_id);
    assert_eq!(fs::read(old_file).unwrap(), saved);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stage_and_unstage_keep_the_focused_file_while_an_older_full_read_is_held() {
    let mut h = Harness::new();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.stage("one.txt");
    h.until(|e| !e.busy && e.loading);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(h.editor.focused.as_ref().unwrap().group, Group::Staged);
    assert!(
        h.editor
            .selection
            .contains(&(Group::Staged, "one.txt".into()))
    );
    let context = h.editor.current_context().unwrap();
    assert!(context.change(Group::Unstaged, "two.txt").is_some());
    let stale_generation = h.editor.generation;
    let stale = context.clone();
    h.click(&text("CommitUnstage"));
    h.until(|e| {
        !e.busy
            && e.current_context()
                .is_some_and(|c| c.change(Group::Unstaged, "one.txt").is_some())
    });
    assert_eq!(h.git(&["show", ":one.txt"]), "base");
    assert!(
        h.editor
            .selection
            .contains(&(Group::Unstaged, "one.txt".into()))
    );
    assert_eq!(h.editor.focused.as_ref().unwrap().path, "one.txt");
    assert!(h.editor.generation > stale_generation);
    // Both a successful stale event and the cancelled native read must be ignored.
    h.editor
        .sender
        .send(Event::Loaded(stale_generation, Box::new(Ok(stale)), None))
        .unwrap();
    release.send(()).unwrap();
    h.until(|e| !e.loading);
    assert!(h.editor.snapshot_error.is_none());
    assert!(
        h.editor
            .current_context()
            .unwrap()
            .change(Group::Staged, "one.txt")
            .is_none()
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_wider_scan_keeps_successful_target_rows_and_requires_a_fresh_read() {
    let mut h = Harness::new();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.stage("one.txt");
    h.until(|e| !e.busy && e.loading);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let moved = h._temp.path().join("temporarily moved");
    fs::rename(&h.editor.path, &moved).unwrap();
    release.send(()).unwrap();
    h.until(|e| !e.loading && e.snapshot_error.is_some());
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .change(Group::Staged, "one.txt")
            .is_some()
    );
    assert!(!h.editor.working_ready());
    assert!(
        h.editor
            .scheduler
            .records()
            .iter()
            .any(|r| r.outcome == Some(Outcome::Succeeded))
    );
    fs::rename(&moved, &h.editor.path).unwrap();
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.working_ready());
    assert_eq!(h.git(&["show", ":one.txt"]), "one");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn distinct_stage_requests_and_commit_use_owned_index_after_view_closes() {
    let mut h = Harness::new();
    let before = h.editor.context.as_ref().unwrap().repository.head.clone();
    let config = fs::read(h.editor.path.join(".git/config")).unwrap();
    let release = hold_index(&h);
    h.stage("one.txt");
    h.until(|e| e.path.join(".git/queue-entered").exists());
    h.stage("two.txt");
    // The same immutable request coalesces even while the first Stage is running.
    h.editor.stage(false, false, &h.ctx);
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        2
    );
    h.submit_commit("queued commit");
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        3
    );
    assert_eq!(h.git(&["rev-parse", "HEAD"]), before.unwrap());
    drop(release);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "queued commit");
    assert_eq!(h.git(&["show", "HEAD:one.txt"]), "one");
    assert_eq!(h.git(&["show", "HEAD:two.txt"]), "two");
    assert_eq!(h.git(&["show", "HEAD:other.txt"]), "base");
    assert!(h.git(&["status", "--porcelain"]).is_empty());
    assert_eq!(fs::read(h.editor.path.join(".git/config")).unwrap(), config);
    assert!(h.editor.draft.is_empty());
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Succeeded))
            .count(),
        3
    );
    assert!(
        h.activity
            .summary(&h.editor.path)
            .unwrap()
            .contains(&strings::format(
                "CommitCreated",
                &[&h.git(&["rev-parse", "HEAD"])]
            ))
    );
    h.export("stage-commit");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn activity_removes_only_waiting_commit_and_preserves_accepted_stage_and_draft() {
    let mut h = Harness::new();
    let head = h.git(&["rev-parse", "HEAD"]);
    let release = hold_index(&h);
    h.stage("one.txt");
    h.until(|e| e.path.join(".git/queue-entered").exists());
    h.submit_commit("preserve waiting draft");
    h.show_activity = true;
    h.click(&text("CancelWaitingRequest"));
    h.until(|e| {
        e.scheduler
            .records()
            .iter()
            .any(|r| r.outcome == Some(Outcome::Removed))
    });
    assert!(h.editor.busy);
    assert!(h.editor.scheduler.has_accepted_work());
    drop(release);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(h.git(&["show", ":one.txt"]), "one");
    assert_eq!(h.git(&["show", ":two.txt"]), "base");
    assert_eq!(h.editor.draft.subject, "preserve waiting draft");
    let saved = h
        .editor
        .store
        .load(
            &identity::read(&h.editor.path).unwrap(),
            &Cancellation::default(),
        )
        .unwrap();
    assert_eq!(saved.text.subject, "preserve waiting draft");
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Succeeded))
            .count(),
        1
    );
    h.export("removed-commit");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn external_index_change_rejects_commit_and_stops_only_own_waiting_work() {
    let mut h = Harness::new();
    h.git(&["add", "one.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading);
    let head = h.git(&["rev-parse", "HEAD"]);
    let gate = h.barrier();
    h.submit_commit("must remain");
    // Queue another immutable request from this same retained owner.
    let entry = h
        .editor
        .context
        .as_ref()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.path == "two.txt")
        .unwrap()
        .clone();
    h.editor.submit(Action::Stage(vec![entry]), &h.ctx);
    h.git(&["add", "two.txt"]);
    let index = h.git(&["ls-files", "--stage", "-z"]);
    drop(gate);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert!(h.editor.failed_commit);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(h.git(&["ls-files", "--stage", "-z"]), index);
    assert_eq!(h.editor.draft.subject, "must remain");
    let records = h.editor.scheduler.records();
    assert_eq!(
        records
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Failed))
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r.outcome == Some(Outcome::StoppedAfterFailure))
            .count(),
        1
    );
    h.export("external-index");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn distinct_unstage_requests_adopt_only_prior_owned_index() {
    let mut h = Harness::new();
    h.git(&["add", "one.txt", "two.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading);
    let context = h.editor.context.clone().unwrap();
    let head = h.git(&["rev-parse", "HEAD"]);
    let gate = h.barrier();
    for name in ["one.txt", "two.txt"] {
        let entry = context
            .entries
            .iter()
            .find(|e| e.group == Group::Staged && e.path == name)
            .unwrap()
            .clone();
        h.editor.submit(Action::Unstage(vec![entry]), &h.ctx);
    }
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        3
    );
    h.editor.open = false;
    drop(gate);
    h.until(|e| !e.busy);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert!(h.git(&["diff", "--cached", "--name-only"]).is_empty());
    assert_eq!(
        fs::read_to_string(h.editor.path.join("one.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        fs::read_to_string(h.editor.path.join("two.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Succeeded))
            .count(),
        3
    );
    h.export("unstage");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_commit_can_retire_and_activity_reopens_its_durable_draft_and_real_index() {
    exercise_retired_commit(false);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_commit_activity_preserves_the_message_when_another_repo_takes_its_path() {
    exercise_retired_commit(true);
}

fn exercise_retired_commit(replace: bool) {
    use crate::workspace_interaction_tests::{frame, workspace};
    let mut h = Harness::new();
    h.git(&["add", "one.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading);
    h.editor.draft.subject = "retain failed subject".into();
    h.editor.draft.description = "retain failed body".into();
    h.editor.edited();
    fs::write(
        h.editor.path.join(".git/hooks/pre-commit"),
        "#!/bin/sh\necho retired-fixture-failure >&2\nexit 1\n",
    )
    .unwrap();
    let head = h.git(&["rev-parse", "HEAD"]);
    let index = h.git(&["ls-files", "--stage", "-z"]);
    let config = fs::read(h.editor.path.join(".git/config")).unwrap();
    h.editor.request_commit(false, &h.ctx);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert!(h.editor.failed_commit);
    assert!(h.editor.can_retire());
    let root = h.editor.path.clone();
    assert_eq!(h.activity.failure_path(), Some(root.as_path()));
    let ctx = h.ctx.clone();
    let git = h.editor.git.clone();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.draft_store = Some(h.editor.store.clone());
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    app.operations = std::mem::take(&mut h.activity);
    app.editors.push(h.editor);
    app.open(root.clone(), &ctx);
    let start = Instant::now();
    while app.tabs[0].loading {
        app.receive(&ctx);
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    let owner = app.tabs[0].id;
    app.close_tab(owner, &ctx);
    // Add three newer idle closed owners, without reading any other repository.
    app.git = None;
    for mut tab in workspace().tabs {
        tab.id += 100;
        tab.path = h._temp.path().join(format!("unused-cache-{}", tab.id));
        let id = tab.id;
        app.tabs.push(tab);
        app.close_tab(id, &ctx);
    }
    app.git = Some(git.clone());
    assert_eq!(app.retained_tabs.len(), 3);
    assert!(!app.retained_tabs.iter().any(|tab| tab.id == owner));
    assert!(
        app.editors.is_empty(),
        "saved failed editors must not grow without bound"
    );
    assert!(app.tabs.is_empty());
    let parked = h._temp.path().join("parked-original");
    let store = app.draft_store.clone().unwrap();
    let original = identity::read(&root).unwrap();
    let foreign = drafts::Text {
        subject: "replacement draft".into(),
        description: "separate owner".into(),
    };
    let cancel = Cancellation::default();
    if replace {
        fs::rename(&root, &parked).unwrap();
        fs::create_dir(&root).unwrap();
        command(&git, &root, &["init", "--initial-branch=unrelated"]);
        fs::write(root.join("foreign.txt"), b"new repository").unwrap();
        command(&git, &root, &["add", "foreign.txt"]);
        let replacement = identity::read(&root).unwrap();
        assert_ne!(original, replacement);
        store.save(&replacement, None, &foreign, &cancel).unwrap();
    }
    let foreign_index = replace.then(|| command(&git, &root, &["ls-files", "--stage", "-z"]));
    app.activity_open = true;
    app.activity_all = true;
    let mut point = None;
    let mut copy_point = None;
    let mut saw_failure_log = false;
    for _ in 0..3 {
        let mut out = frame(&ctx, &mut app, vec![]);
        // Released at once: the asserts below run while the frame is inspected.
        out.textures_delta.clear();
        for (_, node) in &out.platform_output.accesskit_update.as_ref().unwrap().nodes {
            saw_failure_log |= node
                .label()
                .or_else(|| node.value())
                .is_some_and(|label| label.contains("retired-fixture-failure"));
            let target = if node.label() == Some(text("ReopenCommit").as_str()) {
                &mut point
            } else if node.label() == Some(text("CopySubmittedMessage").as_str()) {
                &mut copy_point
            } else {
                continue;
            };
            assert!(!node.is_disabled());
            let r = node.bounds().unwrap();
            *target = Some(egui::pos2(
                (r.x0 + r.x1) as f32 / 2.,
                (r.y0 + r.y1) as f32 / 2.,
            ));
        }
        out.drop_without_applying_deltas();
    }
    assert!(saw_failure_log, "the failure log survives editor retirement");
    let mut click = |pos| {
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
        let mut copied = None;
        for pressed in [true, false] {
            let out = frame(
                &ctx,
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
            for command in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(value) = command {
                    copied = Some(value.clone());
                }
            }
            out.drop_without_applying_deltas();
        }
        copied
    };
    assert_eq!(
        click(copy_point.unwrap()).as_deref(),
        Some("retain failed subject\n\nretain failed body")
    );
    click(point.expect("completed Activity retains Reopen after editor retirement"));
    assert_eq!(app.tabs[app.selected].path, root);
    let start = Instant::now();
    while app.tabs[app.selected].loading
        || app.tabs[app.selected].view.reopen_commit_owner.is_some()
        || (!replace
            && app
                .editors
                .first()
                .is_none_or(|e| !e.draft_loaded || e.loading))
    {
        app.receive(&ctx);
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    if replace {
        assert!(app.editors.is_empty());
        assert_eq!(
            app.notice.as_deref(),
            Some(text("FailedCommitOwnerUnavailable").as_str())
        );
        assert!(app.tabs[app.selected].view.identity_blocked);
        assert!(app.tabs[app.selected].history.is_none());
        assert_eq!(
            command(&git, &root, &["ls-files", "--stage", "-z"]),
            foreign_index.unwrap()
        );
        assert_eq!(
            fs::read(root.join("foreign.txt")).unwrap(),
            b"new repository"
        );
        assert_eq!(
            store
                .load(&identity::read(&root).unwrap(), &cancel)
                .unwrap()
                .text,
            foreign
        );
        fs::rename(&root, h._temp.path().join("parked-replacement")).unwrap();
        fs::rename(&parked, &root).unwrap();
        assert_eq!(
            store.load(&original, &cancel).unwrap().text.message(),
            "retain failed subject\n\nretain failed body"
        );
        return;
    }
    assert_eq!(app.editors.len(), 1);
    assert!(app.editors[0].open);
    assert_eq!(app.editors[0].draft.subject, "retain failed subject");
    assert_eq!(app.editors[0].draft.description, "retain failed body");
    assert_eq!(command(&git, &root, &["rev-parse", "HEAD"]), head);
    assert_eq!(command(&git, &root, &["ls-files", "--stage", "-z"]), index);
    assert_eq!(fs::read(root.join(".git/config")).unwrap(), config);
    assert_eq!(fs::read(root.join("one.txt")).unwrap(), b"one\n");
    assert_eq!(fs::read(root.join("two.txt")).unwrap(), b"two\n");
    assert!(
        app.editors[0]
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.group == Group::Staged && entry.path == "one.txt")
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn closing_a_tab_during_failed_commit_reopen_leaves_the_editor_closed() {
    let h = Harness::new();
    let root = h.editor.path.clone();
    let owner = identity::read(&root).unwrap().fingerprint;
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.git = Some(h.editor.git.clone());
    app.draft_store = Some(h.editor.store.clone());
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let (started, release) = crate::history_cache::tests::hold_read(root.clone());
    app.reopen_failed_commit(root, owner, &h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(app.tabs[0].view.reopen_commit_owner.is_some());
    app.close_tab(app.tabs[0].id, &h.ctx);
    release.send(()).unwrap();
    let start = Instant::now();
    while app.retained_tabs[0].loading {
        app.receive(&h.ctx);
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(app.tabs.is_empty() && app.editors.is_empty());
    assert!(app.retained_tabs[0].view.reopen_commit_owner.is_none());
}

#[test]
fn retirement_keeps_failed_or_pending_draft_writes_and_unfinished_initialization() {
    let mut h = Harness::new();
    h.editor.open = false;
    assert!(h.editor.can_retire());
    h.editor.draft_loaded = false;
    assert!(
        !h.editor.can_retire(),
        "an unresolved draft load retains its owner"
    );
    h.editor.draft_loaded = true;
    let blocked = h._temp.path().join("blocked-profile");
    fs::write(&blocked, "existing file").unwrap();
    h.editor.store.directory = blocked.clone();
    h.editor.draft.subject = "unsaved text must remain".into();
    h.editor.edited();
    assert!(!h.editor.can_retire());
    h.editor.flush(&h.ctx);
    assert!(!h.editor.can_retire());
    h.until(|e| !e.draft_saving && e.draft_error.is_some());
    assert!(
        !h.editor.can_retire(),
        "failed save/recovery must keep the only in-memory text"
    );
    assert_eq!(h.editor.draft.subject, "unsaved text must remain");
    assert_eq!(fs::read_to_string(blocked).unwrap(), "existing file");
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.editors.push(h.editor);
    app.close(&h.ctx);
    assert!(
        !app.pending_exit && !app.closing && !app.exit_ready,
        "a failed draft write must leave the workspace usable for recovery"
    );
    assert!(app.notice.is_some());
    assert!(app.editors[0].open && !app.editors[0].inline);
}

#[test]
fn recovery_copy_preserves_other_files_and_unlocks_exit_only_for_the_saved_text() {
    let mut h = Harness::new();
    let destination = h._temp.path().join("recovered");
    fs::create_dir(&destination).unwrap();
    let primary = destination.join("Shovel commit message.txt");
    fs::write(&primary, b"keep prior copy").unwrap();
    let blocked = h._temp.path().join("invalid-profile");
    fs::write(&blocked, b"preserve profile").unwrap();
    h.editor.store.directory = blocked.clone();
    let index = fs::read(h.editor.path.join(".git/index")).unwrap();
    h.editor.draft.subject = "First β version".into();
    h.editor.draft.description = "Line one\n\nLine two  ".into();
    h.editor.edited();
    h.editor.flush(&h.ctx);
    h.until(|e| e.draft_problem().is_some());
    h.point(&text("CommitDraftCopy"));
    h.editor.begin_draft_copy(&h.ctx, |_| None);
    h.until(|e| !e.draft_copying);
    assert!(h.editor.blocks_exit());
    assert_eq!(h.editor.status, Some(text("CommitDraftCopyCancelled")));
    let metadata = h.editor.path.join(".git");
    h.editor.begin_draft_copy(&h.ctx, move |_| Some(metadata));
    h.until(|e| !e.draft_copying);
    assert!(h.editor.draft_problem().is_some());
    assert!(
        !h.editor
            .path
            .join(".git/Shovel commit message.txt")
            .exists()
    );
    let (release, wait) = mpsc::channel();
    let first = destination.clone();
    h.editor.begin_draft_copy(&h.ctx, move |_| {
        wait.recv_timeout(Duration::from_secs(8)).unwrap();
        Some(first)
    });
    h.editor.request_leave(Leave::Close, &h.ctx);
    assert!(h.editor.open && h.editor.native_picker_open());
    let earlier = h.editor.draft.message();
    h.editor.draft.description.push_str("\nNew typing");
    h.editor.edited();
    release.send(()).unwrap();
    h.until(|e| !e.draft_copying);
    assert!(h.editor.draft_dirty && h.editor.blocks_exit());
    let contents = || {
        fs::read_dir(&destination)
            .unwrap()
            .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(contents().contains(&earlier));
    h.editor.flush(&h.ctx);
    h.until(|e| e.draft_problem().is_some());
    let final_folder = destination.clone();
    h.editor
        .begin_draft_copy(&h.ctx, move |_| Some(final_folder));
    h.until(|e| !e.draft_copying);
    assert!(!h.editor.draft_dirty && !h.editor.blocks_exit());
    assert!(contents().contains(&h.editor.draft.message()));
    assert_eq!(contents().len(), 3);
    assert_eq!(fs::read(primary).unwrap(), b"keep prior copy");
    assert_eq!(fs::read(blocked).unwrap(), b"preserve profile");
    assert_eq!(fs::read(h.editor.path.join(".git/index")).unwrap(), index);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shutdown_waits_for_required_draft_restore_and_saves_newer_typing_before_exit() {
    let h = Harness::new();
    let identity = h.editor.identity.clone().unwrap();
    let old = drafts::Text {
        subject: "restored subject".into(),
        description: "saved body".into(),
    };
    h.editor
        .store
        .save(
            &identity,
            h.editor.revision.as_deref(),
            &old,
            &Cancellation::default(),
        )
        .unwrap();
    let head = h.git(&["rev-parse", "HEAD"]);
    let index = h.git(&["ls-files", "--stage"]);
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.git = Some(h.editor.git.clone());
    let mut profile = crate::SettingsStore::new(h._temp.path().join("profile"));
    app.settings = profile.load().unwrap();
    app.store = Some(profile);
    let mut editor = Editor::new(
        h.editor.path.clone(),
        h.editor.git.clone(),
        app.scheduler.clone(),
        h.editor.store.clone(),
    );
    editor.read_workers = app.read_workers.clone();
    let (started, release) = crate::history_cache::tests::hold_read(editor.store.directory.clone());
    editor.initialize(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    editor.draft.subject = "newer typing during restore".into();
    editor.draft.description = "Unicode \u{05e9}\u{05dc}\u{05d5}\u{05dd}".into();
    editor.edited();
    let expected = editor.draft.clone();
    app.editors.push(editor);
    app.close(&h.ctx);
    assert!(app.pending_exit && !app.exit_ready);
    assert!(!app.editors[0].draft_loaded);
    assert!(!app.read_workers.cancel_and_drained());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app.exit_ready {
        app.receive(&h.ctx);
        assert!(Instant::now() < deadline, "{:?}", app.notice);
        thread::sleep(Duration::from_millis(3));
    }
    assert!(app.editors[0].draft_loaded);
    assert!(!app.editors[0].draft_dirty && !app.editors[0].draft_saving);
    assert!(app.editors[0].draft_error.is_none());
    let actual = h
        .editor
        .store
        .load(&identity, &Cancellation::default())
        .unwrap();
    assert_eq!(actual.text, expected);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(h.git(&["ls-files", "--stage"]), index);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn text_diff_and_whole_file_stage_work_during_status_scans_and_shift_stages_whole_groups() {
    let mut h = Harness::new();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.editor.refresh(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    h.click("Unstaged · Modified · one.txt");
    h.until(|editor| editor.diff_current);
    assert!(h.editor.loading);
    let output = h.render(vec![]);
    let rows = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label)
            if label.galley.text().ends_with(" - base") || label.galley.text().ends_with(" + one") =>
        {
            Some((label.pos.x, shape.clip_rect.left()))
        }
        _ => None,
    }).collect::<Vec<_>>();
    let controls = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label) => Some(label.galley.text()),
        _ => None,
    }).any(|label| ["DiffIgnoreWhitespace", "DiffWholeFile", "DiffSideBySide", "DiffPreviousHunk", "DiffNextHunk"]
        .iter().any(|key| label == text(key)));
    output.drop_without_applying_deltas();
    assert_eq!(rows.len(), 2);
    assert!(!controls);
    for (x, left) in rows {
        assert!((0. ..=6.).contains(&(x - left)), "diff row was offset from its left edge");
    }
    release.send(()).unwrap();
    h.until(|editor| !editor.loading);

    // The settled diff starts under its header without Git headers.
    h.click("Unstaged · Modified · one.txt");
    h.until(|e| e.diff_current && !e.loading);
    let output = h.render(vec![]);
    let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label) => Some((label.galley.text().to_owned(), egui::Rect::from_min_size(label.pos, label.galley.size()))),
        _ => None,
    }).collect::<Vec<_>>();
    output.drop_without_applying_deltas();
    for header in ["diff --git", "index ", "--- a/", "+++ b/"] {
        assert!(!texts.iter().any(|(text, _)| text.contains(header)), "Git header {header:?} was painted: {texts:?}");
    }
    let hunk = texts.iter().find(|(text, _)| text.contains("@@ -1")).expect("hunk line").1;
    // The file name in the diff header bar, not the file-list row on the left.
    let title = texts.iter().filter(|(text, _)| text == "one.txt").map(|(_, rect)| *rect)
        .max_by(|a, b| a.left().total_cmp(&b.left())).expect("file name in the diff header bar");
    assert!(title.left() > 300., "header bar title sits over the diff: {title:?}");
    let gap = hunk.top() - title.bottom();
    assert!((0. ..=18. + 4.).contains(&gap), "first hunk line starts {gap} px under the header bar");
    let removed = texts.iter().find(|(text, _)| text.ends_with(" - base")).expect("removed line").1;
    let step = removed.top() - hunk.top();
    assert!((17. ..=18. + 6.).contains(&step), "rows are {step} px apart instead of one row height");

    // Shift replaces each staging button and operates on the whole group.
    h.click("Unstaged · Modified · one.txt");
    let normal = h.point(&text("CommitStage"));
    h.modifiers = egui::Modifiers::SHIFT;
    assert_eq!(h.point(&text("CommitStageAll")), normal);
    let output = h.render(vec![]);
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    assert!(
        nodes
            .iter()
            .all(|(_, node)| !matches!(node.label(), Some("Stage" | "Unstage" | "Refresh")))
    );
    output.drop_without_applying_deltas();
    h.click(&text("CommitStageAll"));
    h.until(|editor| editor.working_ready() && !editor.busy);
    assert_eq!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .group(Group::Staged)
            .len(),
        2
    );
    h.click(&text("CommitUnstageAll"));
    h.until(|editor| editor.working_ready() && !editor.busy);
    let context = h.editor.context.as_ref().unwrap();
    assert!(context.group(Group::Staged).is_empty());
    assert_eq!(context.group(Group::Unstaged).len(), 2);
    h.modifiers = egui::Modifiers::NONE;

    // Whole-file Stage remains available during an ordinary status refresh.
    h.until(|e| !e.loading && !e.busy && !e.refresh_pending);
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.editor.refresh(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(h.editor.loading);
    h.stage("one.txt");
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Staged, "one.txt").is_some()));
    assert_eq!(h.git(&["show", ":one.txt"]), "one");
    release.send(()).unwrap();
    h.until(|e| !e.loading);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn previous_and_next_change_move_between_hunks() {
    let mut h = Harness::new();
    // Three hunks, each taller than the pane, so one header is on screen at a time.
    let lines = |changed: &[std::ops::RangeInclusive<usize>]| {
        (1..=300)
            .map(|n| if changed.iter().any(|r| r.contains(&n)) { format!("changed {n}\n") } else { format!("line {n}\n") })
            .collect::<String>()
    };
    fs::write(h.editor.path.join("long.txt"), lines(&[])).unwrap();
    h.git(&["add", "long.txt"]);
    h.git(&["commit", "-m", "long"]);
    fs::write(h.editor.path.join("long.txt"), lines(&[5..=60, 120..=175, 240..=295])).unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "long.txt").is_some()));
    h.click("Unstaged · Modified · long.txt");
    h.until(|editor| editor.diff_current);
    // Which hunk headers are painted, by their old start line.
    let headers = |h: &mut Harness| {
        let output = h.render(vec![]);
        let found = ["@@ -2,", "@@ -117,", "@@ -237,"]
            .map(|header| output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(label) if label.galley.text().contains(header))
            }));
        output.drop_without_applying_deltas();
        found
    };
    let key = |h: &mut Harness, shift: bool| {
        let modifiers = if shift { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
        h.modifiers = modifiers;
        for pressed in [true, false] {
            h.render(vec![egui::Event::Key {
                key: egui::Key::F7,
                physical_key: Some(egui::Key::F7),
                pressed,
                repeat: false,
                modifiers,
            }])
            .drop_without_applying_deltas();
        }
        h.modifiers = egui::Modifiers::NONE;
        h.render(vec![]).drop_without_applying_deltas();
    };
    // The first header sits below the file's metadata rows yet counts as the current hunk.
    assert_eq!(headers(&mut h), [true, false, false]);
    key(&mut h, false);
    assert_eq!(headers(&mut h), [false, true, false], "F7 moves to the second hunk, not past it");
    h.click(&text("DiffNextHunk"));
    h.render(vec![]).drop_without_applying_deltas();
    assert_eq!(headers(&mut h), [false, false, true]);
    key(&mut h, true);
    assert_eq!(headers(&mut h), [false, true, false], "Shift+F7 returns to the previous hunk");
    h.click(&text("DiffPreviousHunk"));
    h.render(vec![]).drop_without_applying_deltas();
    assert_eq!(headers(&mut h), [true, false, false]);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shift_selects_a_file_range_window_focus_controls_its_color_and_select_all_takes_the_focused_list() {
    let mut h = Harness::new();
    for file in ["new.txt", "z-last.txt"] {
        fs::write(h.editor.path.join(file), b"untracked").unwrap();
    }
    h.refresh();
    h.until(|editor| !editor.loading);
    let one = "Unstaged · Modified · one.txt";
    let two = "Unstaged · Modified · two.txt";
    let new = "Untracked · new.txt";
    let last = "Untracked · z-last.txt";

    // Untracked files sort into the Unstaged list by path: new, one, two, z-last.
    h.click(one);
    h.modifiers.shift = true;
    h.click(last);
    assert_eq!(h.editor.selection.len(), 3);
    h.click(two);
    assert_eq!(h.editor.selection.len(), 2);

    h.modifiers.shift = false;
    h.modifiers.ctrl = true;
    h.click(new);
    h.modifiers.shift = true;
    h.click(last);
    assert_eq!(h.editor.selection.len(), 4);
    h.modifiers.shift = false;
    h.click(new);
    assert_eq!(h.editor.selection.len(), 3);
    assert!(!h.editor.selection.contains(&(Group::Untracked, "new.txt".into())));
    assert!(!h.editor.scheduler.has_accepted_work());

    h.modifiers = egui::Modifiers::NONE;
    let points = [h.point(one), h.point(two), h.point(last)];
    let palette = crate::workspace_style::Palette::for_mode(h.ctx.global_style().visuals.dark_mode);
    for focused in [true, false, true] {
        let output = h.render(vec![egui::Event::WindowFocused(focused)]);
        let expected = if focused {
            palette.active_selection
        } else if h.ctx.global_style().visuals.dark_mode {
            palette.selected
        } else {
            egui::Color32::from_gray(96)
        };
        let filled = points.map(|point| output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Rect(rect) if rect.rect.height() == 22.
                && rect.rect.contains(point) && rect.fill == expected)
        }));
        let labels = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text()),
            _ => None,
        }).collect::<Vec<_>>();
        let unstaged = labels.iter().filter(|&&label| label == "Unstaged (4)").count();
        let subgroup = labels.contains(&"Untracked (2)");
        let duplicate = labels.iter().any(|label| label.starts_with("Tracked files"));
        output.drop_without_applying_deltas();
        assert_eq!(filled, [true; 3], "window focus = {focused}");
        assert_eq!(unstaged, 1);
        assert!(!subgroup, "untracked files have no subheading of their own");
        assert!(!duplicate);
    }

    // Select All uses the whole focused file list.
    for file in ["new.txt", "z-last.txt"] {
        fs::remove_file(h.editor.path.join(file)).unwrap();
    }
    let untracked = "extra.txt";
    fs::write(h.editor.path.join(untracked), "untracked").unwrap();
    h.refresh();
    h.until(|editor| !editor.loading);
    h.click("Unstaged · Modified · one.txt");
    h.select_all();
    assert_eq!(h.editor.selection, BTreeSet::from([
        (Group::Unstaged, "one.txt".into()),
        (Group::Unstaged, "two.txt".into()),
        (Group::Untracked, untracked.into()),
    ]));

    h.git(&["add", "one.txt", "two.txt"]);
    h.refresh();
    h.until(|editor| !editor.loading);
    h.click("Staged · Modified · one.txt");
    h.select_all();
    assert_eq!(h.editor.selection, BTreeSet::from([
        (Group::Staged, "one.txt".into()),
        (Group::Staged, "two.txt".into()),
    ]));
    assert_eq!(h.editor.focused.as_ref().unwrap().path, "one.txt");
    assert!(!h.editor.scheduler.has_accepted_work());
}
