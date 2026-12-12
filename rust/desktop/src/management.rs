//! Tag, worktree and submodule management from the sidebar. Menus read cached state only;
//! the destructive reviews name their exact targets and start on their action, and the
//! accepted action is revalidated by Git on a worker.
use super::*;
use crate::{repository_menu::Item, strings::text};
use shovel_core::{
    git::{Commit, Reference, Snapshot},
    network,
    repository_actions::Action,
    sidebar::Submodule,
    submodules::{self, Details},
    worktrees::Worktree,
};
use std::path::Path;

/// What a sidebar tag, worktree or submodule menu asked for, handled after the sidebar is drawn.
pub(crate) enum Request {
    PushTag { snapshot: Snapshot, tag: String, remote: String },
    DeleteTag { snapshot: Snapshot, tag: Reference },
    OpenWorktree(PathBuf),
    RemoveWorktree { snapshot: Snapshot, worktree: Worktree },
    PruneWorktrees { snapshot: Snapshot, targets: Vec<Worktree> },
    NewWorktree,
    AddSubmodule(Snapshot),
    /// Deinit with `remove` false, removal with it true; both open a review.
    ReviewSubmodule { snapshot: Snapshot, module: Submodule, remove: bool },
}

/// Review data a worker reads after the review opens.
pub(crate) enum Loaded<T> {
    Waiting(mpsc::Receiver<Result<T, String>>),
    Ready(T),
    Failed(String),
}

impl<T> Loaded<T> {
    fn poll(&mut self) {
        if let Self::Waiting(receiver) = self {
            match receiver.try_recv() {
                Ok(Ok(value)) => *self = Self::Ready(value),
                Ok(Err(error)) => *self = Self::Failed(error),
                Err(mpsc::TryRecvError::Disconnected) => *self = Self::Failed(text("ActionReadFailed")),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }
}

pub(crate) enum Review {
    DeleteTag {
        tag: Reference,
        commit: Option<Box<Commit>>,
        on_remote: bool,
        remote: String,
    },
    RemoveWorktree {
        worktree: Worktree,
        force: bool,
        open_tab: bool,
    },
    PruneWorktrees(Vec<Worktree>),
    Submodule {
        module: Submodule,
        remove: bool,
        details: Loaded<Details>,
    },
}

pub(crate) enum Submission {
    Local(Action),
    Network { action: network::Action, target: String },
    Submodule(submodules::Action),
}

/// A bounded list of paths, with the count of any not shown.
fn path_list(ui: &mut egui::Ui, id: &str, paths: &[String], total: usize) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(140.)
        .show(ui, |ui| {
            for path in paths {
                ui.add(egui::Label::new(path).truncate());
            }
            if total > paths.len() {
                let more = total - paths.len();
                ui.label(strings::plural("SubmoduleMore", more as u64, &[&more.to_string()]));
            }
        });
}

/// The tag's short name.
fn tag_name(tag: &Reference) -> &str {
    tag.name.strip_prefix("refs/tags/").unwrap_or(&tag.name)
}

fn short(hash: &str) -> &str {
    hash.get(..8).unwrap_or(hash)
}

/// A worktree's checkout in words: its branch, or the detached commit.
pub(crate) fn checkout_text(worktree: &Worktree) -> String {
    if worktree.bare {
        return text("WorktreeBare");
    }
    match (&worktree.branch, &worktree.head) {
        (Some(branch), _) => branch.strip_prefix("refs/heads/").unwrap_or(branch).to_owned(),
        (None, Some(head)) => strings::format("WorktreeDetached", &[short(head)]),
        (None, None) => String::new(),
    }
}

/// The sidebar row: folder name, checkout and any state, each in words.
pub(crate) fn row_label(worktree: &Worktree) -> String {
    let mut label = format!("{}  {}", worktree.name(), checkout_text(worktree));
    for (state, key) in [
        (worktree.main, "WorktreeMain"),
        (worktree.locked.is_some(), "WorktreeLocked"),
        (worktree.prunable.is_some(), "WorktreePrunable"),
    ] {
        if state {
            label.push_str(&format!(" · {}", text(key)));
        }
    }
    label
}

/// The full path and any lock or prune reason Git gave.
pub(crate) fn row_hover(worktree: &Worktree) -> String {
    let mut hover = worktree.path.to_string_lossy().into_owned();
    for (key, reason) in [("WorktreeLocked", &worktree.locked), ("WorktreePrunable", &worktree.prunable)] {
        if let Some(reason) = reason.as_deref() {
            hover.push('\n');
            hover.push_str(&strings::format("LabelWithValue", &[&text(key), reason]));
        }
    }
    hover
}

impl Review {
    pub(crate) fn delete_tag(snapshot: &Snapshot, tag: Reference, commit: Option<Commit>) -> Self {
        let remote = snapshot
            .upstream_target
            .as_ref()
            .map(|target| target.remote.clone())
            .filter(|remote| snapshot.remotes.contains(remote))
            .or_else(|| snapshot.remotes.iter().find(|r| *r == "origin").cloned())
            .or_else(|| snapshot.remotes.first().cloned())
            .unwrap_or_default();
        Self::DeleteTag {
            tag,
            commit: commit.map(Box::new),
            on_remote: false,
            remote,
        }
    }

