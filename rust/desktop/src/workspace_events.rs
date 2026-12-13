//! Applies background results (history, Git, settings, workers) to the workspace each frame.
use super::*;

impl Workspace {
    /// Applies the startup read: settings, look, Git and the saved tabs.
    pub(super) fn initialize(
        &mut self,
        settings: Settings,
        store: SettingsStore,
        git: Result<Git, String>,
        notice: Option<String>,
        ctx: &egui::Context,
    ) {
        self.settings = settings;
        self.refresh_avatar_sources(ctx);
        self.draft_store = Some(shovel_core::drafts::Store {
            directory: store.path().parent().unwrap().join("CommitDrafts"),
        });
        self.store = Some(store);
        self.initialized = true;
        if let Some(notice) = notice {
            self.errors.push(notice);
        }
        ui_scale::set(ctx, self.settings.ui_scale() as f32);
        self.restore_window_layout = true;
        theme(ctx, &self.settings);
        match git {
            Ok(git) => self.git = Some(Arc::new(git)),
            Err(error) => self.errors.push(error),
        }
        let paths = self.settings.repositories();
        for path in paths {
            let id = self.next_id;
            self.next_id += 1;
            self.tabs.push(Tab {
                qualified_name: None,
                id,
                path,
                local_changes: false,
                history: None,
                owner_snapshot: None,
                divergence: Default::default(),
                remotes: Default::default(),
                sidebar: Default::default(),
                rows: None,
                selected: None,
                view: history_view::State::restored(),
                loading: false,
                refresh_again: false,
                locating: None,
                scroll_selected: false,
                error: None,
                comparison: None,
            });
        }
        self.update_tab_names();
        self.selected = self
            .settings
            .get("SelectedRepositoryPath")
            .and_then(serde_json::Value::as_str)
            .and_then(|p| {
                self.tabs
                    .iter()
                    .position(|t| Self::same_path(&t.path, std::path::Path::new(p)))
            })
            .unwrap_or(0);
        self.refresh(ctx);
        self.restore_startup_preview(ctx);
    }

