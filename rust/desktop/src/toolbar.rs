//! Toolbar with network, branch and stash actions, plus the Activity popup anchored to it.
use super::*;

/// Horizontal padding of the header block: its text clears the corner menu on either side.
const CONTEXT_MARGIN: f32 = 6. + workspace_style::CORNER_MENU_SIZE;

impl Workspace {
    pub(super) fn show_toolbar(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags) {
        let FrameFlags { activity_was_open, sidebar_commit, modal_open, palette, .. } = flags;
        let mut activity_anchor = None;
        egui::Panel::top("toolbar")
            // The bottom gap keeps the header block off the repository tabs below it.
            .frame(workspace_style::pane(palette.chrome, 6, 0).inner_margin(egui::Margin {
                left: 6,
                right: 6,
                top: 0,
                bottom: workspace_style::CONTROL_GAP as i8,
            }))
            .show(ui, |ui| {
                if modal_open {
                    ui.disable();
                }
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button(strings::text("FileMenu"), |ui| {
                        if ui
                            .add_enabled(
                                self.git.is_some()
                                    && self.tabs.len() < 20
                                    && !self.initialization.busy,
                                egui::Button::new(strings::text("NewRepository")),
                            )
                            .on_hover_text(strings::text(if self.git.is_none() {
                                "GitErrorMissingGit"
                            } else if self.tabs.len() >= 20 {
                                "TooManyRepositories"
                            } else if self.initialization.busy {
                                "RustRepositoryCreationBusy"
                            } else {
                                "ActionExplainInit"
                            }))
                            .clicked()
                        {
                            self.initialization.open();
                            ui.close();
                        }

                        if ui
                            .add_enabled(
                                self.git.is_some()
                                    && self.tabs.len() < 20
                                    && !self.initialization.busy,
                                egui::Button::new(strings::text("ActionTitleClone")),
                            )
                            .on_hover_text(strings::text(if self.git.is_none() {
                                "GitErrorMissingGit"
                            } else if self.tabs.len() >= 20 {
                                "TooManyRepositories"
                            } else if self.initialization.busy {
                                "RustRepositoryCreationBusy"
                            } else {
                                "CloneReady"
                            }))
                            .clicked()
                        {
                            self.initialization.open_clone();
                            ui.close();
                        }

                        if ui.button(strings::text("SettingsMenu")).clicked() {
                            self.settings_dialog = Some(settings_ui::Dialog::new(&self.settings));
                            ui.close();
                        }
                        if ui.button(strings::text("OpenRepository")).clicked() {
                            self.pick_repository(&ctx);
                            ui.close();
                        }
                        let recent = self.recent_repositories();
                        ui.add_enabled_ui(!recent.is_empty(), |ui| {
                            ui.menu_button(strings::text("RecentRepositories"), |ui| {
                                for path in recent {
                                    let allowed = self.tabs.len() < 20 || self.tabs.iter().any(|tab| tab.matches_path(&path));
                                    if ui.add_enabled(allowed, egui::Button::new(path.to_string_lossy()).truncate())
                                        .on_disabled_hover_text(strings::text("TooManyRepositories")).clicked()
                                    {
                                        self.open(path, &ctx);
                                        ui.close();
                                    }
                                }
                            });
                        });
                        if ui
                            .add_enabled(
                                !self.tabs.is_empty(),
                                egui::Button::new(strings::text("CloseTab")),
                            )
                            .clicked()
                        {
                            self.close_tab(self.tabs[self.selected].id, &ctx);
                            ui.close();
                        }
                    });
                    ui.menu_button(strings::text("ViewMenu"), |ui| {
                        if ui.button(strings::text("ActivityTitle")).clicked() {
                            self.activity_open = true;
                            ui.close();
                        }

                        ui.menu_button(strings::text("WorkspaceAppearance"), |ui| {
                            for (value, key) in [(0, "WorkspaceDark"), (1, "WorkspaceLight")] {
                                let current = self
                                    .settings
                                    .get("Appearance")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(0);
                                if ui
                                    .selectable_label(current == value, strings::text(key))
                                    .clicked()
                                {
                                    self.settings.set("Appearance", serde_json::json!(value));
                                    theme(&ctx, &self.settings);
                                    self.preferences_dirty = true;
                                    ui.close();
                                }
                            }
                        });
                        ui.separator();
                        if ui.button(strings::text("RefreshRepository")).clicked() {
                            self.refresh(&ctx);
                            ui.close();
                        }
                        let ready = self
                            .tabs
                            .get(self.selected)
                            .is_some_and(|t| !t.loading && !t.view.stale);
                        let older = ready
                            && self
                                .tabs
                                .get(self.selected)
                                .is_some_and(|t| t.page.as_ref().is_some_and(|p| p.next.is_some()));
                        let newer = self.tabs.get(self.selected).is_some_and(|tab| {
                            !tab.loading && !tab.view.identity_blocked
                                && tab.page.as_ref().is_some_and(|page| page.cursor.offset > 0)
                        });
                        let unavailable = self
                            .tabs
                            .get(self.selected)
                            .map(|t| t.history_notice(&ctx))
                            .unwrap_or_else(|| strings::text("HistoryNotLoaded"));
                        if ui
                            .add_enabled(
                                older,
                                egui::Button::new(strings::text("LoadOlderCommits")),
                            )
                            .on_disabled_hover_text(&unavailable)
                            .clicked()
                        {
                            self.page(true, &ctx);
                            ui.close();
                        }
                        if ui
                            .add_enabled(newer, egui::Button::new(strings::text("NewerCommits")))
                            .on_disabled_hover_text(if ready {
                                strings::text("RustHistoryNoNewer")
                            } else {
                                unavailable.clone()
                            })
                            .clicked()
                        {
                            self.page(false, &ctx);
                            ui.close();
                        }
                        let first = self.tabs.get(self.selected).is_some_and(|t| {
                            !t.loading && !t.view.identity_blocked && t.page.is_some()
                        });
                        if ui
                            .add_enabled(
                                first,
                                egui::Button::new(strings::text("FirstHistoryPage"))
                                    .shortcut_text(strings::text("HistoryFirstShortcut")),
                            )
                            .on_disabled_hover_text(
                                self.tabs
                                    .get(self.selected)
                                    .and_then(|t| t.error.as_ref())
                                    .unwrap_or(&unavailable),
                            )
                            .clicked()
                        {
                            self.first_page(&ctx);
                            ui.close();
                        }
                        if let Some(tab) = self.tabs.get(self.selected) {
                            ui.separator();
                            if let Some(page) = &tab.page {
                                let start = if page.entries.is_empty() {
                                    0
                                } else {
                                    page.cursor.offset + 1
                                };
                                ui.label(strings::format(
                                    "HistoryRange",
                                    &[
                                        &start.to_string(),
                                        &(page.cursor.offset + page.entries.len()).to_string(),
                                    ],
                                ));
                            }
                            ui.label(tab.history_notice(&ctx));
                        }
                    });
                    ui.menu_button(strings::text("RepositoryMenu"), |ui| self.repository_menu(ui));
                    ui.menu_button(strings::text("WindowMenu"), |ui| {
                        if ui.button(strings::text("WindowMinimize")).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            ui.close();
                        }
                        let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                        if ui.button(strings::text(if maximized { "WindowRestore" } else { "WindowMaximize" })).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                            ui.close();
                        }
                        if ui.button(strings::text("WindowClose")).clicked() {
                            self.close(&ctx);
                            ui.close();
                        }
                    });
                    ui.menu_button(strings::text("HelpMenu"), |ui| {
                        for key in ["HelpReleaseNotes", "HelpShortcuts"] {
                            if ui.button(strings::text(key)).clicked() {
                                repository_menu::open_help(&ctx, key);
                                ui.close();
                            }
                        }
                        if ui.button(strings::text("RustUpdatesTitle")).clicked() {
                            self.updater.open_window(&ctx);
                            ui.close();
                        }
                    });
                    caption::controls(ui);
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), workspace_style::TOOLBAR_HEIGHT),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = workspace_style::CONTROL_GAP;
                        if workspace_style::action(ui, "OpenRepository", true).clicked() {
                            self.pick_repository(&ctx);
                        }
                        self.operations.divergence = self
                            .tabs
                            .get(self.selected)
                            .map(|t| t.divergence.display())
                            .unwrap_or_default();
                        self.operations.toolbar(
                            ui,
                            &self.settings,
                            self.tabs.get(self.selected).map(|t| &t.path),
                            self.tabs
                                .get(self.selected)
                                .and_then(|t| t.history.as_ref())
                                .map(|h| &h.snapshot),
                            self.git.as_ref(),
                            &self.scheduler,
                        );
                        if !sidebar_commit {
                            let count = self
                                .tabs
                                .get(self.selected)
                                .and_then(|tab| self.tab_markers.count(tab))
                                .filter(|count| *count > 0)
                                .map(|count| count.to_string());
                            if workspace_style::action_with_count(
                                ui,
                                "Commit",
                                self.git.is_some() && !self.tabs.is_empty(),
                                count.as_deref().map(|count| (count, "WorkspaceLocalChanges")),
                            )
                            .clicked()
                            {
                                self.open_commit();
                            }
                        }
                        let left = ui.next_widget_position().x;
                        let right = ui.max_rect().right() - 215.;
                        let update_slot = updater::UPDATE_CARD_WIDTH + 6.;
                        let context_width = (right - left - update_slot).clamp(105., 246.);
                        let centered = ui.max_rect().center().x - context_width / 2.;
                        let context_left =
                            centered.min(right - context_width).max(left + update_slot);
                        ui.add_space((context_left - update_slot - left).max(0.));
                        let offer = self.updater.available_version(self.settings.channel());
                        let (update_rect, _) = ui.allocate_exact_size(
                            egui::vec2(updater::UPDATE_CARD_WIDTH, workspace_style::TOOLBAR_HEIGHT),
                            egui::Sense::hover(),
                        );
                        if offer.is_some() {
                            let mut slot = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(update_rect)
                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            );
                            if slot
                                .add_enabled_ui(self.updater.can_update(), |ui| {
                                    updater::offer_card(ui, offer)
                                })
                                .inner
                            {
                                self.updater.start_update(&ctx);
                            }
                        }
                        ui.add_space(2.);
                        let context_response = egui::Frame::new()
                            .fill(palette.raised)
                            .stroke(egui::Stroke::new(1., palette.border))
                            .corner_radius(6)
                            // Room for the corner menu on both sides keeps the text centered.
                            .inner_margin(egui::Margin::symmetric(CONTEXT_MARGIN as i8, 0))
                            .show(ui, |ui| {
                                ui.set_width((context_width - 2. * CONTEXT_MARGIN - 2.).max(1.));
                                ui.spacing_mut().item_spacing.y = 1.;
                                ui.vertical_centered(|ui| {
                                    if let Some(tab) = self.tabs.get(self.selected) {
                                        let name = tab.name();
                                        let name = path_text::PathText::new(&ctx, &name);
                                        let root = tab.path.to_string_lossy();
                                        let root = path_text::PathText::new(&ctx, &root);
                                        let label = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(name.visual()).size(15.).strong(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(root.visual());
                                        if name.reordered() {
                                            ctx.accesskit_node_builder(label.id, |node| {
                                                node.set_value(name.spoken())
                                            });
                                        }
                                        let branch = tab
                                            .history
                                            .as_ref()
                                            .map(|h| &h.snapshot)
                                            .or_else(|| tab.view.preview.as_ref().map(|(s, _)| s))
                                            .and_then(|snapshot| snapshot.branch.as_deref())
                                            .unwrap_or_default();
                                        let editor =
                                            self.editors.iter().find(|e| tab.owns_editor(e));
                                        let progress = self
                                            .operations
                                            .progress(&tab.path, &self.scheduler)
                                            .or_else(|| editor.and_then(commit::Editor::progress))
                                            .or_else(|| {
                                                tab.locating
                                                    .is_some()
                                                    .then(|| strings::text("HistoryLocatingCommit"))
                                            })
                                            .or_else(|| {
                                                tab.loading.then(|| strings::text("HistoryLoading"))
                                            });
                                        let active = progress.is_some();
                                        let status = progress.or_else(|| {
                                            let completed = self.operations.summary(&tab.path);
                                            let local = editor.and_then(|e| e.status.clone());
                                            match (completed, local) {
                                                (Some(run), Some(local)) => {
                                                    Some(format!("{run} · {local}"))
                                                }
                                                (run, local) => run.or(local),
                                            }
                                        });
                                        let width = ui.available_width();
                                        let branch_width = ui
                                            .painter()
                                            .layout_no_wrap(
                                                branch.to_owned(),
                                                egui::FontId::proportional(14.),
                                                palette.text,
                                            )
                                            .size()
                                            .x
                                            .min(width * 0.55);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(width, 17.),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.;
                                                ui.add_space((width - branch_width) / 2.);
                                                if !branch.is_empty() {
                                                    ui.add_sized(
                                                        egui::vec2(branch_width, 17.),
                                                        egui::Label::new(
                                                            RichText::new(branch).size(14.),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(branch);
                                                }
                                                if active {
                                                    ui.add(egui::Spinner::new().size(13.));
                                                }
                                                if let Some(status) = status {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&status)
                                                                .small()
                                                                .color(palette.muted),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(status);
                                                }
                                            },
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new(strings::text("AppTitle"))
                                                .size(15.)
                                                .strong(),
                                        );
                                        ui.allocate_space(egui::vec2(0., 17.));
                                    }
                                });
                            });
                        let rect = context_response.response.rect;
                        activity_anchor = Some(rect.center_bottom() + egui::vec2(0., 4.));
                        let activity = context_response.response.interact(egui::Sense::click());
                        let activity_title = strings::text("ActivityTitle");
                        activity.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                &activity_title,
                            )
                        });
                        let corner = egui::Rect::from_min_size(
                            egui::pos2(rect.right() - workspace_style::CORNER_MENU_SIZE - 3., rect.top() + 3.),
                            egui::Vec2::splat(workspace_style::CORNER_MENU_SIZE),
                        );
                        let menu_label = strings::text("ActivityMenu");
                        let menu = workspace_style::corner_menu(ui, corner, ui.scope_id().with("activity-menu"), &menu_label);
                        if activity.on_hover_text(activity_title).clicked() || menu.clicked() {
                            self.activity_open = !self.activity_open;
                        }
                        if self.branches.toolbar(
                            ui,
                            self.tabs
                                .get(self.selected)
                                .and_then(|t| t.history.as_ref())
                                .map(|h| &h.snapshot),
                            self.git.is_some() && self.tabs.get(self.selected).is_some(),
                        ) && let Some(tab) = self.tabs.get(self.selected)
                        {
                            self.operations.defer_new_branch(
                                &tab.path,
                                &self.settings,
                                &self.scheduler,
                                &ctx,
                            );
                        }
                        let tab = self.tabs.get(self.selected);
                        if let Some(kind) = repository_tools::toolbar(ui, tab.is_some())
                            && let Some(tab) = tab
                        {
                            let path = tab.path.clone();
                            let settings = self.settings.clone();
                            self.begin_tool_handoff(&ctx, move || {
                                repository_tools::launch(kind, &path, &settings)
                            });
                        }
                    },
                );
                if self.initialization.busy
                    && let Some(summary) = &self.initialization.summary
                {
                    ui.label(summary);
                }
                if let Some(notice) = &self.notice {
                    ui.colored_label(palette.diff_removed_text, notice);
                }
            });
        if self.activity_open {
            let mut open = true;
            let selected_path = self.tabs.get(self.selected).map(|t| t.path.clone());
            let available = ctx.content_rect();
            let min_size = egui::vec2(360., 180.);
            let size = egui::vec2(760., 415.)
                .min(available.size() - egui::vec2(16., 80.))
                .max(min_size);
            let title = strings::text("ActivityTitle");
            let mut window = egui::Window::new(&title)
                .id(egui::Id::unique("workspace-activity"))
                .enabled(!modal_open && !self.closing)
                .default_size(size)
                .min_size(min_size)
                .resizable(true)
                .collapsible(false);
            if let Some(anchor) = activity_anchor {
                let x = (anchor.x - size.x / 2.)
                    .min(available.right() - size.x)
                    .max(available.left());
                let pos = egui::pos2(x, anchor.y);
                window = window.default_pos(pos);
                if !activity_was_open {
                    window = window.current_pos(pos);
                }
            }
            let mut reopen = None;
            workspace_style::show_closable_window(&ctx, window, &title, &mut open, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (filter, key) in [
                            (operations::ActivityFilter::All, "ActivityAll"),
                            (operations::ActivityFilter::User, "ActivityUser"),
                            (operations::ActivityFilter::Background, "ActivityBackground"),
                        ] {
                            ui.selectable_value(&mut self.operations.filter, filter, strings::text(key));
                        }
                        ui.separator();
                        ui.checkbox(&mut self.activity_all, strings::text("ActivityAllRepositories"));
                    });
                    ui.separator();
                    let scope = selected_path.as_ref().filter(|_| !self.activity_all);
                    reopen = self.operations.activity(ui, scope, &self.scheduler);
                });
            self.activity_open = open;
            if let Some((path, owner)) = reopen {
                self.reopen_failed_commit(path, owner, &ctx);
            }
        }
    }
}