    pub(crate) fn item(&self) -> Item {
        match self {
            Self::DeleteTag { .. } => Item::DeleteTag,
            Self::RemoveWorktree { .. } => Item::RemoveWorktree,
            Self::PruneWorktrees(_) => Item::PruneWorktrees,
            Self::Submodule { remove: true, .. } => Item::RemoveSubmodule,
            Self::Submodule { remove: false, .. } => Item::DeinitSubmodule,
        }
    }

    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::DeleteTag { .. } => "TagDeleteTitle",
            Self::RemoveWorktree { .. } => "WorktreeRemoveTitle",
            Self::PruneWorktrees(_) => "WorktreePruneTitle",
            Self::Submodule { remove: true, .. } => "SubmoduleRemoveTitle",
            Self::Submodule { remove: false, .. } => "SubmoduleDeinitTitle",
        }
    }

    /// The Activity label of the submitted action.
    pub(crate) fn activity_label(&self) -> &'static str {
        match self {
            Self::DeleteTag { .. } => "TagDeleteActivity",
            Self::RemoveWorktree { .. } => "WorktreeRemoveActivity",
            Self::PruneWorktrees(_) => "WorktreePruneActivity",
            Self::Submodule { remove: true, .. } => "ActionTitleSubmoduleRemove",
            Self::Submodule { remove: false, .. } => "ActionTitleSubmoduleDeinit",
        }
    }

    /// The body and footer. Returns the confirmed submission and whether Cancel was chosen.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) -> (Option<Submission>, bool) {
        let (label, request) = workspace_style::dialog_body(ui, |ui| {
            let path = snapshot.worktree.to_string_lossy();
            ui.add(egui::Label::new(path.as_ref()).truncate());
            match self {
                Self::DeleteTag {
                    tag,
                    commit,
                    on_remote,
                    remote,
                } => {
                    let name = tag_name(tag).to_owned();
                    ui.add(egui::Label::new(strings::format(
                        "TagDeleteConfirmation",
                        &[&name, short(&tag.hash)],
                    )).wrap());
                    if let Some(commit) = commit {
                        crate::history_review::commit_card(ui, commit, snapshot);
                    }
                    if !snapshot.remotes.is_empty() {
                        ui.add_space(4.);
                        workspace_style::dialog_checkbox(ui, on_remote, text("TagDeleteAlsoRemote"));
                        if *on_remote {
                            ui.horizontal(|ui| {
                                let remote_label = ui.label(text("ActionRemote"));
                                egui::ComboBox::from_id_salt("tag-delete-remote").icon(crate::workspace_style::combo_caret)
                                    .width(200.)
                                    .selected_text(remote.as_str())
                                    .show_ui(ui, |ui| {
                                        for name in &snapshot.remotes {
                                            ui.selectable_value(remote, name.clone(), name);
                                        }
                                    })
                                    .response
                                    .labelled_by(remote_label.id);
                            });
                            ui.add(egui::Label::new(strings::format(
                                "TagDeleteRemoteTarget",
                                &[&name, remote],
                            )).wrap());
                        }
                    }
                    let remote = (*on_remote && snapshot.remotes.contains(remote)).then(|| remote.clone());
                    let request = match &remote {
                        Some(remote) => Submission::Network {
                            action: network::Action::DeleteTag {
                                remote: remote.clone(),
                                tag: name.clone(),
                                target: tag.hash.clone(),
                            },
                            target: strings::format("TagDeleteRemoteActivityTarget", &[&name, remote]),
                        },
                        None => Submission::Local(Action::DeleteTag {
                            name: name.clone(),
                            target: tag.hash.clone(),
                        }),
                    };
                    let label = match &remote {
                        Some(remote) => strings::format("TagDeleteEverywhere", &[remote]),
                        None => text("TagDeleteConfirm"),
                    };
                    (label, Some(request))
                }
                Self::RemoveWorktree {
                    worktree,
                    force,
                    open_tab,
                } => {
                    let path = worktree.path.to_string_lossy().into_owned();
                    ui.add(egui::Label::new(strings::format("WorktreeRemoveConfirmation", &[&path])).wrap());
                    ui.add(egui::Label::new(strings::format(
                        if worktree.branch.is_some() { "WorktreeRemoveBranch" } else { "WorktreeRemoveDetached" },
                        &[&checkout_text(worktree)],
                    )).wrap());
                    if let Some(reason) = &worktree.locked {
                        ui.add(egui::Label::new(strings::format("WorktreeRemoveLocked", &[reason])).wrap());
                    }
                    if *open_tab {
                        ui.label(text("WorktreeRemoveOpenTab"));
                    }
                    ui.add_space(4.);
                    workspace_style::dialog_checkbox(ui, force, text("WorktreeRemoveForce"));
                    // The consequence of forcing stays visible whether or not it is chosen.
                    ui.add(egui::Label::new(text(if *force {
                        "WorktreeRemoveForceWarning"
                    } else {
                        "WorktreeRemoveRefusal"
                    })).wrap());
                    (
                        text(if *force { "WorktreeRemoveForceConfirm" } else { "WorktreeRemoveConfirm" }),
                        Some(Submission::Local(Action::RemoveWorktree {
                            path: worktree.path.clone(),
                            force: *force,
                        })),
                    )
                }
                Self::PruneWorktrees(targets) => {
                    ui.add(egui::Label::new(text("WorktreePruneConfirmation")).wrap());
                    egui::ScrollArea::vertical()
                        .id_salt("prune-targets")
                        .max_height(140.)
                        .show(ui, |ui| {
                            for worktree in targets.iter() {
                                ui.label(worktree.path.to_string_lossy())
                                    .on_hover_text(row_hover(worktree));
                            }
                        });
                    (
                        text("WorktreePruneConfirm"),
                        (!targets.is_empty()).then(|| {
                            Submission::Local(Action::PruneWorktrees {
                                expected: targets.iter().map(|w| w.path.clone()).collect(),
                            })
                        }),
                    )
                }
                Self::Submodule { module, remove, details } => {
                    details.poll();
                    let wrap = |ui: &mut egui::Ui, line: String| {
                        ui.add(egui::Label::new(line).wrap());
                    };
                    let working = snapshot.worktree.join(&module.path);
                    let working = working.to_string_lossy().replace('/', "\\");
                    let (label, operation) = if *remove {
                        ("SubmoduleRemoveConfirm", submodules::Operation::Remove)
                    } else {
                        ("SubmoduleDeinitConfirm", submodules::Operation::Deinit)
                    };
                    wrap(ui, strings::format(
                        if *remove { "SubmoduleRemoveConfirmation" } else { "SubmoduleDeinitConfirmation" },
                        &[&module.path],
                    ));
                    let ready = match details {
                        Loaded::Waiting(_) => {
                            // Shown only if the read takes a while; the dialog keeps its top
                            // edge and grows downward when the details arrive.
                            workspace_style::dialog_pending_line(ui, text("SubmoduleReviewLoading"));
                            false
                        }
                        Loaded::Failed(error) => {
                            wrap(ui, error.clone());
                            false
                        }
                        Loaded::Ready(details) if *remove => {
                            // Every target the removal deletes, named in full.
                            let modules = details.modules.to_string_lossy().replace('/', "\\");
                            wrap(ui, strings::format("SubmoduleRemoveWorking", &[&working]));
                            wrap(ui, strings::format("SubmoduleRemoveEntry", &[&details.name]));
                            wrap(ui, strings::format(
                                if details.modules_present { "SubmoduleRemoveModules" } else { "SubmoduleRemoveModulesMissing" },
                                &[&modules],
                            ));
                            if details.change_count > 0 {
                                ui.add_space(4.);
                                wrap(ui, strings::plural("SubmoduleRemoveChanges", details.change_count as u64, &[&details.change_count.to_string()]));
                                path_list(ui, "submodule-changes", &details.changes, details.change_count);
                            }
                            ui.add_space(4.);
                            wrap(ui, text("SubmoduleRemoveStaged"));
                            true
                        }
                        Loaded::Ready(details) => {
                            if !details.initialized {
                                wrap(ui, text("SubmoduleNotInitialized"));
                                false
                            } else if details.change_count > 0 {
                                // Git refuses these; say so before anything runs.
                                wrap(ui, text("SubmoduleDeinitDirtyReview"));
                                path_list(ui, "submodule-changes", &details.changes, details.change_count);
                                false
                            } else {
                                wrap(ui, strings::plural("SubmoduleDeinitFiles", details.file_count as u64, &[&working, &details.file_count.to_string()]));
                                path_list(ui, "submodule-files", &details.files, details.file_count);
                                ui.add_space(4.);
                                wrap(ui, strings::format(
                                    "SubmoduleDeinitKeeps",
                                    &[&details.modules.to_string_lossy().replace('/', "\\")],
                                ));
                                true
                            }
                        }
                    };
                    (
                        text(label),
                        ready.then(|| {
                            Submission::Submodule(submodules::Action {
                                target: module.clone(),
                                operation,
                            })
                        }),
                    )
                }
            }
        });
        // Deleting a tag, forcing a worktree's removal and removing a submodule lose data.
        let destructive = matches!(
            self,
            Self::DeleteTag { .. } | Self::RemoveWorktree { force: true, .. } | Self::Submodule { remove: true, .. }
        );
        workspace_style::dialog_footer(ui, |ui| {
            let confirm = if destructive {
                workspace_style::danger_button(ui, request.is_some(), label)
            } else {
                ui.add_enabled(request.is_some(), egui::Button::new(label))
            };
            let cancel = ui.button(text("ActionCancel"));
            // A review still reading starts on Cancel and moves to its action when ready.
            workspace_style::dialog_confirm_focus(ui, (), &confirm, &cancel);
            (request.filter(|_| confirm.clicked()), cancel.clicked())
        })
    }
}

