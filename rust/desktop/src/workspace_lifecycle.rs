//! Exit, close and preference saving for the workspace.
use super::*;
use std::time::{Duration, Instant};

/// How long a close waits for background work before it says so and dims the window.
/// Most waits (marker scans, avatar reads, a draft save) end well within it.
pub(super) const QUIET_EXIT_WAIT: Duration = Duration::from_millis(300);

fn exit_wait_id() -> egui::Id {
    egui::Id::unique("shovel-exit-wait-since")
}

impl Workspace {
    /// A close waits for background work and checks again when the work it waits for wakes
    /// the window by ending, never on a timer. `notice` (a string key) says why;
    /// `exit_wait_visible` keeps it and the dimming hidden for `QUIET_EXIT_WAIT`, and one
    /// repaint then shows them.
    fn wait_before_exit(&mut self, since: Option<Instant>, notice: &str, ctx: &egui::Context) {
        self.pending_exit = true;
        self.notice = Some(strings::text(notice));
        let since = since.unwrap_or_else(Instant::now);
        ctx.data_mut(|data| data.insert_temp(exit_wait_id(), since));
        // A timer may wake a little early; the margin makes that one frame show the wait
        // instead of asking again for the last microseconds.
        if let Some(left) = QUIET_EXIT_WAIT.checked_sub(since.elapsed()).filter(|left| !left.is_zero()) {
            ctx.request_repaint_after(left + Duration::from_millis(10));
        }
    }

    /// Whether a pending exit shows: its notice, a dimmed and disabled window. False during
    /// the quiet start of a wait for background work.
    pub(super) fn exit_wait_visible(&self, ctx: &egui::Context) -> bool {
        if !self.pending_exit {
            ctx.data_mut(|data| data.remove::<Instant>(exit_wait_id()));
            return false;
        }
        ctx.data(|data| data.get_temp::<Instant>(exit_wait_id()))
            .is_none_or(|since| since.elapsed() >= QUIET_EXIT_WAIT)
    }

    // Recheck immediately before every final close: saving settings yields to
    // other views and must never turn a previously safe exit into a command kill.
    pub(super) fn prepare_exit(&mut self, ctx: &egui::Context) -> bool {
        // Only a wait for background work keeps its start; every other outcome ends it.
        let waiting_since = ctx.data_mut(|data| {
            let since = data.get_temp::<Instant>(exit_wait_id());
            data.remove::<Instant>(exit_wait_id());
            since
        });
        self.sync_inspector_layouts(true);
        if self.updater.restart_requested
            && self.updater.needs_tool_confirmation(self.tools_opened())
        {
            self.pending_exit = false;
            self.updater.restart_requested = false;
            self.updater.open = true;
            return false;
        }
        if self.git_selection.busy() {
            self.notice = Some(strings::text("RustGitSelecting"));
            return false;
        }
        if self.initialization.picking || self.repository_picker.is_some()
            || self.repository_dialog.as_ref().is_some_and(repository_menu::Dialog::picking)
        {
            self.errors.push(strings::text("RustRepositoryChooserOpen"));
            return false;
        }
        if let Some(notice) = self.editors.iter().find_map(commit::Editor::picker_notice) {
            self.pending_exit = false;
            self.errors.push(notice);
            return false;
        }
        self.auto_fetch.cancel();
        if self
            .settings_dialog
            .as_ref()
            .is_some_and(|d| d.identity.busy)
        {
            self.errors.push(strings::text("SettingsIdentityWorkingClose"));
            return false;
        }
        let work = self.scheduler.active_records();
        if work
            .iter()
            .any(|record| !record.is_automatic_fetch())
        {
            self.pending_exit = false;
            self.discard_settings_on_exit = false;
            self.notice = Some(strings::text("AppCommandRunningClose"));
            self.updater.restart_requested = false;
            return false;
        }
        if !self.auto_fetch.drained() || !work.is_empty() {
            // Only automatic fetches are left: each sends its result with a repaint, then
            // leaves the scheduler, which wakes the window once none is left.
            let wake = ctx.clone();
            self.scheduler.wake_when_idle(move || wake.request_repaint());
            self.wait_before_exit(waiting_since, "RustShutdownBackground", ctx);
            return false;
        }
        if !self.updater.stop_and_drained() {
            self.updater.wake_when_drained(ctx);
            self.wait_before_exit(waiting_since, "RustShutdownUpdates", ctx);
            return false;
        }
        if !self.read_workers.cancel_and_drained() {
            self.read_workers.wake_when_drained(ctx);
            self.wait_before_exit(waiting_since, "RustShutdownReads", ctx);
            return false;
        }
        // The background wait is over. A later draft failure must leave
        // the workspace usable rather than retain a modal pending-exit state.
        self.pending_exit = false;
        if let Some(editor) = self.editors.iter_mut().find(|e| e.unsaved_conflict()) {
            self.pending_exit = true;
            editor.confirm_exit(ctx);
            return false;
        }
        for editor in &mut self.editors {
            editor.flush(ctx);
            if editor.open {
                editor.save_layout(&mut self.settings);
            }
        }
        if self.editors.iter().any(commit::Editor::blocks_exit) {
            // Continue the same close after a load/save/result delivery finishes.
            // A failed draft write instead returns control for explicit recovery.
            if let Some(editor) = self
                .editors
                .iter_mut()
                .find(|editor| editor.draft_problem().is_some())
            {
                self.pending_exit = false;
                if let Some(problem) = editor.draft_problem() {
                    self.errors.push(problem.to_owned());
                }
                editor.inline = false;
                editor.activate();
            } else {
                self.wait_before_exit(waiting_since, "CommitDraftSaving", ctx);
            }
            return false;
        }
        if !self.initialized {
            return false;
        }
        true
    }

