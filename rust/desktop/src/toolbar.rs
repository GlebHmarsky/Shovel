//! Toolbar with network, branch and stash actions, plus the Activity popup anchored to it.
use super::*;
use crate::workspace_style::{MenuIcon, icon};
use shovel_core::settings::MAX_TABS;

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
/// Room kept for the actions after the header block (Branch, Open In, Console, Workspaces) until a frame
/// has measured them.
const TRAILING_GUESS: f32 = 288.;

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

    /// The menu bar's File menu. Every top menu has the icon column (`context_menu::with_icons`).
    fn file_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let room = self.tabs.len() < MAX_TABS;
        let creatable = self.git.is_some() && room && !self.initialization.busy;
        let refusal = if self.git.is_none() {
            Some("GitErrorMissingGit")
        } else if !room {
            Some("TooManyRepositories")
        } else if self.initialization.busy {
            Some("RustRepositoryCreationBusy")
        } else {
            None
        };
        let new = MenuIcon::glyph(icon::FOLDER_PLUS);
        if context_menu::icon_item(ui, Some(new), strings::text("NewRepository"), None, creatable)
            .on_hover_text(strings::text(refusal.unwrap_or("NewRepositoryTip")))
            .clicked()
        {
            self.initialization.open();
        }
        let clone = MenuIcon::glyph(icon::CLOUD_ARROW_DOWN);
        if context_menu::icon_item(ui, Some(clone), strings::text("ActionTitleClone"), None, creatable)
            .on_hover_text(strings::text(refusal.unwrap_or("CloneTip")))
            .clicked()
        {
            self.initialization.open_clone();
        }
        let settings = MenuIcon::glyph(icon::GEAR);
        if context_menu::icon_item(ui, Some(settings), strings::text("SettingsMenu"), None, true).clicked() {
            self.settings_dialog = Some(settings_ui::Dialog::new(&self.settings));
        }
        let open = MenuIcon::action("OpenRepository");
        if context_menu::icon_item(ui, open, strings::text("OpenRepository"), None, room)
            .on_disabled_hover_text(strings::text("TooManyRepositories"))
            .clicked()
        {
            self.pick_repository(ctx);
        }
        let recent = self.recent_repositories();
        let history = MenuIcon::glyph(icon::CLOCK_COUNTER_CLOCKWISE);
        context_menu::icon_submenu(ui, Some(history), strings::text("RecentRepositories"), !recent.is_empty(), |ui| {
            for path in recent {
                let allowed = room || self.tabs.iter().any(|tab| tab.matches_path(&path));
                let folder = MenuIcon::glyph(icon::FOLDER);
                if context_menu::truncated_item(ui, Some(folder), path.to_string_lossy(), allowed)
                    .on_disabled_hover_text(strings::text("TooManyRepositories"))
                    .clicked()
                {
                    self.open(path, ctx);
                }
            }
        });
        let close = MenuIcon::glyph(icon::X);
        let keys = context_menu::keys(ctx, egui::Modifiers::CTRL, egui::Key::W);
        if context_menu::icon_item(ui, Some(close), strings::text("CloseTab"), Some(&keys), !self.tabs.is_empty()).clicked() {
            self.close_tab(self.tabs[self.selected].id, ctx);
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let activity = MenuIcon::glyph(icon::PULSE);
        if context_menu::icon_item(ui, Some(activity), strings::text("ActivityTitle"), None, true).clicked() {
            self.activity_open = true;
        }
        let appearance = MenuIcon::glyph(icon::CIRCLE_HALF);
        context_menu::icon_submenu(ui, Some(appearance), strings::text("WorkspaceAppearance"), true, |ui| {
            let current = self.settings.get("Appearance").and_then(serde_json::Value::as_u64).unwrap_or(0);
            for (value, key, glyph) in [(0, "WorkspaceDark", icon::MOON), (1, "WorkspaceLight", icon::SUN)] {
                if context_menu::icon_choice(ui, Some(MenuIcon::glyph(glyph)), strings::text(key), current == value).clicked() {
                    self.settings.set("Appearance", serde_json::json!(value));
                    theme(ctx, &self.settings);
                    self.preferences_dirty = true;
                }
            }
        });
        context_menu::separator(ui);
        let refresh = MenuIcon::glyph(icon::ARROW_CLOCKWISE);
        let keys = context_menu::keys(ctx, egui::Modifiers::NONE, egui::Key::F5);
        if context_menu::icon_item(ui, Some(refresh), strings::text("RefreshRepository"), Some(&keys), true).clicked() {
            self.refresh(ctx);
        }
        if let Some(tab) = self.tabs.get(self.selected) {
            context_menu::separator(ui);
            context_menu::note(ui, tab.history_notice(ctx));
        }
    }

    fn window_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // The caption buttons' own glyphs.
        let minimize = MenuIcon::glyph(icon::MINUS);
        if context_menu::icon_item(ui, Some(minimize), strings::text("WindowMinimize"), None, true).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        let (key, glyph) = if maximized { ("WindowRestore", icon::COPY) } else { ("WindowMaximize", icon::SQUARE) };
        if context_menu::icon_item(ui, Some(MenuIcon::glyph(glyph)), strings::text(key), None, true).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        let close = MenuIcon::glyph(icon::X);
        if context_menu::icon_item(ui, Some(close), strings::text("WindowClose"), None, true).clicked() {
            self.close(ctx);
        }
    }

    fn help_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        for (key, glyph) in [("HelpReleaseNotes", icon::FILE_TEXT), ("HelpShortcuts", icon::KEYBOARD)] {
            if context_menu::icon_item(ui, Some(MenuIcon::glyph(glyph)), strings::text(key), None, true).clicked() {
                repository_menu::open_help(ctx, key);
            }
        }
        let updates = MenuIcon::glyph(icon::ARROW_CIRCLE_UP);
        if context_menu::icon_item(ui, Some(updates), strings::text("RustUpdatesTitle"), None, true).clicked() {
            self.updater.open_window(ctx);
        }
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
                        context_menu::with_icons(ui, |ui| self.file_menu(ui, &ctx))
                    }).response;
                    let view = ui.menu_button(strings::text("ViewMenu"), |ui| {
                        context_menu::with_icons(ui, |ui| self.view_menu(ui, &ctx))
                    }).response;
                    let repository = ui.menu_button(strings::text("RepositoryMenu"), |ui| {
                        context_menu::with_icons(ui, |ui| self.repository_menu(ui))
                    }).response;
                    let window = ui.menu_button(strings::text("WindowMenu"), |ui| {
                        context_menu::with_icons(ui, |ui| self.window_menu(ui, &ctx))
                    }).response;
                    let help = ui.menu_button(strings::text("HelpMenu"), |ui| {
                        context_menu::with_icons(ui, |ui| self.help_menu(ui, &ctx))
                    }).response;
                    // Like a Windows menu, an open menu closes when a click elsewhere takes focus from Shovel.
                    // Before the caption controls, so the drag strip comes back in the same frame.
                    if ctx.input(|i| i.events.contains(&egui::Event::WindowFocused(false))) {
                        for title in [file, view, repository, window, help] {
                            egui::Popup::close_id(&ctx, egui::Popup::default_response_id(&title));
                        }
                    }
                    let title = self.settings.workspace_in_title().then(|| workspaces::active_name(&self.settings));
                    caption::controls(ui, title.as_deref());
                });
                // The row is as tall as the framed header block, so the actions before it and
                // after it are centered on the same line and their captions share a baseline.
                let row_height = workspace_style::TOOLBAR_HEIGHT.max(header_status::height(ui) + 2. * CONTEXT_STROKE);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = workspace_style::CONTROL_GAP;
                        if workspace_style::action(ui, "OpenRepository", self.tabs.len() < MAX_TABS)
                            .on_disabled_hover_text(strings::text("TooManyRepositories"))
                            .clicked()
                        {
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
                            let conflicts = self
                                .tabs
                                .get(self.selected)
                                .is_some_and(|tab| self.tab_markers.has_conflicts(tab));
                            let commit = workspace_style::action_with_count(
                                ui,
                                "Commit",
                                self.git.is_some() && !self.tabs.is_empty(),
                                count.as_deref().map(|count| (count, "WorkspaceLocalChanges")),
                            );
                            // Unresolved files mark the button that leads to them.
                            let commit = if conflicts {
                                let size = workspace_style::BADGE_SIZE / 2.;
                                workspace_style::conflict_mark(
                                    ui,
                                    egui::pos2(commit.rect.left() + size + 1., commit.rect.top() + size + 1.),
                                );
                                commit.on_hover_text(strings::text("ConflictsNeedAttention"))
                            } else {
                                commit
                            };
                            if commit.clicked() {
                                self.open_commit();
                            }
                        }
                        // The header block: centered in the window and CONTEXT_MAX_WIDTH wide
                        // where that fits between the actions on either side. The update card's
                        // slot is kept even without an update, so an offer never moves the block.
                        // The LFS bar sits between that slot and the block; without an offer it
                        // takes the slot's room first, so the block moves only for the rest.
                        let left = ui.next_widget_position().x;
                        let trailing_id = ui.scope_id().with("toolbar-trailing");
                        let trailing = ui.ctx().data(|d| d.get_temp::<f32>(trailing_id)).unwrap_or(TRAILING_GUESS);
                        let right = ui.max_rect().right() - trailing;
                        let offer = self.updater.available_version(self.settings.channel());
                        let lfs = self.tabs.get(self.selected).and_then(|tab| {
                            let refusal = if self.operations.lfs_pruning(&tab.path) {
                                Some("LfsPruneRunning")
                            } else {
                                self.repository_menu_unavailable(repository_menu::Item::LfsPrune)
                            };
                            lfs_status::bar(&self.settings, &tab.path, refusal)
                        });
                        let lfs_width = lfs.as_ref().map_or(0., |bar| lfs_status::width(ui, bar));
                        let card = if offer.is_some() || lfs.is_none() { updater::UPDATE_CARD_WIDTH } else { 0. };
                        let update_slot = (card + 6. + lfs_width + if lfs.is_some() { 4. } else { 0. })
                            .max(updater::UPDATE_CARD_WIDTH + 6.);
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
                        let (slot_rect, _) = ui.allocate_exact_size(
                            egui::vec2(update_slot - 6., workspace_style::TOOLBAR_HEIGHT),
                            egui::Sense::hover(),
                        );
                        // Right-aligned against the block: [update card] [LFS bar] block.
                        let lfs_rect = egui::Rect::from_min_max(
                            egui::pos2(slot_rect.right() - lfs_width, slot_rect.top()),
                            slot_rect.right_bottom(),
                        );
                        let update_rect = egui::Rect::from_min_size(
                            egui::pos2(
                                if lfs.is_some() { lfs_rect.left() - 4. - updater::UPDATE_CARD_WIDTH } else { slot_rect.left() },
                                slot_rect.top(),
                            ),
                            egui::vec2(updater::UPDATE_CARD_WIDTH, workspace_style::TOOLBAR_HEIGHT),
                        );
                        let prune = lfs.as_ref().is_some_and(|bar| lfs_status::show(ui, lfs_rect, bar));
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
                        if prune {
                            self.invoke_repository_item(repository_menu::Item::LfsPrune, &ctx);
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
                                // A pending rename of the current branch shows its new name.
                                let renamed = tab.and_then(|tab| {
                                    let real = tab.history.as_ref()?.snapshot.branch.as_deref();
                                    self.operations.refs.tab(tab).branch(real).filter(|drawn| Some(drawn.as_str()) != real)
                                });
                                let idle = tab.zip(names.as_ref()).map(|(tab, (name, root))| {
                                    let editor = self.editors.iter().find(|e| tab.owns_editor(e));
                                    let local = editor.and_then(|e| e.status.clone());
                                    let last = match (self.operations.summary(&tab.path), local) {
                                        (Some(run), Some(local)) => Some(format!("{run} · {local}")),
                                        (run, local) => run.or(local),
                                    };
                                    let snapshot = tab
                                        .history
                                        .as_ref()
                                        .map(|h| &h.snapshot)
                                        .or_else(|| tab.view.preview.as_ref().map(|(s, _)| s));
                                    header_status::Idle {
                                        name,
                                        root,
                                        branch: snapshot
                                            .and_then(|snapshot| snapshot.branch.as_deref())
                                            .map(|real| renamed.as_deref().unwrap_or(real))
                                            .unwrap_or_default(),
                                        // No branch, but a commit: a detached HEAD.
                                        detached: snapshot
                                            .filter(|snapshot| snapshot.branch.is_none())
                                            .and_then(|snapshot| snapshot.head.as_deref()),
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
                        let mut workspace_choice = None;
                        let tools = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            workspace_choice = workspaces::toolbar(ui, &self.settings);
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
                        match workspace_choice {
                            Some(workspaces::Choice::Switch(id)) => self.switch_workspace(&id, &ctx),
                            Some(workspaces::Choice::Configure) => {
                                self.workspaces_dialog = Some(workspaces::Dialog::new(&self.settings));
                            }
                            None => {}
                        }
                    },
                );
                if self.initialization.busy
                    && let Some(summary) = &self.initialization.summary
                {
                    ui.label(summary);
                }
                // A close's waiting text, only while it still waits (errors go to `errors`).
                if self.notice.is_some()
                    && !self.pending_exit
                    && !self.git_selection.busy()
                    && !self.scheduler.has_accepted_work()
                {
                    self.notice = None;
                }
                if let Some(notice) = &self.notice {
                    notice_dialog::show_wait_line(ui, notice);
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

#[cfg(test)]
mod tests {
    use crate::operations::Kind;
    use crate::repository_menu::Item;
    use crate::workspace_interaction_tests::{button, frame, sidebar_point, workspace};
    use crate::workspace_style::{MENU_ICON, MenuIcon};
    use crate::{Workspace, egui, strings::text};

    /// Each top menu, open: its labels start at one x, after the icon column, whether the
    /// item has an icon (New repository), none (Git executable, Reflog, Add remote, which
    /// other modules draw) or is a submenu (Recent repositories, Git Flow).
    #[test]
    fn top_menus_line_up_their_labels_after_one_icon_column_and_reuse_the_toolbar_icons() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = workspace();
        let run = |app: &mut Workspace, events| frame(&ctx, app, events).drop_without_applying_deltas();
        run(&mut app, vec![]);
        let menus: [(&str, &[&str]); 5] = [
            ("FileMenu", &["NewRepository", "ActionTitleClone", "SettingsMenu", "OpenRepository", "RecentRepositories", "CloseTab"]),
            ("ViewMenu", &["ActivityTitle", "WorkspaceAppearance", "RefreshRepository"]),
            (
                "RepositoryMenu",
                &["RepositoryFilter", "RepositoryFetch", "Stashes", "RepositoryReflog", "RepositoryGitFlow",
                  "RepositoryOpenConsole", "RemoteAddTitle", "ChooseGit", "HistoryUndoLastCommit"],
            ),
            ("WindowMenu", &["WindowMinimize", "WindowMaximize", "WindowClose"]),
            ("HelpMenu", &["HelpReleaseNotes", "HelpShortcuts", "RustUpdatesTitle"]),
        ];
        for (menu, items) in menus {
            let (title, _) = sidebar_point(&ctx, &mut app, &text(menu)).unwrap();
            for event in [egui::Event::PointerMoved(title), button(title, true), button(title, false)] {
                run(&mut app, vec![event]);
            }
            let mut out = frame(&ctx, &mut app, vec![]);
            let nodes = out.platform_output.accesskit_update.take().unwrap().nodes;
            let texts: Vec<(String, egui::Rect)> = std::mem::take(&mut out.shapes)
                .into_iter()
                .filter_map(|clipped| match clipped.shape {
                    egui::Shape::Text(shape) => {
                        // The layout box, not the ink: glyphs differ in side bearing.
                        let rect = shape.galley.rect.translate(shape.pos.to_vec2());
                        Some((shape.galley.text().to_owned(), rect))
                    }
                    _ => None,
                })
                .collect();
            out.drop_without_applying_deltas();
            let starts: Vec<(&str, f32)> = items
                .iter()
                .map(|&key| {
                    let label = text(key);
                    // The menu row, not a toolbar button of the same name: rows span the menu.
                    let row = nodes
                        .iter()
                        .filter_map(|(_, node)| (node.label() == Some(label.as_str())).then(|| node.bounds()).flatten())
                        .max_by(|a, b| a.width().total_cmp(&b.width()))
                        .unwrap_or_else(|| panic!("{menu}: no {key}"));
                    let (_, rect) = texts
                        .iter()
                        .find(|(text, rect)| *text == label && rect.center().y > row.y0 as f32 && rect.center().y < row.y1 as f32)
                        .unwrap_or_else(|| panic!("{menu}: {key} painted no label"));
                    assert!(rect.left() - row.x0 as f32 >= MENU_ICON, "{menu}: {key} has no icon column");
                    (key, rect.left())
                })
                .collect();
            for (key, start) in &starts {
                assert!((start - starts[0].1).abs() <= 0.5, "{menu}: {key} starts at {start}, {} at {}", starts[0].0, starts[0].1);
            }
            let escape = egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            run(&mut app, vec![escape]);
            assert!(!egui::Popup::is_any_open(&ctx), "{menu} stayed open");
        }
        // A menu row for a toolbar action paints the toolbar's own icon.
        for (item, action) in [
            (Item::Network(Kind::Fetch), "Fetch"),
            (Item::Network(Kind::Pull), "Pull"),
            (Item::Network(Kind::Push), "Push"),
            (Item::Branch, "BranchToolbar"),
        ] {
            assert!(item.icon().is_some() && item.icon() == MenuIcon::action(action), "{action}");
        }
        assert_eq!(MenuIcon::action("Fetch"), Some(MenuIcon::Fetch));
    }
}