    pub(super) fn receive(&mut self, ctx: &egui::Context) {
        self.sync_inspector_layouts(false);
        if !self.closing
            && !self.pending_exit
            && !self.confirm_exit_without_save
            && !self.exit_ready
        {
            self.read_workers.resume();
            self.updater.resume();
        }
        self.sync_ui_scale(ctx);
        self.poll_git_selection(ctx);
        self.poll_repository_changes(ctx);
        self.observe_own_runs(ctx);
        if let Some(result) = self
            .repository_picker
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(path) => Some(path),
                Err(mpsc::TryRecvError::Disconnected) => Some(None),
                Err(mpsc::TryRecvError::Empty) => None,
            })
        {
            self.repository_picker = None;
            if let Some(path) = result {
                self.open(path, ctx);
            }
        }
        // Keep the displayed rows and popup anchors together until the user dismisses the menu.
        let protected_owner = self
            .tabs
            .get(self.selected)
            .filter(|_| !self.pending_exit && !self.closing && egui::Popup::is_any_open(ctx))
            .map(|tab| tab.id);
        let mut avatar_sources_changed = false;
        let mut deferred = std::mem::take(&mut self.deferred_history);
        while let Some(event) = deferred
            .pop_front()
            .or_else(|| self.receiver.try_recv().ok())
        {
            let owner = match &event {
                Event::Loaded(id, ..)
                | Event::Remotes(id, ..)
                | Event::Filtered(id, ..)
                | Event::Rows(id, ..)
                | Event::RowsDone(id, ..)
                | Event::RowCount(id, ..)
                | Event::Preview(id, ..)
                | Event::InitialHistory(id, ..) => Some(*id),
                Event::Failed(id, _, failure) if !failure.identity => Some(*id),
                _ => None,
            };
            if owner.is_some() && owner == protected_owner {
                self.deferred_history.push_back(event);
                continue;
            }
            match event {
                Event::ToolFinished(result) => {
                    if result.is_ok() {
                        self.external_tools_opened = true;
                        self.updater.tool_opened();
                    }
                    self.tool_error = result.err();
                }
                Event::ToolLaunched(launched) => self.tool_launched(*launched),
                Event::ToolExited(id, code) => {
                    if let Some(session) = self.operations.tools.exited(id) {
                        self.operations.finish_tool(session, code);
                    }
                }
                Event::PreferencesSaved(store, mut saved, result, scale_revision) => {
                    self.store = Some(*store);
                    self.saving = false;
                    if let Err(error) = result {
                        if let Some(dialog) = &mut self.settings_dialog {
                            dialog.saving = false;
                            dialog.error = Some(error);
                        }
                    } else {
                        if ui_scale::revision(ctx) != scale_revision {
                            saved.set("UiScale", serde_json::json!(ui_scale::current(ctx)));
                            self.preferences_dirty = true;
                        }
                        for key in settings_ui::KEYS {
                            if let Some(value) = saved.get(key) {
                                self.settings.set(*key, value.clone());
                            }
                        }
                        self.settings_dialog = None;
                        self.apply_preferences(ctx);
                    }
                }
                Event::RevealFile(path, hash) => {
                    if let Some(index) = self.open(path, ctx) {
                        self.tabs[index].view.pending_file_reveal = Some(hash);
                    }
                }
                Event::RestoreHistorical(review) => {
                    if let Some(git) = &self.git {
                        let snapshot = review.source.repository.clone();
                        self.operations.submit_repository_action("HistoricalRestore", shovel_core::repository_actions::Action::HistoricalRestore(review), &snapshot, git.clone(), &self.scheduler, ctx);
                    }
                }
                Event::Initialized(settings, store, git, notice) => {
                    self.initialize(*settings, *store, git, notice, ctx);
                }
                Event::Preview(id, generation, preview) => {
                    if !self.closing
                        && let Some(preview) = preview
                        && let Some(tab) = self.tabs.get_mut(self.selected)
                        && tab.id == id
                        && tab.view.generation == generation
                        && tab.rows.is_none()
                        && tab.history.is_none()
                        && tab.owner_snapshot.is_none()
                        && tab.error.is_none()
                        && !tab.view.identity_blocked
                    {
                        tab.apply_preview(*preview);
                    }
                }
                Event::InitialHistory(id, generation, rows) => {
                    if !self.closing
                        && !self.pending_exit
                        && let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id)
                        && tab.view.generation == generation
                        && tab.loading
                        && tab.rows.is_none()
                        && tab.observed_snapshot().is_none()
                        && !tab.view.external_history_change
                        && !tab.view.identity_blocked
                    {
                        tab.show_initial_history(*rows);
                    }
                }
                Event::SubmoduleOpened(owner, parent, result) => {
                    if self.closing {
                        continue;
                    }
                    let opened = match result {
                        Ok(path) => {
                            let selected = self.tabs.get(self.selected).is_some_and(|t| t.id == owner);
                            let index = if selected {
                                self.open(path.clone(), ctx)
                            } else {
                                self.ensure_tab(path.clone())
                            };
                            if let Some(index) = index {
                                self.tabs[index].sidebar.set_superproject(&path, Some(&parent));
                                if !selected {
                                    self.remember_tabs();
                                }
                            }
                            // Refused past the tab limit, with its notice.
                            index.ok_or_else(|| strings::text("TooManyRepositories"))
                        }
                        Err(error) => {
                            self.errors.push(error.clone());
                            Err(error)
                        }
                    };
                    if let Err(error) = opened {
                        self.operations.record_local(parent, error, String::new(), None);
                    }
                }
                Event::Remotes(id, generation, remotes) => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id && t.view.generation == generation)
                    {
                        tab.remotes.prefetch(remotes);
                    }
                }
                Event::Loaded(id, generation, read, first) => {
                    let Some(owner_path) = self
                        .tabs
                        .iter()
                        .chain(self.retained_tabs.iter())
                        .find(|t| t.id == id && t.view.generation == generation)
                        .map(|t| t.path.clone())
                    else {
                        continue;
                    };
                    // A pause found while Shovel's own run passes through it stays hidden.
                    if !self.admit_read(id, read.snapshot(), ctx) {
                        continue;
                    }
                    let snapshot = read.snapshot();
                    self.remember_identity(&owner_path, &snapshot.identity.fingerprint);
                    let shown = self.tabs.get(self.selected).is_some_and(|tab| tab.id == id);
                    if shown {
                        self.remember_recent_repository(&owner_path);
                    }
                    let mut reopen_inline = false;
                    let mut reopen_failed = false;
                    for editor in &mut self.editors {
                        if (Self::same_path(&editor.path, &owner_path)
                            || Self::same_path(&editor.path, &snapshot.worktree))
                            && !editor.accept_identity(&snapshot.identity)
                        {
                            reopen_inline |= editor.inline && editor.open;
                            editor.detach_replaced();
                        }
                    }
                    if let Some(git) = &self.git {
                        self.operations.resolve_initialization(
                            &owner_path,
                            Ok(snapshot),
                            git,
                            &self.scheduler,
                            ctx,
                        );
                    }
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id)
                    {
                        for view in &mut self.stash_views {
                            if view.path == snapshot.worktree {
                                view.observe(snapshot);
                            }
                        }
                        for view in &mut self.reflog_views {
                            if view.path == snapshot.worktree {
                                view.observe(snapshot);
                            }
                        }
                        if let Some(expected) = tab.view.reopen_commit_owner.take() {
                            reopen_failed =
                                snapshot.identity.matches_recorded_fingerprint(&expected);
                            if !reopen_failed {
                                reopen_inline = false;
                                self.errors.push(strings::text("FailedCommitOwnerUnavailable"));
                            }
                        }
                        let watch_mismatch = tab.view.watch.as_ref().is_some_and(|watch| {
                            !watch.covers(&snapshot.identity.fingerprint)
                        });
                        tab.view.filter.loaded();
                        tab.publish_history(read, first);
                        if tab.view.filter.filtered() {
                            tab.update_lane_color();
                        }
                        if tab.view.external_history_change {
                            tab.view.stale = true;
                        }
                        let prewarmed = std::mem::take(&mut tab.view.prewarm);
                        if watch_mismatch {
                            tab.view.watch = None;
                            tab.view.stale = true;
                            tab.refresh_again = true;
                        }
                        if !self.closing
                            && !self.pending_exit
                            && !self.confirm_exit_without_save
                            && let (Some(git), Some(history)) = (&self.git, &tab.history)
                        {
                            tab.divergence.start(
                                git.clone(),
                                &history.snapshot,
                                ctx,
                                &self.read_workers,
                            );
                            tab.remotes.start(
                                git.clone(),
                                &history.snapshot,
                                ctx,
                                &self.read_workers,
                            );
                            tab.sidebar.start(
                                git.clone(),
                                &history.snapshot,
                                ctx,
                                &self.read_workers,
                            );
                            if prewarmed && shown {
                                prime_comparison(tab, git, &self.settings, &self.read_workers, ctx);
                            }
                        }
                        // Startup warm-up prepares a background tab only to its first
                        // screen; the rest is read once the tab is shown.
                        if prewarmed && !shown {
                            tab.view.tier = tab_memory::Tier::Idle;
                            tab.keep_first_screen();
                        }
                    }
                    if !self.closing
                        && !self.pending_exit
                        && !self.confirm_exit_without_save
                        && self.tabs.get(self.selected).is_some_and(|tab| {
                            tab.id == id && (reopen_failed || reopen_inline && tab.local_changes)
                        })
                    {
                        self.open_commit();
                    }
                    self.finish_locating(id, ctx);
                }
                Event::Filtered(id, generation, rows) => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id && t.view.generation == generation)
                    {
                        if tab.view.external_history_change {
                            tab.view.filter.interrupted();
                            tab.loading = false;
                        } else {
                            tab.publish_filtered_rows(*rows);
                        }
                    }
                }
                Event::Rows(id, stream, segment) => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id)
                        && let Some(rows) = &mut tab.rows
                        && rows.stream == stream
                        && rows.streaming
                    {
                        rows.append(*segment);
                        tab.rows_arrived();
                        tab.estimate_cache();
                    }
                }
                Event::RowCount(id, stream, count) => {
                    if let Some(rows) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id)
                        .and_then(|tab| tab.rows.as_mut())
                        .filter(|rows| rows.stream == stream && rows.streaming)
                    {
                        rows.expected = Some(count);
                    }
                }
                Event::RowsDone(id, stream, result) => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id)
                        && let Some(rows) = &mut tab.rows
                        && rows.stream == stream
                        && rows.streaming
                    {
                        rows.finish(result);
                        tab.rows_arrived();
                        tab.estimate_cache();
                        self.finish_locating(id, ctx);
                    }
                }
                Event::Message(id, hash, message) => {
                    if let Some(tab) = self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()).find(|t| t.id == id)
                        && tab.view.message.as_ref().is_some_and(|(read, _)| *read == hash)
                    {
                        // A failed read keeps the subject until another commit is selected.
                        if let Some(message) = message {
                            tab.view.message = Some((hash, Some(message)));
                        }
                    }
                }
                Event::CachedIdentity(id, generation, result) => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id && t.view.generation == generation)
                    {
                        tab.view.checking_identity = false;
                        if let Err(failure) = result {
                            let _ = self.sender.send(Event::Failed(id, generation, failure));
                        }
                    }
                }
                Event::Failed(id, generation, failure) => {
                    avatar_sources_changed |= failure.identity;
                    if failure.identity
                        && self
                            .tabs
                            .get(self.selected)
                            .is_some_and(|tab| tab.id == id && tab.view.generation == generation)
                    {
                        egui::Popup::close_all(ctx);
                        self.history_menu = None;
                        self.reference_menu = None;
                    }
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .chain(self.retained_tabs.iter_mut())
                        .find(|t| t.id == id && t.view.generation == generation)
                    {
                        tab.loading = false;
                        tab.view.filter.read_failed();
                        tab.view.checking_identity = false;
                        tab.discard_initial_history();
                        if tab.view.reopen_commit_owner.take().is_some() {
                            self.errors.push(if failure.identity {
                                strings::text("FailedCommitOwnerUnavailable")
                            } else {
                                failure.message.clone()
                            });
                        }
                        let error = failure.message;
                        if failure.identity {
                            for editor in &mut self.editors {
                                if tab.matches_path(&editor.path) {
                                    editor.block_repository(&error);
                                }
                            }
                            self.tab_markers.forget(id);
                            tab.view.generation = tab.view.generation.wrapping_add(1);
                            tab.locating = None;
                            tab.divergence = Default::default();
                            tab.remotes = Default::default();
                            tab.sidebar = Default::default();
                            tab.history = None;
                            tab.owner_snapshot = None;
                            tab.view.preview = None;
                            tab.view.bytes = 0;
                            tab.rows = None;
                            tab.selected = None;
                            tab.comparison = None;
                            tab.view.clear_views();
                            tab.view.identity_blocked = true;
                            tab.view.watch = None;
                            tab.refresh_again = false;
                        }
                        tab.view.stale = true;
                        tab.view.validated = None;
                        if tab.history.is_none()
                            && let Some(git) = &self.git
                        {
                            self.operations.resolve_initialization(
                                &tab.path,
                                Err(&error),
                                git,
                                &self.scheduler,
                                ctx,
                            );
                        }
                        tab.error = Some(error);
                    }
                }
                Event::Saved(store, result) => {
                    self.store = Some(*store);
                    self.saving = false;
                    match result {
                        Ok(()) => {
                            if self.closing && !self.preferences_dirty {
                                if !self.prepare_exit(ctx) {
                                    self.closing = false;
                                    if !self.pending_exit {
                                        self.updater.restart_requested = false;
                                    }
                                    continue;
                                }
                                if self.updater.restart_requested {
                                    self.updater.apply(
                                        ctx,
                                        self.git.clone(),
                                        self.tabs
                                            .iter()
                                            .chain(self.retained_tabs.iter())
                                            .map(|tab| update_restart::Repository {
                                                path: tab.path.clone(),
                                                observed: tab.observed_snapshot().map(|s| s.identity.clone()),
                                                identity_blocked: tab.view.identity_blocked,
                                            })
                                            .collect(),
                                    );
                                    continue;
                                }
                                self.exit_ready = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                        Err(error) => {
                            if self.closing && self.updater.restart_requested {
                                self.updater.profile_save_failed();
                            } else {
                                // Closing, the exit review that follows says it.
                                if !self.closing {
                                    self.errors.push(error);
                                }
                                self.confirm_exit_without_save = self.closing;
                            }
                            self.closing = false;
                        }
                    }
                }
            }
        }
        for path in self.operations.pending_paths() {
            if let Some(owner) = self.tabs.iter().chain(self.retained_tabs.iter()).find(|t| {
                Self::same_path(&t.path, &path)
                    && t.history.is_none()
                    && !t.loading
                    && !t.view.identity_blocked
            }) {
                self.refresh_owner(owner.id, ctx);
            }
        }
        self.restore_main_window_layout(ctx);
        if self.initialized {
            self.updater.tick(
                ctx,
                self.settings.channel(),
                self.settings
                    .get("CheckUpdatesPeriodically")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            );
        }
        if self.updater.exit_ready() {
            if self.scheduler.has_accepted_work() {
                self.notice = Some(strings::text("AppCommandRunningClose"));
                // The last accepted command to end wakes the window to restart.
                let wake = ctx.clone();
                self.scheduler.wake_when_idle(move || wake.request_repaint());
            } else {
                self.exit_ready = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if self.closing
            && !self.updater.restart_requested
            && !self.saving
            // A closing layout can still be queued behind an earlier write.
            && !self.preferences_dirty
            && !self.exit_ready
        {
            self.closing = false;
        }
        if let Some(result) = self.initialization.poll(ctx) {
            if let Some(notice) = result.notice {
                self.errors.push(notice);
            }
            if let Some(path) = result.path {
                if self.tabs.is_empty()
                    || self.tabs.get(self.selected).map(|t| t.id) == result.origin
                {
                    self.open(path, ctx);
                } else if self.ensure_tab(path).is_some() {
                    self.remember_tabs();
                }
            }
        }
        if let Some((path, activity)) = self.initialization.take_activity() {
            self.operations.record_owned(path, activity);
        }
        let mut changed = self.operations.poll(ctx);
        // Automatic fetch brings its own counts for tabs not shown (`tab_markers::record_fetch`).
        let mut fetched = vec![];
        // Before the refreshes below, which would reread a removed worktree's folder.
        for path in self.operations.take_removed_worktrees() {
            self.forget_worktree(&path, ctx);
        }
        for result in self.auto_fetch.tick(
            ctx,
            self.initialized
                && !self.closing
                && !self.pending_exit
                && !self.confirm_exit_without_save
                && !self.git_selection.busy()
                // The app setting, or a repository that fetches on its own (Repository settings).
                && self.settings.auto_fetch_anywhere(),
            self.settings
                .get("AutoFetchIntervalSeconds")
                .and_then(|v| v.as_u64())
                .unwrap_or(shovel_core::settings::AUTO_FETCH_DEFAULT_SECONDS)
                .clamp(10, 3600),
            &self.settings,
            self.tabs.iter().filter_map(Tab::observed_snapshot),
            self.git.clone(),
            &self.scheduler,
        ) {
            if result.succeeded {
                changed.push(result.path.clone());
                fetched.push(result.path.clone());
                // Inactive tabs show these until their own comparison runs again.
                for tab in self.tabs.iter().filter(|tab| Self::same_path(&tab.path, &result.path)) {
                    self.tab_markers.record_fetch(tab.id, result.counts.clone(), result.fetched_at);
                }
            }
            self.operations.record_background(result);
        }
        for path in self.operations.take_lfs_pruned() {
            self.lfs.due_now(path);
        }
        {
            // The selected repository first, then the other open ones.
            let order = std::iter::once(self.selected).chain((0..self.tabs.len()).filter(|i| *i != self.selected));
            let repositories: Vec<_> = order
                .filter_map(|index| self.tabs.get(index))
                .filter(|tab| !tab.view.identity_blocked)
                .filter_map(|tab| Some((tab.path.as_path(), &tab.history.as_ref()?.snapshot)))
                .collect();
            self.preferences_dirty |= self.lfs.tick(
                ctx,
                self.initialized && !self.closing && !self.pending_exit,
                repositories,
                &mut self.settings,
                self.git.as_ref(),
                &self.read_workers,
                &self.scheduler,
                chrono::Utc::now().timestamp(),
            );
        }
        for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
            if tab.divergence.poll(ctx) {
                self.tab_markers.compared(tab.id);
            }
            if Some(tab.id) == protected_owner {
                continue;
            }
            let remote_changed = tab.remotes.poll();
            avatar_sources_changed |= remote_changed;
            let sidebar_changed = tab.sidebar.poll(&tab.path);
            if remote_changed || sidebar_changed {
                tab.estimate_cache();
            }
        }
        if avatar_sources_changed {
            self.refresh_avatar_sources(ctx);
        }
        for editor in &mut self.editors {
            let worktree = editor
                .context
                .as_ref()
                .map_or(editor.path.as_path(), |context| {
                    context.repository.worktree.as_path()
                });
            let stash_conflict = self.operations.stash_conflict(worktree);
            let had_stash_conflicts = stash_conflict.is_some()
                && editor.context.as_ref().is_some_and(|context| {
                    !context
                        .group(shovel_core::working::Group::Conflicted)
                        .is_empty()
                });
            editor.observe_stash_conflict(stash_conflict);
            if changed.iter().any(|path| {
                Self::same_path(path, &editor.path)
                    || editor
                        .current_context()
                        .is_some_and(|c| Self::same_path(path, &c.repository.worktree))
            }) {
                editor.external_changed();
            }
            let was_busy = editor.busy;
            let owned_work = editor.has_working_queue() || editor.owns_file_activity();
            if editor.poll(ctx) {
                changed.push(editor.path.clone());
            }
            if let Some(context) = editor.current_context() {
                // Commit can finish its independent scan before history. Bind
                // waiting requests now, before its controls can submit mutations.
                self.operations.bind_initialization(
                    &editor.path,
                    &context.repository,
                    &self.scheduler,
                );
                if had_stash_conflicts
                    && context
                        .group(shovel_core::working::Group::Conflicted)
                        .is_empty()
                {
                    self.operations
                        .forget_stash_conflict(&context.repository.worktree);
                    editor.observe_stash_conflict(None);
                }
            }
            for activity in editor.take_activity() {
                self.operations.record_owned(editor.path.clone(), activity);
            }
            // Commit and Sync made its commit: the toolbar's Sync follows, with its options.
            if let Some(snapshot) = editor.take_sync_request()
                && let Some(git) = &self.git
            {
                self.operations.sync_or_publish(&self.settings, &snapshot, git, &self.scheduler, ctx);
            }
            let failure = editor.failed_operation.take();
            if (failure.is_some() || was_busy && !owned_work && !editor.busy)
                && let Some(status) = &editor.status
            {
                self.operations.record_local(
                    editor.path.clone(),
                    status.clone(),
                    editor.output.clone(),
                    failure,
                );
            }
        }
        // After Local Changes recorded its runs: a Commit and Push that ended this frame counts.
        for path in self.operations.take_network_ended() {
            for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
                if tab.matches_path(&path) {
                    tab.divergence.settle();
                }
            }
        }
        self.receive_rebase_outcomes();
        // A command that ended in a tab not shown badges it until it is opened; the shown
        // tab's header already said how it ended.
        for finished in self.operations.take_finished() {
            for (index, tab) in self.tabs.iter().enumerate() {
                if index != self.selected && tab.matches_path(&finished.path) {
                    self.tab_markers.finished(tab.id, finished.failed, finished.text.clone());
                    ctx.request_repaint();
                }
            }
        }
        let common: Vec<_> = self
            .tabs
            .iter()
            .chain(self.retained_tabs.iter())
            .filter(|t| changed.iter().any(|p| t.matches_path(p)))
            .filter_map(|t| t.observed_snapshot().map(|s| s.common_directory.clone()))
            .collect();
        for tab in self.tabs.iter().chain(self.retained_tabs.iter()) {
            if let Some(snapshot) = tab.observed_snapshot()
                && common.contains(&snapshot.common_directory)
            {
                for path in [&tab.path, &snapshot.worktree] {
                    if !changed.contains(path) {
                        changed.push(path.clone());
                    }
                }
            }
        }
        for view in &mut self.stash_views {
            if changed.iter().any(|path| Self::same_path(path, &view.path)) {
                view.changed();
            }
            view.poll(ctx, &self.scheduler);
        }
        for view in &mut self.reflog_views {
            if changed.iter().any(|path| Self::same_path(path, &view.path)) {
                view.changed();
            }
            view.poll(ctx, &self.scheduler);
        }
        self.own_runs_ended(&changed, ctx);
        let mut compared = vec![];
        for path in changed {
            if let Some(index) = self.tabs.iter().position(|tab| tab.path == path) {
                self.tab_markers.invalidate(self.tabs[index].id);
                if index == self.selected {
                    self.refresh_at(index, ctx);
                } else {
                    let tab = &mut self.tabs[index];
                    tab.refresh_again = true;
                    tab.view.stale = true;
                    tab.divergence.mark_stale();
                    tab.remotes.invalidate();
                    tab.sidebar.invalidate();
                    // History waits until the tab is shown; its counts, which the tab strip
                    // shows, are compared again now (the shown tab's come with its read).
                    if !compared.contains(&tab.id)
                        && !fetched.iter().any(|fetched| tab.matches_path(fetched))
                        && !self.closing
                        && let (Some(git), Some(snapshot)) = (&self.git, tab.observed_snapshot())
                    {
                        let worktree = snapshot.worktree.clone();
                        tab.divergence.refresh(git.clone(), worktree, ctx, &self.read_workers);
                        compared.push(tab.id);
                    }
                }
            } else if let Some(owner) = self
                .retained_tabs
                .iter_mut()
                .find(|t| Self::same_path(&t.path, &path))
            {
                owner.refresh_again = true;
                owner.remotes.invalidate();
                owner.sidebar.invalidate();
            }
        }
        self.prune_retained_tabs();
        self.evict_closed_history();
        if let Some(tab) = self.tabs.get_mut(self.selected)
            && !tab.loading && !tab.view.stale
            && let Some(hash) = tab.view.pending_file_reveal.take()
        {
            self.locate(hash, ctx);
        }
        for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
            if let Some(pane) = &mut tab.comparison {
                pane.poll(ctx);
                pane.actions.poll();
                self.file_windows.append(&mut pane.actions.windows);
            }
        }
        self.retry_held_reads(ctx);
        let pending = self
            .tabs
            .iter_mut()
            .enumerate()
            .filter_map(|(index, tab)| {
                (index == self.selected
                    && !tab.loading
                    && std::mem::take(&mut tab.refresh_again))
                .then_some(index)
            })
            .collect::<Vec<_>>();
        for index in pending {
            self.refresh_at(index, ctx);
        }
        if let Some(tab) = self.tabs.get_mut(self.selected)
            && !tab.loading && !tab.view.stale
            && let Some(hash) = tab.view.pending_stash_reveal.take()
        {
            self.reveal_stash(hash, ctx);
        }
        self.poll_tab_markers(ctx);
        self.update_tab_memory(std::time::Instant::now(), ctx);
        self.warm_restored_tabs(ctx);
        if self.preferences_dirty && !self.saving {
            self.save_preferences(ctx);
        }
        if self
            .editors
            .iter_mut()
            .any(commit::Editor::take_exit_cancelled)
        {
            self.pending_exit = false;
            self.discard_settings_on_exit = false;
            self.updater.restart_requested = false;
        }
        if self.pending_exit && !self.editors.iter().any(commit::Editor::exit_prompt_open) {
            if self.discard_settings_on_exit {
                self.exit_without_saving(ctx);
            } else {
                self.close(ctx);
            }
        }
    }

    /// A locate waiting on tab `id` ends once its rows are complete without
    /// the commit (see `locate_not_listed`).
    fn finish_locating(&mut self, id: u64, ctx: &egui::Context) {
        if self.tabs.get(self.selected).is_some_and(|tab| {
            tab.id == id
                && tab.locating.is_some()
                && !tab.loading
                && tab.rows.as_ref().is_some_and(|rows| !rows.streaming)
        }) {
            self.locate_not_listed(ctx);
        }
    }
}
