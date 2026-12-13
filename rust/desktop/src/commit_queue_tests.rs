//! Shared harness for Local Changes queue tests. The tests live in the child
//! modules below, one per feature.
use super::*;
use shovel_core::process::{self, Lifetime};
use crate::workspace_interaction_tests::released;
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
                self.editor.show(&ctx, true, None::<fn(&egui::Context)>);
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
            // A hang guard, not a speed check: Commit+Push starts many Git processes (testing.md).
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "{:?}",
                self.editor.status
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn point(&mut self, label: &str) -> egui::Pos2 {
        let out = released(self.render(vec![]));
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
        egui::pos2((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.)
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
            crate::test_askpass(),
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

/// Git processes Local Changes starts to open, stage a file and commit it, each counted until
/// nothing runs for 300 ms. Prints `GIT-STARTS` lines; compare them between releases.
#[test]
#[ignore = "measurement: counts every Git process the process starts; run alone with --nocapture"]
fn measure_git_starts_to_stage_and_commit() {
    let settle = |h: &mut Harness| {
        let mut quiet = Instant::now();
        let started = Instant::now();
        while quiet.elapsed() < Duration::from_millis(300) {
            assert!(started.elapsed() < Duration::from_secs(60), "never settled: {:?}", h.editor.status);
            h.render(vec![]).drop_without_applying_deltas();
            if h.editor.busy || h.editor.loading || h.editor.blocks_exit() || !h.editor.scheduler.active_records().is_empty() {
                quiet = Instant::now();
            }
            thread::sleep(Duration::from_millis(5));
        }
    };
    let before = process::started();
    let mut h = Harness::new();
    settle(&mut h);
    let mut lines = vec![format!("GIT-STARTS open Local Changes: {}", process::started() - before)];
    let before = process::started();
    h.stage("one.txt");
    settle(&mut h);
    lines.push(format!("GIT-STARTS stage one file: {}", process::started() - before));
    let before = process::started();
    h.submit_commit("measured commit");
    settle(&mut h);
    lines.push(format!("GIT-STARTS commit: {}", process::started() - before));
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "measured commit");
    println!("{}", lines.join("\n"));
}

#[path = "commit_queue_view_tests.rs"]
mod view_tests;
#[path = "commit_message_tests.rs"]
mod message_tests;
#[path = "commit_queue_push_tests.rs"]
mod push_tests;
#[path = "commit_queue_draft_tests.rs"]
mod draft_tests;
#[path = "commit_queue_index_tests.rs"]
mod index_tests;
#[path = "commit_queue_retire_tests.rs"]
mod retire_tests;
#[path = "commit_line_staging_tests.rs"]
mod line_staging_tests;
#[path = "commit_file_view_tests.rs"]
mod file_view_tests;
#[path = "commit_file_timing_tests.rs"] mod file_timing_tests;
#[path = "commit_instant_tests.rs"] mod instant_tests;
