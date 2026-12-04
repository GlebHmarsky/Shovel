use super::*;
use crate::strings::{format, text};
use shovel_core::{
    branches::Checkout,
    git::{Commit, Reference, Snapshot},
    history_actions::Action,
};

/// More branch labels than this on one commit put the remote branches that are not
/// beside their local branch under one "Remote branches" submenu.
const BRANCH_SUBMENUS: usize = 6;

/// One branch submenu: a local branch on the commit, the current branch whose upstream
/// is on the commit (`here` false), or a remote branch.
struct Label<'a> {
    reference: &'a Reference,
    /// The name without `refs/heads/` or `refs/remotes/`.
    name: &'a str,
    local: bool,
    here: bool,
    /// A remote branch shown right after its local branch.
    paired: bool,
}

/// The branch labels of `target` in menu order: the current branch first, then the other
/// local branches, each followed by its upstream when that is on the same commit, then
/// the remaining remote branches.
fn labels<'a>(snapshot: &'a Snapshot, target: &str) -> Vec<Label<'a>> {
    let current = snapshot.branch.as_deref();
    let here = |r: &&Reference| r.hash == target;
    let mut locals: Vec<Label> = snapshot
        .references
        .iter()
        .filter(here)
        .filter_map(|reference| {
            let name = reference.name.strip_prefix("refs/heads/")?;
            Some(Label { reference, name, local: true, here: true, paired: false })
        })
        .collect();
    // The current branch elsewhere still offers Pull, Push and Sync beside its upstream here.
    if let Some(reference) = current
        .filter(|branch| !locals.iter().any(|label| label.name == *branch))
        .and_then(|branch| {
            snapshot
                .references
                .iter()
                .find(|r| r.name.strip_prefix("refs/heads/") == Some(branch))
        })
        .filter(|reference| {
            reference.upstream.as_ref().is_some_and(|upstream| {
                snapshot.references.iter().any(|r| &r.name == upstream && r.hash == target)
            })
        })
    {
        locals.push(Label { reference, name: current.unwrap_or_default(), local: true, here: false, paired: false });
    }
    locals.sort_by_key(|label| Some(label.name) != current);
    let mut remotes: Vec<Label> = snapshot
        .references
        .iter()
        .filter(here)
        .filter(|r| history_row::visible_ref(&r.name))
        .filter_map(|reference| {
            let name = reference.name.strip_prefix("refs/remotes/")?;
            Some(Label { reference, name, local: false, here: true, paired: false })
        })
        .collect();
    let mut ordered = Vec::with_capacity(locals.len() + remotes.len());
    for local in locals {
        let upstream = local.reference.upstream.as_ref().and_then(|upstream| {
            remotes.iter().position(|r| &r.reference.name == upstream)
        });
        ordered.push(local);
        if let Some(index) = upstream {
            let mut remote = remotes.remove(index);
            remote.paired = true;
            ordered.push(remote);
        }
    }
    ordered.extend(remotes);
    ordered
}

/// The local branch a remote branch's Checkout switches to, as `git switch <name>` does:
/// one tracking it (the one with its name first), else the local branch with its name.
/// `None` creates that branch.
fn tracking_branch<'a>(snapshot: &'a Snapshot, remote: &Reference, short: &str) -> Option<&'a Reference> {
    let locals = || snapshot.references.iter().filter(|r| r.name.starts_with("refs/heads/"));
    let named = |r: &&Reference| r.name.strip_prefix("refs/heads/") == Some(short);
    locals()
        .filter(|r| r.upstream.as_ref() == Some(&remote.name))
        .min_by_key(|r| !named(r))
        .or_else(|| locals().find(named))
}

#[derive(Clone)]
pub(super) struct HistoryMenu {
    pub owner: u64,
    pub snapshot: Snapshot,
    pub commit: Commit,
    pub stash: Option<Reference>,
    /// The commits an interactive rebase from here edits, from the loaded page,
    /// or the string key of why it is unavailable.
    pub interactive: Result<Vec<Commit>, &'static str>,
}

