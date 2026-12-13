//! Opens repositories, tabs, stashes and Local Changes, and hands repositories to external tools.
use super::*;

impl Workspace {
    /// Opens `path` in its tab, or a new one, and selects it; `None` when a new tab would
    /// pass the limit (see [`Self::ensure_tab`]).
    pub(super) fn open(&mut self, path: PathBuf, ctx: &egui::Context) -> Option<usize> {
        let index = self.ensure_tab(path)?;
        if self.tabs[index].view.identity_blocked {
            let path = self.tabs[index].path.clone();
            self.forget_identity(&path);
            self.tabs[index].owner_snapshot = None;
        }
        self.tabs[index].view.identity_blocked = false;
        self.select_tab(index, ctx);
        Some(index)
    }

    /// The tab showing `path`, added when there is none. Every new tab comes through here:
    /// past [`MAX_TABS`](shovel_core::settings::MAX_TABS) open tabs it is refused with a
    /// notice and `None`.
    pub(super) fn ensure_tab(&mut self, path: PathBuf) -> Option<usize> {
        if let Some(index) = self.tabs.iter().position(|t| t.matches_path(&path)) {
            return Some(index);
        }
        if self.tabs.len() >= shovel_core::settings::MAX_TABS {
            self.errors.push(strings::text("TooManyRepositories"));
            return None;
        }
        if let Some(index) = self
            .retained_tabs
            .iter()
            .position(|t| t.matches_path(&path))
        {
            let mut owner = self.retained_tabs.remove(index);
            if owner.view.watch.as_ref().is_none_or(|watch| !watch.available())
                && !owner.view.identity_blocked
            {
                // The cached page can display immediately while observation resumes.
                owner.view.stale = owner.history.is_some();
            }
            self.tabs.push(owner);
            self.update_tab_names();
            return Some(self.tabs.len() - 1);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab {
            id,
            path,
            qualified_name: None,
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
        });
        self.update_tab_names();
        Some(self.tabs.len() - 1)
    }

    pub(super) fn pick_repository(&mut self, ctx: &egui::Context) {
        let picker = file_picker::owned(rfd::FileDialog::new());
        self.begin_repository_picker(ctx, move || picker.pick_folder());
    }