    pub(super) fn exit_without_saving(&mut self, ctx: &egui::Context) {
        if self.saving {
            return;
        }
        self.confirm_exit_without_save = false;
        self.discard_settings_on_exit = true;
        self.updater.restart_requested = false;
        if !self.prepare_exit(ctx) {
            self.closing = false;
            return;
        }
        self.pending_exit = false;
        self.exit_ready = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(super) fn close(&mut self, ctx: &egui::Context) {
        if self.exit_ready {
            return;
        }
        // Only a close Windows asked for this frame needs cancelling. A pending exit retries
        // this every frame it is woken, and each viewport command asks for another frame.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.closing || self.confirm_exit_without_save {
            return;
        }
        self.discard_settings_on_exit = false;
        if !self.prepare_exit(ctx) {
            return;
        }
        self.settings.set(
            "RepositoryPaths",
            serde_json::json!(
                self.tabs
                    .iter()
                    .map(|t| t.path.to_string_lossy())
                    .collect::<Vec<_>>()
            ),
        );
        self.settings.set(
            "SelectedRepositoryPath",
            serde_json::json!(
                self.tabs
                    .get(self.selected)
                    .map(|t| t.path.to_string_lossy())
            ),
        );
        self.sync_ui_scale(ctx);
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        self.settings
            .set("IsMaximized", serde_json::json!(maximized));
        let layout = window_geometry::saved_layout(&self.settings, "MainWindow");
        let size = self.main_geometry.native_size.unwrap_or_else(|| {
            let value = |key, legacy, fallback| {
                layout
                    .and_then(|v| v.get(key))
                    .or_else(|| self.settings.get(legacy))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(fallback) as f32
            };
            egui::vec2(
                value("Width", "WindowWidth", 1200.),
                value("Height", "WindowHeight", 800.),
            )
        });
        self.settings.set("WindowWidth", serde_json::json!(size.x));
        self.settings.set("WindowHeight", serde_json::json!(size.y));
        window_geometry::save_layout(&mut self.settings, "MainWindow", size, maximized);
        // Unobserved since the restore: the saved position still stands.
        if let Some(outer) = self.main_geometry.outer {
            use window_geometry::placement;
            let monitors = placement::monitors();
            let outer = placement::follow_maximized(outer, self.main_geometry.maximized_on.filter(|_| maximized), &monitors);
            let monitor = placement::monitor_of(outer.bounds, &monitors).map(|m| m.area);
            window_geometry::update_layout(&mut self.settings, "MainWindow", placement::fields(outer, monitor));
        }
        self.closing = true;
        self.pending_exit = false;
        self.preferences_dirty = true;
        self.save_preferences(ctx);
    }

