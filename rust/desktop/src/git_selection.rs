//! Session-only explicit Git selection. Discovery runs after user selection.
use crate::{Workspace, error_text, strings::text};
use eframe::egui;
use shovel_core::{git::Git, process::Cancellation};
#[cfg(test)]
use std::path::PathBuf;
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    thread,
};
type Selection = Result<Option<Git>, String>;
#[derive(Default)]
pub(super) struct Controller {
    receiver: Option<Receiver<Selection>>,
    #[cfg(test)]
    pub test_choice: Option<Option<PathBuf>>,
}
impl Controller {
    pub fn busy(&self) -> bool {
        self.receiver.is_some()
    }
    fn start(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        let ctx = ctx.clone();
        #[cfg(test)]
        let fixture = self.test_choice.take();
        let picker = crate::file_picker::owned(
            rfd::FileDialog::new()
                .set_title(text("ChooseGitTitle"))
                .add_filter(text("RustGitExecutableFilter"), &["exe"]),
        );
        thread::spawn(move || {
            #[cfg(test)]
            let selected = match fixture {
                Some(path) => path,
                None => picker.pick_file(),
            };
            #[cfg(not(test))]
            let selected = picker.pick_file();
            let result = selected
                .map(|path| {
                    Git::discover(Some(&path), &Cancellation::default()).map_err(error_text)
                })
                .transpose();
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) -> Option<Selection> {
        let receiver = self.receiver.as_ref()?;
        let value = match receiver.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(text("GitErrorStartFailed")),
        };
        self.receiver = None;
        Some(value)
    }
}
impl Workspace {
    pub(super) fn can_choose_git(&self) -> bool {
        self.initialized
            && !self.closing
            && !self.git_selection.busy()
            && !self.scheduler.has_user_work()
            && !self.initialization.busy
            && self
                .tabs
                .iter()
                .chain(self.retained_tabs.iter())
                .all(|t| !t.loading)
            && self.editors.iter().all(|e| e.can_retire())
            && self.stash_views.iter().all(|v| v.can_retire())
            && self.reflog_views.iter().all(|v| v.can_retire())
    }
    pub(super) fn choose_git(&mut self, ctx: &egui::Context) {
        if !self.can_choose_git() {
            self.errors.push(text("RustGitSelectionBusy"));
            return;
        }
        self.auto_fetch.cancel();
        self.notice = Some(text("RustGitSelecting"));
        self.git_selection.start(ctx);
    }
    pub(super) fn poll_git_selection(&mut self, ctx: &egui::Context) {
        if self.git_selection.busy() && !self.auto_fetch.drained() {
            ctx.request_repaint_after(std::time::Duration::from_millis(25));
            return;
        }
        let Some(result) = self.git_selection.poll() else {
            return;
        };
        match result {
            Ok(None) => self.notice = None,
            Err(error) => {
                self.notice = None;
                self.errors.push(error);
            }
            Ok(Some(mut git)) => {
                // Keep the current process environment policy (including isolated
                // test/config environments) when replacing the executable.
                if let Some(current) = &self.git {
                    git.environment = current.environment.clone();
                }
                self.git = Some(Arc::new(git));
                self.tab_markers.reset();
                // Selection is admitted only with retired editors and no user
                // commands. Persisted drafts remain owned by the draft store.
                self.editors.clear();
                self.stash_views.clear();
                self.reflog_views.clear();
                for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
                    tab.view.stale = true;
                    tab.view.validated = None;
                    tab.refresh_again = true;
                    tab.comparison = None;
                    tab.divergence.invalidate();
                    tab.remotes.invalidate();
                    tab.sidebar.invalidate();
                }
                self.notice = None;
                if !self.tabs.is_empty() {
                    self.refresh(ctx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history_view::tests::{Fixture, wait},
        workspace_interaction_tests::{frame, sidebar_click},
    };
    use std::time::{Duration, Instant};
    fn finish(app: &mut Workspace, ctx: &egui::Context) {
        let end = Instant::now() + Duration::from_secs(60);
        while app.git_selection.busy() {
            app.receive(ctx);
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        wait(app, ctx);
    }
    fn select(app: &mut Workspace, ctx: &egui::Context, path: Option<PathBuf>) {
        app.git_selection.test_choice = Some(path);
        sidebar_click(
            ctx,
            app,
            &text("RepositoryMenu"),
            egui::PointerButton::Primary,
        );
        sidebar_click(ctx, app, &text("ChooseGit"), egui::PointerButton::Primary);
        finish(app, ctx);
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn actual_repository_menu_selects_native_git_and_refreshes_without_saving_choice() {
        let f = Fixture::new();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = f.app(&ctx);
        let chosen = f
            .git
            .executable
            .ancestors()
            .map(|p| p.join("cmd/git.exe"))
            .find(|p| p.is_file())
            .unwrap();
        let old = app.git.as_ref().unwrap().clone();
        let config = std::fs::read(f.root.join(".git/config")).unwrap();
        sidebar_click(
            &ctx,
            &mut app,
            &text("RepositoryMenu"),
            egui::PointerButton::Primary,
        );
        assert!(!app.git_selection.busy());
        assert!(Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        frame(
            &ctx,
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        select(&mut app, &ctx, Some(chosen.clone()));
        assert_eq!(app.git.as_ref().unwrap().executable, chosen);
        assert!(!Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        assert!(app.tabs[0].error.is_none());
        assert!(app.tabs[0].history.is_some());
        assert_eq!(std::fs::read(f.root.join(".git/config")).unwrap(), config);
        assert!(
            app.settings.get("GitExecutable").is_none(),
            "selection is session-only in baseline"
        );
        // A real native mutation uses the newly selected Git and original
        // isolated fixture configuration, not any normal user repository.
        let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
        app.operations.submit_remote(
            "RemoteAddSubmit",
            shovel_core::remotes::Action::Add {
                name: "chosen-git".into(),
                location: "../no-contact".into(),
            },
            &snapshot,
            app.git.as_ref().unwrap().clone(),
            &app.scheduler,
            &ctx,
        );
        let end = Instant::now() + Duration::from_secs(60);
        while app.scheduler.has_accepted_work() || app.operations.has_pending(&snapshot.worktree) {
            app.receive(&ctx);
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        app.receive(&ctx);
        wait(&mut app, &ctx);
        assert_eq!(
            f.command(&["remote", "get-url", "chosen-git"], &[]),
            "../no-contact"
        );
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn selecting_git_preempts_only_automatic_fetch_and_waits_before_switching() {
        let f = Fixture::new();
        let remote = f._temp.path().join("origin.git");
        f.command(&["clone", "--bare", ".", remote.to_str().unwrap()], &[]);
        f.command(&["remote", "add", "origin", remote.to_str().unwrap()], &[]);
        let marker = f._temp.path().join("fetch-started");
        let script = f._temp.path().join("upload.sh");
        let slash = |path: &std::path::Path| path.to_string_lossy().replace('\\', "/");
        std::fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\nsleep 60\nexit 1\n", slash(&marker)),
        )
        .unwrap();
        f.command(
            &[
                "config",
                "remote.origin.uploadpack",
                &format!("sh '{}'", slash(&script)),
            ],
            &[],
        );
        let ctx = egui::Context::default();
        let mut app = f.app(&ctx);
        let old = app.git.clone().unwrap();
        app.settings
            .set("AutoFetchEnabled", serde_json::json!(true));
        app.auto_fetch.due_now(f.root.clone());
        let start = Instant::now();
        while !marker.is_file() {
            app.receive(&ctx);
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "real automatic fetch did not start"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!app.auto_fetch.drained());
        assert!(app.scheduler.has_accepted_work());
        assert!(!app.scheduler.has_user_work());
        assert!(app.can_choose_git());
        app.git_selection.test_choice = Some(Some(old.executable.clone()));
        let selected = Instant::now();
        app.choose_git(&ctx);
        app.poll_git_selection(&ctx);
        assert!(app.git_selection.busy());
        assert!(Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        finish(&mut app, &ctx);
        assert!(selected.elapsed() < Duration::from_secs(8));
        assert!(app.auto_fetch.drained());
        assert_eq!(app.operations.background_count(), 1);
        assert!(!Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        assert_eq!(app.git.as_ref().unwrap().executable, old.executable);
        assert!(app.operations.failure_path().is_none());
        assert!(f.command(&["for-each-ref", "refs/remotes"], &[]).is_empty());
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn cancel_and_invalid_selection_preserve_current_git_and_accepted_work_blocks_selection() {
        let f = Fixture::new();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = f.app(&ctx);
        let old = app.git.as_ref().unwrap().clone();
        app.initialized = false;
        app.git_selection.test_choice = Some(None);
        app.choose_git(&ctx);
        assert!(
            !app.git_selection.busy(),
            "startup discovery must not race an explicit choice"
        );
        app.initialized = true;
        crate::workspace_interaction_tests::dismiss_error(&ctx, &mut app);
        select(&mut app, &ctx, None);
        assert!(Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        select(&mut app, &ctx, Some(f.root.join("missing-git.exe")));
        assert!(Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        assert!(app.errors.is_open());
        let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
        let (id, _) = app.scheduler.reserve(
            snapshot.identity.fingerprint.clone(),
            shovel_core::case::path_key(&snapshot.common_directory),
            "held".into(),
            shovel_core::scheduler::Lane::Exclusive,
            |_| {},
        );
        assert!(!app.can_choose_git());
        app.choose_git(&ctx);
        assert!(!app.git_selection.busy());
        assert!(Arc::ptr_eq(app.git.as_ref().unwrap(), &old));
        assert!(app.scheduler.remove_waiting(id));
    }
}