    pub(super) fn begin_repository_picker(
        &mut self,
        ctx: &egui::Context,
        pick: impl FnOnce() -> Option<PathBuf> + Send + 'static,
    ) {
        if self.repository_picker.is_some() || self.closing || self.pending_exit {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.repository_picker = Some(receiver);
        let lease = self.read_workers.start_required();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _lease = lease;
            let _ = sender.send(pick());
            ctx.request_repaint();
        });
    }

    /// A bare handoff reported as [`Event::ToolFinished`]; Open In uses [`Self::open_tool`].
    #[cfg(test)]
    pub(super) fn begin_tool_handoff(
        &self,
        ctx: &egui::Context,
        launch: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        let lease = self.read_workers.start_required();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _lease = lease;
            let _ = tx.send(Event::ToolFinished(launch()));
            ctx.request_repaint();
        });
    }

    /// Open In and Console. A launch already starting for the same tool and
    /// repository absorbs repeated requests.
    pub(super) fn open_tool(&mut self, kind: &'static str, path: PathBuf, ctx: &egui::Context) {
        let settings = self.settings.clone();
        let root = path.clone();
        self.open_tool_with(kind, path, ctx, move || {
            repository_tools::launch(kind, &root, &settings)
        });
    }

    /// The launch runs on a worker that holds exit like any handoff. A started
    /// process is then waited on by its own thread, which does not hold exit:
    /// the tool is the user's, and Shovel never ends it.
    pub(crate) fn open_tool_with(
        &mut self,
        kind: &'static str,
        path: PathBuf,
        ctx: &egui::Context,
        launch: impl FnOnce() -> Result<repository_tools::Handoff, String> + Send + 'static,
    ) -> bool {
        let Some(id) = self.operations.tools.begin(kind, &path) else {
            return false;
        };
        let lease = self.read_workers.start_required();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut result = launch();
            let child = result.as_mut().ok().and_then(|handoff| handoff.child.take());
            let _ = tx.send(Event::ToolLaunched(Box::new(repository_tools::Launched {
                id,
                kind,
                path,
                watched: child.is_some(),
                result,
            })));
            ctx.request_repaint();
            drop(lease);
            if let Some(mut child) = child {
                let code = child.wait().ok().and_then(|status| status.code());
                let _ = tx.send(Event::ToolExited(id, code));
                ctx.request_repaint();
            }
        });
        true
    }

    /// An external tool may still be running Git: an untracked handoff, or a console still open.
    pub(super) fn tools_opened(&self) -> bool {
        self.external_tools_opened || self.operations.tools.consoles_open()
    }

    pub(super) fn tool_launched(&mut self, launched: repository_tools::Launched) {
        self.operations.tools.launched(launched.id);
        let handoff = match launched.result {
            Ok(handoff) => handoff,
            Err(error) => {
                self.tool_error = Some(error);
                return;
            }
        };
        let tracked = handoff.tracked && launched.watched;
        // Only a console whose end Shovel sees stops counting once it closes;
        // an editor may keep running Git in another instance.
        self.external_tools_opened |= !tracked;
        self.updater.tool_opened();
        let sequence = self.operations.record_tool(
            launched.path.clone(),
            repository_tools::label(launched.kind),
            handoff.command,
            launched.watched,
            tracked,
        );
        if launched.watched {
            self.operations.tools.watch(
                launched.id,
                repository_tools::Session {
                    kind: launched.kind,
                    path: launched.path,
                    sequence,
                    tracked,
                },
            );
        }
    }

    pub(super) fn open_stashes(&mut self, selected: Option<String>) {
        let Some(git) = self.git.clone() else {
            return;
        };
        let Some(history) = self
            .tabs
            .get(self.selected)
            .and_then(|t| t.history.as_ref())
        else {
            return;
        };
        let snapshot = history.snapshot.clone();
        let mut view = if let Some(index) = self
            .stash_views
            .iter()
            .position(|v| v.path == snapshot.worktree)
        {
            let mut view = self.stash_views.remove(index);
            view.activate(&snapshot);
            view
        } else {
            stashes::View::new(snapshot, git).with_read_workers(self.read_workers.clone())
        };
        if let Some(hash) = selected {
            view.focus(hash);
        }
        self.stash_views.push(view);
        for view in self.stash_views.iter_mut().rev().skip(3) {
            view.release_cache();
        }
    }

    pub(super) fn reopen_failed_commit(&mut self, path: PathBuf, owner: String, ctx: &egui::Context) {
        if self.git.is_none() || self.closing || self.pending_exit || self.confirm_exit_without_save
        {
            return;
        }
        if self.tabs.iter().chain(&self.retained_tabs).any(|tab| {
            tab.matches_path(&path)
                && (tab.view.identity_blocked
                    || tab.observed_snapshot().is_some_and(|snapshot| {
                        !snapshot.identity.matches_recorded_fingerprint(&owner)
                    }))
        }) {
            self.errors.push(strings::text("FailedCommitOwnerUnavailable"));
            return;
        }
        let Some(index) = self.ensure_tab(path) else {
            return;
        };
        self.tabs[index].view.reopen_commit_owner = Some(owner);
        self.select_tab(index, ctx);
    }

    pub(super) fn open_commit(&mut self) {
        let Some(tab) = self.tabs.get(self.selected) else {
            return;
        };
        if tab.view.identity_blocked {
            if let Some(error) = &tab.error {
                self.errors.push(error.clone());
            }
            return;
        }
        let expected = tab
            .observed_snapshot()
            .map(|s| s.identity.fingerprint.clone())
            .or_else(|| self.known_identity(&tab.path));
        let tab = &mut self.tabs[self.selected];
        let inline = self.settings.commit_in_workspace();
        let observed_recently = tab
            .view
            .watch
            .as_ref()
            .is_some_and(|watch| watch.available())
            && tab
                .view
                .validated
                .is_some_and(|time| time.elapsed().as_secs() < 30);
        self.editors.retain(|editor| {
            !(tab.matches_path(&editor.path)
                && !editor.matches_owner(expected.as_deref())
                && editor.can_retire())
        });
        // A draft from the old repository can remain open for copying. A
        // deliberately reopened replacement receives its own editor and draft.
        for editor in &mut self.editors {
            if tab.matches_path(&editor.path) && !editor.matches_owner(expected.as_deref()) {
                editor.block_repository(&strings::text("IdentityChanged"));
                editor.detach_replaced();
            }
        }
        if let Some(editor) = self.editors.iter_mut().find(|editor| {
            tab.matches_path(&editor.path) && editor.matches_owner(expected.as_deref())
        }) {
            if inline && !editor.open && (!observed_recently || editor.current_context().is_none()) {
                editor.external_changed();
            }
            if let Some(rows) = self.tab_markers.preview_rows(tab) {
                editor.seed_preview(rows);
            }
            tab.local_changes = inline;
            editor.inline = inline;
            editor.activate();
            return;
        }
        if let (Some(git), Some(store)) = (&self.git, &self.draft_store) {
            let mut editor = commit::Editor::new(
                tab.path.clone(),
                git.clone(),
                self.scheduler.clone(),
                store.clone(),
            );
            tab.local_changes = inline;
            editor.inline = inline;
            editor.read_workers = self.read_workers.clone();
            editor.owner_fingerprint = expected;
            // A watched history read that recently confirmed these directories
            // spares the first scan its rev-parse; the scan still re-reads the
            // on-disk identity, refs and status before using them.
            if observed_recently && !tab.view.stale {
                editor.verified_directories = tab.observed_snapshot().map(history_cache::metadata);
            }
            if let Some(rows) = self.tab_markers.preview_rows(tab) {
                editor.seed_preview(rows);
            }
            editor.authentication = Some(self.operations.external_authentication());
            editor.progress = Some(self.operations.progress.clone());
            editor.restore_layout(&self.settings);
            editor.apply_preferences(&self.settings);
            self.editors.push(editor);
        }
    }

    pub(super) fn inline_editor(&self) -> Option<usize> {
        let tab = self
            .tabs
            .get(self.selected)
            .filter(|tab| tab.local_changes)?;
        self.editors
            .iter()
            .position(|editor| editor.inline && editor.open && tab.owns_editor(editor))
    }

    pub(super) fn show_history(&mut self, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.get_mut(self.selected) {
            tab.view.reopen_commit_owner = None;
            if std::mem::take(&mut tab.local_changes) {
                self.sync_inline_editor(ctx);
            }
        }
    }

    pub(super) fn sync_inline_editor(&mut self, ctx: &egui::Context) {
        let target = self.tabs.get(self.selected).filter(|tab| tab.local_changes);
        for editor in &mut self.editors {
            if editor.inline
                && editor.open
                && !editor.exit_prompt_open()
                && target.is_none_or(|tab| !tab.owns_editor(editor))
            {
                editor.suspend(ctx);
                editor.save_layout(&mut self.settings);
                self.preferences_dirty = true;
            }
        }
        if target.is_some() && self.inline_editor().is_none() {
            self.open_commit();
        }
    }
}
