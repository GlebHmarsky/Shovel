//! Shared harness for the Commit file menu tests. The tests live in the child
//! modules below, one per feature.
use super::*;
use shovel_core::process::{self, Lifetime};
use crate::workspace_interaction_tests::released;
use std::fs;

struct Harness {
    _temp: tempfile::TempDir,
    ctx: egui::Context,
    editor: Editor,
    copied: Vec<String>,
}
impl Harness {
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
        fs::write(root.join("file.txt"), "base\n").unwrap();
        fs::write(root.join("other.txt"), "keep\n").unwrap();
        cmd(&["add", "file.txt", "other.txt"]);
        cmd(&["commit", "-m", "base"]);
        fs::write(root.join("file.txt"), "staged\n").unwrap();
        cmd(&["add", "file.txt"]);
        fs::write(root.join("file.txt"), "worktree\n").unwrap();
        fs::write(root.join("other.txt"), "keep changed\n").unwrap();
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
            copied: vec![],
        };
        h.until(|e| e.draft_loaded && e.context.is_some() && !e.loading);
        h
    }
    fn render(&mut self, mut events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = self.ctx.clone();
        self.editor.poll(&ctx);
        let modifiers = events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::Key { modifiers, .. }
                | egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let mut out = ctx.run_ui(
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
        out.textures_delta.clear();
        for command in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.push(text.clone());
            }
        }
        out
    }
    fn until(&mut self, ready: impl Fn(&Editor) -> bool) {
        let start = Instant::now();
        loop {
            self.render(vec![]).drop_without_applying_deltas();
            if ready(&self.editor) {
                return;
            }
            // A hang guard, not a speed check: a stash or discard starts many Git
            // processes and takes over 25 s on a loaded machine (testing.md).
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "{:?}",
                self.editor.status
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn point(&mut self, label: &str) -> egui::Pos2 {
        let out = released(self.render(vec![]));
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let n = nodes
            .iter()
            .filter(|(_, n)| {
                n.role() == egui::Role::Button && n.label() == Some(label) && n.bounds().is_some()
            })
            .min_by(|(_, a), (_, b)| a.bounds().unwrap().y0.total_cmp(&b.bounds().unwrap().y0))
            .unwrap_or_else(|| {
                panic!(
                    "missing {label}: {:?}",
                    nodes
                        .iter()
                        .map(|(_, n)| (n.role(), n.label(), n.value()))
                        .collect::<Vec<_>>()
                )
            });
        let r = n.1.bounds().unwrap();
        egui::pos2((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.)
    }
    fn click_at(&mut self, point: egui::Pos2, button: egui::PointerButton) {
        self.render(vec![egui::Event::PointerMoved(point)])
            .drop_without_applying_deltas();
        for pressed in [true, false] {
            self.render(vec![egui::Event::PointerButton {
                pos: point,
                button,
                pressed,
                modifiers: Default::default(),
            }])
            .drop_without_applying_deltas();
        }
    }
    fn click(&mut self, label: &str) {
        let point = self.point(label);
        self.click_at(point, egui::PointerButton::Primary);
    }
    fn menu(&mut self) {
        // A partially staged path has distinct accessible names in the two lists.
        let point = self.point("Unstaged · Modified · file.txt");
        self.click_at(point, egui::PointerButton::Secondary);
        assert!(self.editor.file_menu.is_some());
        self.render(vec![]).drop_without_applying_deltas();
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.render(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }])
            .drop_without_applying_deltas();
        }
    }
}

#[path = "commit_file_menu_inspect_tests.rs"]
mod inspect_tests;
#[path = "commit_file_menu_patch_tests.rs"]
mod patch_tests;
#[path = "commit_file_menu_shell_tests.rs"]
mod shell_tests;
#[path = "commit_file_menu_review_tests.rs"]
mod review_tests;
#[path = "commit_file_menu_tool_tests.rs"]
mod tool_tests;
