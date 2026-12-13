//! Repository sidebar: branches, remotes, tags, stashes, submodules and worktrees.
use super::*;
use operations::ref_optimistic::{Drawn, Overlay};
use shovel_core::git::{Reference, Snapshot};
use workspace_split::Divider;
use workspace_style::{REFERENCE_ROW_HEIGHT, RowState};
use std::rc::Rc;

/// The sections in order, with the start of the names of the refs each lists.
const SECTIONS: [(&str, &str); 6] = [
    ("Branches", "refs/heads/"),
    ("Remotes", "refs/remotes/"),
    ("Tags", "refs/tags/"),
    ("Stashes", "stash@{"),
    ("Submodules", ""),
    ("Worktrees", ""),
];

/// A repository's sidebar section choices and the settings value and path they were read from.
type Choices = (Option<serde_json::Value>, PathBuf, Rc<Option<serde_json::Map<String, serde_json::Value>>>);

thread_local! {
    /// The last [`section_choices`]: every frame asks for each section and remote group.
    static CHOICES: std::cell::RefCell<Option<Choices>> = const { std::cell::RefCell::new(None) };
}

/// The sections the user opened or closed in `path`'s sidebar, read again (with each listed
/// repository's path normalised) only when the setting or the repository changed.
fn section_choices(settings: &Settings, path: &std::path::Path) -> Rc<Option<serde_json::Map<String, serde_json::Value>>> {
    CHOICES.with_borrow_mut(|cached| {
        let source = settings.get(shovel_core::settings::SIDEBAR_SECTIONS);
        if let Some((value, cached_path, choices)) = cached.as_ref()
            && value.as_ref() == source
            && cached_path == path
        {
            return choices.clone();
        }
        let choices = Rc::new(settings.sidebar_section_choices(path).cloned());
        *cached = Some((source.cloned(), path.to_owned(), choices.clone()));
        choices
    })
}

impl Workspace {
    pub(super) fn show_sidebar(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags, width: f32) {
        let FrameFlags { sidebar_commit, modal_open, palette, .. } = flags;
        let mut requests = Requests::default();
        let sidebar = egui::Panel::left("sidebar")
            .frame(workspace_style::pane(palette.sidebar, 8, 4))
            .exact_size(Divider::Sidebar.size(ui, &self.settings, width))
            .resizable(false)
            .show(ui, |ui| {
                if modal_open {
                    ui.disable();
                }
                if self.sidebar_header(ui, &ctx, sidebar_commit) {
                    if self.inline_editor().is_some() {
                        self.show_history(&ctx);
                    }
                    self.open_history_filter();
                }
                self.sidebar_sections(ui, &ctx, &palette, &mut requests);
            });
        self.sidebar_requests(requests, &ctx);
        self.preferences_dirty |=
            Divider::Sidebar.handle(ui, sidebar.response.rect, width, &mut self.settings);
    }