pub(super) enum Command {
    Create(bool),
    Checkout,
    Reset,
    Integrate(Action, &'static str),
    Interactive(Vec<Commit>),
    CherryPick(usize),
    Apply(Action, &'static str),
    Rename(Reference),
    Pull,
    Push(Reference),
    Sync,
    Switch(Checkout),
    /// The New worktree form for a branch name and its start ref.
    Worktree(String, String),
    Delete(Reference),
    /// Delete a remote-tracking branch's branch on its server, after a review.
    DeleteRemote(Reference),
    ExportPatch(Option<String>),
    Compare,
}

fn button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    context_menu::item(ui, text(label), None, enabled).clicked()
}

fn button_text(ui: &mut egui::Ui, label: String, enabled: bool) -> bool {
    context_menu::item(ui, label, None, enabled).clicked()
}

/// An item that, on a merge commit, becomes a submenu choosing the parent to apply against.
fn relative_to_parent(
    ui: &mut egui::Ui,
    label: &str,
    commit: &Commit,
    enabled: bool,
) -> Option<usize> {
    if commit.parents.len() <= 1 {
        return button(ui, label, enabled).then_some(0);
    }
    let mut mainline = None;
    context_menu::submenu(ui, text(label), enabled, |ui| {
        for (index, parent) in commit.parents.iter().enumerate() {
            let label = format("HistoryRevertParent", &[&(index + 1).to_string(), parent]);
            if context_menu::item(ui, label, None, true).clicked() {
                mainline = Some(index + 1);
            }
        }
    });
    mainline
}

impl HistoryMenu {
    /// A local branch's submenu: switch, then the network actions of the current branch,
    /// integrate, rename, copy, and Delete last in red.
    fn local_branch(&self, ui: &mut egui::Ui, label: &Label, writable: bool, choice: &mut Option<Command>) {
        let snapshot = &self.snapshot;
        let reference = label.reference;
        let branch = label.name;
        let active = snapshot.branch.as_deref() == Some(branch);
        let attached = snapshot.head.is_some() && snapshot.branch.is_some();
        let other = snapshot.head.as_ref() != Some(&reference.hash);
        let remotes = writable && !snapshot.remotes.is_empty();
        // Pull, Push and Sync wait while the same action (or a Sync) waits or runs here.
        let network = crate::operations::NetworkBusy::read(ui.ctx());
        let idle = |action| !network.busy(action, &snapshot.worktree);
        use crate::operations::NetworkAction;
        context_menu::header(ui, branch);
        context_menu::separator(ui);
        if !active && button_text(ui, format("HistoryBranchSwitch", &[branch]), writable) {
            *choice = Some(Command::Switch(Checkout::Branch(reference.clone())));
        }
        if !active && button(ui, "HistoryBranchWorktree", writable) {
            *choice = Some(Command::Worktree(branch.to_owned(), reference.name.clone()));
        }
        if active {
            if let Some(upstream) = reference.upstream.as_ref().and_then(|name| {
                snapshot
                    .references
                    .iter()
                    .find(|r| &r.name == name && r.hash != reference.hash)
            }) {
                let name = upstream
                    .name
                    .strip_prefix("refs/remotes/")
                    .unwrap_or(&upstream.name);
                if context_menu::item(ui, format("HistoryFastForwardTo", &[name]), None, writable).clicked() {
                    *choice = Some(Command::Integrate(
                        Action::Merge {
                            target: upstream.hash.clone(),
                            fast_forward: true,
                        },
                        "HistoryFastForward",
                    ));
                }
            }
            if button(ui, "RepositoryPull", remotes && idle(NetworkAction::Pull)) {
                *choice = Some(Command::Pull);
            }
        }
        if button(ui, "RepositoryPush", remotes && idle(NetworkAction::Push)) {
            *choice = Some(Command::Push(reference.clone()));
        }
        if active && button(ui, if snapshot.upstream.is_some() { "Sync" } else { "Publish" }, remotes && idle(NetworkAction::Sync)) {
            *choice = Some(Command::Sync);
        }
        if !active && let Some(current) = snapshot.branch.as_deref() {
            context_menu::separator(ui);
            let integrate = writable && attached && other;
            if button_text(ui, format("HistoryBranchMerge", &[branch, current]), integrate) {
                *choice = Some(Command::Integrate(
                    Action::Merge {
                        target: reference.hash.clone(),
                        fast_forward: false,
                    },
                    "HistoryMerge",
                ));
            }
            if button_text(ui, format("HistoryBranchRebase", &[current, branch]), integrate) {
                *choice = Some(Command::Integrate(
                    Action::Rebase {
                        target: reference.hash.clone(),
                    },
                    "HistoryRebase",
                ));
            }
        }
        context_menu::separator(ui);
        if button(ui, "HistoryRenameBranch", writable) {
            *choice = Some(Command::Rename(reference.clone()));
        }
        if button(ui, "HistoryCopyBranchName", true) {
            ui.ctx().copy_text(branch.to_owned());
        }
        context_menu::separator(ui);
        let delete = context_menu::danger_item(ui, text("BranchManageTitleDeleteBranch"), None, writable && !active);
        if active {
            delete.on_disabled_hover_text(text("BranchManageCurrent"));
        } else if delete.clicked() {
            *choice = Some(Command::Delete(reference.clone()));
        }
    }

