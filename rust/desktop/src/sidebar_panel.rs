//! Repository sidebar: branches, remotes, tags, stashes and submodules.
use super::*;
use workspace_split::Divider;

impl Workspace {
    pub(super) fn show_sidebar(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags, width: f32) {
        let FrameFlags { sidebar_commit, modal_open, palette, .. } = flags;
        let mut locate_request = None;
        let mut stash_request = None;
        let mut stash_reveal = None;
        let mut submodule_open = None;
        let sidebar = egui::Panel::left("sidebar")
            .frame(workspace_style::pane(palette.sidebar, 8, 4))
            .exact_size(Divider::Sidebar.size(ui, &self.settings, width))
            .resizable(false)
            .show(ui, |ui| {
                if modal_open {
                    ui.disable();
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
                    if ui.add(navigation(!local, strings::text("FileHistoryTab"))).clicked() {
                        self.show_history(&ctx);
                    }
                    let tab = &self.tabs[self.selected];
                    let label = self.tab_markers.count(tab).map_or_else(
                        || strings::text("WorkspaceLocalChanges"),
                        |count| strings::format("WorkspaceLocalChangesCount", &[&count.to_string()]),
                    );
                    if ui.add_enabled(
                        self.git.is_some() && self.draft_store.is_some(),
                        navigation(local, label),
                    ).clicked() {
                        self.open_commit();
                    }
                    ui.separator();
                }
                if let Some(tab) = self.tabs.get_mut(self.selected)
                    && let Some(history) = &tab.history
                {
                    egui::ScrollArea::vertical().id_salt(("repository-sidebar", tab.id)).show(ui, |ui| {
                        for (key, prefix) in [
                            ("Branches", "refs/heads/"),
                            ("Remotes", "refs/remotes/"),
                            ("Tags", "refs/tags/"),
                            ("Stashes", "stash@{"),
                            ("Submodules", ""),
                        ] {
                            let group_id = format!("{}|{}", tab.path.display(), key);
                            let mut collapsed: Vec<String> = self
                                .settings
                                .get("CollapsedSidebarGroups")
                                .and_then(|v| serde_json::from_value(v.clone()).ok())
                                .unwrap_or_default();
                            let group = egui::CollapsingHeader::new(
                                RichText::new(format!(
                                    "{}  {}",
                                    strings::text(key),
                                    if key == "Submodules" { tab.sidebar.value.as_ref().map_or(0,|v|v.submodules.len()) }
                                    else { history.snapshot.references.iter().filter(|r|r.name.starts_with(prefix)).count() }
                                ))
                                .strong()
                                .color(palette.muted),
                            )
                            .default_open(!collapsed.iter().any(|g| g == &group_id))
                            .id_salt((tab.id, key))
                            .show(ui, |ui| {
                                let group_height = ((ui.clip_rect().height() - 112.) / 4.).max(48.);
                                egui::ScrollArea::vertical()
                                    .id_salt(("refs", key))
                                    .max_height(group_height)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        if key == "Submodules" {
                                            if let Some(value) = &tab.sidebar.value {
                                                for module in &value.submodules {
                                                    let response = workspace_style::reference_row(ui, false, &module.path, key).on_hover_text(&module.path);
                                                    if response.clicked() || response.has_focus() && ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Enter)) {
                                                        submodule_open = Some((tab.id, history.snapshot.clone(), module.clone()));
                                                    }
                                                    response.context_menu(|ui| {
                                                        if ui.button(strings::text("SidebarOpenSubmodule")).clicked() {
                                                            submodule_open=Some((tab.id,history.snapshot.clone(),module.clone())); ui.close();
                                                        }
                                                        for (operation,label) in [(shovel_core::submodules::Operation::Update,"ActionTitleSubmoduleUpdate"),
                                                            (shovel_core::submodules::Operation::Sync,"ActionTitleSubmoduleSync")] {
                                                            if ui.add_enabled(history.snapshot.operations.is_empty() && self.git.is_some(),egui::Button::new(strings::text(label)))
                                                                .on_disabled_hover_text(strings::text(if self.git.is_none() { "GitErrorMissingGit" } else { "ActionSequence" })).clicked()
                                                                && let Some(git)=&self.git {
                                                                self.operations.submit_submodule(shovel_core::submodules::Action{target:module.clone(),operation},
                                                                    &history.snapshot,git.clone(),&self.scheduler,&ctx);
                                                                ui.close();
                                                            }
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
                                                let remote_id = format!(
                                                    "{}|Remotes/{}",
                                                    tab.path.display(),
                                                    name
                                                );
                                                let remote = egui::CollapsingHeader::new(name)
                                                    .default_open(!collapsed.contains(&remote_id))
                                                    .id_salt((tab.id, "remote", name))
                                                    .show(ui, |ui| {
                                                        for reference in history
                                                            .snapshot
                                                            .references
                                                            .iter()
                                                            .filter(|r| r.name.starts_with(&prefix) && history_row::visible_ref(&r.name))
                                                        {
                                                            let response =
                                                                workspace_style::reference_row(
                                                                    ui,
                                                                    tab.selected.as_deref()
                                                                        == Some(&reference.hash),
                                                                    reference
                                                                        .name
                                                                        .strip_prefix(&prefix)
                                                                        .unwrap_or(&reference.name),
                                                                    key,
                                                                )
                                                                .on_hover_text(&reference.name);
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
                                                            response.context_menu(|ui| {
                                                                if ui
                                                                    .button(strings::text(
                                                                        "SidebarLocate",
                                                                    ))
                                                                    .clicked()
                                                                {
                                                                    locate_request = Some(
                                                                        reference.hash.clone(),
                                                                    );
                                                                    ui.close();
                                                                }
                                                            });
                                                        }
                                                    });
                                                let clicked = remote.header_response.clicked();
                                                remote
                                                    .header_response
                                                    .on_hover_text(name)
                                                    .context_menu(|ui| {
                                                        if history
                                                            .snapshot
                                                            .remotes
                                                            .iter()
                                                            .any(|r| r == name)
                                                            && ui
                                                                .add_enabled(
                                                                    self.git.is_some(),
                                                                    egui::Button::new(
                                                                        strings::text(
                                                                            "ActionTitleFetch",
                                                                        ),
                                                                    ),
                                                                )
                                                                .on_disabled_hover_text(
                                                                    strings::text(
                                                                        "GitErrorMissingGit",
                                                                    ),
                                                                )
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
                                                            ui.close();
                                                        }
                                                        self.remotes.menu(
                                                            ui,
                                                            Some(&history.snapshot),
                                                            Some(&tab.remotes),
                                                            Some(name),
                                                        );
                                                    });
                                                if clicked {
                                                    if collapsed.contains(&remote_id) {
                                                        collapsed.retain(|id| id != &remote_id);
                                                    } else {
                                                        if collapsed.len() >= 256 {
                                                            collapsed.remove(0);
                                                        }
                                                        collapsed.push(remote_id);
                                                    }
                                                    self.settings.set(
                                                        "CollapsedSidebarGroups",
                                                        serde_json::json!(&collapsed),
                                                    );
                                                    self.preferences_dirty = true;
                                                }
                                            }
                                            if let Some(error) = &tab.remotes.error {
                                                ui.label(error);
                                            }
                                        }
                                        for reference in
                                            history.snapshot.references.iter().filter(|r| {
                                                key != "Remotes" && key != "Submodules" && r.name.starts_with(prefix)
                                            })
                                        {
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
                                            let detail = if key == "Branches" { tab.sidebar.tracking(reference) } else { String::new() };
                                            let label = if detail.is_empty() { short } else { format!("{short}  {detail}") };
                                            let stash = key == "Stashes";
                                            let response = workspace_style::reference_row(
                                                ui,
                                                if stash {
                                                    tab.view.stash_selection.contains(reference)
                                                } else {
                                                    tab.selected.as_deref() == Some(&reference.hash)
                                                },
                                                &label,
                                                key,
                                            )
                                            .on_hover_text(if stash {
                                                strings::text("StashSidebarSelect")
                                            } else {
                                                reference.name.clone()
                                            });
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
                                                response.context_menu(|ui| {
                                                    if let Some(menu) = &self.reference_menu
                                                        && menu.owner == tab.id
                                                    {
                                                        if menu.stash_targets.len() > 1 {
                                                            let count = menu.stash_targets.len().to_string();
                                                            if ui.add_enabled(
                                                                self.git.is_some(),
                                                                egui::Button::new(strings::format("StashDropManyMenu", &[&count])),
                                                            ).clicked() {
                                                                self.branches.confirm_stashes_drop(&menu.snapshot, menu.stash_targets.clone());
                                                                ui.close();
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
                            if key == "Remotes" {
                                group.header_response.context_menu(|ui| {
                                    self.remotes.menu(
                                        ui,
                                        Some(&history.snapshot),
                                        Some(&tab.remotes),
                                        None,
                                    )
                                });
                            }
                            if group.header_response.clicked() {
                                if collapsed.iter().any(|g| g == &group_id) {
                                    collapsed.retain(|g| g != &group_id);
                                } else {
                                    if collapsed.len() >= 256 {
                                        collapsed.remove(0);
                                    }
                                    collapsed.push(group_id);
                                }
                                self.settings
                                    .set("CollapsedSidebarGroups", serde_json::json!(collapsed));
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
        if let Some(hash) = locate_request {
            self.locate(hash, &ctx);
        }
        if let Some(hash) = stash_reveal {
            self.reveal_stash(hash, &ctx);
        }
        if let Some(hash) = stash_request {
            let tab = &mut self.tabs[self.selected];
            if tab.locating.as_ref() == Some(&hash) {
                tab.locate_cancel.cancel();
                tab.locating = None;
            }
            tab.view.pending_stash_reveal = None;
            self.open_stashes(Some(hash));
        }
        self.preferences_dirty |=
            Divider::Sidebar.handle(ui, sidebar.response.rect, width, &mut self.settings);
    }
}