    pub(super) fn apply_preferences(&mut self, ctx: &egui::Context) {
        self.refresh_avatar_sources(ctx);
        ui_scale::set(ctx, self.settings.ui_scale() as f32);
        theme(ctx, &self.settings);
        for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
            if let Some(pane) = &mut tab.comparison {
                pane.view.side_by_side = self
                    .settings
                    .get("DiffSideBySide")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                pane.view.font_size = self
                    .settings
                    .get("DiffFontSize")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(12.) as f32;
            }
        }
        let inline = self.settings.commit_in_workspace();
        for editor in &mut self.editors {
            if editor.inline != inline && !editor.exit_prompt_open() && !editor.native_picker_open()
            {
                if editor.open {
                    editor.hide(ctx);
                    editor.save_layout(&mut self.settings);
                    self.preferences_dirty = true;
                }
                editor.inline = inline;
            }
            editor.apply_preferences(&self.settings);
        }
        if !inline {
            for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
                tab.local_changes = false;
            }
        }
    }

    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let (save, close) = dialog.show(ctx, self.git.clone());
        if close {
            // Cancel drops the live accent and theme preview.
            self.settings_dialog = None;
            theme(ctx, &self.settings);
            return;
        }
        if save
            && !self.saving
            && let Some(mut store) = self.store.take()
        {
            let mut settings = self.settings.clone();
            dialog.merge(&mut settings);
            dialog.saving = true;
            dialog.error = None;
            self.saving = true;
            let tx = self.sender.clone();
            let scale_revision = ui_scale::revision(ctx);
            let ctx = ctx.clone();
            thread::spawn(move || {
                let result = store
                    .save(&settings)
                    .map_err(|_| strings::text("SettingsSaveFailed"));
                let _ = tx.send(Event::PreferencesSaved(
                    Box::new(store),
                    Box::new(settings),
                    result,
                    scale_revision,
                ));
                ctx.request_repaint();
            });
        }
    }

    /// Whether Settings or Repository settings is open: either blocks the workspace.
    pub(super) fn settings_open(&self) -> bool {
        self.settings_dialog.is_some() || self.repository_settings.is_some() || self.workspaces_dialog.is_some()
    }

    pub(super) fn open_repository_settings(&mut self, id: u64, ctx: &egui::Context) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        let remotes = tab
            .remotes
            .value
            .as_ref()
            .map(|config| config.remotes.iter().map(|r| (r.name.clone(), r.location.clone())).collect())
            .unwrap_or_default();
        let state = (tab_markers::color(&self.settings, &tab.path), tab_markers::counts_shown(&self.settings, &tab.path));
        self.repository_settings = Some(crate::repository_settings::Dialog::new(
            &self.settings,
            &tab.path,
            id,
            tab.name().into_owned(),
            state,
            remotes,
            self.git.clone(),
            ctx,
        ));
    }

    pub(super) fn repository_settings_window(&mut self, ctx: &egui::Context) {
        use crate::repository_settings::Outcome;
        let Some(dialog) = &mut self.repository_settings else {
            return;
        };
        match dialog.show(ctx, self.git.clone()) {
            Outcome::Open => {}
            Outcome::Cancelled => self.repository_settings = None,
            Outcome::ManageRemotes(id) => {
                self.repository_settings = None;
                if let Some(tab) = self.tabs.iter().find(|tab| tab.id == id)
                    && let (Some(history), Some(config)) = (&tab.history, &tab.remotes.value)
                {
                    self.remotes.manage(&history.snapshot, config, None);
                }
            }
            Outcome::Saved(saved) => {
                self.repository_settings = None;
                crate::repository_settings::apply(&mut self.settings, &saved);
                if tab_markers::color(&self.settings, &saved.path) != saved.marker {
                    self.set_tab_marker(saved.tab, saved.marker, ctx);
                }
                if tab_markers::counts_shown(&self.settings, &saved.path) != saved.counts {
                    self.set_tab_counts(saved.tab, saved.counts, ctx);
                }
                self.preferences_dirty = true;
                self.refresh_avatar_sources(ctx);
                self.apply_preferences(ctx);
                // A new identity shows in the commit box and History after a refresh.
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == saved.tab) {
                    self.refresh_at(index, ctx);
                }
            }
        }
    }

    pub(super) fn save_preferences(&mut self, ctx: &egui::Context) {
        let cache = self
            .closing
            .then(|| (self.startup_store(), self.capture_startup_preview()));
        let Some(mut store) = self.store.take() else {
            return;
        };
        self.preferences_dirty = false;
        let settings = self.settings.clone();
        self.saving = true;
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = store
                .save(&settings)
                .map_err(|_| strings::text("SettingsSaveFailedStatus"));
            if result.is_ok()
                && let Some((Some(cache_store), preview)) = cache
            {
                cache_store.save(preview.as_ref());
            }
            let _ = sender.send(Event::Saved(Box::new(store), result));
            ctx.request_repaint();
        });
    }
}