    /// The repository's name, its settings (as a right-click on its tab offers) and, without
    /// the History row below, History search; with Local Changes in the sidebar, its History
    /// and Local Changes rows. Returns whether search was clicked.
    fn sidebar_header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, sidebar_commit: bool) -> bool {
        let mut search = false;
        if let Some(tab) = self.tabs.get(self.selected) {
            let (id, name) = (tab.id, tab.name().into_owned());
            let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), egui::Sense::hover());
            let gear = egui::Rect::from_center_size(egui::pos2(row.right() - 12., row.center().y), egui::Vec2::splat(22.));
            if icon_button(ui, gear, workspace_style::icon::GEAR, "RepoSettingsMenu").clicked() {
                self.open_repository_settings(id, ctx);
            }
            let mut name_right = gear.left() - 2.;
            if !sidebar_commit {
                let find = gear.translate(egui::vec2(-24., 0.));
                search |= icon_button(ui, find, workspace_style::icon::MAGNIFYING_GLASS, "SidebarSearchHistory").clicked();
                name_right = find.left() - 2.;
            }
            let name_rect = egui::Rect::from_min_max(row.left_top() + egui::vec2(4., 0.), egui::pos2(name_right, row.bottom()));
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(name_rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| ui.add(egui::Label::new(RichText::new(name).strong()).truncate().selectable(false)),
            );
        }
        if sidebar_commit && self.tabs.get(self.selected).is_some() {
            ui.spacing_mut().item_spacing.y = workspace_style::CONTROL_GAP;
            let local = self.inline_editor().is_some();
            let row_size = egui::vec2(ui.available_width(), 24.);
            let navigation = |selected, label| {
                egui::Button::selectable(selected, (label, egui::Atom::grow()))
                    .min_size(row_size)
                    .truncate()
            };
            let history_row = ui.add(navigation(!local, strings::text("FileHistoryTab")));
            // Search sits at the History row's right end and does what Ctrl+F does.
            let find = egui::Rect::from_center_size(
                egui::pos2(history_row.rect.right() - 13., history_row.rect.center().y),
                egui::Vec2::splat(22.),
            );
            search |= icon_button(ui, find, workspace_style::icon::MAGNIFYING_GLASS, "SidebarSearchHistory").clicked();
            if history_row.clicked() && !search {
                self.show_history(ctx);
            }
            let tab = &self.tabs[self.selected];
            let label = self.tab_markers.count(tab).map_or_else(
                || strings::text("WorkspaceLocalChanges"),
                |count| strings::format("WorkspaceLocalChangesCount", &[&count.to_string()]),
            );
            let conflicts = self.tab_markers.has_conflicts(tab);
            let row = ui.add_enabled(
                self.git.is_some() && self.draft_store.is_some(),
                navigation(local, label),
            );
            // Unresolved files (a paused merge, or a stash that came back with
            // conflicts) mark the way to them.
            let row = if conflicts {
                let center = egui::pos2(row.rect.right() - 14., row.rect.center().y);
                workspace_style::conflict_mark(ui, center);
                row.on_hover_text(strings::text("ConflictsNeedAttention"))
            } else {
                row
            };
            if row.clicked() {
                self.open_commit();
            }
            ui.separator();
        }
        search
    }

    /// The selected tab's sections, each under a header that opens and closes it, in one
    /// scroll area.
    fn sidebar_sections(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, palette: &workspace_style::Palette, requests: &mut Requests) {
        let Some(tab) = self.tabs.get_mut(self.selected) else { return };
        // Branches, tags and stashes being created, renamed or removed show as they will be.
        let overlay = self.operations.refs.tab(tab);
        let Some(history) = &tab.history else { return };
        tab.sidebar.lists.refresh(&history.snapshot, &history.stashes, tab.view.history_revision, (&overlay, self.operations.refs.revision()));
        let mut sections = Sections {
            choices: section_choices(&self.settings, &tab.path),
            ctx,
            palette,
            tab_id: tab.id,
            path: &tab.path,
            view: &mut tab.view,
            snapshot: &history.snapshot,
            cache: &tab.sidebar,
            remote_config: &tab.remotes,
            settings: &mut self.settings,
            preferences_dirty: &mut self.preferences_dirty,
            git: self.git.as_ref(),
            scheduler: &self.scheduler,
            operations: &mut self.operations,
            remotes: &mut self.remotes,
            branches: &mut self.branches,
            reference_menu: &mut self.reference_menu,
            errors: &mut self.errors,
            requests,
        };
        egui::ScrollArea::vertical().id_salt(("repository-sidebar", tab.id)).show(ui, |ui| {
            for (key, prefix) in SECTIONS {
                sections.section(ui, key, prefix);
            }
        });
    }

    /// Carries out what the sidebar's rows asked for while it was drawn.
    fn sidebar_requests(&mut self, requests: Requests, ctx: &egui::Context) {
        let Requests { locate, stash, stash_reveal, submodule_open, management } = requests;
        if let Some((owner, snapshot, target)) = submodule_open
            && let Some(git) = &self.git
        {
            let git = git.clone();
            let sender = self.sender.clone();
            let ctx = ctx.clone();
            let lease = self.read_workers.start_required();
            thread::spawn(move || {
                let _lease = lease;
                let result = git
                    .open_submodule(&snapshot, &target)
                    .map_err(|e| strings::text(&e.code()));
                let _ = sender.send(Event::SubmoduleOpened(owner, snapshot.worktree, result));
                ctx.request_repaint();
            });
        }
        if let Some(request) = management {
            self.management_request(request, ctx);
        }
        if let Some(hash) = locate {
            self.locate(hash, ctx);
        }
        if let Some(hash) = stash_reveal {
            self.reveal_stash(hash, ctx);
        }
        if let Some(hash) = stash {
            let tab = &mut self.tabs[self.selected];
            if tab.locating.as_ref().is_some_and(|(locating, _)| *locating == hash) {
                tab.locating = None;
            }
            tab.view.pending_stash_reveal = None;
            self.open_stashes(Some(hash));
        }
    }
}

/// What the sidebar's rows asked for, carried out once the panel is drawn.
#[derive(Default)]
struct Requests {
    /// A commit for History to select.
    locate: Option<String>,
    /// A stash to open in the Stashes inspector.
    stash: Option<String>,
    /// A stash for History to select without opening it.
    stash_reveal: Option<String>,
    submodule_open: Option<(u64, Snapshot, shovel_core::sidebar::Submodule)>,
    management: Option<management::Request>,
}

/// One frame of the selected tab's sections: the parts of the tab they read and change, the
/// workspace's dialogs and queue, and the requests they make.
struct Sections<'a> {
    /// The sections the user opened or closed here, as the frame began.
    choices: Rc<Option<serde_json::Map<String, serde_json::Value>>>,
    ctx: &'a egui::Context,
    palette: &'a workspace_style::Palette,
    tab_id: u64,
    path: &'a std::path::Path,
    view: &'a mut history_view::State,
    snapshot: &'a Snapshot,
    cache: &'a sidebar::Cache,
    remote_config: &'a remotes::Cache,
    settings: &'a mut Settings,
    preferences_dirty: &'a mut bool,
    git: Option<&'a Arc<Git>>,
    scheduler: &'a shovel_core::scheduler::Scheduler,
    operations: &'a mut operations::Controller,
    remotes: &'a mut remotes::Dialogs,
    branches: &'a mut branches::Dialogs,
    reference_menu: &'a mut Option<ReferenceMenu>,
    errors: &'a mut notice_dialog::Queue,
    requests: &'a mut Requests,
}

