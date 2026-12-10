//! Fetch, Pull and Push forms: saved options, destinations and the toolbar network buttons.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Options {
    pub(super) kind: Kind,
    pub(super) source: String,
    pub(super) remote: String,
    pub(super) branch: String,
    pub(super) strategy: Strategy,
    pub(super) auto_stash: bool,
    pub(super) all_remotes: bool,
    pub(super) all_tags: bool,
    pub(super) set_upstream: bool,
    pub(super) explicit: bool,
    pub(super) remember: bool,
    /// Publish: a Push that names the remote and current branch and sets the upstream.
    /// Saving keeps the user's own Set upstream choice for later pushes.
    pub(super) publish: bool,
}
impl Options {
    pub(super) fn saved<'a>(settings: &'a Settings, path: &Path, kind: Kind) -> Option<&'a serde_json::Value> {
        settings
            .get("NetworkActions")?
            .as_array()?
            .iter()
            .find(|entry| {
                entry["Action"].as_u64() == Some(kind.number())
                    && entry["Path"]
                        .as_str()
                        .is_some_and(|p| crate::Workspace::same_path(Path::new(p), path))
            })
    }
    pub(super) fn queue_key(&self, snapshot: &Snapshot) -> String {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(&(&snapshot.branch, self.action()))
            .expect("network action contains only strings and flags");
        format!("network:{}:{:x}", self.kind.key(), Sha256::digest(bytes))
    }
    /// What a repository with no saved choice starts with, from Settings → Network: the
    /// Pull strategy, Pull's auto-stash and Push's all tags.
    fn app_defaults(settings: &Settings, kind: Kind) -> (Strategy, bool, bool) {
        let strategy = if settings.pull_merge() { Strategy::Merge } else { Strategy::Rebase };
        (strategy, kind == Kind::Pull && settings.pull_auto_stash(), kind == Kind::Push && settings.push_all_tags())
    }
    pub(super) fn load(settings: &Settings, snapshot: &Snapshot, kind: Kind) -> Self {
        let branch = snapshot.branch.clone().unwrap_or_default();
        let upstream = snapshot
            .upstream
            .as_deref()
            .and_then(|u| u.strip_prefix("refs/remotes/"))
            .and_then(|u| {
                snapshot.remotes.iter().find_map(|r| {
                    u.strip_prefix(&format!("{r}/"))
                        .map(|b| (r.clone(), b.to_owned()))
                })
            });
        let (remote, destination) = snapshot
            .upstream_target
            .as_ref()
            .map(|target| (target.remote.clone(), target.branch.clone()))
            .or(upstream)
            .unwrap_or_else(|| {
                (
                    snapshot
                        .remotes
                        .iter()
                        .find(|r| *r == "origin")
                        .or(snapshot.remotes.first())
                        .cloned()
                        .unwrap_or_default(),
                    branch.clone(),
                )
            });
        let (strategy, auto_stash, all_tags) = Self::app_defaults(settings, kind);
        let mut options = Self {
            kind,
            source: branch.clone(),
            remote,
            branch: destination,
            strategy,
            auto_stash,
            all_remotes: false,
            all_tags,
            set_upstream: false,
            explicit: false,
            remember: true,
            publish: false,
        };
        let saved = Self::saved(settings, &snapshot.worktree, kind);
        if let Some(saved) = saved {
            // A choice reset in Repository settings has no Strategy: the app default stays.
            options.strategy = match saved["Strategy"].as_u64() {
                Some(1) => Strategy::Merge,
                Some(_) => Strategy::Rebase,
                None => options.strategy,
            };
            options.auto_stash = saved["AutoStash"].as_bool().unwrap_or(options.auto_stash);
            options.all_remotes = saved["AllRemotes"].as_bool().unwrap_or(false);
            options.all_tags = saved["AllTags"].as_bool().unwrap_or(options.all_tags);
            options.set_upstream = saved["SetUpstream"].as_bool().unwrap_or(false);
            let valid = ["SourceBranch", "Remote", "RemoteBranch"].iter().all(|k| {
                saved[*k]
                    .as_str()
                    .is_some_and(|s| s.len() <= 1024 && !s.chars().any(char::is_control))
            });
            if valid
                && saved["ExplicitTarget"].as_bool() == Some(true)
                && (kind == Kind::Fetch || saved["Branch"].as_str() == Some(&branch))
            {
                options.source = saved["SourceBranch"].as_str().unwrap().into();
                options.remote = saved["Remote"].as_str().unwrap().into();
                options.branch = saved["RemoteBranch"].as_str().unwrap().into();
                options.explicit = true;
            }
        }
        options
    }
    /// Saves this form as the repository's choices for its action, newest first.
    pub(super) fn save(&self, settings: &mut Settings, snapshot: &Snapshot) {
        let saved_upstream = Self::saved(settings, &snapshot.worktree, self.kind)
            .and_then(|entry| entry["SetUpstream"].as_bool())
            .unwrap_or(false);
        let mut entries = settings
            .get("NetworkActions")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        let path = snapshot.worktree.to_string_lossy();
        entries.retain(|v| {
            !(v["Action"].as_u64() == Some(self.kind.number())
                && v["Path"]
                    .as_str()
                    .is_some_and(|p| crate::Workspace::same_path(Path::new(p), &snapshot.worktree)))
        });
        entries.insert(
            0,
            serde_json::json!({
                "Path": path,
                "Action": self.kind.number(),
                "Branch": snapshot.branch.as_deref().unwrap_or_default(),
                "SourceBranch": self.source,
                "Remote": self.remote,
                "RemoteBranch": self.branch,
                "Strategy": if self.strategy == Strategy::Merge { 1 } else { 0 },
                "AutoStash": self.auto_stash,
                "AllRemotes": self.all_remotes,
                "AllTags": self.all_tags,
                "SetUpstream": if self.publish { saved_upstream } else { self.set_upstream },
                "ExplicitTarget": self.explicit,
            }),
        );
        entries.truncate(shovel_core::settings::NETWORK_ACTIONS_LIMIT);
        settings.set("NetworkActions", serde_json::Value::Array(entries));
    }
    /// The target the header names, from the form or the cached upstream Git resolves for a
    /// default Fetch or Pull. A default Push reads more configuration; its worker names it.
    pub(super) fn header_target(&self, snapshot: &Snapshot) -> Option<String> {
        let named = |remote: &str, branch: &str| {
            (!remote.is_empty() && !branch.is_empty()).then(|| format!("{remote}/{branch}"))
        };
        let upstream = snapshot.upstream_target.as_ref();
        match self.kind {
            Kind::Fetch if self.all_remotes => Some(text("HeaderAllRemotes")),
            Kind::Fetch if self.explicit => Some(self.remote.clone()).filter(|r| !r.is_empty()),
            Kind::Fetch => upstream.map(|t| t.remote.clone()).or_else(|| {
                let remotes = &snapshot.remotes;
                remotes
                    .iter()
                    .find(|r| *r == "origin")
                    .or(remotes.first().filter(|_| remotes.len() == 1))
                    .cloned()
            }),
            Kind::Pull | Kind::Push if self.explicit => named(&self.remote, &self.branch),
            Kind::Pull => upstream.and_then(|t| named(&t.remote, &t.branch)),
            Kind::Push => None,
        }
    }
    pub(super) fn action(&self) -> Action {
        let target = Target {
            remote: self.remote.clone(),
            branch: self.branch.clone(),
        };
        match self.kind {
            Kind::Fetch => Action::Fetch {
                remote: self.explicit.then(|| self.remote.clone()),
                all: self.all_remotes,
            },
            Kind::Pull => Action::Pull {
                target: self.explicit.then_some(target),
                strategy: self.strategy,
                auto_stash: self.auto_stash,
            },
            Kind::Push => Action::Push {
                target: self.explicit.then(|| PushTarget {
                    source: self.source.clone(),
                    commit: None,
                    destination: target,
                }),
                all_tags: self.all_tags,
                set_upstream: self.set_upstream,
            },
        }
    }

    pub(super) fn show_destinations(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, field_width: f32) {
        let remote_label = ui.label(text("ActionRemote"));
        let old = self.remote.clone();
        ui.add_enabled_ui(self.kind != Kind::Fetch || !self.all_remotes, |ui| {
            egui::ComboBox::from_id_salt("remote").icon(crate::workspace_style::combo_caret)
                .width(field_width)
                .selected_text(display_network_target(&self.remote))
                .show_ui(ui, |ui| {
                    for remote in &snapshot.remotes {
                        ui.selectable_value(&mut self.remote, remote.clone(), remote);
                    }
                })
                .response
                .labelled_by(remote_label.id);
        });
        self.explicit |= self.remote != old;
        ui.end_row();

        if self.kind != Kind::Fetch {
            let branch_label = ui.label(text("NetworkBranch"));
            let branch = if self.remote.is_empty() || self.branch.is_empty() {
                display_network_target(&self.branch)
            } else {
                format!("{}/{}", self.remote, self.branch)
            };
            egui::ComboBox::from_id_salt("remote-branch").icon(crate::workspace_style::combo_caret)
                .width(field_width)
                .selected_text(branch)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    let name = text("NetworkBranchName");
                    let entry = ui.add_sized(
                        egui::vec2(ui.available_width(), 26.),
                        egui::TextEdit::singleline(&mut self.branch)
                            .char_limit(1024)
                            .hint_text(&name),
                    );
                    crate::workspace_style::text_field_focus(ui, &entry);
                    self.explicit |= entry.changed();
                    if entry.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        ui.close();
                    }
                    let branches = cached_remote_branches(snapshot, &self.remote);
                    if !branches.is_empty() {
                        ui.separator();
                    }
                    for name in branches {
                        if ui.selectable_label(self.branch == name, name).clicked() {
                            self.explicit |= self.branch != name;
                            self.branch = name.into();
                            ui.close();
                        }
                    }
                })
                .response
                .labelled_by(branch_label.id);
            ui.end_row();
        }

        match self.kind {
            Kind::Fetch => {}
            Kind::Pull => {
                ui.label(text("NetworkInto"));
                let branch = snapshot.branch.clone().unwrap_or_else(|| {
                    snapshot.head.as_deref().map_or_else(
                        || text("NetworkNoTarget"),
                        |head| strings::format("DetachedHead", &[head.get(..7).unwrap_or(head)]),
                    )
                });
                ui.monospace(branch);
                ui.end_row();
            }
            Kind::Push => {
                let source = ui.label(text("ActionBranchLabel"));
                if self.remember {
                    let old = self.source.clone();
                    egui::ComboBox::from_id_salt("source").icon(crate::workspace_style::combo_caret)
                        .width(field_width)
                        .selected_text(display_network_target(&self.source))
                        .show_ui(ui, |ui| {
                            for reference in &snapshot.references {
                                if let Some(branch) = reference.name.strip_prefix("refs/heads/") {
                                    ui.selectable_value(
                                        &mut self.source,
                                        branch.to_owned(),
                                        branch,
                                    );
                                }
                            }
                        })
                        .response
                        .labelled_by(source.id);
                    self.explicit |= self.source != old;
                } else {
                    ui.monospace(display_network_target(&self.source));
                }
                ui.end_row();
            }
        }
    }

    pub(super) fn show_flags(&mut self, ui: &mut egui::Ui) {
        use crate::workspace_style::dialog_checkbox as checkbox;
        match self.kind {
            Kind::Fetch => {
                checkbox(ui, &mut self.all_remotes, text("ActionAllRemotes"));
            }
            Kind::Pull => {
                let mut rebase = self.strategy == Strategy::Rebase;
                if checkbox(ui, &mut rebase, text("NetworkRebase"))
                    .on_hover_text(text("ActionPullStrategyHelp"))
                    .changed()
                {
                    self.strategy = if rebase {
                        Strategy::Rebase
                    } else {
                        Strategy::Merge
                    };
                }
                checkbox(ui, &mut self.auto_stash, text("ActionAutoStash"))
                    .on_hover_text(text("ActionAutoStashHelp"));
            }
            Kind::Push => {
                checkbox(ui, &mut self.all_tags, text("ActionAllTags"));
                checkbox(ui, &mut self.set_upstream, text("ActionSetUpstream"));
            }
        }
    }
}

