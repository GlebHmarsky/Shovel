use crate::{
    operations,
    strings::{self, text},
};
use eframe::egui;
use shovel_core::{
    branches::{Action, Changes, Checkout, Manage},
    git::{Commit, Git, Reference, Snapshot},
    history_actions,
    process::Cancellation,
    recovery,
    scheduler::Scheduler,
    working,
};
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    thread,
};

pub fn recovery_title(action: recovery::Action) -> &'static str {
    match action {
        recovery::Action::Continue => "ActionTitleContinue",
        recovery::Action::Skip => "ActionTitleSkip",
        recovery::Action::Abort => "ActionTitleAbort",
    }
}
pub fn recovery_name(kind: recovery::Kind) -> String {
    text(match kind {
        recovery::Kind::Merge => "OperationMerge",
        recovery::Kind::Rebase => "OperationRebase",
        recovery::Kind::CherryPick => "OperationCherryPick",
        recovery::Kind::Revert => "OperationRevert",
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Management {
    SetUpstream,
    UnsetUpstream,
}
impl Management {
    fn title(self) -> &'static str {
        match self {
            Self::SetUpstream => "BranchManageTitleSetUpstream",
            Self::UnsetUpstream => "BranchManageTitleUnsetUpstream",
        }
    }
    fn explanation(self) -> &'static str {
        match self {
            Self::SetUpstream => "BranchManageExplainSetUpstream",
            Self::UnsetUpstream => "BranchManageExplainUnsetUpstream",
        }
    }
    fn submit(self) -> &'static str {
        match self {
            Self::SetUpstream => "BranchManageSubmitSetUpstream",
            Self::UnsetUpstream => "BranchManageSubmitUnsetUpstream",
        }
    }
}
struct Review {
    target: Checkout,
    commit: Option<Box<Commit>>,
    changes: Changes,
    context: Option<Arc<working::Context>>,
    receiver: Option<Receiver<Result<working::Context, &'static str>>>,
    cancel: Cancellation,
    started: bool,
    can_retry: bool,
    status: String,
}
impl Review {
    fn new(target: Checkout) -> Self {
        Self {
            target,
            commit: None,
            changes: Changes::Keep,
            context: None,
            receiver: None,
            cancel: Cancellation::default(),
            started: false,
            can_retry: false,
            status: text("CheckoutReading"),
        }
    }
    fn title(&self) -> &'static str {
        if matches!(self.target, Checkout::Detached(_)) {
            "HistoryMenuCheckoutCommit"
        } else {
            "ActionTitleSwitchBranch"
        }
    }
    /// The user chose to discard the tracked changes this checkout would overwrite.
    fn discards(&self) -> bool {
        self.changes == Changes::DiscardTracked && self.context.as_ref().is_some_and(|c| !c.entries.is_empty())
    }
    fn target_text(&self) -> String {
        match &self.target {
            Checkout::Branch(reference) => format!(
                "{} · {}",
                reference
                    .name
                    .strip_prefix("refs/heads/")
                    .unwrap_or(&reference.name),
                reference.hash
            ),
            Checkout::New { name, start, .. } => format!("{name} · {} · {}", start.name, start.hash),
            Checkout::Detached(hash) => hash.clone(),
        }
    }
    fn start(
        &mut self,
        git: Arc<Git>,
        snapshot: &Snapshot,
        ctx: &egui::Context,
        workers: &crate::read_workers::Workers,
    ) {
        if workers.stopping() {
            return;
        }
        self.started = true;
        self.cancel = Cancellation::default();
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        let expected = snapshot.clone();
        let cancel = self.cancel.clone();
        let worker_ctx = ctx.clone();
        let lease = workers.start(cancel.clone());
        let worker = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let read = || {
                #[cfg(test)]
                crate::history_cache::tests::wait_for_read(&expected.worktree);
                let context = git
                    .working_copy(&expected.worktree, &cancel)
                    .map_err(|_| "CheckoutReadFailed")?;
                if context.repository.identity != expected.identity
                    || context.repository.branch != expected.branch
                    || context.repository.head != expected.head
                {
                    return Err("CheckoutChanged");
                }
                Ok(context)
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
                .unwrap_or(Err("CheckoutReadFailed"));
            let _ = sender.send(result);
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            ctx.request_repaint();
        }
    }
    fn poll(&mut self) {
        let Some(receiver) = &self.receiver else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("CheckoutReadFailed"),
        };
        self.receiver = None;
        match result {
            Ok(context) => {
                self.status = text(if context.entries.is_empty() {
                    "CheckoutClean"
                } else {
                    "CheckoutDirtyHelp"
                });
                self.context = Some(Arc::new(context));
            }
            Err(error) => {
                self.status = text(error);
                self.can_retry = error == "CheckoutReadFailed";
            }
        }
    }
}
impl Drop for Review {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
/// The control a branch form starts on: a form's first field, or a review's action
/// (`dialog_confirm_focus`), so Enter continues and Escape cancels.
enum InitialFocus {
    Control(egui::Response),
    Primary,
}

enum Form {
    HistoryReview(crate::history_review::Review),
    StashDrop {
        target: shovel_core::stashes::Target,
        message: String,
    },
    StashesDrop(Vec<shovel_core::stashes::Target>),
    Recovery(recovery::Action),
    Integrate {
        action: history_actions::Action,
        commit: Box<Commit>,
        title: &'static str,
    },
    Rename {
        branch: Reference,
        name: String,
    },
    New {
        name: String,
        start: String,
        checkout: bool,
    },
    Manage {
        action: Management,
        branch: String,
        upstream: String,
    },
    // A fixed, immutable branch/tip confirmation, not an immediately executing menu.
    ConfirmDelete {
        branch: Reference,
    },
    Checkout(Review),
}
enum Submission {
    Branch(Action),
    History(history_actions::Action),
    Recovery(recovery::Action),
    Stash(shovel_core::stashes::Action),
    ReviewCheckout(Checkout),
}

struct Dialog {
    snapshot: Snapshot,
    form: Form,
    id: egui::Id,
    queue_hold: Option<operations::DialogLease>,
}
#[derive(Default)]
pub struct Dialogs {
    pub(super) read_workers: crate::read_workers::Workers,
    active: Option<Dialog>,
}
impl Dialogs {
    pub fn confirm_undo_last(&mut self, snapshot: &Snapshot) {
        self.set(
            snapshot,
            Form::HistoryReview(crate::history_review::Review::UndoLast(
                crate::history_review::UndoLast::default(),
            )),
        );
    }
    pub fn confirm_cherry_pick(
        &mut self,
        snapshot: &Snapshot,
        commit: shovel_core::git::Commit,
        mainline: usize,
    ) {
        self.set(
            snapshot,
            Form::HistoryReview(crate::history_review::Review::CherryPick(Box::new(
                crate::history_review::CherryPick::new(commit, mainline),
            ))),
        );
    }
    pub fn confirm_integration(
        &mut self,
        snapshot: &Snapshot,
        action: history_actions::Action,
        commit: Commit,
        title: &'static str,
    ) {
        self.set(
            snapshot,
            Form::Integrate {
                action,
                commit: Box::new(commit),
                title,
            },
        );
    }
    pub fn rename(&mut self, snapshot: &Snapshot, branch: &Reference) {
        self.set(
            snapshot,
            Form::Rename {
                branch: branch.clone(),
                name: branch.name.trim_start_matches("refs/heads/").to_owned(),
            },
        );
    }
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }
    pub fn create(&mut self, snapshot: &Snapshot) {
        let start = snapshot
            .references
            .iter()
            .find(|r| r.name == "HEAD")
            .or(snapshot.references.first())
            .map(|r| r.name.clone())
            .unwrap_or_default();
        self.set(
            snapshot,
            Form::New {
                name: String::new(),
                start,
                checkout: true,
            },
        );
    }
    pub fn create_queued(&mut self, snapshot: &Snapshot, lease: operations::DialogLease) {
        self.create(snapshot);
        self.active.as_mut().unwrap().queue_hold = Some(lease);
    }
    pub fn checkout(&mut self, snapshot: &Snapshot, target: Checkout) {
        self.set(snapshot, Form::Checkout(Review::new(target)));
    }
    pub fn checkout_commit(&mut self, snapshot: &Snapshot, commit: Commit) {
        let mut review = Review::new(Checkout::Detached(commit.hash.clone()));
        review.commit = Some(Box::new(commit));
        self.set(snapshot, Form::Checkout(review));
    }
    pub fn confirm_stash_drop(
        &mut self,
        snapshot: &Snapshot,
        target: shovel_core::stashes::Target,
        message: &str,
    ) {
        self.set(
            snapshot,
            Form::StashDrop {
                target,
                message: message.into(),
            },
        );
    }
    pub fn confirm_recovery(&mut self, snapshot: &Snapshot, action: recovery::Action) {
        self.set(snapshot, Form::Recovery(action));
    }
    pub fn confirm_stashes_drop(
        &mut self,
        snapshot: &Snapshot,
        targets: Vec<shovel_core::stashes::Target>,
    ) {
        self.set(snapshot, Form::StashesDrop(targets));
    }
    pub fn reset(&mut self, snapshot: &Snapshot, target: shovel_core::git::Commit) {
        self.set(
            snapshot,
            Form::HistoryReview(crate::history_review::Review::Reset(Box::new(
                crate::history_review::ResetReview::new(target),
            ))),
        );
    }
    pub fn confirm_delete(&mut self, snapshot: &Snapshot, branch: &Reference) {
        self.set(
            snapshot,
            Form::ConfirmDelete {
                branch: branch.clone(),
            },
        );
    }
    pub fn manage(
        &mut self,
        snapshot: &Snapshot,
        action: Management,
        selected: Option<&Reference>,
    ) {
        let current = format!(
            "refs/heads/{}",
            snapshot.branch.as_deref().unwrap_or_default()
        );
        let branches = snapshot
            .references
            .iter()
            .filter(|r| r.name.starts_with("refs/heads/"))
            .collect::<Vec<_>>();
        let branch = selected
            .or_else(|| branches.iter().copied().find(|r| r.name == current))
            .or(branches.first().copied());
        let upstream = snapshot
            .references
            .iter()
            .filter(|r| r.name.starts_with("refs/remotes/") && !r.name.ends_with("/HEAD"))
            .find(|r| Some(&r.name) == branch.and_then(|b| b.upstream.as_ref()))
            .or_else(|| {
                snapshot
                    .references
                    .iter()
                    .find(|r| r.name.starts_with("refs/remotes/") && !r.name.ends_with("/HEAD"))
            });
        self.set(
            snapshot,
            Form::Manage {
                action,
                branch: branch.map(|r| r.name.clone()).unwrap_or_default(),
                upstream: upstream.map(|r| r.name.clone()).unwrap_or_default(),
            },
        );
    }
    fn set(&mut self, snapshot: &Snapshot, form: Form) {
        self.active = Some(Dialog {
            snapshot: snapshot.clone(),
            form,
            id: egui::Id::unique(("branch-options", uuid::Uuid::new_v4())),
            queue_hold: None,
        });
    }
    pub fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: Option<&Snapshot>,
        can_request: bool,
    ) -> bool {
        let mut deferred = false;
        ui.add_enabled_ui(
            can_request && snapshot.is_none_or(|s| s.operations.is_empty()),
            |ui| {
                // It always creates a branch: the plus on its icon and its tooltip say so.
                let button = crate::workspace_style::action(ui, "BranchToolbar", can_request);
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_description(text("BranchToolbarTip")));
                if button.on_hover_text(text("BranchToolbarTip")).clicked() {
                    if let Some(snapshot) = snapshot {
                        self.create(snapshot);
                    } else {
                        deferred = true;
                    }
                }
                // New branch first, then a branch to switch to, the upstream, and deleting
                // a branch last in red: the shared menu items, so it reads like the others.
                crate::workspace_style::options_menu(ui, text("BranchMenu"), |ui| {
                    use crate::context_menu::{icon_danger_item, icon_item, icon_submenu, separator};
                    use crate::workspace_style::{Icon, MenuIcon};
                    let branch = Some(MenuIcon::Icon(Icon::Branch));
                    if icon_item(ui, MenuIcon::item("BranchNewMenu"), text("BranchNewMenu"), None, true).clicked() {
                        if let Some(snapshot) = snapshot {
                            self.create(snapshot);
                        } else {
                            deferred = true;
                        }
                    }
                    let Some(snapshot) = snapshot else {
                        return;
                    };
                    let branches = || {
                        snapshot.references.iter().filter(|r| r.name.starts_with("refs/heads/"))
                    };
                    separator(ui);
                    for reference in branches() {
                        let name = reference.name.trim_start_matches("refs/heads/");
                        if icon_item(ui, branch, name, None, true).clicked() {
                            self.checkout(snapshot, Checkout::Branch(reference.clone()));
                        }
                    }
                    separator(ui);
                    for action in [Management::SetUpstream, Management::UnsetUpstream] {
                        if icon_item(ui, MenuIcon::item(action.title()), text(action.title()), None, true).clicked() {
                            self.manage(snapshot, action, None);
                        }
                    }
                    separator(ui);
                    let delete = "BranchManageTitleDeleteBranch";
                    icon_submenu(ui, MenuIcon::item(delete), text(delete), true, |ui| {
                        for reference in branches() {
                            let name = reference.name.trim_start_matches("refs/heads/");
                            if icon_danger_item(ui, branch, name, None, true).clicked() {
                                self.confirm_delete(snapshot, reference);
                            }
                        }
                    });
                })
                .on_disabled_hover_text(text("ActionInspectionNeeded"));
            },
        )
        .response
        .on_disabled_hover_text(text(
            if snapshot.is_some_and(|s| !s.operations.is_empty()) {
                "ActionSequence"
            } else {
                "ActionInspectionNeeded"
            },
        ));
        deferred
    }
    pub fn ref_menu(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, reference: &Reference) {
        use crate::context_menu::{icon_danger_item, icon_item, separator};
        use crate::workspace_style::MenuIcon;
        if reference.name.starts_with("refs/heads/") {
            if icon_item(ui, MenuIcon::item("ActionTitleSwitchBranch"), text("ActionTitleSwitchBranch"), None, true).clicked() {
                self.checkout(snapshot, Checkout::Branch(reference.clone()));
            }
            for action in [Management::SetUpstream, Management::UnsetUpstream] {
                if icon_item(ui, MenuIcon::item(action.title()), text(action.title()), None, true).clicked() {
                    self.manage(snapshot, action, Some(reference));
                }
            }
            separator(ui);
            let delete = "BranchManageTitleDeleteBranch";
            if icon_danger_item(ui, MenuIcon::item(delete), text(delete), None, true).clicked() {
                self.confirm_delete(snapshot, reference);
            }
        }
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        git: Option<&Arc<Git>>,
        operations: &mut operations::Controller,
        scheduler: &Scheduler,
        enabled: bool,
    ) {
        let Some(dialog) = &mut self.active else {
            return;
        };
        let Some(git) = git else {
            return;
        };
        if let Form::HistoryReview(review) = &mut dialog.form {
            use crate::history_review::Decision;
            match review.show(ctx, git, &dialog.snapshot, &self.read_workers, enabled) {
                Decision::Visible => {}
                Decision::Close => self.active = None,
                Decision::Submit(action) => {
                    operations.submit_history(
                        review.label(),
                        action,
                        &dialog.snapshot,
                        git.clone(),
                        scheduler,
                        ctx,
                    );
                    self.active = None;
                }
            }
            return;
        }
        // A checkout review reads first and opens once it knows the local changes (or
        // after a short wait), so its checking line is not replaced at once.
        let mut ready = true;
        if let Form::Checkout(review) = &mut dialog.form {
            if !review.started {
                review.start(git.clone(), &dialog.snapshot, ctx, &self.read_workers);
            }
            review.poll();
            ready = review.started && review.receiver.is_none();
        }
        if !crate::workspace_style::review_dialog_ready(ctx, dialog.id, ready) {
            return;
        }
        let title = match &dialog.form {
            Form::HistoryReview(_) => unreachable!(),
            Form::Integrate { title, .. } => title,
            Form::Rename { .. } => "HistoryRenameBranch",
            Form::StashDrop { .. } | Form::StashesDrop(_) => "ActionTitleStashDrop",
            Form::Recovery(action) => recovery_title(*action),
            Form::New { .. } => "ActionTitleNewBranch",
            Form::Manage { action, .. } => action.title(),
            Form::ConfirmDelete { .. } => "BranchManageTitleDeleteBranch",
            Form::Checkout(review) => review.title(),
        };
        let snapshot = &dialog.snapshot;
        let form_kind = std::mem::discriminant(&dialog.form);
        let ((request, canceled), dismissed) = crate::workspace_style::show_dialog(
            ctx,
            dialog.id,
            &text(title),
            490.,
            enabled,
            true,
            |ui| {
                // Enter in a form's only name field runs its action.
                let mut entered = false;
                let (label, request, initial) = crate::workspace_style::dialog_body(ui, |ui| {
                    ui.add(egui::Label::new(snapshot.worktree.to_string_lossy()).truncate());
                    match &mut dialog.form {
                        Form::HistoryReview(_) => unreachable!(),
                        Form::Integrate {
                            action,
                            commit,
                            title,
                        } => {
                            let branch = snapshot.branch.as_deref().unwrap_or_default();
                            let prompt = match action {
                                history_actions::Action::Merge {
                                    fast_forward: true, ..
                                } => "HistoryConfirmFastForward",
                                history_actions::Action::Merge { .. } => "HistoryConfirmMerge",
                                _ => "HistoryConfirmRebase",
                            };
                            let target = action.target();
                            ui.label(strings::format(
                                prompt,
                                &[branch, target.get(..8).unwrap_or(target)],
                            ));
                            crate::history_review::commit_card(ui, commit, snapshot);
                            (
                                text(title),
                                Some(Submission::History(action.clone())),
                                InitialFocus::Primary,
                            )
                        }
                        Form::Rename { branch, name } => {
                            ui.label(branch.name.trim_start_matches("refs/heads/"));
                            let label = ui.label(text("RepositoryBranchName"));
                            let field = crate::workspace_style::text_field(ui, egui::TextEdit::singleline(name).desired_width(f32::INFINITY))
                                .labelled_by(label.id);
                            entered = crate::workspace_style::field_entered(ui, &field);
                            let valid = !name.trim().is_empty()
                                && name.trim() != branch.name.trim_start_matches("refs/heads/");
                            (
                                text("HistoryRename"),
                                valid.then(|| {
                                    Submission::Branch(Action::Manage {
                                        branch: branch.clone(),
                                        action: Manage::Rename(name.trim().to_owned()),
                                    })
                                }),
                                InitialFocus::Control(field),
                            )
                        }
                        Form::StashDrop { target, message } => {
                            let hash = target.hash.get(..8).unwrap_or(&target.hash);
                            ui.strong(message.lines().next().unwrap_or_default());
                            ui.monospace(format!("{} · {hash}", target.selector));
                            ui.label(text("StashDropEffect"));
                            (
                                text("RustConfirmStashDrop"),
                                Some(Submission::Stash(shovel_core::stashes::Action::Drop(
                                    target.clone(),
                                ))),
                                InitialFocus::Primary,
                            )
                        }
                        Form::StashesDrop(targets) => {
                            let (number, count) = (targets.len() as u64, targets.len().to_string());
                            ui.label(strings::plural("StashConfirmDropMany", number, &[&count]));
                            egui::ScrollArea::vertical()
                                .max_height(115.)
                                .show(ui, |ui| {
                                    for target in targets.iter() {
                                        ui.label(format!(
                                            "{} · {}",
                                            target.selector,
                                            &target.hash[..target.hash.len().min(12)]
                                        ));
                                    }
                                });
                            (
                                strings::plural("StashDropMany", number, &[&count]),
                                Some(Submission::Stash(shovel_core::stashes::Action::DropMany(
                                    targets.clone(),
                                ))),
                                InitialFocus::Primary,
                            )
                        }
                        Form::Recovery(action) => {
                            if let Some(state) = &snapshot.recovery {
                                let key = if *action == recovery::Action::Skip && state.editing {
                                    "RecoveryConfirmSkipEdit"
                                } else if *action == recovery::Action::Skip {
                                    "RecoveryConfirmSkip"
                                } else {
                                    "RecoveryConfirmAbort"
                                };
                                let unknown = text("RustRecoveryTargetUnknown");
                                ui.label(strings::format(
                                    key,
                                    &[
                                        &snapshot.worktree.to_string_lossy(),
                                        &recovery_name(state.kind),
                                        snapshot.branch.as_deref().unwrap_or(&state.branch),
                                        if state.target.is_empty() {
                                            &unknown
                                        } else {
                                            &state.target
                                        },
                                        &state.current,
                                    ],
                                ));
                                let submit = if *action == recovery::Action::Skip {
                                    "RustConfirmSkip"
                                } else {
                                    "RustConfirmAbort"
                                };
                                (
                                    text(submit),
                                    (*action != recovery::Action::Skip || state.can_skip())
                                        .then_some(Submission::Recovery(*action)),
                                    InitialFocus::Primary,
                                )
                            } else {
                                ui.label(text("RecoveryUnavailable"));
                                (text(title), None, InitialFocus::Primary)
                            }
                        }
                        Form::New {
                            name,
                            start,
                            checkout,
                        } => {
                            ui.label(text("RustNewBranchHelp"));
                            let name_label = ui.label(text("ActionBranchNameLabel"));
                            let field = crate::workspace_style::text_field(
                                ui,
                                egui::TextEdit::singleline(name)
                                        .char_limit(1024)
                                        .desired_width(f32::INFINITY),
                                )
                                .labelled_by(name_label.id);
                            entered = crate::workspace_style::field_entered(ui, &field);
                            let start_label = ui.label(text("ActionStart"));
                            egui::ComboBox::from_id_salt("branch-start").icon(crate::workspace_style::combo_caret)
                                .selected_text(start.as_str())
                                .width(ui.available_width().min(620.))
                                .show_ui(ui, |ui| {
                                    for reference in &snapshot.references {
                                        ui.selectable_value(
                                            start,
                                            reference.name.clone(),
                                            format!("{} · {}", reference.name, reference.hash),
                                        );
                                    }
                                })
                                .response
                                .labelled_by(start_label.id);
                            crate::workspace_style::dialog_checkbox(ui, checkout, text("ActionCheckout"));
                            let reference = snapshot.references.iter().find(|r| &r.name == start);
                            let valid = !name.trim().is_empty() && reference.is_some();
                            if !valid {
                                ui.weak(text(if reference.is_none() {
                                    "ActionNoStart"
                                } else {
                                    "ActionEnterBranchName"
                                }));
                            }
                            let request = reference.filter(|_| valid).map(|start| {
                                if *checkout {
                                    Submission::ReviewCheckout(Checkout::New {
                                        name: name.clone(),
                                        start: start.clone(),
                                        track: false,
                                    })
                                } else {
                                    Submission::Branch(Action::Create {
                                        name: name.clone(),
                                        start: start.clone(),
                                    })
                                }
                            });
                            (text("ActionTitleNewBranch"), request, InitialFocus::Control(field))
                        }
                        Form::Manage {
                            action,
                            branch,
                            upstream,
                        } => {
                            ui.label(text(action.explanation()));
                            ui.add_space(10.);
                            let branch_label = ui.label(text("BranchManageLocalBranch"));
                            let picker = egui::ComboBox::from_id_salt("branch").icon(crate::workspace_style::combo_caret)
                                .selected_text(branch.trim_start_matches("refs/heads/"))
                                .width(ui.available_width().min(620.))
                                .show_ui(ui, |ui| {
                                    for reference in snapshot
                                        .references
                                        .iter()
                                        .filter(|r| r.name.starts_with("refs/heads/"))
                                    {
                                        ui.selectable_value(
                                            branch,
                                            reference.name.clone(),
                                            reference.name.trim_start_matches("refs/heads/"),
                                        );
                                    }
                                })
                                .response
                                .labelled_by(branch_label.id);
                            let selected = snapshot.references.iter().find(|r| &r.name == branch);
                            if let Some(selected) = selected {
                                ui.label(strings::format(
                                    "BranchManageTarget",
                                    &[
                                        &selected.name,
                                        &selected.hash,
                                        selected
                                            .upstream
                                            .as_deref()
                                            .unwrap_or(&text("BranchManageNoUpstream")),
                                    ],
                                ));
                            }
                            if *action == Management::SetUpstream {
                                let upstream_label = ui.label(text("BranchManageRemoteBranch"));
                                egui::ComboBox::from_id_salt("upstream").icon(crate::workspace_style::combo_caret)
                                    .selected_text(upstream.trim_start_matches("refs/remotes/"))
                                    .width(ui.available_width().min(620.))
                                    .show_ui(ui, |ui| {
                                        for reference in snapshot.references.iter().filter(|r| {
                                            r.name.starts_with("refs/remotes/")
                                                && !r.name.ends_with("/HEAD")
                                        }) {
                                            ui.selectable_value(
                                                upstream,
                                                reference.name.clone(),
                                                reference.name.trim_start_matches("refs/remotes/"),
                                            );
                                        }
                                    })
                                    .response
                                    .labelled_by(upstream_label.id);
                            }
                            let remote = snapshot.references.iter().find(|r| &r.name == upstream);
                            let problem = if selected.is_none() {
                                Some("BranchManageChooseBranch")
                            } else if *action == Management::SetUpstream && remote.is_none() {
                                Some("BranchManageNoRemoteRef")
                            } else {
                                None
                            };
                            if let Some(problem) = problem {
                                ui.label(text(problem));
                            }
                            let request = problem.is_none().then(|| {
                                Submission::Branch(Action::Manage {
                                    branch: selected.unwrap().clone(),
                                    action: match action {
                                        Management::UnsetUpstream => Manage::UnsetUpstream,
                                        Management::SetUpstream => {
                                            Manage::SetUpstream(remote.unwrap().clone())
                                        }
                                    },
                                })
                            });
                            (text(action.submit()), request, InitialFocus::Control(picker))
                        }
                        Form::ConfirmDelete { branch } => {
                            // Confirmation displays the actual immutable repository,
                            // full branch name and exact reviewed tip before enabling deletion.
                            ui.label(strings::format(
                                "RustDeleteBranchConfirmation",
                                &[
                                    &snapshot.worktree.to_string_lossy(),
                                    &branch.name,
                                    &branch.hash,
                                ],
                            ));
                            let current = branch.name
                                == format!(
                                    "refs/heads/{}",
                                    snapshot.branch.as_deref().unwrap_or_default()
                                );
                            if current {
                                ui.label(text("BranchManageCurrent"));
                            }
                            (
                                text("RustConfirmDeleteBranch"),
                                (!current).then(|| {
                                    Submission::Branch(Action::Manage {
                                        branch: branch.clone(),
                                        action: Manage::Delete,
                                    })
                                }),
                                InitialFocus::Primary,
                            )
                        }
                        Form::Checkout(review) => {
                            ui.label(text(if matches!(review.target, Checkout::Detached(_)) {
                                "CheckoutDetachedHelp"
                            } else {
                                "CheckoutBranchHelp"
                            }));
                            if let Some(commit) = &review.commit {
                                crate::history_review::commit_card(ui, commit, snapshot);
                            } else {
                                ui.strong(review.target_text());
                            }
                            if review
                                .context
                                .as_ref()
                                .is_some_and(|c| !c.entries.is_empty())
                            {
                                ui.label(text("CheckoutLocalChanges"));
                                for (changes, label) in [
                                    (Changes::Keep, "CheckoutKeep"),
                                    (Changes::StashAndReapply, "CheckoutStash"),
                                    (Changes::DiscardTracked, "CheckoutDiscard"),
                                ] {
                                    ui.radio_value(&mut review.changes, changes, text(label));
                                }
                            }
                            let discard = review.discards();
                            if discard {
                                // The final button is an explicit destructive confirmation
                                // naming repository, checkout target and every reviewed tracked path.
                                ui.label(strings::format(
                                    "RustDiscardCheckoutConfirmation",
                                    &[&snapshot.worktree.to_string_lossy(), &review.target_text()],
                                ));
                                let files = review
                                    .context
                                    .as_ref()
                                    .unwrap()
                                    .entries
                                    .iter()
                                    .filter(|e| {
                                        e.group != working::Group::Untracked
                                            && e.group != working::Group::Ignored
                                    })
                                    .flat_map(|e| std::iter::once(&e.path).chain(e.original.iter()))
                                    .collect::<BTreeSet<_>>()
                                    .into_iter()
                                    .collect::<Vec<_>>();
                                egui::ScrollArea::vertical()
                                    .id_salt("discard-targets")
                                    .max_height(100.)
                                    .show_rows(ui, 20., files.len(), |ui, range| {
                                        for index in range {
                                            ui.label(files[index]);
                                        }
                                    });
                            }
                            ui.add_space(12.);
                            if review.receiver.is_some() || !review.started {
                                crate::workspace_style::dialog_pending_line(ui, &review.status);
                            } else {
                                ui.colored_label(
                                    if review.context.is_none() {
                                        ui.visuals().error_fg_color
                                    } else {
                                        ui.visuals().text_color()
                                    },
                                    &review.status,
                                );
                            }
                            if review.can_retry && ui.button(text("CheckoutRetry")).clicked() {
                                review.can_retry = false;
                                review.started = false;
                                review.status = text("CheckoutReading");
                            }
                            let confirmation = if discard {
                                "RustConfirmDiscardCheckout"
                            } else {
                                title
                            };
                            let request = review.context.as_ref().map(|context| {
                                Submission::Branch(Action::Checkout {
                                    target: review.target.clone(),
                                    changes: if context.entries.is_empty() {
                                        Changes::Keep
                                    } else {
                                        review.changes
                                    },
                                    review: context.clone(),
                                    stash_message: text("CheckoutStashMessage"),
                                })
                            });
                            (text(confirmation), request, InitialFocus::Primary)
                        }
                    }
                });
                // Deleting a branch, dropping stashes and discarding changes lose data.
                let destructive = match &dialog.form {
                    Form::ConfirmDelete { .. } | Form::StashDrop { .. } | Form::StashesDrop(_) => true,
                    Form::Checkout(review) => review.discards(),
                    _ => false,
                };
                crate::workspace_style::dialog_footer(ui, |ui| {
                    let confirm = if destructive {
                        crate::workspace_style::danger_button(ui, request.is_some(), label)
                    } else {
                        ui.add_enabled(request.is_some(), egui::Button::new(label))
                    };
                    let cancel = ui.button(text("ActionCancel"));
                    // Focus is given once per form. A review that cannot run yet starts on
                    // Cancel and moves to its action once the action is enabled.
                    match initial {
                        InitialFocus::Control(control) => {
                            crate::workspace_style::dialog_initial_focus(ui, form_kind, &[&control, &cancel]);
                        }
                        InitialFocus::Primary => {
                            crate::workspace_style::dialog_confirm_focus(ui, form_kind, &confirm, &cancel);
                        }
                    }
                    (request.filter(|_| confirm.clicked() || entered), cancel.clicked())
                })

            },
        );
        if canceled || dismissed {
            self.active = None;
            return;
        }
        match request {
            Some(Submission::Stash(action)) => {
                operations.submit_stash(title, action, snapshot, git.clone(), scheduler, ctx);
            }
            Some(Submission::Recovery(action)) => {
                operations.submit_recovery(title, action, snapshot, git.clone(), scheduler, ctx);
            }
            Some(Submission::History(action)) => {
                operations.submit_history(title, action, snapshot, git.clone(), scheduler, ctx);
            }
            Some(Submission::Branch(action)) => {
                let command =
                    operations.submit_branch(title, action, snapshot, git.clone(), scheduler, ctx);
                if let Some(lease) = &dialog.queue_hold {
                    lease.continue_with(scheduler, command);
                }
            }
            Some(Submission::ReviewCheckout(target)) => {
                dialog.form = Form::Checkout(Review::new(target));
                ctx.request_repaint();
                return;
            }
            None => return,
        }
        self.active = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shovel_core::process::{self, Lifetime};
    use std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };
    fn command(git: &Git, root: &Path, args: &[&str]) -> String {
        let result = process::run(
            &git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 65536),
            &Cancellation::default(),
            None,
        )
        .unwrap();
        assert!(result.success(), "{result:?}");
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }
    /// `main` and `target` at one commit of `tracked.txt` ("base\n").
    fn fixture() -> (tempfile::TempDir, Arc<Git>, Snapshot) {
        let configured = |root: &Path| {
            let mut git = crate::history_view::tests::discovered_git();
            git.environment.insert(
                "GIT_CONFIG_GLOBAL".into(),
                Some(root.join("isolated.config").into_os_string()),
            );
            git.environment
                .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
            git
        };
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        crate::history_view::tests::from_template("branches", root, |root| {
            fs::write(root.join("isolated.config"), "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n").unwrap();
            let git = configured(root);
            command(&git, root, &["init", "--initial-branch=main"]);
            fs::write(root.join("tracked.txt"), "base\n").unwrap();
            command(&git, root, &["add", "tracked.txt"]);
            command(&git, root, &["commit", "-m", "base"]);
            command(&git, root, &["branch", "target"]);
        });
        let git = configured(root);
        let snapshot = git.inspect(root, &Cancellation::default()).unwrap();
        (temp, Arc::new(git), snapshot)
    }
    #[test]
    fn checkout_review_worker_remains_owned_after_review_is_removed() {
        let (_temp, git, snapshot) = fixture();
        let ctx = egui::Context::default();
        let workers = crate::read_workers::Workers::default();
        let (started, release) = crate::history_cache::tests::hold_read(snapshot.worktree.clone());
        let mut review = Review::new(Checkout::Detached(command(
            &git,
            &snapshot.worktree,
            &["rev-parse", "HEAD"],
        )));
        review.start(git, &snapshot, &ctx, &workers);
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(review);
        assert!(!workers.cancel_and_drained());
        drop(release);
        let deadline = Instant::now() + Duration::from_secs(60);
        while !workers.cancel_and_drained() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    struct Harness {
        ctx: egui::Context,
        dialogs: Dialogs,
        operations: operations::Controller,
        scheduler: Scheduler,
        git: Arc<Git>,
    }
    impl Harness {
        fn new(git: Arc<Git>) -> Self {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.set_embed_viewports(true);
            Self {
                ctx,
                dialogs: Default::default(),
                operations: Default::default(),
                scheduler: Default::default(),
                git,
            }
        }
        fn render(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let ctx = self.ctx.clone();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 700.),
                    )),
                    events,
                    ..Default::default()
                },
                |_ui| {
                    self.dialogs.show(
                        &ctx,
                        Some(&self.git),
                        &mut self.operations,
                        &self.scheduler,
                        true,
                    );
                },
            );
            output.textures_delta.clear();
            output
        }
        fn click(&mut self, label: &str) {
            for _ in 0..2 {
                self.render(vec![]).drop_without_applying_deltas();
            }
            let update = self.visible();
            let bounds = update
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.label() == Some(label)
                        && n.bounds().is_some()
                        && matches!(
                            n.role(),
                            egui::Role::Button | egui::Role::RadioButton | egui::Role::CheckBox
                        )
                })
                .and_then(|(_, node)| node.bounds());
            let labels = update
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
                .collect::<Vec<_>>();
            let bounds = bounds
                .unwrap_or_else(|| panic!("missing control {label}; visible labels: {labels:?}"));
            let point = egui::pos2(
                (bounds.x0 + bounds.x1) as f32 / 2.,
                (bounds.y0 + bounds.y1) as f32 / 2.,
            );
            self.render(vec![egui::Event::PointerMoved(point)])
                .drop_without_applying_deltas();
            for pressed in [true, false] {
                self.render(vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }])
                .drop_without_applying_deltas();
            }
        }
        /// The first accessibility tree with labelled controls, taken out and the frame
        /// released before the caller reads nodes or asserts on them.
        fn visible(&mut self) -> egui::accesskit::TreeUpdate {
            // A review opens once its scan ends, or after a few frames.
            for _ in 0..30 {
                let mut output = self.render(vec![]);
                let update = output.platform_output.accesskit_update.take();
                output.drop_without_applying_deltas();
                if let Some(update) =
                    update.filter(|u| u.nodes.iter().any(|(_, n)| n.label().is_some()))
                {
                    return update;
                }
            }
            panic!("dialog did not publish visible controls");
        }
        fn ready(&mut self) {
            let until = Instant::now() + Duration::from_secs(60);
            loop {
                self.render(vec![]).drop_without_applying_deltas();
                if self.dialogs.active.as_ref().is_some_and(
                    |d| matches!(&d.form, Form::Checkout(review) if review.context.is_some()),
                ) {
                    break;
                }
                assert!(Instant::now() < until, "checkout scan did not complete");
                thread::sleep(Duration::from_millis(20));
            }
        }
        fn settled(&mut self) {
            let until = Instant::now() + Duration::from_secs(60);
            while self.scheduler.has_accepted_work() {
                assert!(Instant::now() < until);
                self.operations.poll(&self.ctx);
                thread::sleep(Duration::from_millis(20));
            }
            self.operations.poll(&self.ctx);
            assert!(!self.scheduler.records().is_empty());
            assert!(
                self.scheduler
                    .records()
                    .iter()
                    .all(|r| r.outcome == Some(shovel_core::scheduler::Outcome::Succeeded))
            );
        }
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn hard_reset_confirms_actual_targets_and_cancel_keeps_repository_unchanged() {
        let (temp, git, base) = fixture();
        let root = temp.path();
        fs::write(root.join("tracked.txt"), "second\n").unwrap();
        command(&git, root, &["commit", "-am", "second"]);
        let snapshot = git.inspect(root, &Cancellation::default()).unwrap();
        fs::write(
            root.join("tracked.txt"),
            "discarded only after confirmation\n",
        )
        .unwrap();
        let target = base.head.as_ref().unwrap();
        let commit = git
            .history_commit(&base, target, &Cancellation::default())
            .unwrap();
        let mut h = Harness::new(git.clone());
        h.dialogs.reset(&snapshot, commit.clone());
        let update = h.visible();
        let labels = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value().or(node.label()))
            .collect::<Vec<_>>()
            .join("\n");
        let mixed_selected = update.nodes.iter().any(|(_, node)| {
            node.role() == egui::Role::RadioButton
                && node.label() == Some(text("HistoryResetMixed").as_str())
                && node.toggled() == Some(egui::accesskit::Toggled::True)
        });
        for required in [
            snapshot.worktree.to_string_lossy().as_ref(),
            "main",
            &snapshot.head.as_ref().unwrap()[..8],
            &target[..8],
            "base",
            "Fixture",
            &text("HistoryEffectResetHard"),
        ] {
            assert!(
                labels.contains(required),
                "missing confirmation detail {required}"
            );
        }
        assert!(mixed_selected);
        h.click(&text("HistoryResetHard"));
        assert!(!h.scheduler.has_accepted_work());
        h.render(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat: false,
        }])
        .drop_without_applying_deltas();
        assert!(!h.dialogs.is_open());
        assert_eq!(
            command(&git, root, &["rev-parse", "HEAD"]),
            *snapshot.head.as_ref().unwrap()
        );
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "discarded only after confirmation\n"
        );
        h.dialogs.reset(&snapshot, commit);
        h.click(&text("HistoryResetHard"));
        h.click(&strings::format("HistoryResetHardSubmit", &["main"]));
        assert!(!h.dialogs.is_open());
        h.settled();
        assert_eq!(command(&git, root, &["rev-parse", "HEAD"]), *target);
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "base\n"
        );
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn recovery_abort_requires_fixed_sequence_confirmation_and_runs_native_recovery() {
        let (temp, git, base) = fixture();
        let root = temp.path();
        fs::write(root.join("tracked.txt"), "second\n").unwrap();
        command(&git, root, &["commit", "-am", "second"]);
        command(
            &git,
            root,
            &["switch", "--create", "side", base.head.as_ref().unwrap()],
        );
        fs::write(root.join("tracked.txt"), "side\n").unwrap();
        command(&git, root, &["commit", "-am", "side"]);
        let merge = process::run(
            &git.request(
                root,
                ["merge", "--no-edit", "main"],
                Lifetime::AcceptedCommand,
                65536,
            ),
            &Cancellation::default(),
            None,
        )
        .unwrap();
        assert_ne!(merge.exit_code, 0);
        let snapshot = git.inspect(root, &Cancellation::default()).unwrap();
        let mut h = Harness::new(git.clone());
        h.dialogs
            .confirm_recovery(&snapshot, recovery::Action::Abort);
        let update = h.visible();
        let labels = update
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value().or(n.label()))
            .collect::<Vec<_>>()
            .join("\n");
        for required in [
            snapshot.worktree.to_string_lossy().as_ref(),
            "side",
            &snapshot.recovery.as_ref().unwrap().target,
        ] {
            assert!(labels.contains(required));
        }
        assert!(!h.scheduler.has_accepted_work());
        h.click(&text("ActionCancel"));
        assert!(root.join(".git/MERGE_HEAD").exists());
        h.dialogs
            .confirm_recovery(&snapshot, recovery::Action::Abort);
        h.click(&text("RustConfirmAbort"));
        assert!(!h.dialogs.is_open());
        h.settled();
        assert!(!root.join(".git/MERGE_HEAD").exists());
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "side\n"
        );
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn checkout_reads_before_it_opens_and_submitted_stash_work_outlives_its_view() {
        let (temp, git, snapshot) = fixture();
        let root = temp.path();
        fs::write(root.join("tracked.txt"), "staged
").unwrap();
        command(&git, root, &["add", "tracked.txt"]);
        fs::write(root.join("tracked.txt"), "unstaged
").unwrap();
        let target = snapshot
            .references
            .iter()
            .find(|r| r.name == "refs/heads/target")
            .unwrap()
            .clone();
        let mut h = Harness::new(git.clone());
        let (started, release) = crate::history_cache::tests::hold_read(snapshot.worktree.clone());
        h.dialogs.checkout(&snapshot, Checkout::Branch(target));
        assert!(
            matches!(&h.dialogs.active.as_ref().unwrap().form, Form::Checkout(review) if !review.started && review.receiver.is_none())
        );
        // Labels, the focused label and the title's top edge of one frame (60 frames a second).
        let title = text("ActionTitleSwitchBranch");
        let frame = |h: &mut Harness| {
            let mut output = h.render(vec![]);
            let update = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            let label = |id| update.nodes.iter().find(|(node, _)| *node == id).and_then(|(_, n)| n.label().map(str::to_owned));
            let labels = update.nodes.iter().filter_map(|(_, n)| n.value().or(n.label()).map(str::to_owned)).collect::<Vec<_>>();
            let top = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() != egui::Role::Button && n.value().or(n.label()) == Some(title.as_str()))
                .and_then(|(_, n)| n.bounds())
                .map(|b| b.y0);
            (labels, label(update.focus), top)
        };
        // The scan starts at once; the dialog waits for it, then opens without its checking
        // line, which appears later in a slot already reserved.
        let mut hidden = 0;
        while frame(&mut h).0.is_empty() {
            hidden += 1;
            assert!(hidden < 60, "the review never opened");
        }
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!((10..=15).contains(&hidden), "opened after {hidden} frames");
        let (labels, focus, opened) = frame(&mut h);
        assert!(!labels.contains(&text("CheckoutReading")), "{labels:?}");
        assert_eq!(focus, Some(text("ActionCancel")));
        let opened = opened.expect("dialog title");
        assert!(opened > 100., "the dialog opens centered, not at the top: {opened}");
        let reading = (0..10).any(|_| frame(&mut h).0.contains(&text("CheckoutReading")));
        assert!(reading, "the checking line never appeared");
        // The scan ends: its choices appear below, the dialog keeps its top edge and focus
        // moves from Cancel to the now enabled switch.
        drop(release);
        h.ready();
        let (labels, focus, top) = frame(&mut h);
        assert!(labels.contains(&text("CheckoutStash")), "{labels:?}");
        assert_eq!(focus, Some(title.clone()));
        assert_eq!(top, Some(opened));
        h.ready();
        h.click(&text("CheckoutStash"));
        assert!(matches!(&h.dialogs.active.as_ref().unwrap().form,
            Form::Checkout(review) if review.changes == Changes::StashAndReapply));
        fs::write(root.join(".git/hooks/post-checkout"), "#!/bin/sh\necho entered > .git/entered\nwhile [ ! -f .git/release ]; do sleep 0.05; done\n").unwrap();
        struct Release(PathBuf);
        impl Drop for Release {
            fn drop(&mut self) {
                let _ = fs::write(&self.0, "done");
            }
        }
        let release = Release(root.join(".git/release"));
        h.click(&text("ActionTitleSwitchBranch"));
        assert!(!h.dialogs.is_open());
        assert!(h.scheduler.has_accepted_work());
        let until = Instant::now() + Duration::from_secs(60);
        while !root.join(".git/entered").is_file() {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(20));
        }
        assert!(h.scheduler.has_accepted_work());
        drop(release);
        h.settled();
        assert_eq!(command(&git, root, &["branch", "--show-current"]), "target");
        assert_eq!(command(&git, root, &["show", ":tracked.txt"]), "staged");
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "unstaged\n"
        );
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn delete_requires_fixed_repository_branch_tip_confirmation_then_executes() {
        let (temp, git, snapshot) = fixture();
        let root = temp.path();
        let target = snapshot
            .references
            .iter()
            .find(|r| r.name == "refs/heads/target")
            .unwrap();
        let mut h = Harness::new(git.clone());
        h.dialogs.confirm_delete(&snapshot, target);
        let nodes = h.visible().nodes;
        let confirmation = nodes.iter().any(|(_, n)| n.value().is_some_and(|s| {
            s.contains(&snapshot.worktree.to_string_lossy().to_string())
                && s.contains(&target.name)
                && s.contains(&target.hash)
        }));
        assert!(confirmation);
        assert!(!h.scheduler.has_accepted_work());
        h.click(&text("ActionCancel"));
        assert!(!h.dialogs.is_open());
        assert_eq!(command(&git, root, &["rev-parse", "target"]), target.hash);
        h.dialogs.confirm_delete(&snapshot, target);
        h.click(&text("RustConfirmDeleteBranch"));
        assert!(!h.dialogs.is_open());
        h.settled();
        assert!(
            !git.inspect(root, &Cancellation::default())
                .unwrap()
                .references
                .iter()
                .any(|r| r.name == target.name)
        );
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn tracked_discard_lists_exact_paths_and_runs_only_after_specific_confirmation() {
        let (temp, git, snapshot) = fixture();
        let root = temp.path();
        fs::write(root.join("tracked.txt"), "discarded\n").unwrap();
        fs::write(root.join("untracked.txt"), "kept\n").unwrap();
        let target = snapshot
            .references
            .iter()
            .find(|r| r.name == "refs/heads/target")
            .unwrap()
            .clone();
        let mut h = Harness::new(git.clone());
        h.dialogs
            .checkout(&snapshot, Checkout::Branch(target.clone()));
        h.ready();
        h.click(&text("CheckoutDiscard"));
        assert!(matches!(&h.dialogs.active.as_ref().unwrap().form,
            Form::Checkout(review) if review.changes == Changes::DiscardTracked));
        let nodes = h.visible().nodes;
        let tracked = nodes.iter().any(|(_, n)| n.value() == Some("tracked.txt"));
        let untracked = nodes
            .iter()
            .any(|(_, n)| n.value() == Some("untracked.txt"));
        let confirmation = nodes.iter().any(|(_, n)| {
            n.value()
                .is_some_and(|s| s.contains("Confirm discarding") && s.contains(&target.hash))
        });
        assert!(tracked);
        assert!(!untracked);
        assert!(confirmation);
        assert!(!h.scheduler.has_accepted_work());
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "discarded\n"
        );
        h.click(&text("RustConfirmDiscardCheckout"));
        h.settled();
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "base\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("untracked.txt")).unwrap(),
            "kept\n"
        );
    }
    /// Every confirmation these dialogs open starts on the action that continues, so
    /// Enter continues; Escape cancels and runs nothing. One that cannot run starts on
    /// Cancel; one still reading moves to its action when the read ends.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn confirm_reviews_start_on_their_action_and_escape_cancels() {
        use crate::dialog_keyboard_tests::{assert_keyboard_path, focused, tap};
        use egui::{Key, Modifiers};
        let (temp, git, base) = fixture();
        command(&git, temp.path(), &["commit", "--allow-empty", "-m", "second"]);
        let snapshot = git.inspect(temp.path(), &Cancellation::default()).unwrap();
        let commit = |hash: &str| git.history_commit(&snapshot, hash, &Cancellation::default()).unwrap();
        let head = commit(snapshot.head.as_deref().unwrap());
        let base_commit = commit(base.head.as_deref().unwrap());
        let reference = |name: &str| snapshot.references.iter().find(|r| r.name == name).unwrap().clone();
        let (target, main) = (reference("refs/heads/target"), reference("refs/heads/main"));
        let stash = shovel_core::stashes::Target { hash: "f".repeat(40), selector: "stash@{0}".into(), list_stamp: None };
        let mut h = Harness::new(git.clone());
        let (close, cancel, cancel_operation) = (text("WindowClose"), text("ActionCancel"), text("CancelOperation"));
        let escape = |h: &mut Harness, action: &str, waits: bool| {
            // A review that reads first opens, and enables its action, when the read ends.
            let until = Instant::now() + Duration::from_secs(60);
            loop {
                let now = focused(&mut |e| h.render(e)).map(|c| c.name);
                if now.as_deref() == Some(action) {
                    break;
                }
                assert!(waits && Instant::now() < until, "{action}: focus starts on {now:?}");
                thread::sleep(Duration::from_millis(20));
            }
            tap(&mut |e| h.render(e), Key::Escape, Modifiers::NONE);
            assert!(!h.dialogs.is_open(), "Escape cancels {action}");
        };

        // Reset starts on Reset, whichever mode, after the modes in Tab order.
        let submit = strings::format("HistoryResetSubmit", &["main"]);
        h.dialogs.reset(&snapshot, base_commit.clone());
        let modes = ["HistoryResetSoft", "HistoryResetMixed", "HistoryResetHard"].map(text);
        let order = [&close, &modes[0], &modes[1], &modes[2], &submit, &cancel_operation];
        assert_keyboard_path(&mut |e| h.render(e), &submit, &order.map(String::as_str));
        escape(&mut h, &submit, false);

        // A form starts in its first field instead.
        h.dialogs.create(&snapshot);
        let order = [&close, &text("ActionBranchNameLabel"), &text("ActionStart"), &text("ActionCheckout"), &cancel];
        assert_keyboard_path(&mut |e| h.render(e), order[1], &order.map(String::as_str));
        escape(&mut h, order[1], false);

        h.dialogs.confirm_delete(&snapshot, &target);
        let order = [&close, &text("RustConfirmDeleteBranch"), &cancel];
        assert_keyboard_path(&mut |e| h.render(e), order[1], &order.map(String::as_str));
        escape(&mut h, order[1], false);
        // The current branch cannot be deleted: its review starts on Cancel.
        h.dialogs.confirm_delete(&snapshot, &main);
        escape(&mut h, &cancel, false);

        h.dialogs.set(&snapshot, Form::HistoryReview(crate::history_review::Review::UndoLast(Default::default())));
        escape(&mut h, &text("HistoryUndoSubmit"), true);
        h.dialogs.confirm_cherry_pick(&snapshot, base_commit.clone(), 0);
        escape(&mut h, &text("HistoryCherryPick"), true);
        for (action, title) in [
            (history_actions::Action::Merge { target: target.hash.clone(), fast_forward: false }, "HistoryMerge"),
            (history_actions::Action::Merge { target: target.hash.clone(), fast_forward: true }, "HistoryFastForward"),
            (history_actions::Action::Rebase { target: target.hash.clone() }, "HistoryRebase"),
        ] {
            h.dialogs.confirm_integration(&snapshot, action, base_commit.clone(), title);
            escape(&mut h, &text(title), false);
        }
        h.dialogs.confirm_stash_drop(&snapshot, stash.clone(), "fixture stash");
        escape(&mut h, &text("RustConfirmStashDrop"), false);
        h.dialogs.confirm_stashes_drop(&snapshot, vec![stash.clone(), stash]);
        escape(&mut h, &strings::plural("StashDropMany", 2, &["2"]), false);
        h.dialogs.checkout(&snapshot, Checkout::Branch(target.clone()));
        escape(&mut h, &text("ActionTitleSwitchBranch"), true);
        h.dialogs.checkout_commit(&snapshot, head);
        escape(&mut h, &text("HistoryMenuCheckoutCommit"), true);

        assert!(h.scheduler.records().is_empty(), "Escape ran nothing");
        assert_eq!(command(&git, temp.path(), &["rev-parse", "target"]), target.hash);

        // Enter in a new branch's name, its only text field, creates the branch.
        h.dialogs.create(&snapshot);
        if let Some(Dialog { form: Form::New { checkout, .. }, .. }) = &mut h.dialogs.active {
            *checkout = false;
        }
        let mut render = |e| h.render(e);
        assert_eq!(focused(&mut render).map(|c| c.name), Some(text("ActionBranchNameLabel")));
        render(vec![egui::Event::Text("entered".into())]).drop_without_applying_deltas();
        tap(&mut render, Key::Enter, Modifiers::NONE);
        drop(render);
        assert!(!h.dialogs.is_open(), "Enter submits the form");
        h.settled();
        assert_eq!(command(&git, temp.path(), &["rev-parse", "entered"]), *snapshot.head.as_ref().unwrap());
    }
}