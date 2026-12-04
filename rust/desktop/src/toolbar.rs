//! Toolbar with network, branch and stash actions, plus the Activity popup anchored to it.
use super::*;

/// Horizontal padding of the header block: its text clears the corner menu on either side.
const CONTEXT_MARGIN: f32 = 6. + workspace_style::CORNER_MENU_SIZE;
/// Width of the header block's outline.
const CONTEXT_STROKE: f32 = 1.;
/// The header block's width where the toolbar has room for it centered.
pub(super) const CONTEXT_MAX_WIDTH: f32 = 320.;
/// Narrower windows shrink the block, centered, down to this; below it the block moves
/// right of center instead, and only a window without room for this shrinks it further.
const CONTEXT_CENTERED_WIDTH: f32 = 246.;
const CONTEXT_MIN_WIDTH: f32 = 105.;
/// Room kept for the actions after the header block (Branch, Open In, Console) until a frame
/// has measured them.
const TRAILING_GUESS: f32 = 215.;

impl Workspace {
    /// Fetch all open repositories: every tab, loaded or not, each with its saved Fetch
    /// options. A tab whose repository was replaced waits for the user, so it is left out.
    pub(super) fn fetch_all_open(&mut self, ctx: &egui::Context) {
        let Some(git) = self.git.clone() else {
            return;
        };
        let open = self
            .tabs
            .iter()
            .filter(|tab| !tab.view.identity_blocked)
            .map(|tab| operations::OpenRepository {
                path: tab.path.clone(),
                snapshot: tab.history.as_ref().map(|history| history.snapshot.clone()),
            })
            .collect();
        self.operations.fetch_all(open, &self.settings, &git, &self.scheduler, ctx);
    }

