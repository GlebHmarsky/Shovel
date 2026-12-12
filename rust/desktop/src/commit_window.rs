//! The Commit window shell: the native window or inline view, its saved size and
//! pane widths, shortcuts, and the order its panels are drawn in.
use super::*;
impl Editor {
    pub fn restore_layout(&mut self, settings: &shovel_core::settings::Settings) {
        if let Some(layout) = settings.get("CommitLayout") {
            let value = |key: &str, default: f32, min: f32, max: f32| {
                layout
                    .get(key)
                    .and_then(|v| v.as_f64())
                    .map(|v| (v as f32).clamp(min, max))
                    .unwrap_or(default)
            };
            self.size = egui::vec2(
                value("Width", 1200., 900., 7680.),
                value("Height", 800., 620., 4320.),
            );
            self.files_width = value("FilesWidth", 380., 250., 3000.);
            self.unstaged_share = value("UnstagedShare", 0.5, 0., 1.);
            let (min, max) = message::MESSAGE_HEIGHT_LIMITS;
            self.message_area = layout.get("MessageHeight").and_then(|v| v.as_f64()).map(|v| (v as f32).clamp(min, max));
        }
        if let Some(layout) = crate::window_geometry::saved_layout(settings, "CommitWindow") {
            self.size = egui::vec2(
                layout["Width"].as_f64().unwrap().clamp(900., 7680.) as f32,
                layout["Height"].as_f64().unwrap().clamp(620., 4320.) as f32,
            );
        }
    }
    pub fn save_layout(&self, settings: &mut shovel_core::settings::Settings) {
        let mut layout = settings
            .get("CommitLayout")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        for (key, value) in [
            ("Width", self.size.x),
            ("Height", self.size.y),
            ("FilesWidth", self.files_width),
            ("UnstagedShare", self.unstaged_share),
        ] {
            layout.insert(key.into(), serde_json::json!(value));
        }
        if let Some(height) = self.message_area {
            layout.insert("MessageHeight".into(), serde_json::json!(height));
        }
        settings.set("CommitLayout", serde_json::Value::Object(layout));
        crate::window_geometry::save_layout(settings, "CommitWindow", self.size, false);
    }
    pub(super) fn observe_geometry(&mut self, ctx: &egui::Context, class: egui::ViewportClass) {
        if class != egui::ViewportClass::EmbeddedWindow {
            self.geometry.observe(ctx);
            if let Some(size) = self.geometry.native_size {
                self.size = size;
            }
        }
    }
    pub fn native_modal_visible(&self, ctx: &egui::Context) -> bool {
        self.open && !self.inline && !crate::native_windows::handle(ctx, self.viewport()).is_null()
    }