impl<'a> Sections<'a> {
    /// Whether section `key` is open, as [`Settings::sidebar_section_open`] says.
    fn open(&self, key: &str) -> bool {
        shovel_core::settings::sidebar_section_open_in(self.choices.as_ref().as_ref(), key)
    }

    /// The section `key` (listing refs named from `prefix`) under its header, its rows in a
    /// scroll area of their own.
    fn section(&mut self, ui: &mut egui::Ui, key: &'static str, prefix: &'static str) {
        let (snapshot, cache) = (self.snapshot, self.cache);
        // Submodule commands need Git, no paused sequence and no other
        // accepted work here; the menus read only cached state.
        let submodule_blocked = if self.git.is_none() {
            Some("GitErrorMissingGit")
        } else if !snapshot.operations.is_empty() {
            Some("ActionSequence")
        } else if self.operations.running_in(&snapshot.worktree) {
            Some("SubmoduleBusy")
        } else {
            None
        };
        let open = self.open(key);
        let count = match key {
            "Submodules" => cache.value.as_ref().map_or(0, |v| v.submodules.len()),
            "Worktrees" => cache.value.as_ref().map_or(0, |v| v.worktrees.len()),
            _ => cache.lists.count(key),
        };
        // The guide line beside an open section marks its rows; with none it
        // would be a stray stub under the header.
        ui.visuals_mut().indent_has_left_vline = count > 0;
        let title = workspace_style::header_title(
            ui,
            RichText::new(format!("{}  {}", strings::text(key), count)).strong().color(self.palette.muted),
        );
        let group = workspace_style::collapsing_header(title)
            .open(Some(open))
            .id_salt((self.tab_id, key))
            .show(ui, |ui| {
                let group_height = ((ui.clip_rect().height() - 112.) / 4.).max(48.);
                egui::ScrollArea::vertical()
                    .id_salt(("refs", key))
                    .max_height(group_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // Rows touch so a multi-selection reads as one block.
                        ui.spacing_mut().item_spacing.y = 0.;
                        match key {
                            "Submodules" => self.submodule_rows(ui, submodule_blocked),
                            "Worktrees" => self.worktree_rows(ui),
                            "Remotes" => self.remote_groups(ui),
                            _ => self.reference_rows(ui, key, prefix),
                        }
                    });
            });
        if let Some(icon) = workspace_style::section_icon(key) {
            workspace_style::header_icon(ui, &group.header_response, icon, self.palette.muted);
        }
        self.section_menu(&group.header_response, key, submodule_blocked);
        if group.header_response.clicked() {
            self.settings.set_sidebar_section_open(self.path, key, !open);
            *self.preferences_dirty = true;
        }
    }

    /// The menu of a section's header: Worktrees, Submodules and Remotes have one.
    fn section_menu(&mut self, header: &egui::Response, key: &str, submodule_blocked: Option<&'static str>) {
        let (snapshot, cache) = (self.snapshot, self.cache);
        if key == "Worktrees" {
            context_menu::show_icons(header, |ui| {
                if context_menu::icon_item(ui, workspace_style::MenuIcon::item("RepositoryNewWorktree"), strings::text("RepositoryNewWorktree"), None, true).clicked() {
                    self.requests.management = Some(management::Request::NewWorktree);
                }
                let prunable: Vec<_> = cache.value.iter()
                    .flat_map(|value| value.worktrees.iter().filter(|w| w.prunable.is_some()).cloned())
                    .collect();
                let prune = if self.git.is_none() {
                    Some("GitErrorMissingGit")
                } else if !snapshot.operations.is_empty() {
                    Some("ActionSequence")
                } else if prunable.is_empty() {
                    Some("WorktreePruneNothing")
                } else {
                    None
                };
                if context_menu::icon_item(ui, workspace_style::MenuIcon::item("RepositoryPruneWorktrees"), strings::text("RepositoryPruneWorktrees"), None, prune.is_none())
                    .on_disabled_hover_text(strings::text(prune.unwrap_or_default()))
                    .clicked()
                {
                    self.requests.management = Some(management::Request::PruneWorktrees {
                        snapshot: snapshot.clone(),
                        targets: prunable,
                    });
                }
            });
        }
        if key == "Submodules" {
            context_menu::show_icons(header, |ui| {
                if context_menu::icon_item(ui, workspace_style::MenuIcon::item("SubmoduleAddMenu"), strings::text("SubmoduleAddMenu"), None, submodule_blocked.is_none())
                    .on_disabled_hover_text(strings::text(submodule_blocked.unwrap_or_default()))
                    .clicked()
                {
                    self.requests.management = Some(management::Request::AddSubmodule(snapshot.clone()));
                }
                let update = submodule_blocked.or(match &cache.value {
                    None => Some("SidebarLoading"),
                    Some(value) if value.submodules.is_empty() => Some("SubmoduleNone"),
                    Some(_) => None,
                });
                if context_menu::icon_item(ui, workspace_style::MenuIcon::item("ActionTitleSubmoduleUpdateAll"), strings::text("ActionTitleSubmoduleUpdateAll"), None, update.is_none())
                    .on_disabled_hover_text(strings::text(update.unwrap_or_default()))
                    .clicked()
                    && let Some(git) = self.git
                {
                    self.operations.submit_submodule_change(
                        shovel_core::submodules::Change::UpdateAll,
                        snapshot,
                        git.clone(),
                        self.scheduler,
                        self.ctx,
                    );
                }
            });
        }
        if key == "Remotes" {
            context_menu::show(header, |ui| {
                self.remotes.menu(ui, Some(snapshot), Some(self.remote_config), None)
            });
        }
    }

    /// The submodules, each opened by a click or Enter.
    fn submodule_rows(&mut self, ui: &mut egui::Ui, blocked: Option<&'static str>) {
        let (snapshot, cache) = (self.snapshot, self.cache);
        if let Some(value) = &cache.value {
            for module in &value.submodules {
                let row = format!("submodule:{}", module.path);
                let state = RowState { selected: self.view.sidebar_selection.as_ref() == Some(&row), ..Default::default() };
                let response = workspace_style::reference_row(ui, state, &module.path, "Submodules");
                if response.clicked() || response.secondary_clicked() {
                    pick(self.view, row);
                }
                if response.clicked() || response.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                    self.requests.submodule_open = Some((self.tab_id, snapshot.clone(), module.clone()));
                }
                context_menu::show_icons(&response, |ui| {
                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("SidebarOpenSubmodule"), strings::text("SidebarOpenSubmodule"), None, true).clicked() {
                        self.requests.submodule_open = Some((self.tab_id, snapshot.clone(), module.clone()));
                    }
                    context_menu::separator(ui);
                    use shovel_core::submodules::Operation;
                    for (operation, label) in [
                        (Operation::Update, "ActionTitleSubmoduleUpdate"),
                        (Operation::UpdateRecursive, "ActionTitleSubmoduleUpdateRecursive"),
                        (Operation::Sync, "ActionTitleSubmoduleSync"),
                    ] {
                        if context_menu::icon_item(ui, workspace_style::MenuIcon::item(label), strings::text(label), None, blocked.is_none())
                            .on_disabled_hover_text(strings::text(blocked.unwrap_or_default())).clicked()
                            && let Some(git) = self.git
                        {
                            self.operations.submit_submodule(
                                shovel_core::submodules::Action { target: module.clone(), operation },
                                snapshot,
                                git.clone(),
                                self.scheduler,
                                self.ctx,
                            );
                        }
                    }
                    context_menu::separator(ui);
                    // Both open a review that reads the actual targets first.
                    for (remove, label) in [(false, "SubmoduleDeinitMenu"), (true, "SubmoduleRemoveMenu")] {
                        if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item(label), strings::text(label), None, blocked.is_none())
                            .on_disabled_hover_text(strings::text(blocked.unwrap_or_default()))
                            .clicked()
                        {
                            self.requests.management = Some(management::Request::ReviewSubmodule {
                                snapshot: snapshot.clone(),
                                module: module.clone(),
                                remove,
                            });
                        }
                    }
                });
            }
        } else if cache.pending() {
            ui.label(strings::text("SidebarLoading"));
        }
        if let Some(error) = &cache.error {
            ui.label(error);
        }
    }

    /// The worktrees, each but the current one opened by a double click or Enter.
    fn worktree_rows(&mut self, ui: &mut egui::Ui) {
        let (snapshot, cache) = (self.snapshot, self.cache);
        if let Some(value) = &cache.value {
            // Git work needs a usable Git and no paused merge or rebase here.
            let blocked = if self.git.is_none() {
                Some("GitErrorMissingGit")
            } else if !snapshot.operations.is_empty() {
                Some("ActionSequence")
            } else {
                None
            };
            let prunable: Vec<_> = value.worktrees.iter().filter(|w| w.prunable.is_some()).cloned().collect();
            for worktree in &value.worktrees {
                let current = worktree.same_path(&snapshot.worktree);
                let openable = !current && !worktree.bare && worktree.prunable.is_none();
                let row = format!("worktree:{}", worktree.path.display());
                let state = RowState {
                    selected: self.view.sidebar_selection.as_ref() == Some(&row),
                    current,
                    ..Default::default()
                };
                let response = workspace_style::reference_row(ui, state, &management::row_label(worktree), "Worktrees")
                    .on_hover_text(management::row_hover(worktree));
                if response.clicked() || response.secondary_clicked() {
                    pick(self.view, row);
                }
                if openable && (response.double_clicked() || response.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)))
                {
                    self.requests.management = Some(management::Request::OpenWorktree(worktree.path.clone()));
                }
                context_menu::show_icons(&response, |ui| {
                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("WorktreeOpen"), strings::text("WorktreeOpen"), None, openable)
                        .on_disabled_hover_text(strings::text(if current { "WorktreeIsCurrent" } else { "WorktreeUnavailable" }))
                        .clicked()
                    {
                        self.requests.management = Some(management::Request::OpenWorktree(worktree.path.clone()));
                    }
                    context_menu::separator(ui);
                    let prune = blocked.or(prunable.is_empty().then_some("WorktreePruneNothing"));
                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("RepositoryPruneWorktrees"), strings::text("RepositoryPruneWorktrees"), None, prune.is_none())
                        .on_disabled_hover_text(strings::text(prune.unwrap_or_default()))
                        .clicked()
                    {
                        self.requests.management = Some(management::Request::PruneWorktrees {
                            snapshot: snapshot.clone(),
                            targets: prunable.clone(),
                        });
                    }
                    context_menu::separator(ui);
                    let refusal = if worktree.main || current {
                        Some("WorktreeRemoveCurrent")
                    } else if worktree.prunable.is_some() {
                        Some("WorktreeRemovePrunable")
                    } else {
                        blocked
                    };
                    if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item("WorktreeRemoveMenu"), strings::text("WorktreeRemoveMenu"), None, refusal.is_none())
                        .on_disabled_hover_text(strings::text(refusal.unwrap_or_default()))
                        .clicked()
                    {
                        self.requests.management = Some(management::Request::RemoveWorktree {
                            snapshot: snapshot.clone(),
                            worktree: worktree.clone(),
                        });
                    }
                });
            }
        } else if cache.pending() {
            ui.label(strings::text("SidebarLoading"));
        }
        if let Some(error) = &cache.error {
            ui.label(error);
        }
    }

    /// Each remote under a header of its own, its branches the default first, then the newest.
    fn remote_groups(&mut self, ui: &mut egui::Ui) {
        let (snapshot, cache, palette) = (self.snapshot, self.cache, self.palette);
        for remote in &cache.lists.remotes {
            let name = remote.name.as_str();
            let remote_open = self.open(&remote.section);
            let remote_title = workspace_style::header_title(ui, RichText::new(name));
            let group = workspace_style::collapsing_header(remote_title)
                .open(Some(remote_open))
                .id_salt((self.tab_id, "remote", name))
                .show(ui, |ui| {
                    workspace_style::visible_rows(ui, REFERENCE_ROW_HEIGHT, 0..remote.rows.len(), |ui, index| {
                        self.remote_row(ui, remote, &snapshot.references[remote.rows[index]])
                    });
                });
            if let Some(icon) = workspace_style::section_icon("Remotes") {
                workspace_style::header_icon(ui, &group.header_response, icon, palette.muted);
            }
            let clicked = group.header_response.clicked();
            context_menu::show_icons(&group.header_response, |ui| {
                if snapshot.remotes.iter().any(|r| r == name) {
                    // A Fetch of this remote that waits or runs greys it; one of
                    // another remote does not, and this one queues behind it.
                    let busy = self.operations.network_busy().fetch_remote_busy(name, &snapshot.worktree);
                    let refusal = if self.git.is_none() {
                        Some("GitErrorMissingGit")
                    } else if busy {
                        Some(crate::operations::NetworkAction::Fetch.running_key())
                    } else {
                        None
                    };
                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("ActionTitleFetch"), strings::text("ActionTitleFetch"), None, refusal.is_none())
                        .on_disabled_hover_text(strings::text(refusal.unwrap_or_default()))
                        .clicked()
                        && let Some(git) = self.git
                    {
                        self.operations.fetch_remote(name, snapshot, git.clone(), self.scheduler, self.ctx);
                    }
                    context_menu::separator(ui);
                }
                self.remotes.menu(ui, Some(snapshot), Some(self.remote_config), Some(name));
            });
            if clicked {
                self.settings.set_sidebar_section_open(self.path, &remote.section, !remote_open);
                *self.preferences_dirty = true;
            }
        }
        if let Some(error) = &self.remote_config.error {
            ui.label(error);
        }
    }

    /// One branch of `remote`: a click or Enter finds its commit in History.
    fn remote_row(&mut self, ui: &mut egui::Ui, remote: &Remote, reference: &Reference) -> egui::Response {
        let snapshot = self.snapshot;
        let response = workspace_style::reference_row(
            ui,
            RowState { selected: self.view.sidebar_selection.as_ref() == Some(&reference.name), ..Default::default() },
            reference.name.strip_prefix(&remote.prefix).unwrap_or(&reference.name),
            "Remotes",
        );
        if response.clicked() || response.secondary_clicked() {
            pick(self.view, reference.name.clone());
        }
        if response.clicked()
            || response.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            self.requests.locate = Some(reference.hash.clone());
        }
        context_menu::show_icons(&response, |ui| {
            if context_menu::icon_item(ui, workspace_style::MenuIcon::item("SidebarLocate"), strings::text("SidebarLocate"), None, true).clicked() {
                self.requests.locate = Some(reference.hash.clone());
            }
            // Only a configured remote has a server to delete it on.
            if snapshot.remotes.contains(&remote.name) {
                context_menu::separator(ui);
                let refusal = if self.git.is_none() { Some("GitErrorMissingGit") } else { None };
                if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item("RemoteBranchDeleteMenu"), strings::text("RemoteBranchDeleteMenu"), None, refusal.is_none())
                    .on_disabled_hover_text(strings::text(refusal.unwrap_or_default()))
                    .clicked()
                {
                    self.remotes.delete_branch(snapshot, Some(self.remote_config), reference);
                }
            }
        });
        response
    }

    /// Branches, Tags or Stashes: the rows on screen of the section's sorted list.
    fn reference_rows(&mut self, ui: &mut egui::Ui, key: &'static str, prefix: &'static str) {
        let (snapshot, cache) = (self.snapshot, self.cache);
        let (references, order) = (cache.lists.references(&snapshot.references), cache.lists.order(key));
        let is_selected = |view: &history_view::State, index: usize| {
            order.get(index).is_some_and(|&at| {
                let reference = &references[at];
                if key == "Stashes" {
                    view.stash_selection.contains(reference)
                } else {
                    view.sidebar_selection.as_ref() == Some(&reference.name)
                }
            })
        };
        // Which rows on screen are selected is read before any is drawn, as it was for the
        // whole section: a click changes the selection from the next frame on. The rows just
        // outside the view are read too, for joining.
        let shown = workspace_style::visible_range(ui, REFERENCE_ROW_HEIGHT, order.len());
        let read = shown.start.saturating_sub(1)..(shown.end + 1).min(order.len());
        let flags: Vec<bool> = read.clone().map(|index| is_selected(self.view, index)).collect();
        workspace_style::visible_rows(ui, REFERENCE_ROW_HEIGHT, 0..order.len(), |ui, index| {
            // A focused row away from the view is read as it is now.
            let view = &*self.view;
            let selected = |index: usize| match index.checked_sub(read.start).and_then(|at| flags.get(at)) {
                Some(&flag) => flag,
                None => is_selected(view, index),
            };
            let state = RowState {
                selected: selected(index),
                current: false,
                joined_above: selected(index) && index > 0 && selected(index - 1),
                joined_below: selected(index) && selected(index + 1),
            };
            self.reference_row(ui, (key, prefix), index, state)
        });
    }

    /// Row `index` of Branches, Tags or Stashes, selected and joined as `state` says. A branch
    /// is checked out by a double click or Enter; a click finds a branch's or tag's commit in
    /// History and selects a stash.
    fn reference_row(&mut self, ui: &mut egui::Ui, (key, prefix): (&'static str, &'static str), index: usize, state: RowState) -> egui::Response {
        let (snapshot, cache) = (self.snapshot, self.cache);
        let lists = &cache.lists;
        let reference = &lists.references(&snapshot.references)[lists.order(key)[index]];
        let stash = key == "Stashes";
        let current = lists.current.as_ref() == Some(&reference.name);
        // Only drawn, not real yet: muted, with no menu and no click.
        if let Some(note) = lists.note(&reference.name) {
            let label = if stash {
                strings::text(note)
            } else {
                reference.name.strip_prefix(prefix).unwrap_or(&reference.name).to_owned()
            };
            let state = RowState { current, ..Default::default() };
            let response = ui.add_enabled_ui(false, |ui| workspace_style::reference_row(ui, state, &label, key)).inner;
            return if stash { response } else { response.on_disabled_hover_text(strings::text(note)) };
        }
        let state = RowState { current, ..state };
        let short = if stash { lists.stash_label(index) } else { reference.name.strip_prefix(prefix).unwrap_or(&reference.name) };
        let tracking = if key == "Branches" { cache.tracking(reference) } else { Default::default() };
        let response = workspace_style::tracked_reference_row(ui, state, short, key, &tracking);
        let response = if stash {
            response.on_hover_text(strings::text("StashSidebarSelect"))
        } else {
            response
        };
        let activated = response.double_clicked()
            || response.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let modifiers = ui.input(|i| i.modifiers);
        if stash && response.clicked() {
            self.view.stash_selection.select(reference, &snapshot.references, modifiers);
        }
        if response.clicked() || response.secondary_clicked() {
            if stash {
                self.view.sidebar_selection = None;
            } else {
                pick(self.view, reference.name.clone());
            }
        }
        let multiselect = stash && (modifiers.ctrl || modifiers.shift);
        if activated && reference.name.starts_with("refs/heads/") {
            if snapshot.operations.is_empty() {
                self.branches.checkout(snapshot, shovel_core::branches::Checkout::Branch(reference.clone()));
            } else {
                self.errors.push(strings::text("ActionSequence"));
            }
        } else if !multiselect && (response.clicked() || activated) {
            if stash {
                if activated {
                    self.requests.stash = Some(reference.hash.clone());
                } else {
                    self.requests.stash_reveal = Some(reference.hash.clone());
                }
            } else {
                self.requests.locate = Some(reference.hash.clone());
            }
        }
        if let Some(name) = reference.name.strip_prefix("refs/tags/") {
            self.tag_menu(&response, reference, name);
        }
        if reference.name.starts_with("refs/heads/") || reference.name.starts_with("stash@{") {
            if response.secondary_clicked() {
                *self.reference_menu = Some(ReferenceMenu {
                    owner: self.tab_id,
                    snapshot: snapshot.clone(),
                    reference: reference.clone(),
                    stash_targets: if stash {
                        self.view.stash_selection.context_targets(reference, &snapshot.references)
                    } else {
                        vec![]
                    },
                });
            }
            self.reference_menu_items(&response);
        }
        response
    }

    /// A tag's menu: push it to a remote, delete it.
    fn tag_menu(&mut self, response: &egui::Response, reference: &Reference, name: &str) {
        let snapshot = self.snapshot;
        context_menu::show_icons(response, |ui| {
            let blocked = if self.git.is_none() {
                Some("GitErrorMissingGit")
            } else if !snapshot.operations.is_empty() {
                Some("ActionSequence")
            } else {
                None
            };
            let push = blocked.or(snapshot.remotes.is_empty().then_some("RepositoryNeedRemote"));
            context_menu::icon_submenu(ui, workspace_style::MenuIcon::item("TagPushTo"), strings::text("TagPushTo"), push.is_none(), |ui| {
                for remote in &snapshot.remotes {
                    if context_menu::icon_item(ui, Some(workspace_style::MenuIcon::glyph(workspace_style::icon::CLOUD)), remote, None, true).clicked() {
                        self.requests.management = Some(management::Request::PushTag {
                            snapshot: snapshot.clone(),
                            tag: name.to_owned(),
                            remote: remote.clone(),
                        });
                    }
                }
            })
            .on_disabled_hover_text(strings::text(push.unwrap_or_default()));
            context_menu::separator(ui);
            if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item("TagDeleteMenu"), strings::text("TagDeleteMenu"), None, blocked.is_none())
                .on_disabled_hover_text(strings::text(blocked.unwrap_or_default()))
                .clicked()
            {
                self.requests.management = Some(management::Request::DeleteTag {
                    snapshot: snapshot.clone(),
                    tag: reference.clone(),
                });
            }
        });
    }

    /// The menu of a branch or stash row, for the ref captured when it was opened.
    fn reference_menu_items(&mut self, response: &egui::Response) {
        context_menu::show_icons(response, |ui| {
            if let Some(menu) = &*self.reference_menu
                && menu.owner == self.tab_id
            {
                if menu.stash_targets.len() > 1 {
                    let count = menu.stash_targets.len();
                    let label = strings::plural("StashDropManyMenu", count as u64, &[&count.to_string()]);
                    if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item("StashDropManyMenu"), label, None, self.git.is_some()).clicked() {
                        self.branches.confirm_stashes_drop(&menu.snapshot, menu.stash_targets.clone());
                    }
                } else if menu.reference.name.starts_with("stash@{") {
                    let message = self
                        .cache
                        .lists
                        .stash_message(&menu.reference.hash)
                        .unwrap_or_default();
                    stashes::quick_actions(
                        ui,
                        stashes::QuickTarget { snapshot: &menu.snapshot, reference: &menu.reference, message },
                        self.git,
                        self.operations,
                        self.branches,
                        self.scheduler,
                    );
                } else {
                    self.branches.ref_menu(ui, &menu.snapshot, &menu.reference);
                }
            }
        });
    }
}

