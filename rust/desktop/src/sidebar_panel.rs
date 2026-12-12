//! Repository sidebar: branches, remotes, tags, stashes, submodules and worktrees.
use super::*;
use workspace_split::Divider;
use workspace_style::RowState;

impl Workspace {
    pub(super) fn show_sidebar(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags, width: f32) {
        let FrameFlags { sidebar_commit, modal_open, palette, .. } = flags;
        let mut locate_request = None;
        let mut stash_request = None;
        let mut stash_reveal = None;
        let mut submodule_open = None;
        let mut management = None;
        let sidebar = egui::Panel::left("sidebar")
            .frame(workspace_style::pane(palette.sidebar, 8, 4))
            .exact_size(Divider::Sidebar.size(ui, &self.settings, width))
            .resizable(false)
            .show(ui, |ui| {
                if modal_open {
                    ui.disable();
                }
                // The repository's name, its settings (as a right-click on its tab offers) and,
                // without the History row below, History search.
                let mut search = false;
                if let Some(tab) = self.tabs.get(self.selected) {
                    let (id, name) = (tab.id, tab.name().into_owned());
                    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), egui::Sense::hover());
                    let gear = egui::Rect::from_center_size(egui::pos2(row.right() - 12., row.center().y), egui::Vec2::splat(22.));
                    if icon_button(ui, gear, workspace_style::icon::GEAR, "RepoSettingsMenu").clicked() {
                        self.open_repository_settings(id, &ctx);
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
                        self.show_history(&ctx);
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
                if search {
                    if self.inline_editor().is_some() {
                        self.show_history(&ctx);
                    }
                    self.open_history_filter();
                }
                if let Some(tab) = self.tabs.get_mut(self.selected)
                    && let Some(history) = &tab.history
                {
                    // Branches, tags and stashes being created, renamed or removed show as they will be.
                    let overlay = self.operations.refs.tab(tab);
                    let drawn = overlay.references(&history.snapshot.references);
                    let drawn_branch = overlay.branch(history.snapshot.branch.as_deref());
                    egui::ScrollArea::vertical().id_salt(("repository-sidebar", tab.id)).show(ui, |ui| {
                        for (key, prefix) in [
                            ("Branches", "refs/heads/"),
                            ("Remotes", "refs/remotes/"),
                            ("Tags", "refs/tags/"),
                            ("Stashes", "stash@{"),
                            ("Submodules", ""),
                            ("Worktrees", ""),
                        ] {
                            // Submodule commands need Git, no paused sequence and no other
                            // accepted work here; the menus read only cached state.
                            let submodule_blocked = if self.git.is_none() {
                                Some("GitErrorMissingGit")
                            } else if !history.snapshot.operations.is_empty() {
                                Some("ActionSequence")
                            } else if self.operations.running_in(&history.snapshot.worktree) {
                                Some("SubmoduleBusy")
                            } else {
                                None
                            };
                            let open = self.settings.sidebar_section_open(&tab.path, key);
                            let count = if key == "Submodules" { tab.sidebar.value.as_ref().map_or(0,|v|v.submodules.len()) }
                                else if key == "Worktrees" { tab.sidebar.value.as_ref().map_or(0,|v|v.worktrees.len()) }
                                else { drawn.references.iter().filter(|r|r.name.starts_with(prefix)).count() };
                            // The guide line beside an open section marks its rows; with none it
                            // would be a stray stub under the header.
                            ui.visuals_mut().indent_has_left_vline = count > 0;
                            let title = workspace_style::header_title(
                                ui,
                                RichText::new(format!("{}  {}", strings::text(key), count)).strong().color(palette.muted),
                            );
                            let group = crate::workspace_style::collapsing_header(title)
                            .open(Some(open))
                            .id_salt((tab.id, key))
                            .show(ui, |ui| {
                                let group_height = ((ui.clip_rect().height() - 112.) / 4.).max(48.);
                                egui::ScrollArea::vertical()
                                    .id_salt(("refs", key))
                                    .max_height(group_height)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        // Rows touch so a multi-selection reads as one block.
                                        ui.spacing_mut().item_spacing.y = 0.;
                                        if key == "Submodules" {
                                            if let Some(value) = &tab.sidebar.value {
                                                let blocked = submodule_blocked;
                                                for module in &value.submodules {
                                                    let row = format!("submodule:{}", module.path);
                                                    let state = RowState { selected: tab.view.sidebar_selection.as_ref() == Some(&row), ..Default::default() };
                                                    let response = workspace_style::reference_row(ui, state, &module.path, key);
                                                    if response.clicked() || response.secondary_clicked() {
                                                        pick(&mut tab.view, row);
                                                    }
                                                    if response.clicked() || response.has_focus() && ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Enter)) {
                                                        submodule_open = Some((tab.id, history.snapshot.clone(), module.clone()));
                                                    }
                                                    context_menu::show_icons(&response, |ui| {
                                                        if context_menu::icon_item(ui, workspace_style::MenuIcon::item("SidebarOpenSubmodule"), strings::text("SidebarOpenSubmodule"), None, true).clicked() {
                                                            submodule_open = Some((tab.id, history.snapshot.clone(), module.clone()));
                                                        }
                                                        context_menu::separator(ui);
                                                        use shovel_core::submodules::Operation;
                                                        for (operation,label) in [(Operation::Update,"ActionTitleSubmoduleUpdate"),
                                                            (Operation::UpdateRecursive,"ActionTitleSubmoduleUpdateRecursive"),
                                                            (Operation::Sync,"ActionTitleSubmoduleSync")] {
                                                            if context_menu::icon_item(ui, workspace_style::MenuIcon::item(label), strings::text(label), None, blocked.is_none())
                                                                .on_disabled_hover_text(strings::text(blocked.unwrap_or_default())).clicked()
                                                                && let Some(git)=&self.git {
                                                                self.operations.submit_submodule(shovel_core::submodules::Action{target:module.clone(),operation},
                                                                    &history.snapshot,git.clone(),&self.scheduler,&ctx);
                                                            }
                                                        }
                                                        context_menu::separator(ui);
                                                        // Both open a review that reads the actual targets first.
                                                        for (remove, label) in [(false, "SubmoduleDeinitMenu"), (true, "SubmoduleRemoveMenu")] {
                                                            if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item(label), strings::text(label), None, blocked.is_none())
                                                                .on_disabled_hover_text(strings::text(blocked.unwrap_or_default()))
                                                                .clicked()
                                                            {
                                                                management = Some(management::Request::ReviewSubmodule {
                                                                    snapshot: history.snapshot.clone(),
                                                                    module: module.clone(),
                                                                    remove,
                                                                });
                                                            }
                                                        }
                                                    });
                                                }
                                            } else if tab.sidebar.pending() { ui.label(strings::text("SidebarLoading")); }
                                            if let Some(error) = &tab.sidebar.error { ui.label(error); }
                                        }
                                        if key == "Worktrees" {
                                            if let Some(value) = &tab.sidebar.value {
                                                let snapshot = &history.snapshot;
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
                                                        selected: tab.view.sidebar_selection.as_ref() == Some(&row),
                                                        current,
                                                        ..Default::default()
                                                    };
                                                    let response = workspace_style::reference_row(ui, state, &management::row_label(worktree), key)
                                                        .on_hover_text(management::row_hover(worktree));
                                                    if response.clicked() || response.secondary_clicked() {
                                                        pick(&mut tab.view, row);
                                                    }
                                                    if openable && (response.double_clicked() || response.has_focus()
                                                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)))
                                                    {
                                                        management = Some(management::Request::OpenWorktree(worktree.path.clone()));
                                                    }
                                                    context_menu::show_icons(&response, |ui| {
                                                        if context_menu::icon_item(ui, workspace_style::MenuIcon::item("WorktreeOpen"), strings::text("WorktreeOpen"), None, openable)
                                                            .on_disabled_hover_text(strings::text(if current { "WorktreeIsCurrent" } else { "WorktreeUnavailable" }))
                                                            .clicked()
                                                        {
                                                            management = Some(management::Request::OpenWorktree(worktree.path.clone()));
                                                        }
                                                        context_menu::separator(ui);
                                                        let prune = blocked.or(prunable.is_empty().then_some("WorktreePruneNothing"));
                                                        if context_menu::icon_item(ui, workspace_style::MenuIcon::item("RepositoryPruneWorktrees"), strings::text("RepositoryPruneWorktrees"), None, prune.is_none())
                                                            .on_disabled_hover_text(strings::text(prune.unwrap_or_default()))
                                                            .clicked()
                                                        {
                                                            management = Some(management::Request::PruneWorktrees {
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
                                                            management = Some(management::Request::RemoveWorktree {
                                                                snapshot: snapshot.clone(),
                                                                worktree: worktree.clone(),
                                                            });
                                                        }
                                                    });
                                                }
                                            } else if tab.sidebar.pending() { ui.label(strings::text("SidebarLoading")); }
                                            if let Some(error) = &tab.sidebar.error { ui.label(error); }
                                        }
                                        if key == "Remotes" {
                                            let names: std::collections::BTreeSet<_> = history
                                                .snapshot
                                                .remotes
                                                .iter()
                                                .map(String::as_str)
                                                .chain(
                                                    history.snapshot.references.iter().filter_map(
                                                        |r| {
                                                            r.name
                                                                .strip_prefix("refs/remotes/")
                                                                .and_then(|s| s.split('/').next())
                                                        },
                                                    ),
                                                )
                                                .collect();
                                            for name in names {
                                                let prefix = format!("refs/remotes/{name}/");
                                                let remote_section = format!("Remotes/{name}");
                                                let remote_open = self.settings.sidebar_section_open(&tab.path, &remote_section);
                                                let remote_title = workspace_style::header_title(ui, RichText::new(name));
                                                let remote = crate::workspace_style::collapsing_header(remote_title)
                                                    .open(Some(remote_open))
                                                    .id_salt((tab.id, "remote", name))
                                                    .show(ui, |ui| {
                                                        let default = history.snapshot.remote_defaults.iter().find(|r| r.starts_with(&prefix)).map(String::as_str);
                                                        for reference in recent_first(
                                                            history.snapshot.references.iter()
                                                                .filter(|r| r.name.starts_with(&prefix) && history_row::visible_ref(&r.name)),
                                                            default,
                                                        )
                                                        {
                                                            let response =
                                                                workspace_style::reference_row(
                                                                    ui,
                                                                    RowState {
                                                                        selected: tab.view.sidebar_selection.as_ref() == Some(&reference.name),
                                                                        ..Default::default()
                                                                    },
                                                                    reference
                                                                        .name
                                                                        .strip_prefix(&prefix)
                                                                        .unwrap_or(&reference.name),
                                                                    key,
                                                                );
                                                            if response.clicked() || response.secondary_clicked() {
                                                                pick(&mut tab.view, reference.name.clone());
                                                            }
                                                            if response.clicked()
                                                                || response.has_focus()
                                                                    && ui.input_mut(|i| {
                                                                        i.consume_key(
                                                                            egui::Modifiers::NONE,
                                                                            egui::Key::Enter,
                                                                        )
                                                                    })
                                                            {
                                                                locate_request =
                                                                    Some(reference.hash.clone());
                                                            }
                                                            context_menu::show_icons(&response, |ui| {
                                                                if context_menu::icon_item(ui, workspace_style::MenuIcon::item("SidebarLocate"), strings::text("SidebarLocate"), None, true).clicked() {
                                                                    locate_request = Some(reference.hash.clone());
                                                                }
                                                                // Only a configured remote has a server to delete it on.
                                                                if history.snapshot.remotes.iter().any(|r| r == name) {
                                                                    context_menu::separator(ui);
                                                                    let refusal = if self.git.is_none() { Some("GitErrorMissingGit") } else { None };
                                                                    if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item("RemoteBranchDeleteMenu"), strings::text("RemoteBranchDeleteMenu"), None, refusal.is_none())
                                                                        .on_disabled_hover_text(strings::text(refusal.unwrap_or_default()))
                                                                        .clicked()
                                                                    {
                                                                        self.remotes.delete_branch(&history.snapshot, Some(&tab.remotes), reference);
                                                                    }
                                                                }
                                                            });
                                                        }
                                                    });
                                                if let Some(icon) = workspace_style::section_icon(key) {
                                                    workspace_style::header_icon(ui, &remote.header_response, icon, palette.muted);
                                                }
                                                let clicked = remote.header_response.clicked();
                                                context_menu::show_icons(&remote.header_response, |ui| {
                                                        if history.snapshot.remotes.iter().any(|r| r == name) {
                                                            // A Fetch of this remote that waits or runs greys it; one of
                                                            // another remote does not, and this one queues behind it.
                                                            let busy = self.operations.network_busy().fetch_remote_busy(name, &history.snapshot.worktree);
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
                                                                && let Some(git) = &self.git
                                                            {
                                                                self.operations.fetch_remote(
                                                                    name,
                                                                    &history.snapshot,
                                                                    git.clone(),
                                                                    &self.scheduler,
                                                                    &ctx,
                                                                );
                                                            }
                                                            context_menu::separator(ui);
                                                        }
                                                        self.remotes.menu(
                                                            ui,
                                                            Some(&history.snapshot),
                                                            Some(&tab.remotes),
                                                            Some(name),
                                                        );
                                                    });
                                                if clicked {
                                                    self.settings.set_sidebar_section_open(&tab.path, &remote_section, !remote_open);
                                                    self.preferences_dirty = true;
                                                }
                                            }
                                            if let Some(error) = &tab.remotes.error {
                                                ui.label(error);
                                            }
                                        }
                                        let section = drawn.references.iter().filter(|r| {
                                            !matches!(key, "Remotes" | "Submodules" | "Worktrees") && r.name.starts_with(prefix)
                                        });
                                        // Stashes already arrive newest first (stash@{0}); branches lead with the default one.
                                        let section: Vec<_> = match key {
                                            "Branches" => recent_first(section, local_default(&history.snapshot)),
                                            "Tags" => recent_first(section, None),
                                            _ => section.collect(),
                                        };
                                        let current = drawn_branch.as_ref().map(|b| format!("refs/heads/{b}"));
                                        let selected: Vec<bool> = section
                                            .iter()
                                            .map(|r| if key == "Stashes" {
                                                tab.view.stash_selection.contains(r)
                                            } else {
                                                tab.view.sidebar_selection.as_ref() == Some(&r.name)
                                            })
                                            .collect();
                                        for (index, reference) in section.into_iter().enumerate()
                                        {
                                            // Only drawn, not real yet: muted, with no menu and no click.
                                            if let Some(note) = drawn.note(&reference.name) {
                                                let stash = key == "Stashes";
                                                let label = if stash {
                                                    strings::text(note)
                                                } else {
                                                    reference.name.strip_prefix(prefix).unwrap_or(&reference.name).to_owned()
                                                };
                                                let state = RowState { current: current.as_ref() == Some(&reference.name), ..Default::default() };
                                                let response = ui.add_enabled_ui(false, |ui| workspace_style::reference_row(ui, state, &label, key)).inner;
                                                if !stash {
                                                    response.on_disabled_hover_text(strings::text(note));
                                                }
                                                continue;
                                            }
                                            let short = if key == "Stashes" {
                                                history
                                                    .stashes
                                                    .iter()
                                                    .find(|c| c.hash == reference.hash)
                                                    .map(|c| {
                                                        format!(
                                                            "{}  {}",
                                                            reference.name,
                                                            c.subject()
                                                        )
                                                    })
                                                    .unwrap_or_else(|| reference.name.clone())
                                            } else {
                                                reference
                                                    .name
                                                    .strip_prefix(prefix)
                                                    .unwrap_or(&reference.name)
                                                    .to_owned()
                                            };
                                            let tracking = if key == "Branches" { tab.sidebar.tracking(reference) } else { Default::default() };
                                            let stash = key == "Stashes";
                                            let response = workspace_style::tracked_reference_row(
                                                ui,
                                                RowState {
                                                    selected: selected[index],
                                                    current: current.as_ref() == Some(&reference.name),
                                                    joined_above: selected[index] && index > 0 && selected[index - 1],
                                                    joined_below: selected[index] && selected.get(index + 1) == Some(&true),
                                                },
                                                &short,
                                                key,
                                                &tracking,
                                            );
                                            let response = if stash {
                                                response.on_hover_text(strings::text("StashSidebarSelect"))
                                            } else {
                                                response
                                            };
                                            let activated = response.double_clicked()
                                                || response.has_focus()
                                                    && ui.input_mut(|i| {
                                                        i.consume_key(
                                                            egui::Modifiers::NONE,
                                                            egui::Key::Enter,
                                                        )
                                                    });
                                            let modifiers = ui.input(|i| i.modifiers);
                                            if stash && response.clicked() {
                                                tab.view.stash_selection.select(reference, &history.snapshot.references, modifiers);
                                            }
                                            if response.clicked() || response.secondary_clicked() {
                                                if stash {
                                                    tab.view.sidebar_selection = None;
                                                } else {
                                                    pick(&mut tab.view, reference.name.clone());
                                                }
                                            }
                                            let multiselect = stash && (modifiers.ctrl || modifiers.shift);
                                            if activated
                                                && reference.name.starts_with("refs/heads/")
                                            {
                                                if history.snapshot.operations.is_empty() {
                                                    self.branches.checkout(
                                                        &history.snapshot,
                                                        shovel_core::branches::Checkout::Branch(
                                                            reference.clone(),
                                                        ),
                                                    );
                                                } else {
                                                    self.notice =
                                                        Some(strings::text("ActionSequence"));
                                                }
                                            } else if !multiselect && (response.clicked() || activated) {
                                                if stash {
                                                    if activated {
                                                        stash_request = Some(reference.hash.clone());
                                                    } else {
                                                        stash_reveal = Some(reference.hash.clone());
                                                    }
                                                } else {
                                                    locate_request = Some(reference.hash.clone());
                                                }
                                            }
                                            if let Some(name) = reference.name.strip_prefix("refs/tags/") {
                                                let snapshot = &history.snapshot;
                                                context_menu::show_icons(&response, |ui| {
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
                                                                management = Some(management::Request::PushTag {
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
                                                        management = Some(management::Request::DeleteTag {
                                                            snapshot: snapshot.clone(),
                                                            tag: reference.clone(),
                                                        });
                                                    }
                                                });
                                            }
                                            if reference.name.starts_with("refs/heads/")
                                                || reference.name.starts_with("stash@{")
                                            {
                                                if response.secondary_clicked() {
                                                    self.reference_menu = Some(ReferenceMenu {
                                                        owner: tab.id,
                                                        snapshot: history.snapshot.clone(),
                                                        reference: reference.clone(),
                                                        stash_targets: if stash {
                                                            tab.view.stash_selection.context_targets(reference, &history.snapshot.references)
                                                        } else {
                                                            vec![]
                                                        },
                                                    });
                                                }
                                                context_menu::show_icons(&response, |ui| {
                                                    if let Some(menu) = &self.reference_menu
                                                        && menu.owner == tab.id
                                                    {
                                                        if menu.stash_targets.len() > 1 {
                                                            let count = menu.stash_targets.len();
                                                            let label = strings::plural("StashDropManyMenu", count as u64, &[&count.to_string()]);
                                                            if context_menu::icon_danger_item(ui, workspace_style::MenuIcon::item("StashDropManyMenu"), label, None, self.git.is_some()).clicked() {
                                                                self.branches.confirm_stashes_drop(&menu.snapshot, menu.stash_targets.clone());
                                                            }
                                                        } else if menu
                                                            .reference
                                                            .name
                                                            .starts_with("stash@{")
                                                        {
                                                            let message = history
                                                                .stashes
                                                                .iter()
                                                                .find(|c| {
                                                                    c.hash == menu.reference.hash
                                                                })
                                                                .map(|c| c.subject())
                                                                .unwrap_or_default();
                                                            stashes::quick_actions(
                                                                ui,
                                                                stashes::QuickTarget {
                                                                    snapshot: &menu.snapshot,
                                                                    reference: &menu.reference,
                                                                    message,
                                                                },
                                                                self.git.as_ref(),
                                                                &mut self.operations,
                                                                &mut self.branches,
                                                                &self.scheduler,
                                                            );
                                                        } else {
                                                            self.branches.ref_menu(
                                                                ui,
                                                                &menu.snapshot,
                                                                &menu.reference,
                                                            );
                                                        }
                                                    }
                                                });
                                            }
                                        }
                                    });
                            });
                            if let Some(icon) = workspace_style::section_icon(key) {
                                workspace_style::header_icon(ui, &group.header_response, icon, palette.muted);
                            }
                            if key == "Worktrees" {
                                context_menu::show_icons(&group.header_response, |ui| {
                                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("RepositoryNewWorktree"), strings::text("RepositoryNewWorktree"), None, true).clicked() {
                                        management = Some(management::Request::NewWorktree);
                                    }
                                    let prunable: Vec<_> = tab.sidebar.value.iter()
                                        .flat_map(|value| value.worktrees.iter().filter(|w| w.prunable.is_some()).cloned())
                                        .collect();
                                    let prune = if self.git.is_none() {
                                        Some("GitErrorMissingGit")
                                    } else if !history.snapshot.operations.is_empty() {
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
                                        management = Some(management::Request::PruneWorktrees {
                                            snapshot: history.snapshot.clone(),
                                            targets: prunable,
                                        });
                                    }
                                });
                            }
                            if key == "Submodules" {
                                let snapshot = &history.snapshot;
                                context_menu::show_icons(&group.header_response, |ui| {
                                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("SubmoduleAddMenu"), strings::text("SubmoduleAddMenu"), None, submodule_blocked.is_none())
                                        .on_disabled_hover_text(strings::text(submodule_blocked.unwrap_or_default()))
                                        .clicked()
                                    {
                                        management = Some(management::Request::AddSubmodule(snapshot.clone()));
                                    }
                                    let update = submodule_blocked.or(match &tab.sidebar.value {
                                        None => Some("SidebarLoading"),
                                        Some(value) if value.submodules.is_empty() => Some("SubmoduleNone"),
                                        Some(_) => None,
                                    });
                                    if context_menu::icon_item(ui, workspace_style::MenuIcon::item("ActionTitleSubmoduleUpdateAll"), strings::text("ActionTitleSubmoduleUpdateAll"), None, update.is_none())
                                        .on_disabled_hover_text(strings::text(update.unwrap_or_default()))
                                        .clicked()
                                        && let Some(git) = &self.git
                                    {
                                        self.operations.submit_submodule_change(
                                            shovel_core::submodules::Change::UpdateAll,
                                            snapshot,
                                            git.clone(),
                                            &self.scheduler,
                                            &ctx,
                                        );
                                    }
                                });
                            }
                            if key == "Remotes" {
                                context_menu::show(&group.header_response, |ui| {
                                    self.remotes.menu(
                                        ui,
                                        Some(&history.snapshot),
                                        Some(&tab.remotes),
                                        None,
                                    )
                                });
                            }
                            if group.header_response.clicked() {
                                self.settings.set_sidebar_section_open(&tab.path, key, !open);
                                self.preferences_dirty = true;
                            }
                        }
                    });
                }
            });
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
            self.management_request(request, &ctx);
        }
        if let Some(hash) = locate_request {
            self.locate(hash, &ctx);
        }
        if let Some(hash) = stash_reveal {
            self.reveal_stash(hash, &ctx);
        }
        if let Some(hash) = stash_request {
            let tab = &mut self.tabs[self.selected];
            if tab.locating.as_ref().is_some_and(|(locating, _)| *locating == hash) {
                tab.locating = None;
            }
            tab.view.pending_stash_reveal = None;
            self.open_stashes(Some(hash));
        }
        self.preferences_dirty |=
            Divider::Sidebar.handle(ui, sidebar.response.rect, width, &mut self.settings);
    }
}