    /// A remote branch's submenu: check it out as its local branch, copy its name, and
    /// delete it on its server last in red.
    fn remote_branch(&self, ui: &mut egui::Ui, label: &Label, writable: bool, choice: &mut Option<Command>) {
        let snapshot = &self.snapshot;
        let remote = label.reference;
        context_menu::header(ui, label.name);
        context_menu::separator(ui);
        let short = label.name.split_once('/').map_or(label.name, |(_, branch)| branch);
        match tracking_branch(snapshot, remote, short) {
            Some(local) => {
                let name = local.name.strip_prefix("refs/heads/").unwrap_or(&local.name);
                let current = snapshot.branch.as_deref() == Some(name);
                let switch = context_menu::item(ui, format("HistoryBranchSwitch", &[name]), None, writable && !current);
                if current {
                    switch.on_disabled_hover_text(format("HistoryRemoteCheckedOut", &[name]));
                } else if switch.clicked() {
                    *choice = Some(Command::Switch(Checkout::Branch(local.clone())));
                }
                if !current && button(ui, "HistoryBranchWorktree", writable) {
                    *choice = Some(Command::Worktree(name.to_owned(), local.name.clone()));
                }
            }
            None => {
                if button_text(ui, format("HistoryRemoteCheckout", &[short]), writable) {
                    *choice = Some(Command::Switch(Checkout::New {
                        name: short.to_owned(),
                        start: remote.clone(),
                        track: true,
                    }));
                }
                if button(ui, "HistoryBranchWorktree", writable) {
                    *choice = Some(Command::Worktree(short.to_owned(), remote.name.clone()));
                }
            }
        }
        context_menu::separator(ui);
        if button(ui, "HistoryCopyBranchName", true) {
            ui.ctx().copy_text(label.name.to_owned());
        }
        // Only a configured remote has a server to delete it on.
        if crate::remotes::split_remote_branch(snapshot, &remote.name).is_some() {
            context_menu::separator(ui);
            if context_menu::danger_item(ui, text("RemoteBranchDeleteMenu"), None, true).clicked() {
                *choice = Some(Command::DeleteRemote(remote.clone()));
            }
        }
    }

    /// One submenu per branch label on this commit (see [`labels`]).
    fn branches(&self, ui: &mut egui::Ui, writable: bool, choice: &mut Option<Command>) -> bool {
        let labels = labels(&self.snapshot, &self.commit.hash);
        let group = labels.len() > BRANCH_SUBMENUS;
        let mut grouped = Vec::new();
        for label in &labels {
            if group && !label.local && !label.paired {
                grouped.push(label);
                continue;
            }
            self.branch_submenu(ui, label, writable, choice);
        }
        if !grouped.is_empty() {
            context_menu::submenu(ui, text("HistoryRemoteBranches"), true, |ui| {
                for label in grouped {
                    self.branch_submenu(ui, label, writable, choice);
                }
            });
        }
        !labels.is_empty()
    }