/// Selects one sidebar row (a ref name, `worktree:<path>` or `submodule:<path>`); a stash
/// multi-selection gives way to it.
fn pick(view: &mut history_view::State, row: String) {
    view.stash_selection = Default::default();
    view.sidebar_selection = Some(row);
}

/// The sidebar's ref lists, sorted once for each History snapshot and the changes drawn over
/// it instead of every frame, which with thousands of branches and tags costs milliseconds.
#[derive(Default)]
pub(crate) struct Lists {
    key: Option<ListsKey>,
    /// The refs as drawn, while changes are pending; otherwise the snapshot's are.
    drawn: Option<Drawn>,
    /// Branches, Tags and Stashes in their order: indices into the drawn refs.
    branches: Vec<usize>,
    tags: Vec<usize>,
    stashes: Vec<usize>,
    /// "stash@{0}  message" for each of `stashes`, and each stash's commit message.
    stash_labels: Vec<String>,
    stash_messages: std::collections::HashMap<String, String>,
    /// The drawn refs under `refs/remotes/`, which the Remotes header counts.
    remote_refs: usize,
    remotes: Vec<Remote>,
    /// The checked-out branch as drawn (`refs/heads/…`).
    current: Option<String>,
}

/// What [`Lists`] were sorted from: the tab's History revision, where the snapshot's refs and
/// the stashes live (so a History set any other way sorts again too), and the revision of
/// the drawn changes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ListsKey {
    history: u64,
    references: (usize, usize),
    stashes: (usize, usize),
    overlay: u64,
}