/// `repository`'s remembered `field` for `kind` ("Strategy", "AutoStash", "AllTags",
/// "AllRemotes"), as Repository settings shows it: `None` when the form starts from the
/// app's Network settings.
pub(crate) fn repository_choice(settings: &Settings, repository: &Path, kind: Kind, field: &str) -> Option<serde_json::Value> {
    Options::saved(settings, repository, kind)?.get(field).cloned().filter(|value| !value.is_null())
}

/// Changes `repository`'s remembered `field` for `kind`; `None` returns it to the app's
/// Network settings. A repository with no remembered form yet gets an entry holding only this.
pub(crate) fn set_repository_choice(settings: &mut Settings, repository: &Path, kind: Kind, field: &str, value: Option<serde_json::Value>) {
    let mut entries = settings.get("NetworkActions").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    let position = entries.iter().position(|entry| {
        entry["Action"].as_u64() == Some(kind.number())
            && entry["Path"].as_str().is_some_and(|p| crate::Workspace::same_path(Path::new(p), repository))
    });
    match (position, value) {
        (Some(index), value) => {
            let entry = entries[index].as_object_mut().expect("saved network actions are objects");
            match value {
                Some(value) => entry.insert(field.into(), value),
                None => entry.remove(field),
            };
        }
        (None, Some(value)) => entries.insert(
            0,
            serde_json::json!({"Path": repository.to_string_lossy(), "Action": kind.number(), field: value}),
        ),
        (None, None) => return,
    }
    entries.truncate(shovel_core::settings::NETWORK_ACTIONS_LIMIT);
    settings.set("NetworkActions", serde_json::Value::Array(entries));
}