impl Workspace {
    /// Runs a sidebar tag or worktree request: a push starts at once, a deletion or
    /// removal opens its review, and a worktree opens as a tab.
    pub(super) fn management_request(&mut self, request: Request, ctx: &egui::Context) {
        match request {
            Request::PushTag { snapshot, tag, remote } => {
                if let Some(git) = self.git.clone() {
                    let target = strings::format("TagPushTarget", &[&tag, &remote]);
                    self.operations.submit_tag(
                        "TagPushActivity",
                        network::Action::PushTag { remote, tag },
                        target,
                        &snapshot,
                        git,
                        &self.scheduler,
                        ctx,
                    );
                }
            }
            Request::DeleteTag { snapshot, tag } => {
                let commit = self.tabs.get(self.selected).and_then(|tab| tab.rows.as_ref()).and_then(|rows| rows.commit(&tag.hash));
                let review = Review::delete_tag(&snapshot, tag, commit);
                self.open_review(snapshot, review);
            }
            Request::OpenWorktree(path) => {
                self.open(path, ctx);
            }
            Request::RemoveWorktree { snapshot, worktree } => {
                let open_tab = self
                    .tabs
                    .iter()
                    .chain(self.retained_tabs.iter())
                    .any(|tab| tab.matches_path(&worktree.path));
                self.open_review(
                    snapshot,
                    Review::RemoveWorktree {
                        worktree,
                        force: false,
                        open_tab,
                    },
                );
            }
            Request::PruneWorktrees { snapshot, targets } => {
                self.open_review(snapshot, Review::PruneWorktrees(targets));
            }
            Request::NewWorktree => self.invoke_repository_item(Item::Worktree, ctx),
            Request::AddSubmodule(snapshot) => {
                if self.repository_dialog.is_none() && !self.repository_form_open() {
                    self.repository_dialog = Some(repository_menu::Dialog::add_submodule(snapshot));
                }
            }
            Request::ReviewSubmodule { snapshot, module, remove } => {
                if self.repository_dialog.is_some() || self.repository_form_open() {
                    return;
                }
                let details = match self.git.clone() {
                    None => Loaded::Failed(text("GitErrorMissingGit")),
                    Some(git) => {
                        let (sender, receiver) = mpsc::channel();
                        let lease = self.read_workers.start_required();
                        let (ctx, snapshot, module) = (ctx.clone(), snapshot.clone(), module.clone());
                        thread::spawn(move || {
                            let _lease = lease;
                            let result = git
                                .submodule_details(&snapshot, &module, &Cancellation::default())
                                .map_err(|e| text(&e.code()));
                            let _ = sender.send(result);
                            ctx.request_repaint();
                        });
                        Loaded::Waiting(receiver)
                    }
                };
                self.open_review(snapshot, Review::Submodule { module, remove, details });
            }
        }
    }

    fn open_review(&mut self, snapshot: Snapshot, review: Review) {
        if self.repository_dialog.is_none() && !self.repository_form_open() {
            self.repository_dialog = Some(repository_menu::Dialog::review(snapshot, review));
        }
    }

    /// The prunable entries of the selected tab's cached worktree list.
    pub(super) fn prunable_worktrees(&self) -> Option<Vec<Worktree>> {
        let tab = self.tabs.get(self.selected)?;
        Some(
            tab.sidebar
                .value
                .as_ref()?
                .worktrees
                .iter()
                .filter(|worktree| worktree.prunable.is_some())
                .cloned()
                .collect(),
        )
    }

    /// Closes the tabs of a worktree Git removed, and forgets closed ones, so no
    /// view keeps reading a folder that is gone.
    pub(super) fn forget_worktree(&mut self, path: &Path, ctx: &egui::Context) {
        let open: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.matches_path(path))
            .map(|tab| tab.id)
            .collect();
        for id in open {
            self.close_tab(id, ctx);
        }
        self.retained_tabs.retain(|tab| !tab.matches_path(path));
    }
}

#[cfg(test)]
#[path = "management_tests.rs"]
mod tests;