/// One remote in the Remotes section, by name, and its visible branches as indices into the
/// snapshot's refs (the real ones: remote branches are not drawn ahead of Git).
pub(crate) struct Remote {
    name: String,
    /// `refs/remotes/<name>/`
    prefix: String,
    /// `Remotes/<name>`, the key of its open state.
    section: String,
    rows: Vec<usize>,
}

impl Lists {
    /// Sorts the lists again unless they were sorted for this `snapshot` and `stashes` at
    /// History revision `history`, with `overlay` drawn over it at store revision `revision`.
    pub(crate) fn refresh(&mut self, snapshot: &Snapshot, stashes: &[shovel_core::git::Commit], history: u64, (overlay, revision): (&Overlay, u64)) {
        let key = ListsKey {
            history,
            references: (snapshot.references.as_ptr() as usize, snapshot.references.len()),
            stashes: (stashes.as_ptr() as usize, stashes.len()),
            overlay: revision,
        };
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.drawn = (!overlay.is_empty()).then(|| overlay.references(&snapshot.references));
        self.current = overlay.branch(snapshot.branch.as_deref()).map(|branch| format!("refs/heads/{branch}"));
        let references = self.drawn.as_ref().map_or(&snapshot.references[..], |drawn| &drawn.references);
        let section = |prefix: &'static str| references.iter().enumerate().filter(move |(_, r)| r.name.starts_with(prefix));
        // Stashes already arrive newest first (stash@{0}); branches lead with the default one.
        self.branches = recent_first(section("refs/heads/"), local_default(snapshot));
        self.tags = recent_first(section("refs/tags/"), None);
        self.stashes = section("stash@{").map(|(index, _)| index).collect();
        self.remote_refs = section("refs/remotes/").count();
        self.stash_messages.clear();
        for commit in stashes {
            self.stash_messages.entry(commit.hash.clone()).or_insert_with(|| commit.subject().to_owned());
        }
        self.stash_labels = self
            .stashes
            .iter()
            .map(|&index| {
                let reference = &references[index];
                match self.stash_messages.get(&reference.hash) {
                    Some(message) => format!("{}  {message}", reference.name),
                    None => reference.name.clone(),
                }
            })
            .collect();
        let names: std::collections::BTreeSet<&str> = snapshot
            .remotes
            .iter()
            .map(String::as_str)
            .chain(snapshot.references.iter().filter_map(|r| r.name.strip_prefix("refs/remotes/").and_then(|s| s.split('/').next())))
            .collect();
        self.remotes = names
            .into_iter()
            .map(|name| {
                let prefix = format!("refs/remotes/{name}/");
                let default = snapshot.remote_defaults.iter().find(|r| r.starts_with(&prefix)).map(String::as_str);
                let branches = snapshot
                    .references
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.name.starts_with(&prefix) && history_row::visible_ref(&r.name));
                let rows = recent_first(branches, default);
                Remote { name: name.to_owned(), section: format!("Remotes/{name}"), prefix, rows }
            })
            .collect();
    }

    /// The refs the lists index: drawn ones while changes are pending, else `real`.
    fn references<'r>(&'r self, real: &'r [Reference]) -> &'r [Reference] {
        self.drawn.as_ref().map_or(real, |drawn| &drawn.references)
    }

    /// What is happening to a drawn ref ("Creating…"), `None` for a real one.
    fn note(&self, name: &str) -> Option<&'static str> {
        self.drawn.as_ref()?.note(name)
    }

    /// The order of section `key` (Branches, Tags or Stashes).
    fn order(&self, key: &str) -> &[usize] {
        match key {
            "Branches" => &self.branches,
            "Tags" => &self.tags,
            "Stashes" => &self.stashes,
            _ => &[],
        }
    }

    /// How many refs the header of section `key` counts.
    fn count(&self, key: &str) -> usize {
        match key {
            "Remotes" => self.remote_refs,
            _ => self.order(key).len(),
        }
    }

    /// The label of row `index` of Stashes.
    fn stash_label(&self, index: usize) -> &str {
        &self.stash_labels[index]
    }

    /// The subject of the stash whose commit is `hash`.
    fn stash_message(&self, hash: &str) -> Option<&str> {
        self.stash_messages.get(hash).map(String::as_str)
    }
}