    pub(super) fn viewport(&self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("commit", &self.recovery_id))
    }

    /// Draws the Commit window; `failure`, when given, draws a failed command's dialog
    /// over it.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        enabled: bool,
        mut failure: Option<impl FnMut(&egui::Context)>,
    ) {
        let id = self.viewport();
        let inspector_input = enabled && !self.has_prompt();
        if let Some(inspector) = &mut self.inspector {
            let launcher = crate::native_windows::handle(ctx, id);
            inspector.show(ctx, launcher, inspector_input);
        }
        let launcher = crate::native_windows::handle(ctx, id);
        for inspector in &mut self.additional_inspectors {
            inspector.show(ctx, launcher, inspector_input);
        }
        if !self.open || self.inline {
            return;
        }
        let title = format!(
            "{} · {}",
            text("LocalChanges"),
            self.path.file_name().unwrap_or_default().to_string_lossy()
        );
        let mut visible = false;
        crate::native_windows::show(
            ctx, id,
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size(crate::window_geometry::points(ctx, self.size))
                .with_min_inner_size(crate::window_geometry::points(ctx, egui::vec2(900., 620.)))
                .with_minimize_button(false)
                .with_maximize_button(false),
            std::ptr::null_mut(),
            enabled,
            |ui, class| {
                visible = ui.is_visible();
                let ctx = ui.ctx().clone();
                // A failed command's dialog over the window blocks it like the window's own
                // reviews do.
                let failing = failure.is_some();
                if ctx.input(|i| i.viewport().close_requested()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    if enabled && !failing && !self.has_prompt() && !self.native_picker_open() {
                        self.request_leave(Leave::Close, &ctx);
                    }
                }
                self.observe_geometry(&ctx, class);
                self.show_contents(ui, enabled && !failing);
                if let Some(show) = &mut failure {
                    show(&ctx);
                }
            },
        );
        // An embedded viewport's first sizing pass is invisible; only a displayed
        // editor may begin its requested reads.
        if visible && !self.initialized {
            self.initialize(ctx);
        }
    }

    pub fn show_inline(&mut self, ui: &mut egui::Ui, enabled: bool) {
        if ui.is_visible() && !self.initialized {
            self.initialize(ui.ctx());
        }
        let id = egui::Id::unique(("inline_commit", &self.path));
        ui.push_id(id, |ui| self.show_contents(ui, enabled));
    }

    pub(super) fn show_contents(&mut self, ui: &mut egui::Ui, enabled: bool) {
        let ctx = ui.ctx().clone();
        let protected = self.has_prompt() || self.native_picker_open();
        if !self.inline {
            crate::workspace_style::modal_focus(&ctx, protected);
        }
        if !enabled || protected {
            ui.disable();
        }
        if self.has_prompt() {
            // egui clicks a focused button on any Enter press. In a review only a
            // fresh, plain Enter answers: a held or Ctrl+Enter commit shortcut must
            // not cancel it, let alone confirm a discard or an amend.
            ctx.input_mut(|input| {
                input.events.retain(|event| {
                    !matches!(event, egui::Event::Key {
                        key: egui::Key::Enter, pressed: true, repeat, modifiers, ..
                    } if *repeat || !modifiers.is_none())
                });
            });
        }
        if !self.inline
            && enabled
            && !protected
            && ctx.input(|i| i.key_pressed(egui::Key::F5))
        {
            self.request_refresh(&ctx);
        }
        let commit_shortcut = if enabled && !protected && self.file_menu.is_none() {
            ctx.input_mut(|input| {
                let index = input.events.iter().position(|event| {
                    matches!(event, egui::Event::Key {
                    key: egui::Key::Enter, pressed: true, modifiers, ..
                } if modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd)
                })?;
                match input.events.remove(index) {
                    egui::Event::Key { modifiers, repeat: false, .. } => Some(modifiers.shift),
                    _ => None,
                }
            })
        } else {
            None
        };
        // Ctrl+F anywhere in Local Changes opens the file filter (History keeps its own).
        if enabled
            && !protected
            && self.file_menu.is_none()
            && ctx.input(|i| i.modifiers.ctrl && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(egui::Key::F))
        {
            self.open_file_search(&ctx);
        }
        // An open dropdown (Stage, Commit, the filter's mode menu) or a focused field takes
        // Escape before the window, though they are drawn after this.
        let escape = crate::workspace_style::escape_closes(&ctx);
        if !self.inline
            && enabled
            && escape
            && self.leave.is_none()
            && self.file_menu.is_none()
            && self.file_confirmation.is_none()
            && self.line_discard.is_none()
            && !self.filter_takes_escape(&ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.request_leave(Leave::Close, &ctx);
        }
        if let Some(error) = &self.snapshot_error {
            egui::Panel::top("commit-status-error").show(ui, |ui| {
                let message = if self.context.is_some() {
                    "CommitPreviousStatus"
                } else {
                    "CommitStatusUnavailable"
                };
                let title = egui::RichText::new(text(message)).color(ui.visuals().error_fg_color);
                crate::workspace_style::collapsing_header(title).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(100.).show(ui, |ui| {
                        ui.add(egui::Label::new(error).selectable(true).wrap());
                    });
                });
            });
        }
        // Left column: the file lists and the message block; the diff takes the rest at
        // full height, with Git's hook output under it.
        self.show_file_lists(ui, commit_shortcut);
        if !self.operation_output.is_empty() || self.operation_error.is_some() {
            egui::Panel::bottom("commit-output").show(ui, |ui| {
                // A failed commit or stash names its error here, with Git's output under it.
                if let Some(error) = &self.operation_error {
                    ui.add(egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color)).wrap());
                }
                if self.operation_output.is_empty() {
                    return;
                }
                crate::workspace_style::collapsing_header(text("ActionOutput")).show(ui, |ui| {
                    egui::ScrollArea::both().max_height(150.).show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&self.operation_output).monospace(),
                            )
                            .selectable(true),
                        );
                    });
                });
            });
        }
        self.open_conflict();
        self.show_diff_pane(ui);
        if enabled {
            self.show_file_menu(&ctx);
            self.show_file_confirmation(&ctx);
            self.show_line_discard(&ctx);
            if !self.inline || !self.exit_prompt_open() {
                self.show_leave_prompt(&ctx);
            }
        }
        if enabled && !protected {
            self.file_shortcuts(&ctx);
        }
    }
}