/// Selects one sidebar row (a ref name, `worktree:<path>` or `submodule:<path>`); a stash
/// multi-selection gives way to it.
fn pick(view: &mut history_view::State, row: String) {
    view.stash_selection = Default::default();
    view.sidebar_selection = Some(row);
}

/// The default branch first, then the most recently updated, then by name.
fn recent_first<'a>(
    refs: impl Iterator<Item = &'a shovel_core::git::Reference>,
    default: Option<&str>,
) -> Vec<&'a shovel_core::git::Reference> {
    let mut refs: Vec<_> = refs.collect();
    refs.sort_by(|a, b| {
        (Some(b.name.as_str()) == default)
            .cmp(&(Some(a.name.as_str()) == default))
            .then(b.date.cmp(&a.date))
            .then_with(|| a.name.cmp(&b.name))
    });
    refs
}

/// The local default branch: the one a remote names as its default, else main, else master.
fn local_default(snapshot: &shovel_core::git::Snapshot) -> Option<&str> {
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
    use shovel_core::git::Reference;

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
        let ordered = recent_first(refs.iter(), Some("refs/heads/master"));
        let names: Vec<_> = ordered.iter().map(|r| r.name.trim_start_matches("refs/heads/")).collect();
        assert_eq!(names, ["master", "beta", "zeta", "alpha"]);
        let tags = [reference("refs/tags/v1", 1), reference("refs/tags/v2", 2)];
        let names: Vec<_> = recent_first(tags.iter(), None).iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["refs/tags/v2", "refs/tags/v1"]);
    }
}