/// The default branch first, then the most recently updated, then by name; returns the
/// indices of `refs`.
fn recent_first<'a>(refs: impl Iterator<Item = (usize, &'a Reference)>, default: Option<&str>) -> Vec<usize> {
    let mut refs: Vec<_> = refs.collect();
    refs.sort_by(|(_, a), (_, b)| {
        (Some(b.name.as_str()) == default)
            .cmp(&(Some(a.name.as_str()) == default))
            .then(b.date.cmp(&a.date))
            .then_with(|| a.name.cmp(&b.name))
    });
    refs.into_iter().map(|(index, _)| index).collect()
}

/// The local default branch: the one a remote names as its default, else main, else master.
fn local_default(snapshot: &Snapshot) -> Option<&str> {
    let local = |name: &str| {
        let full = format!("refs/heads/{name}");
        snapshot.references.iter().find(|r| r.name == full).map(|r| r.name.as_str())
    };
    snapshot
        .remote_defaults
        .iter()
        .filter_map(|r| r.strip_prefix("refs/remotes/").and_then(|r| r.split_once('/')).map(|(_, b)| b))
        .find_map(local)
        .or_else(|| local("main"))
        .or_else(|| local("master"))
}

/// A small icon button at `rect` in the sidebar's header rows, with its name as tooltip.
fn icon_button(ui: &mut egui::Ui, rect: egui::Rect, glyph: char, key: &str) -> egui::Response {
    let label = strings::text(key);
    let response = ui.put(rect, egui::Button::new("").frame_when_inactive(false));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let color = if ui.is_enabled() {
        ui.style().interact(&response).fg_stroke.color
    } else {
        workspace_style::Palette::current(ui).disabled
    };
    workspace_style::paint_icon(ui, rect.center(), glyph, 15., color);
    response.on_hover_text(label)
}

#[cfg(test)]
mod order_tests {
    use super::*;

    fn reference(name: &str, date: i64) -> Reference {
        Reference { name: name.into(), hash: "a".repeat(40), upstream: None, date }
    }

    #[test]
    fn default_branch_leads_then_most_recent_first() {
        let refs = [
            reference("refs/heads/alpha", 100),
            reference("refs/heads/master", 10),
            reference("refs/heads/zeta", 300),
            reference("refs/heads/beta", 300),
        ];
        let ordered = recent_first(refs.iter().enumerate(), Some("refs/heads/master"));
        let names: Vec<_> = ordered.iter().map(|&i| refs[i].name.trim_start_matches("refs/heads/")).collect();
        assert_eq!(names, ["master", "beta", "zeta", "alpha"]);
        let tags = [reference("refs/tags/v1", 1), reference("refs/tags/v2", 2)];
        let names: Vec<_> = recent_first(tags.iter().enumerate(), None).iter().map(|&i| tags[i].name.as_str()).collect();
        assert_eq!(names, ["refs/tags/v2", "refs/tags/v1"]);
    }
}