    pub(super) fn show_toolbar(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags) {
        let FrameFlags { activity_was_open, sidebar_commit, modal_open, palette, .. } = flags;
        let mut activity_anchor = None;
        let mut activity_toggle = None;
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
                    let file = ui.menu_button(strings::text("FileMenu"), |ui| {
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
                                "NewRepositoryTip"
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
                                "CloneTip"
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
                            crate::workspace_style::submenu(ui, strings::text("RecentRepositories"), |ui| {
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
                    }).response;
                    let view = ui.menu_button(strings::text("ViewMenu"), |ui| {
                        if ui.button(strings::text("ActivityTitle")).clicked() {
                            self.activity_open = true;
                            ui.close();
                        }

                        crate::workspace_style::submenu(ui, strings::text("WorkspaceAppearance"), |ui| {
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
                        if let Some(tab) = self.tabs.get(self.selected) {
                            ui.separator();
                            ui.label(tab.history_notice(&ctx));
                        }
                    }).response;
                    let repository =
                        ui.menu_button(strings::text("RepositoryMenu"), |ui| self.repository_menu(ui)).response;
                    let window = ui.menu_button(strings::text("WindowMenu"), |ui| {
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
                    }).response;
                    let help = ui.menu_button(strings::text("HelpMenu"), |ui| {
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
                    }).response;
                    // Like a Windows menu, an open menu closes when a click elsewhere takes focus from Shovel.
                    // Before the caption controls, so the drag strip comes back in the same frame.
                    if ctx.input(|i| i.events.contains(&egui::Event::WindowFocused(false))) {
                        for title in [file, view, repository, window, help] {
                            egui::Popup::close_id(&ctx, egui::Popup::default_response_id(&title));
                        }
                    }
                    caption::controls(ui);
                });
                // The row is as tall as the framed header block, so the actions before it and
                // after it are centered on the same line and their captions share a baseline.
                let row_height = workspace_style::TOOLBAR_HEIGHT.max(header_status::height(ui) + 2. * CONTEXT_STROKE);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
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
                        self.preferences_dirty |= self.operations.toolbar(
                            ui,
                            &mut self.settings,
                            self.tabs.get(self.selected).map(|t| &t.path),
                            self.tabs
                                .get(self.selected)
                                .and_then(|t| t.history.as_ref())
                                .map(|h| &h.snapshot),
                            self.git.as_ref(),
                            &self.scheduler,
                        );
                        if self.operations.take_fetch_all_request() {
                            self.fetch_all_open(&ctx);
                        }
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
                        // The header block: centered in the window and CONTEXT_MAX_WIDTH wide
                        // where that fits between the actions on either side. The update card's
                        // slot is kept even without an update, so an offer never moves the block.
                        let left = ui.next_widget_position().x;
                        let trailing_id = ui.scope_id().with("toolbar-trailing");
                        let trailing = ui.ctx().data(|d| d.get_temp::<f32>(trailing_id)).unwrap_or(TRAILING_GUESS);
                        let right = ui.max_rect().right() - trailing;
                        let update_slot = updater::UPDATE_CARD_WIDTH + 6.;
                        let center = ui.max_rect().center().x;
                        let centered_room = 2. * (center - left - update_slot).min(right - center);
                        let context_width = centered_room
                            .clamp(CONTEXT_CENTERED_WIDTH, CONTEXT_MAX_WIDTH)
                            .min(right - left - update_slot)
                            .max(CONTEXT_MIN_WIDTH);
                        let context_left = (center - context_width / 2.)
                            .min(right - context_width)
                            .max(left + update_slot);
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
                            .stroke(egui::Stroke::new(CONTEXT_STROKE, palette.border))
                            .corner_radius(crate::workspace_style::radius::MEDIUM)
                            // Room for the corner menu on both sides keeps the text centered.
                            .inner_margin(egui::Margin::symmetric(CONTEXT_MARGIN as i8, 0))
                            .show(ui, |ui| {
                                let width = (context_width - 2. * CONTEXT_MARGIN - 2.).max(1.);
                                let tab = self.tabs.get(self.selected);
                                let path = tab.map(|tab| tab.path.as_path());
                                let busy = header_status::current(&self.operations, &self.auto_fetch.progress, &self.scheduler, path);
                                let hover = tab.and_then(|tab| self.operations.progress(&tab.path, &self.scheduler));
                                // Reads, staging and locating: a spinner by the name, never a roll.
                                let housekeeping = tab.is_some_and(|tab| {
                                    tab.loading
                                        || tab.locating.is_some()
                                        || tab.sidebar.pending()
                                        || self.operations.housekeeping(&tab.path)
                                        || self.editors.iter().any(|e| tab.owns_editor(e) && e.reading())
                                });
                                let names = tab.map(|tab| (tab.name(), tab.path.to_string_lossy()));
                                let idle = tab.zip(names.as_ref()).map(|(tab, (name, root))| {
                                    let editor = self.editors.iter().find(|e| tab.owns_editor(e));
                                    let local = editor.and_then(|e| e.status.clone());
                                    let last = match (self.operations.summary(&tab.path), local) {
                                        (Some(run), Some(local)) => Some(format!("{run} · {local}")),
                                        (run, local) => run.or(local),
                                    };
                                    header_status::Idle {
                                        name,
                                        root,
                                        branch: tab
                                            .history
                                            .as_ref()
                                            .map(|h| &h.snapshot)
                                            .or_else(|| tab.view.preview.as_ref().map(|(s, _)| s))
                                            .and_then(|snapshot| snapshot.branch.as_deref())
                                            .unwrap_or_default(),
                                        last,
                                    }
                                });
                                let header = header_status::Header { owner: path, busy, housekeeping, hover, idle };
                                header_status::show(ui, width, CONTEXT_MARGIN, header, &palette);
                            });
                        let rect = context_response.response.rect;
                        activity_anchor = Some(rect.center_bottom() + egui::vec2(0., 4.));
                        activity_toggle = Some(rect);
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
                        // Measure what follows the block, for the next frame's room.
                        let branch_end = ui.next_widget_position().x;
                        let tab = self.tabs.get(self.selected);
                        let tools = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            repository_tools::toolbar(ui, tab.is_some())
                        });
                        let measured = (branch_end - rect.right())
                            + (ui.max_rect().right() - tools.response.rect.left())
                            + workspace_style::CONTROL_GAP;
                        if (measured - trailing).abs() > 0.5 {
                            ui.ctx().data_mut(|d| d.insert_temp(trailing_id, measured));
                            ui.ctx().request_repaint();
                        }
                        if let Some(kind) = tools.inner
                            && let Some(tab) = tab
                        {
                            let path = tab.path.clone();
                            self.open_tool(kind, path, &ctx);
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
            let min_size = egui::vec2(360., 200.);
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
            let dismissible = !modal_open && !self.closing;
            workspace_style::show_light_dismiss_window(&ctx, window, &title, &mut open, activity_toggle, dismissible, |ui| {
                    // Fill the saved size whatever the content, so an empty tab keeps the window's size.
                    ui.set_min_size(ui.available_size());
                    ui.horizontal_wrapped(|ui| {
                        for (filter, key) in [
                            (operations::ActivityFilter::All, "ActivityAll"),
                            (operations::ActivityFilter::User, "ActivityUser"),
                            (operations::ActivityFilter::Background, "ActivityBackground"),
                        ] {
                            let selected = self.operations.filter == filter;
                            if workspace_style::accent_tab(ui, selected, &strings::text(key)).clicked() {
                                self.operations.filter = filter;
                            }
                        }
                        ui.separator();
                        ui.checkbox(&mut self.activity_all, strings::text("ActivityAllRepositories"));
                    });
                    ui.separator();
                    let scope = selected_path.as_ref().filter(|_| !self.activity_all);
                    reopen = self.operations.activity(ui, scope, &self.scheduler, &self.auto_fetch.progress);
                });
            self.activity_open = open;
            if let Some((path, owner)) = reopen {
                self.reopen_failed_commit(path, owner, &ctx);
            }
        }
    }
}