pub(super) fn display_network_target(value: &str) -> String {
    if value.is_empty() {
        text("NetworkNoTarget")
    } else {
        value.to_owned()
    }
}

pub(super) fn cached_remote_branches<'a>(snapshot: &'a Snapshot, remote: &str) -> Vec<&'a str> {
    snapshot
        .references
        .iter()
        .filter_map(|reference| {
            let path = reference.name.strip_prefix("refs/remotes/")?;
            let (owner, branch) = snapshot
                .remotes
                .iter()
                .filter_map(|owner| {
                    let branch = path.strip_prefix(owner)?.strip_prefix('/')?;
                    Some((owner, branch))
                })
                .max_by_key(|(owner, _)| owner.len())?;
            (owner == remote && branch != "HEAD").then_some(branch)
        })
        .collect()
}

impl Controller {
    /// Fetch with Sync, or Fetch, Pull and Push: the repository's own choice, else Settings →
    /// Git → Network buttons. A right click on any of them (or the Sync menu) chooses the
    /// buttons for this repository; returns whether that changed `settings`.
    pub fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut Settings,
        path: Option<&PathBuf>,
        snapshot: Option<&Snapshot>,
        git: Option<&Arc<Git>>,
        scheduler: &Scheduler,
    ) -> bool {
        let available = path.is_some() && git.is_some() && !self.active_modal_open();
        let sync = settings.sync_button_for(path.map(PathBuf::as_path));
        let mut buttons = None;
        // With the Sync button, Fetch stays and Sync replaces Pull and Push.
        let kinds: &[Kind] = if sync {
            &[Kind::Fetch]
        } else {
            &[Kind::Fetch, Kind::Pull, Kind::Push]
        };
        for &kind in kinds {
            ui.push_id(kind.number(), |ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                let count = match kind {
                    Kind::Pull => self
                        .divergence
                        .behind
                        .as_deref()
                        .map(|n| (n, "BehindCount")),
                    Kind::Push => self.divergence.ahead.as_deref().map(|n| (n, "AheadCount")),
                    Kind::Fetch => None,
                };
                // While any transfer waits or runs here (a Commit and Push from Local Changes
                // too) the button is greyed and ignores clicks; its own action also shows a
                // spinner. Automatic fetch is not the user's and leaves the buttons alone.
                let busy = path.is_some_and(|path| self.busy(kind.into(), path));
                let button = if path.is_some_and(|path| self.running(kind.into(), path)) {
                    super::sync_button::busy_action(ui, kind.key(), count)
                } else if busy {
                    crate::workspace_style::action_with_count(ui, kind.key(), false, count)
                } else {
                    crate::workspace_style::action_with_count(ui, kind.key(), available, count)
                };
                if let Some(path) = path {
                    buttons = buttons.or(super::sync_button::buttons_context_menu(&button, settings, path));
                }
                // Screen readers hear the comparison behind the counts; the tooltip only says
                // what the action does, since the button already shows the counts.
                if kind != Kind::Fetch {
                    let help = self.divergence.help.clone();
                    ui.ctx().accesskit_node_builder(button.id, |node| node.set_description(help));
                }
                button.clone().on_hover_text(text(match kind {
                    Kind::Fetch => "FetchTip",
                    Kind::Pull => "PullTip",
                    Kind::Push => "PushTip",
                }));
                if path.is_none() || git.is_none() {
                    button
                        .clone()
                        .on_disabled_hover_text(text("ActionInspectionNeeded"));
                } else if busy {
                    button.clone().on_disabled_hover_text(path.map_or_else(|| NetworkAction::from(kind).running_tip(), |path| self.busy_tip(kind.into(), path, scheduler)));
                }
                let main_clicked = button.clicked() && !busy;
                // The chevron's dropdown: Fetch all open repositories (Fetch only), then the
                // options dialog, then (Pull and Push) the buttons for this repository as in
                // the Sync menu. The main button runs at once with the saved options.
                let (mut fetch_all, mut options) = (false, false);
                ui.add_enabled_ui(available && !busy, |ui| {
                    let label = strings::format("NetworkMenu", &[&text(kind.key())]);
                    crate::workspace_style::options_menu(ui, label, |ui| {
                        use crate::{context_menu::{icon_item, separator}, workspace_style::MenuIcon};
                        if kind == Kind::Fetch {
                            fetch_all = icon_item(ui, MenuIcon::item("FetchAllOpen"), text("FetchAllOpen"), None, true).clicked();
                        }
                        let key = kind.options_key();
                        options = icon_item(ui, MenuIcon::item(key), text(key), None, true).clicked();
                        if kind != Kind::Fetch
                            && let Some(path) = path
                        {
                            separator(ui);
                            buttons = buttons.or(super::sync_button::repository_buttons_submenu(ui, settings, path));
                        }
                    });
                });
                if let (Some(path), Some(git)) = (path, git) {
                    let ctx = ui.ctx().clone();
                    if main_clicked {
                        self.network_clicked(kind, path, snapshot, settings, git, scheduler, &ctx);
                    } else if options {
                        self.open_network_options(kind, path, snapshot, settings, scheduler, &ctx);
                    } else if fetch_all {
                        self.fetch_all_requested = true;
                    }
                }
            });
        }
        if sync {
            buttons = buttons.or(self.sync_toolbar(ui, settings, path, snapshot, git, scheduler, available));
        }
        match (buttons, path) {
            (Some(choice), Some(path)) if settings.repository_sync_button(path) != choice => {
                settings.set_repository_sync_button(path, choice);
                ui.ctx().request_repaint();
                true
            }
            _ => false,
        }
    }

    /// A toolbar or Sync menu Fetch, Pull or Push: runs at once with the repository's saved
    /// options, or the defaults when none were saved. Only "… options…" opens the form.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn network_clicked(
        &mut self,
        kind: Kind,
        path: &Path,
        snapshot: Option<&Snapshot>,
        settings: &Settings,
        git: &Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        match snapshot {
            Some(snapshot) => {
                self.submit(Options::load(settings, snapshot, kind), snapshot, git.clone(), scheduler, ctx);
            }
            None => self.defer(RequestKind::Network(kind), path, settings, scheduler, ctx),
        }
    }

    pub fn open_network_options(
        &mut self,
        kind: Kind,
        path: &Path,
        snapshot: Option<&Snapshot>,
        settings: &Settings,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        if self.active_modal_open() {
            return;
        }
        if let Some(snapshot) = snapshot {
            self.options = Some((Options::load(settings, snapshot, kind), snapshot.clone()));
        } else {
            self.defer(RequestKind::Options(kind), path, settings, scheduler, ctx);
        }
    }

    pub fn open_branch_push(
        &mut self,
        snapshot: &Snapshot,
        reference: &shovel_core::git::Reference,
    ) {
        if self.active_modal_open() {
            return;
        }
        let Some(branch) = reference.name.strip_prefix("refs/heads/") else {
            return;
        };
        let mut options = Options::load(&Settings::default(), snapshot, Kind::Push);
        if snapshot.branch.as_deref() != Some(branch) {
            options.branch = branch.to_owned();
            options.remote = snapshot
                .remotes
                .iter()
                .find(|remote| *remote == "origin")
                .or(snapshot.remotes.first())
                .cloned()
                .unwrap_or_default();
        }
        options.source = branch.to_owned();
        if let Some(upstream) = reference
            .upstream
            .as_deref()
            .and_then(|name| name.strip_prefix("refs/remotes/"))
            && let Some((remote, destination)) = snapshot
                .remotes
                .iter()
                .filter_map(|remote| {
                    upstream
                        .strip_prefix(&format!("{remote}/"))
                        .map(|name| (remote, name))
                })
                .max_by_key(|(remote, _)| remote.len())
        {
            options.remote.clone_from(remote);
            options.branch = destination.to_owned();
        }
        options.explicit = true;
        options.remember = false;
        self.options = Some((options, snapshot.clone()));
    }

    pub fn options_dialog(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        git: Option<&Arc<Git>>,
        scheduler: &Scheduler,
    ) -> bool {
        if self.force_review.is_none() && self.options.is_none() && self.sync_options.is_none() {
            self.force_review = self.force_ready.take();
        }
        if self.force_review.is_some() {
            self.force_push_dialog(ctx, git, scheduler);
            return false;
        }
        if self.sync_options.is_some()
            || self.options.is_none()
                && self.ready_options.front().is_some_and(|ready| ready.sync.is_some())
        {
            return self.sync_options_dialog(ctx, settings, git, scheduler);
        }
        if self.options.is_none()
            && self
                .ready_options
                .front()
                .is_some_and(|ready| ready.options.is_some())
        {
            let ready = self.ready_options.pop_front().unwrap();
            self.options = Some((ready.options.unwrap(), ready.snapshot));
            self.options_hold = Some(ready.lease);
        }
        let Some((mut options, snapshot)) = self.options.take() else {
            return false;
        };
        let before = options.clone();
        let kind = options.kind;
        let mut submitted = false;
        let mut close = false;
        let primary_key = if options.publish { "Publish" } else { kind.key() };
        let title = strings::format("RustNetworkOptions", &[&text(primary_key)]);
        let busy = self.busy(kind.into(), &snapshot.worktree);
        let busy_tip = busy.then(|| self.busy_tip(kind.into(), &snapshot.worktree, scheduler));
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx, egui::Id::unique("network-options"), &title, 442., true, true, |ui| {
            use crate::workspace_style::Palette;
            let palette = Palette::current(ui);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 128.).max(80.))
                .show(ui, |ui| {
                    let path = snapshot.worktree.to_string_lossy();
                    let repository = PathText::new(ctx, &path);
                    ui.add(
                        egui::Label::new(RichText::new(repository.visual()).strong()).truncate(),
                    );
                    ui.separator();
                    let label_width = 97.;
                    let gap = 12.;
                    egui::Grid::new("network-destinations")
                        .num_columns(2)
                        .min_col_width(label_width)
                        .spacing([gap, 7.])
                        .show(ui, |ui| {
                            options.show_destinations(ui, &snapshot, (ui.available_width() - label_width - gap).max(20.));
                        });
                    ui.add_space(4.);
                    ui.horizontal_top(|ui| {
                        ui.add_space(label_width + gap - ui.spacing().item_spacing.x);
                        ui.vertical(|ui| options.show_flags(ui));
                    });
                    ui.label(
                        RichText::new(text(if options.explicit {
                            "ActionCachedTargets"
                        } else {
                            "RustNetworkConfigured"
                        }))
                        .small()
                        .color(palette.muted),
                    );
                    if options.remember
                        && options.explicit
                        && ui.button(text("RustNetworkUseConfigured")).clicked()
                    {
                        options.explicit = false;
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                let button_size = egui::vec2(85., 29.);
                ui.add_space(
                    ui.available_width() - button_size.x * 2. - ui.spacing().item_spacing.x,
                );
                // Any transfer already waiting or running here: this one would be refused.
                let ready = git.is_some() && !busy;
                let primary = if ready {
                    let (fill, foreground) = palette.accent_control(ui.visuals().dark_mode);
                    let button = egui::Button::new(RichText::new(text(primary_key)).strong().color(foreground))
                        .min_size(button_size);
                    crate::workspace_style::filled_button(ui, true, button, fill)
                } else {
                    ui.add_enabled(false, egui::Button::new(RichText::new(text(primary_key)).strong()).min_size(button_size))
                };
                let primary = match &busy_tip {
                    Some(tip) => primary.on_disabled_hover_text(tip),
                    None => primary,
                };
                let cancel =
                    ui.add(egui::Button::new(text("CancelOperation")).min_size(button_size));
                if !self.options_opened && !ui.is_sizing_pass() {
                    if primary.enabled() {
                        primary.request_focus();
                    } else {
                        cancel.request_focus();
                    }
                    self.options_opened = true;
                }
                if primary.clicked()
                    && let Some(git) = git
                {
                    let command =
                        self.submit(options.clone(), &snapshot, git.clone(), scheduler, ctx);
                    if let Some(lease) = &self.options_hold {
                        lease.continue_with(scheduler, command);
                    }
                    // A matching command can already be queued for this worktree.
                    submitted = true;
                    close = true;
                } else if cancel.clicked() {
                    close = true;
                }
            });
        });
        // Saved on every change, run or not, and with the run, for later one-click runs.
        let changed = options.remember && (options != before || submitted);
        if changed {
            options.save(settings, &snapshot);
        }
        if !dismissed && !close {
            self.options = Some((options, snapshot));
        } else {
            // Release the repository lane only after remembered choices are saved
            // and any explicit submission has entered the queue.
            self.options_hold.take();
            self.options_opened = false;
        }
        changed
    }
}

#[cfg(test)]
mod defaults_tests {
    use super::*;

    #[test]
    fn forms_start_from_the_network_settings_until_a_repository_has_its_own_choice() {
        use shovel_core::settings::{PULL_AUTO_STASH, PULL_STRATEGY, PUSH_ALL_TAGS};
        let mut settings = Settings::default();
        // Unset: rebase, auto-stash for Pull, no tags, as before these settings existed.
        assert_eq!(Options::app_defaults(&settings, Kind::Pull), (Strategy::Rebase, true, false));
        assert_eq!(Options::app_defaults(&settings, Kind::Push), (Strategy::Rebase, false, false));
        settings.set(PULL_STRATEGY, serde_json::json!("Merge"));
        settings.set(PULL_AUTO_STASH, serde_json::json!(false));
        settings.set(PUSH_ALL_TAGS, serde_json::json!(true));
        assert_eq!(Options::app_defaults(&settings, Kind::Pull), (Strategy::Merge, false, false));
        assert_eq!(Options::app_defaults(&settings, Kind::Push), (Strategy::Merge, false, true));
        assert!(!Options::app_defaults(&settings, Kind::Fetch).1);
    }
}
