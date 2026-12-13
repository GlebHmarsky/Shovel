//! Draws one workspace frame: modal state, shortcuts, then each panel and window in order.
use super::*;

/// Per-frame state computed once at the top of `Workspace::ui` and read by each panel.
#[derive(Clone, Copy)]
pub(super) struct FrameFlags {
    pub(super) popup_was_open: bool,
    pub(super) activity_was_open: bool,
    pub(super) sidebar_commit: bool,
    pub(super) inline_prompt: bool,
    pub(super) authenticating: bool,
    pub(super) modal_open: bool,
    pub(super) shortcuts_blocked: bool,
    pub(super) shutdown_prompt: bool,
    pub(super) palette: workspace_style::Palette,
}

impl eframe::App for Workspace {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        window_move::present(frame);
        let activity_was_open = self.activity_open;
        let ctx = ui.ctx().clone();
        if !self.initialized && self.tabs.is_empty() {
            // Startup outlasted its bounded read: only the themed background until the
            // settings and tabs arrive, never the welcome screen of an empty workspace.
            ui.painter().rect_filled(ctx.content_rect(), 0., ui.visuals().panel_fill);
            if ctx.input(|i| i.viewport().close_requested()) {
                self.close(&ctx);
            }
            return;
        }
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        self.branches.read_workers = self.read_workers.clone();
        self.sync_ui_scale(&ctx);
        self.main_geometry.observe(&ctx);
        let sidebar_commit = self.settings.commit_in_workspace();
        let native_editor = self.editors.iter().any(|editor| editor.open && !editor.inline);
        // A review inside a Stashes or Reflog window blocks the workspace behind it.
        let stash_confirmation = self.stash_views.iter().any(stashes::View::confirming)
            || self.reflog_views.iter().any(reflog::View::confirming);
        let inline_prompt = self.inline_editor().is_some_and(|i| self.editors[i].has_prompt());
        let authenticating = self.operations.authentication_open();
        // A close waiting on background work stays silent for its first moments.
        let exit_waiting = self.exit_wait_visible(&ctx);
        let choosing = self.git_selection.busy() || self.repository_picker.is_some()
            || self.editors.iter().any(commit::Editor::native_picker_open);
        let workspace_modal = self.closing
            || exit_waiting
            || self.confirm_exit_without_save
            || choosing
            || self.settings_open()
            || self.initialization.is_open()
            || native_editor
            || inline_prompt
            || self.updater.open
            || self.tool_error.is_some()
            || self.errors.is_open()
            || stash_confirmation;
        let file_review = self.tabs.iter().any(|tab| tab.comparison.as_ref().is_some_and(|pane| pane.actions.modal()));
        let workspace_modal = workspace_modal || file_review;
        let form_open = workspace_modal || self.repository_form_open();
        // A failed command's dialog shows only over an otherwise idle workspace (drawn
        // below) and then blocks it like any other dialog.
        let failure_dialog = !form_open && self.operations.failure_path().is_some();
        if !form_open && !failure_dialog {
            self.repository_shortcuts(&ctx);
        }
        let modal_open = form_open || failure_dialog;
        let shortcuts_blocked = modal_open;
        // A review still reading before it opens blocks input without greying the window.
        let review_waiting = !workspace_modal && workspace_style::review_waiting_to_open(&ctx);
        if modal_open && review_waiting {
            workspace_style::block_input_invisibly(&ctx);
        } else if modal_open {
            ui.disable();
        }
        workspace_style::modal_focus(&ctx, modal_open);
        caption::set_modal(modal_open && !self.closing);
        let shutdown_prompt = self.confirm_exit_without_save;
        if authenticating || shutdown_prompt || !native_editor && !stash_confirmation {
            native_windows::block_root(false);
        }
        let workspace_protected = native_editor || stash_confirmation || choosing || exit_waiting;
        if workspace_protected && !authenticating && !shutdown_prompt && !inline_prompt {
            workspace_style::dim_owner(&ctx);
        }
        if shutdown_prompt {
            let title = strings::text("SettingsSaveFailedStatus");
            let ((exit, stay), dismissed) = workspace_style::show_dialog(
                &ctx, egui::Id::unique("exit-save-failed"), &title, 420., !authenticating, !authenticating, |ui| {
                    workspace_style::dialog_body(ui, |ui| ui.label(strings::text("SettingsSaveFailedQuestion")));
                    workspace_style::dialog_footer(ui, |ui| {
                        let exit = ui.button(strings::text("RustExitWithoutSaving"));
                        let stay = ui.button(strings::text("RustStayOpen"));
                        // The user asked to exit: Enter exits, Escape stays.
                        workspace_style::dialog_confirm_focus(ui, (), &exit, &stay);
                        (exit.clicked(), stay.clicked())
                    })
                }
            );
            if exit {
                self.exit_without_saving(&ctx);
            } else if stay || dismissed {
                self.confirm_exit_without_save = false;
                self.pending_exit = false;
                self.discard_settings_on_exit = false;
                self.updater.restart_requested = false;
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if modal_open && !self.closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.close(&ctx);
            }
        }
        let focused = ctx.input(|i| {
            i.events.iter().any(|event| matches!(event, egui::Event::WindowFocused(true)))
        });
        if focused {
            // A watched repository read lately is current: its watch reports every change.
            let recent = std::time::Duration::from_secs(30);
            for tab in &self.tabs {
                self.tab_markers.focused(tab, recent);
            }
            if self.tabs.get(self.selected).is_some_and(|tab| {
                tab.view
                    .validated
                    .is_none_or(|at| at.elapsed() >= recent)
                    || tab.view.watch.as_ref().is_none_or(|watch| !watch.available())
            }) {
                self.activate_history(self.selected, &ctx);
            }
        }
        let system_changed = caption::take_system_change();
        if system_changed {
            numbers::refresh();
            dates::invalidate(&ctx);
        }
        if system_changed || focused {
            theme(&ctx, &self.settings);
        }
        caret::settle(ui, system_changed);
        if !shortcuts_blocked && !self.tabs.is_empty() {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::W)) {
                self.close_tab(self.tabs[self.selected].id, &ctx);
            } else if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Tab)) {
                let count = self.tabs.len();
                let step = if ctx.input(|i| i.modifiers.shift) {
                    count - 1
                } else {
                    1
                };
                self.select_tab((self.selected + step) % count, &ctx);
            }
        }
        let palette = workspace_style::Palette::current(ui);
        let flags = FrameFlags { popup_was_open, activity_was_open, sidebar_commit, inline_prompt, authenticating, modal_open, shortcuts_blocked, shutdown_prompt, palette };
        // The quiet start of a close: its waiting notice is kept but not shown yet.
        let quiet_notice = (self.pending_exit && !exit_waiting).then(|| self.notice.take()).flatten();
        self.show_toolbar(ui, ctx.clone(), flags);
        if self.notice.is_none() {
            self.notice = quiet_notice;
        }
        self.show_repository_tabs(ui, ctx.clone(), flags);
        let width = ui.available_width();
        self.show_sidebar(ui, ctx.clone(), flags, width);
        self.show_recovery_banner(ui, !modal_open && !inline_prompt);
        let height = ui.available_height();
        let inline_editor = self.inline_editor();
        self.show_details(ui, ctx.clone(), flags, height, inline_editor);
        self.show_history_panel(ui, ctx.clone(), flags, inline_editor);
        let forms_open = self.closing || exit_waiting || shutdown_prompt || choosing
            || self.settings_open() || self.initialization.is_open()
            || self.operations.active_modal_open() || self.branches.is_open() || self.remotes.is_open()
            || self.repository_dialog.is_some() || self.rebase_editor.is_some() || self.updater.open;
        let stash_input = !forms_open && !native_editor && !inline_prompt;
        let root_owner = crate::native_windows::handle(&ctx, egui::ViewportId::ROOT);
        let mut more_windows = vec![];
        for inspector in &mut self.file_windows {
            inspector.configure(self.scheduler.clone(), Some(self.sender.clone()));
            inspector.show(&ctx, root_owner, !forms_open && !authenticating && !shutdown_prompt);
            more_windows.append(&mut inspector.take_windows());
        }
        self.file_windows.retain(|window| window.open);
        self.file_windows.append(&mut more_windows);
        let mut native_owner_blocks = false;
        let mut file_view = None;
        let mut recent_scope = None;
        self.sync_inspector_layouts(false);
        for view in &mut self.stash_views {
            let enabled = stash_input && (!stash_confirmation || view.confirming());
            view.show(&ctx, &mut self.operations, &self.scheduler, enabled);
            native_owner_blocks |= enabled && view.native_modal_visible(&ctx);
        }
        native_owner_blocks |= self.show_reflog_views(&ctx, stash_input, stash_confirmation);
        let failure_editor = self.operations.failure_path().and_then(|path| {
            self.editors.iter().position(|editor| {
                editor.open && !editor.inline && Self::same_path(&editor.path, path)
            })
        });
        for (index, editor) in self.editors.iter_mut().enumerate() {
            for inspector in editor.inspector.iter_mut().chain(editor.additional_inspectors.iter_mut()) {
                inspector.configure(self.scheduler.clone(), Some(self.sender.clone()));
            }
            let open = editor.open;
            let enabled = (!forms_open || editor.exit_prompt_open() || editor.native_picker_open())
                && !stash_confirmation && !authenticating && !shutdown_prompt;
            let show_failure = enabled && !editor.has_prompt()
                && !editor.native_picker_open() && failure_editor == Some(index);
            if !authenticating && editor.inline && editor.exit_prompt_open() {
                editor.show_leave_prompt(&ctx);
            }
            editor.show(
                &ctx,
                enabled,
                show_failure.then_some(|ctx: &egui::Context| self.operations.show_failure(ctx)),
            );
            for inspector in editor.inspector.iter_mut().chain(editor.additional_inspectors.iter_mut()) {
                self.file_windows.append(&mut inspector.take_windows());
            }
            native_owner_blocks |= enabled && editor.native_modal_visible(&ctx);
            if open && !editor.open {
                editor.save_layout(&mut self.settings);
                self.preferences_dirty = true;
            }
            file_view = editor.take_file_view_change().or(file_view);
            recent_scope = editor.take_recent_scope_change().or(recent_scope);
        }
        // So is the recent messages' "Show from all repositories".
        if let Some(all) = recent_scope {
            self.settings.set(shovel_core::settings::COMMIT_RECENT_ALL_REPOSITORIES, serde_json::json!(all));
            self.preferences_dirty = true;
            for editor in &mut self.editors {
                editor.apply_recent_scope(&self.settings);
            }
        }
        // The file view mode is app-wide: save it and show it in every Local Changes.
        if let Some(mode) = file_view {
            self.settings.set(shovel_core::settings::COMMIT_FILE_VIEW, serde_json::json!(mode));
            self.preferences_dirty = true;
            for editor in &mut self.editors {
                editor.apply_file_view(&self.settings);
            }
        }
        native_windows::block_root(native_owner_blocks);
        for editor in &mut self.editors {
            if let Some(context) = editor.take_continue_request()
                && let Some(git) = &self.git
            {
                recovery_ui::submit_continue(&mut self.operations, &context.repository, git, &self.scheduler, &ctx);
            }
        }
        if !self.closing && !authenticating && !shutdown_prompt {
            self.initialization.show(
                &ctx,
                self.git.as_ref(),
                &self.scheduler,
                self.tabs.get(self.selected).map(|t| t.id),
                &self.operations,
            );
            self.settings_window(&ctx);
            self.repository_settings_window(&ctx);
        }
        let update_blocked = self.initialization.picking
            || self.scheduler.has_accepted_work()
            || self.saving
            || self
                .editors
                .iter()
                .any(|e| e.blocks_exit() || e.unsaved_conflict() || e.native_picker_open());
        if !authenticating && !shutdown_prompt {
            self.show_repository_dialog(&ctx);
            self.show_rebase_editor(&ctx);
        }
        if !modal_open {
            repository_menu::show_help(&ctx);
        }
        let can_show_update = !authenticating && !shutdown_prompt && !choosing
            && !native_editor && !stash_confirmation && !inline_prompt
            && !self.settings_open() && !self.initialization.is_open()
            && !self.branches.is_open() && !self.remotes.is_open()
            && self.repository_dialog.is_none() && self.rebase_editor.is_none()
            && !self.operations.modal_open();
        if can_show_update || !self.updater.open {
            self.updater.show(&ctx, update_blocked, self.tools_opened());
        }
        if self.updater.restart_requested && !self.closing {
            self.close(&ctx);
        }

        let can_show_options = !self.closing && !self.pending_exit && !shutdown_prompt && !authenticating
            && !choosing && !native_editor && !inline_prompt && !stash_confirmation
            && !self.settings_open() && !self.initialization.is_open()
            && self.repository_dialog.is_none() && self.rebase_editor.is_none();
        if can_show_options && !self.remotes.is_open() {
            self.operations.open_ready_branch(&mut self.branches);
            if !self.branches.is_open() {
                self.preferences_dirty |= self.operations.options_dialog(
                    &ctx,
                    &mut self.settings,
                    self.git.as_ref(),
                    &self.scheduler,
                );
            }
        }
        if can_show_options && !self.operations.active_modal_open() {
            let remotes_open = self.remotes.is_open();
            if remotes_open {
                self.remotes.show(&ctx, self.git.as_ref(), &mut self.operations, &self.scheduler, true);
            } else {
                self.branches.show(&ctx, self.git.as_ref(), &mut self.operations, &self.scheduler, true);
            }
        }
        if failure_dialog && failure_editor.is_none() {
            self.operations.show_failure(&ctx);
        }
        if let Some(git) = &self.git {
            self.operations.start_requested_force_review(git, &self.scheduler, &ctx);
        }
        self.show_tool_error(&ctx);
        self.errors.show(&ctx, !authenticating);
        self.show_workspaces_dialog(&ctx);
        self.sync_window_title(&ctx);
        if self.operations.take_identity_request() {
            let dialog = self.settings_dialog.get_or_insert_with(|| settings_ui::Dialog::new(&self.settings));
            dialog.show_identity();
        }
        self.operations.show_prompt(&ctx);
        if popup_was_open && !egui::Popup::is_any_open(&ctx) {
            ctx.request_repaint();
        }
    }
}

impl Workspace {
    /// Open In could not start a tool: a modal with OK and a shortcut to Settings > Tools.
    fn show_tool_error(&mut self, ctx: &egui::Context) {
        let Some(error) = self.tool_error.clone() else {
            return;
        };
        let ((ok, tools), dismissed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("tool-launch-error"),
            &strings::text("ToolErrorTitle"),
            420.,
            true,
            true,
            |ui| {
                workspace_style::dialog_body(ui, |ui| {
                    ui.add(egui::Label::new(&error).wrap());
                });
                workspace_style::dialog_footer(ui, |ui| {
                    let tools = ui.button(strings::text("ToolErrorOpenSettings"));
                    let ok = ui.add(egui::Button::new(strings::text("OK")).min_size(egui::vec2(70., 28.)));
                    workspace_style::dialog_initial_focus(ui, (), &[&ok]);
                    (ok.clicked(), tools.clicked())
                })
            },
        );
        if ok || tools || dismissed {
            self.tool_error = None;
        }
        if tools {
            self.settings_dialog
                .get_or_insert_with(|| settings_ui::Dialog::new(&self.settings))
                .show_tools();
        }
    }
}