    fn branch_submenu(&self, ui: &mut egui::Ui, label: &Label, writable: bool, choice: &mut Option<Command>) {
        let title = if label.local && self.snapshot.branch.as_deref() == Some(label.name) {
            format("HistoryBranchCurrentLabel", &[label.name])
        } else {
            label.name.to_owned()
        };
        // Branch names are unique per kind; the salt keeps a local and a remote of the same text apart.
        ui.push_id((label.local, label.here, label.name), |ui| {
            context_menu::submenu(ui, title, true, |ui| {
                if label.local {
                    self.local_branch(ui, label, writable, choice);
                } else {
                    self.remote_branch(ui, label, writable, choice);
                }
            });
        });
    }

    /// Order: the branches at this commit, checkout and create, integrate, compare and
    /// export, copy, then Reset last as the destructive action.
    pub(super) fn show(&self, ui: &mut egui::Ui, ready: bool) -> Option<Command> {
        let snapshot = &self.snapshot;
        let target = &self.commit.hash;
        let writable = ready && snapshot.operations.is_empty();
        // A paused sequence is the one reason that is not obvious from the menu itself.
        let blocked = |response: egui::Response| {
            if snapshot.operations.is_empty() {
                response
            } else {
                response.on_disabled_hover_text(text("ActionSequence"))
            }
        };
        let attached = snapshot.head.is_some() && snapshot.branch.is_some();
        let other = snapshot.head.as_ref() != Some(target);
        let mut choice = None;
        if self.branches(ui, writable, &mut choice) {
            context_menu::separator(ui);
        }
        if blocked(context_menu::item(ui, text("HistoryMenuCheckoutCommit"), None, writable)).clicked() {
            choice = Some(Command::Checkout);
        }
        if blocked(context_menu::item(ui, text("RepositoryNewBranch"), None, writable)).clicked() {
            choice = Some(Command::Create(true));
        }
        if blocked(context_menu::item(ui, text("RepositoryNewTag"), None, writable)).clicked() {
            choice = Some(Command::Create(false));
        }
        context_menu::separator(ui);
        if blocked(context_menu::item(ui, text("HistoryMergeIntoCurrent"), None, writable && attached && other)).clicked() {
            choice = Some(Command::Integrate(
                Action::Merge {
                    target: target.clone(),
                    fast_forward: false,
                },
                "HistoryMerge",
            ));
        }
        if blocked(context_menu::item(ui, text("HistoryRebaseCurrent"), None, writable && attached && other)).clicked() {
            choice = Some(Command::Integrate(
                Action::Rebase {
                    target: target.clone(),
                },
                "HistoryRebase",
            ));
        }
        let interactive = context_menu::item(
            ui,
            text("HistoryRebaseInteractive"),
            None,
            ready && self.interactive.is_ok(),
        );
        if let Err(reason) = &self.interactive {
            interactive.on_disabled_hover_text(text(reason));
        } else if interactive.clicked()
            && let Ok(commits) = &self.interactive
        {
            choice = Some(Command::Interactive(commits.clone()));
        }
        if let Some(mainline) = relative_to_parent(
            ui,
            "HistoryCherryPick",
            &self.commit,
            writable && snapshot.head.is_some(),
        ) {
            choice = Some(Command::CherryPick(mainline));
        }
        if let Some(mainline) = relative_to_parent(
            ui,
            "HistoryMenuRevertCommit",
            &self.commit,
            writable && snapshot.head.is_some(),
        ) {
            choice = Some(Command::Apply(
                Action::Revert {
                    target: target.clone(),
                    mainline,
                },
                "ActionTitleRevertCommit",
            ));
        }
        context_menu::separator(ui);
        if button(ui, "HistoryCompareWorktree", writable) {
            choice = Some(Command::Compare);
        }
        if let Some(parent) = relative_to_parent(ui, "HistoryExportPatch", &self.commit, ready) {
            choice = Some(Command::ExportPatch(
                self.commit.parents.get(parent.saturating_sub(1)).cloned(),
            ));
        }
        context_menu::separator(ui);
        if button(ui, "HistoryCopySha", true) {
            ui.ctx().copy_text(target.clone());
        }
        if button(ui, "HistoryCopyInfo", true) {
            let author = history_row::author_details(ui.ctx(), &self.commit);
            let info = format!("{}\n{}\n\n{}", target, author, self.commit.message);
            ui.ctx().copy_text(info);
        }
        context_menu::separator(ui);
        let reset = context_menu::danger_item(ui, text("HistoryResetMenu"), None, writable && attached);
        let reset = if writable && !attached {
            reset.on_disabled_hover_text(text("HistoryResetNeedsBranch"))
        } else {
            blocked(reset)
        };
        if reset.clicked() {
            choice = Some(Command::Reset);
        }
        if choice.is_some() {
            ui.close();
        }
        choice
    }
}

impl Workspace {
    pub(super) fn invoke_history_menu(
        &mut self,
        menu: HistoryMenu,
        command: Command,
        ctx: &egui::Context,
    ) {
        let Some(tab) = self
            .tabs
            .get_mut(self.selected)
            .filter(|tab| tab.id == menu.owner)
        else {
            return;
        };
        let Some(git) = self.git.clone() else {
            return;
        };
        let snapshot = menu.snapshot;
        let commit = menu.commit;
        let busy = match &command {
            Command::Pull => Some(operations::NetworkAction::Pull),
            Command::Push(_) => Some(operations::NetworkAction::Push),
            Command::Sync => Some(operations::NetworkAction::Sync),
            _ => None,
        };
        if busy.is_some_and(|action| self.operations.busy(action, &snapshot.worktree)) {
            return;
        }
        match command {
            Command::Create(branch) => {
                self.repository_dialog = Some(repository_menu::Dialog::at_commit(
                    snapshot,
                    commit,
                    branch,
                ))
            }
            Command::Checkout => self.branches.checkout_commit(&snapshot, commit),
            Command::Reset => self.branches.reset(&snapshot, commit),
            Command::Integrate(action, title) => {
                self.branches.confirm_integration(&snapshot, action, commit, title)
            }
            Command::Interactive(commits) => self.open_rebase_editor(snapshot, commits),
            Command::CherryPick(mainline) => self
                .branches
                .confirm_cherry_pick(&snapshot, commit, mainline),
            Command::Apply(action, title) => {
                self.operations
                    .submit_history(title, action, &snapshot, git, &self.scheduler, ctx)
            }
            Command::Rename(reference) => self.branches.rename(&snapshot, &reference),
            Command::Pull => self.operations.open_network_options(
                operations::Kind::Pull,
                &snapshot.worktree,
                Some(&snapshot),
                &self.settings,
                &self.scheduler,
                ctx,
            ),
            Command::Push(reference) => self.operations.open_branch_push(&snapshot, &reference),
            Command::Sync => self.operations.sync_or_publish(&self.settings, &snapshot, &git, &self.scheduler, ctx),
            Command::Worktree(branch, target) => {
                self.repository_dialog = Some(repository_menu::Dialog::worktree_for(snapshot, &branch, &target));
            }
            Command::Switch(target) => self.branches.checkout(&snapshot, target),
            Command::Delete(reference) => self.branches.confirm_delete(&snapshot, &reference),
            Command::DeleteRemote(reference) => {
                self.remotes.delete_branch(&snapshot, Some(&tab.remotes), &reference)
            }
            Command::ExportPatch(parent) => {
                self.repository_dialog = Some(repository_menu::Dialog::export_patch(
                    snapshot,
                    &commit.hash,
                    parent,
                    ctx,
                    &self.read_workers,
                ));
            }
            Command::Compare => {
                tab.selected = Some(commit.hash.clone());
                prime_comparison(tab, &git, &self.settings, &self.read_workers, ctx);
                if let Some(pane) = &mut tab.comparison {
                    pane.select_worktree(&commit, snapshot, ctx);
                }
            }
        }
    }
}
