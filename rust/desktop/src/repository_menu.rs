use super::*;
use crate::workspace_style::MenuIcon;
use shovel_core::{
    git::Snapshot,
    repository_actions::{Action, Bisect},
};

#[derive(Clone, Copy)]
pub(super) enum Item {
    Refresh,
    UndoLastCommit,
    Network(operations::Kind),
    Stash,
    Branch,
    Tag,
    Worktree,
    PruneWorktrees,
    /// Reviews opened from the sidebar, not menu rows.
    DeleteTag,
    RemoveWorktree,
    AddSubmodule,
    DeinitSubmodule,
    RemoveSubmodule,
    Patch,
    ExportPatch,
    Bisect,
    FlowInit,
    Feature(bool),
    LfsInstall,
    LfsFetch,
    LfsPull,
    LfsPrune,
    LfsPattern(bool),
    Tool(&'static str),
}

impl Item {
    fn label(self) -> &'static str {
        use operations::Kind;
        match self {
            Self::Refresh => "RefreshRepository",
            Self::UndoLastCommit => "HistoryUndoLastCommit",
            Self::Network(Kind::Fetch) => "RepositoryFetch",
            Self::Network(Kind::Pull) => "RepositoryPull",
            Self::Network(Kind::Push) => "RepositoryPush",
            Self::Stash => "RepositorySaveStash",
            Self::Branch => "RepositoryNewBranch",
            Self::Tag => "RepositoryNewTag",
            Self::Worktree => "RepositoryNewWorktree",
            Self::PruneWorktrees => "RepositoryPruneWorktrees",
            Self::DeleteTag => "TagDeleteMenu",
            Self::RemoveWorktree => "WorktreeRemoveMenu",
            Self::AddSubmodule => "SubmoduleAddMenu",
            Self::DeinitSubmodule => "SubmoduleDeinitMenu",
            Self::RemoveSubmodule => "SubmoduleRemoveMenu",
            Self::Patch => "RepositoryApplyPatch",
            Self::ExportPatch => "HistoryExportPatch",
            Self::Bisect => "RepositoryBisect",
            Self::FlowInit => "RepositoryFlowInit",
            Self::Feature(false) => "RepositoryFlowStart",
            Self::Feature(true) => "RepositoryFlowFinish",
            Self::LfsInstall => "RepositoryLfsInstall",
            Self::LfsFetch => "RepositoryLfsFetch",
            Self::LfsPull => "RepositoryLfsPull",
            Self::LfsPrune => "RepositoryLfsPrune",
            Self::LfsPattern(true) => "RepositoryLfsTrack",
            Self::LfsPattern(false) => "RepositoryLfsUntrack",
            Self::Tool("Explorer") => "RepositoryOpenExplorer",
            Self::Tool(_) => "RepositoryOpenConsole",
        }
    }

    /// The row's icon in the menu's icon column: the toolbar's own where the toolbar has the
    /// same action, otherwise a Phosphor glyph only where one clearly fits.
    pub(super) fn icon(self) -> Option<MenuIcon> {
        use operations::Kind;
        use workspace_style::{Icon, icon};
        match self {
            Self::Refresh => Some(MenuIcon::glyph(icon::ARROW_CLOCKWISE)),
            Self::UndoLastCommit => Some(MenuIcon::glyph(icon::ARROW_U_DOWN_LEFT)),
            Self::Network(Kind::Fetch) => MenuIcon::action("Fetch"),
            Self::Network(Kind::Pull) => MenuIcon::action("Pull"),
            Self::Network(Kind::Push) => MenuIcon::action("Push"),
            Self::Stash => Some(MenuIcon::glyph(icon::STACK_PLUS)),
            Self::Branch => MenuIcon::action("BranchToolbar"),
            Self::Tag => Some(MenuIcon::glyph(icon::TAG)),
            Self::Worktree => Some(MenuIcon::Icon(Icon::Worktree)),
            Self::PruneWorktrees | Self::LfsPrune => Some(MenuIcon::glyph(icon::BROOM)),
            // The toolbar's Console and Open In buttons.
            Self::Tool("Explorer") => Some(MenuIcon::glyph(icon::ARROW_BEND_UP_RIGHT)),
            Self::Tool(_) => Some(MenuIcon::glyph(icon::TERMINAL_WINDOW)),
            _ => None,
        }
    }
}

pub(super) const SHORTCUTS: &[(Item, egui::Modifiers, egui::Key)] = &[
    (Item::Refresh, egui::Modifiers::NONE, egui::Key::F5),
    (
        Item::Network(operations::Kind::Fetch),
        egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT),
        egui::Key::F,
    ),
    (
        Item::Network(operations::Kind::Pull),
        egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT),
        egui::Key::L,
    ),
    (
        Item::Network(operations::Kind::Push),
        egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT),
        egui::Key::P,
    ),
    (
        Item::Stash,
        egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT),
        egui::Key::H,
    ),
    (
        Item::Branch,
        egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT),
        egui::Key::B,
    ),
    (
        Item::Tag,
        egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT),
        egui::Key::G,
    ),
    (
        Item::Tool("Explorer"),
        egui::Modifiers::CTRL.plus(egui::Modifiers::ALT),
        egui::Key::O,
    ),
    (
        Item::Tool("Bash"),
        egui::Modifiers::CTRL.plus(egui::Modifiers::ALT),
        egui::Key::T,
    ),
];

fn shortcut_text(ctx: &egui::Context, modifiers: egui::Modifiers, key: egui::Key) -> String {
    ctx.format_shortcut(&egui::KeyboardShortcut::new(modifiers, key))
}

impl Workspace {
    pub(super) fn repository_form_open(&self) -> bool {
        self.operations.modal_open() || self.remotes.is_open() || self.branches.is_open()
            || self.repository_dialog.is_some() || self.rebase_editor.is_some()
    }

    pub(super) fn repository_menu_unavailable(&self, item: Item) -> Option<&'static str> {
        let Some(tab) = self.tabs.get(self.selected) else {
            return Some("RepositorySelectFirst");
        };
        if matches!(item, Item::Refresh) {
            return None;
        }
        if tab.view.identity_blocked {
            return Some("IdentityChanged");
        }
        if matches!(item, Item::Tool(_)) {
            return None;
        }
        if self.git.is_none() {
            return Some("GitErrorMissingGit");
        }
        // The menu row and its shortcut wait while any transfer waits or runs here.
        if let Item::Network(kind) = item {
            let action = operations::NetworkAction::from(kind);
            if self.operations.running(action, &tab.path) {
                return Some(action.running_key());
            }
            if self.operations.busy(action, &tab.path) {
                return Some("NetworkBusyOther");
            }
        }
        let Some(snapshot) = tab.history.as_ref().map(|history| &history.snapshot) else {
            return if matches!(item, Item::Network(_) | Item::Branch) {
                None
            } else {
                Some("HistoryLoading")
            };
        };
        if !snapshot.operations.is_empty() {
            if matches!(item, Item::Bisect) && snapshot.operations == ["bisect"] {
                return None;
            }
            if !matches!(item, Item::Network(operations::Kind::Fetch)) {
                return Some("ActionSequence");
            }
        }
        if matches!(item, Item::UndoLastCommit) {
            if tab.loading || tab.view.stale {
                return Some("HistoryLoading");
            }
            let Some(head) = snapshot.head.as_ref().filter(|_| snapshot.branch.is_some()) else {
                return Some("HistoryResetNeedsBranch");
            };
            if tab.rows.as_ref().and_then(|rows| rows.commit(head)).is_some_and(|commit| commit.parents.is_empty()) {
                return Some("HistoryUndoNoParent");
            }
        }
        if matches!(item, Item::PruneWorktrees) {
            // The menu reads the sidebar's cached worktree list; it never asks Git.
            match self.prunable_worktrees() {
                None => return Some("HistoryLoading"),
                Some(targets) if targets.is_empty() => return Some("WorktreePruneNothing"),
                Some(_) => {}
            }
        }
        // The last background check found no local LFS objects: nothing to prune.
        if matches!(item, Item::LfsPrune)
            && self.settings.repository_lfs_check(&tab.path).is_some_and(|record| record.on_disk == 0)
        {
            return Some("LfsPruneNoObjects");
        }
        if matches!(item, Item::Network(_) | Item::LfsFetch | Item::LfsPull)
            && snapshot.remotes.is_empty()
        {
            return Some("RepositoryNeedRemote");
        }
        if matches!(
            item,
            Item::Stash
                | Item::Tag
                | Item::Worktree
                | Item::Bisect
                | Item::FlowInit
                | Item::Feature(_)
                | Item::LfsFetch
                | Item::LfsPull
        ) && snapshot.head.is_none()
        {
            return Some("RepositoryNeedCommit");
        }
        None
    }

    pub(super) fn repository_shortcuts(&mut self, ctx: &egui::Context) {
        for &(item, modifiers, key) in SHORTCUTS {
            if ctx.input_mut(|input| input.consume_key(modifiers, key)) {
                self.invoke_repository_item(item, ctx);
                break;
            }
        }
    }

    fn repository_row(&mut self, ui: &mut egui::Ui, item: Item) {
        let unavailable = self.repository_menu_unavailable(item);
        let shortcut = SHORTCUTS
            .iter()
            .find(|(candidate, _, _)| candidate.label() == item.label())
            .map(|&(_, modifiers, key)| shortcut_text(ui.ctx(), modifiers, key));
        let response = context_menu::icon_item(
            ui,
            item.icon(),
            strings::text(item.label()),
            shortcut.as_deref(),
            unavailable.is_none(),
        );
        let response = if let Some(hint) = unavailable {
            response.on_disabled_hover_text(strings::text(hint))
        } else {
            response
        };
        if response.clicked() {
            self.invoke_repository_item(item, ui.ctx());
        }
    }

    /// Order: view, network, stashes and recovery, create, tools, settings, then Undo Last
    /// Commit last because it rewrites history.
    pub(super) fn repository_menu(&mut self, ui: &mut egui::Ui) {
        use operations::Kind;
        self.repository_row_filter(ui);
        self.repository_row(ui, Item::Refresh);
        context_menu::separator(ui);
        for item in [Kind::Fetch, Kind::Pull, Kind::Push] {
            self.repository_row(ui, Item::Network(item));
        }
        context_menu::separator(ui);
        self.repository_row(ui, Item::Stash);
        self.repository_row_stashes(ui);
        self.repository_row_reflog(ui);
        context_menu::separator(ui);
        for item in [Item::Branch, Item::Tag, Item::Worktree, Item::PruneWorktrees] {
            self.repository_row(ui, item);
        }
        context_menu::separator(ui);
        context_menu::submenu(ui, strings::text("RepositoryGitFlow"), true, |ui| {
            for item in [Item::FlowInit, Item::Feature(false), Item::Feature(true)] {
                self.repository_row(ui, item);
            }
        });
        context_menu::submenu(ui, strings::text("RepositoryGitLfs"), true, |ui| {
            for item in [
                Item::LfsInstall,
                Item::LfsFetch,
                Item::LfsPull,
                Item::LfsPrune,
                Item::LfsPattern(true),
                Item::LfsPattern(false),
            ] {
                self.repository_row(ui, item);
            }
        });
        self.repository_row(ui, Item::Patch);
        self.repository_row(ui, Item::Bisect);
        context_menu::separator(ui);
        self.repository_row(ui, Item::Tool("Explorer"));
        self.repository_row(ui, Item::Tool("Bash"));
        context_menu::separator(ui);
        let tab = self.tabs.get(self.selected);
        self.remotes.menu(
            ui,
            tab.and_then(|tab| tab.history.as_ref())
                .map(|history| &history.snapshot),
            tab.map(|tab| &tab.remotes),
            None,
        );
        let selected = self.tabs.get(self.selected).map(|tab| tab.id);
        if context_menu::icon_item(ui, workspace_style::MenuIcon::item("RepoSettingsMenu"), strings::text("RepoSettingsMenu"), None, selected.is_some())
            .clicked()
            && let Some(id) = selected
        {
            self.open_repository_settings(id, ui.ctx());
        }
        if context_menu::item(ui, strings::text("ChooseGit"), None, self.can_choose_git())
            .on_disabled_hover_text(strings::text("RustGitSelectionBusy"))
            .clicked()
        {
            self.choose_git(ui.ctx());
        }
        context_menu::separator(ui);
        self.repository_row(ui, Item::UndoLastCommit);
    }

    /// Filter opens the History filter bar; Ctrl+F does the same from History.
    fn repository_row_filter(&mut self, ui: &mut egui::Ui) {
        let keys = shortcut_text(ui.ctx(), egui::Modifiers::CTRL, egui::Key::F);
        if context_menu::icon_item(
            ui,
            Some(MenuIcon::glyph(workspace_style::icon::FUNNEL)),
            strings::text("RepositoryFilter"),
            Some(&keys),
            self.tabs.get(self.selected).is_some(),
        )
        .on_disabled_hover_text(strings::text("RepositorySelectFirst"))
        .clicked()
        {
            self.open_history_filter();
        }
    }

    fn repository_row_stashes(&mut self, ui: &mut egui::Ui) {
        let available = self.git.is_some()
            && self
                .tabs
                .get(self.selected)
                .is_some_and(|tab| tab.history.is_some() && !tab.view.identity_blocked);
        if context_menu::icon_item(ui, MenuIcon::action("Stashes"), strings::text("Stashes"), None, available)
            .on_disabled_hover_text(strings::text("RepositorySelectFirst"))
            .clicked()
        {
            self.open_stashes(None);
        }
    }

    pub(super) fn invoke_repository_item(&mut self, item: Item, ctx: &egui::Context) {
        if self.repository_menu_unavailable(item).is_some() {
            return;
        }
        let tab = &self.tabs[self.selected];
        match item {
            Item::Refresh => self.refresh(ctx),
            Item::UndoLastCommit => {
                if let Some(history) = &tab.history {
                    self.branches.confirm_undo_last(&history.snapshot);
                }
            }
            Item::Network(kind) => self.operations.open_network_options(
                kind,
                &tab.path,
                tab.history.as_ref().map(|history| &history.snapshot),
                &self.settings,
                &self.scheduler,
                ctx,
            ),
            Item::Branch => {
                self.operations
                    .defer_new_branch(&tab.path, &self.settings, &self.scheduler, ctx)
            }
            Item::Tool(kind) => {
                let path = tab.path.clone();
                self.open_tool(kind, path, ctx);
            }
            Item::PruneWorktrees => {
                if let (Some(history), Some(targets)) = (&tab.history, self.prunable_worktrees())
                    && self.repository_dialog.is_none()
                {
                    self.repository_dialog = Some(Dialog::review(
                        history.snapshot.clone(),
                        crate::management::Review::PruneWorktrees(targets),
                    ));
                }
            }
            _ => {
                let Some(history) = &tab.history else {
                    return;
                };
                let snapshot = &history.snapshot;
                let action = match item {
                    Item::LfsInstall => Some(Action::LfsInstall),
                    Item::LfsFetch => Some(Action::LfsFetch),
                    Item::LfsPull => Some(Action::LfsPull),
                    Item::LfsPrune => Some(Action::LfsPrune),
                    _ => None,
                };
                if let Some(action) = action
                    && let Some(git) = self.git.clone()
                {
                    self.operations.submit_repository_action(
                        item.label(),
                        action,
                        snapshot,
                        git,
                        &self.scheduler,
                        ctx,
                    );
                } else if self.repository_dialog.is_none() {
                    self.repository_dialog =
                        Some(Dialog::new(item, snapshot.clone(), tab.selected.as_deref()));
                }
            }
        }
    }

    pub(super) fn show_repository_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.repository_dialog.take() else {
            return;
        };
        if let Some(submission) = dialog.show(
            ctx,
            &self.read_workers,
            !self.closing && !self.operations.authentication_open(),
        ) {
            let label = dialog
                .review
                .as_ref()
                .map_or(dialog.item.label(), |review| review.activity_label());
            if let Some(git) = self.git.clone() {
                match submission {
                    Submission::Repository(action) => self.operations.submit_repository_action(
                        label,
                        action,
                        &dialog.snapshot,
                        git,
                        &self.scheduler,
                        ctx,
                    ),
                    Submission::Network { action, target } => {
                        self.operations.submit_tag(
                            label,
                            action,
                            target,
                            &dialog.snapshot,
                            git,
                            &self.scheduler,
                            ctx,
                        );
                    }
                    Submission::Stash(action) => {
                        self.operations.submit_stash(
                            dialog.item.label(),
                            action,
                            &dialog.snapshot,
                            git,
                            &self.scheduler,
                            ctx,
                        );
                    }
                    Submission::Submodule(action) => {
                        self.operations.submit_submodule(action, &dialog.snapshot, git, &self.scheduler, ctx);
                    }
                    Submission::SubmoduleChange(change) => {
                        self.operations.submit_submodule_change(change, &dialog.snapshot, git, &self.scheduler, ctx);
                    }
                }
            }
        } else if dialog.open {
            self.repository_dialog = Some(dialog);
        }
    }
}

enum Submission {
    Repository(Action),
    Stash(shovel_core::stashes::Action),
    Submodule(shovel_core::submodules::Action),
    SubmoduleChange(shovel_core::submodules::Change),
    /// A tag deletion that also deletes the remote tag.
    Network {
        action: shovel_core::network::Action,
        target: String,
    },
}

pub(super) struct Dialog {
    item: Item,
    snapshot: Snapshot,
    open: bool,
    name: String,
    detail: String,
    destination: String,
    target: String,
    fixed_commit: Option<shovel_core::git::Commit>,
    patch_parent: Option<String>,
    include_untracked: bool,
    picker: Option<mpsc::Receiver<Option<PathBuf>>>,
    /// A tag or worktree review in place of the form.
    review: Option<crate::management::Review>,
}

impl Dialog {
    pub(super) fn at_commit(
        snapshot: Snapshot,
        commit: shovel_core::git::Commit,
        branch: bool,
    ) -> Self {
        let mut dialog = Self::new(
            if branch { Item::Branch } else { Item::Tag },
            snapshot,
            Some(&commit.hash),
        );
        dialog.fixed_commit = Some(commit);
        dialog
    }
    /// The New worktree form for `branch` at `target`: `refs/heads/<branch>` checks out
    /// that branch, a remote-tracking branch creates `branch` tracking it.
    pub(super) fn worktree_for(snapshot: Snapshot, branch: &str, target: &str) -> Self {
        let mut dialog = Self::new(Item::Worktree, snapshot, Some(target));
        branch.clone_into(&mut dialog.name);
        dialog
    }
    pub(super) fn review(snapshot: Snapshot, review: crate::management::Review) -> Self {
        let mut dialog = Self::new(review.item(), snapshot, None);
        dialog.review = Some(review);
        dialog
    }
    /// The Add submodule form: URL, path inside the repository, optional branch.
    pub(super) fn add_submodule(snapshot: Snapshot) -> Self {
        let mut dialog = Self::new(Item::AddSubmodule, snapshot, None);
        dialog.target.clear();
        dialog
    }
    pub(super) fn export_patch(
        snapshot: Snapshot,
        hash: &str,
        parent: Option<String>,
        ctx: &egui::Context,
        workers: &read_workers::Workers,
    ) -> Self {
        let mut dialog = Self::new(Item::ExportPatch, snapshot, Some(hash));
        dialog.patch_parent = parent;
        dialog.browse(ctx, workers);
        dialog
    }
    fn new(item: Item, snapshot: Snapshot, selection: Option<&str>) -> Self {
        let target = selection
            .or(snapshot.head.as_deref())
            .unwrap_or_default()
            .to_owned();
        let (name, detail) = if matches!(item, Item::FlowInit) {
            let production = ["main", "master"].into_iter().find(|name| {
                snapshot
                    .references
                    .iter()
                    .any(|r| r.name == format!("refs/heads/{name}"))
            });
            (
                production
                    .or(snapshot.branch.as_deref())
                    .unwrap_or_default()
                    .to_owned(),
                "develop".to_owned(),
            )
        } else {
            (String::new(), String::new())
        };
        Self {
            item,
            snapshot,
            target,
            fixed_commit: None,
            patch_parent: None,
            open: true,
            name,
            detail,
            destination: String::new(),
            include_untracked: false,
            picker: None,
            review: None,
        }
    }

    pub(super) fn picking(&self) -> bool {
        self.picker.is_some()
    }

    fn browse(&mut self, ctx: &egui::Context, workers: &read_workers::Workers) {
        let item = self.item;
        let (sender, receiver) = mpsc::channel();
        let lease = workers.start_required();
        let ctx = ctx.clone();
        let root = self.snapshot.worktree.clone();
        let filename = format!("{}.patch", self.target.chars().take(12).collect::<String>());
        let picker = crate::file_picker::owned(rfd::FileDialog::new().set_directory(root));
        // Windows shows a filter's name as given, so it names the extensions it lists.
        let (apply_filter, export_filter) = (strings::text("RustPatchDiffFilter"), strings::text("RustPatchFilter"));
        self.picker = Some(receiver);
        thread::spawn(move || {
            let _lease = lease;
            let result = match item {
                Item::Patch => picker
                    .add_filter(apply_filter, &["patch", "diff"])
                    .pick_file(),
                Item::ExportPatch => picker
                    .add_filter(export_filter, &["patch"])
                    .set_file_name(filename)
                    .save_file(),
                _ => picker.pick_folder(),
            };
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    fn show(
        &mut self,
        ctx: &egui::Context,
        workers: &read_workers::Workers,
        enabled: bool,
    ) -> Option<Submission> {
        if matches!(self.item, Item::ExportPatch) {
            let result = self.picker.as_ref()?.try_recv();
            if matches!(result, Err(mpsc::TryRecvError::Empty)) {
                return None;
            }
            self.picker = None;
            self.open = false;
            let path = result.ok().flatten()?;
            return Some(Submission::Repository(Action::ExportPatch {
                commit: self.target.clone(),
                parent: self.patch_parent.take(),
                destination: path,
            }));
        }
        if let Some(picker) = &self.picker {
            match picker.try_recv() {
                Ok(result) => {
                    if let Some(path) = result {
                        self.destination = path.to_string_lossy().into_owned();
                    }
                    self.picker = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.picker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(review) = &mut self.review {
            let snapshot = &self.snapshot;
            let ((request, cancelled), closed) = workspace_style::show_dialog(
                ctx,
                egui::Id::unique(("repository-review", review.title())),
                &strings::text(review.title()),
                470.,
                enabled,
                true,
                |ui| review.show(ui, snapshot),
            );
            self.open = !closed && !cancelled && request.is_none();
            return request.map(|request| match request {
                crate::management::Submission::Local(action) => Submission::Repository(action),
                crate::management::Submission::Network { action, target } => {
                    Submission::Network { action, target }
                }
                crate::management::Submission::Submodule(action) => Submission::Submodule(action),
            });
        }
        let mut dismissed = false;
        let mut submission = None;
        // Enter in the form's last field runs its command, as the button does.
        let mut entered = false;
        let is_bisecting = self.snapshot.operations == ["bisect"];
        let title = strings::text(self.item.label());
        let (_, closed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("repository-command"),
            &title,
            430.,
            enabled && !self.picking(),
            !self.picking(),
            |ui| {
                workspace_style::dialog_body(ui, |ui| {
                    let path = self.snapshot.worktree.to_string_lossy();
                    ui.add(egui::Label::new(path.as_ref()).truncate());
                    if let Some(commit) = &self.fixed_commit {
                        history_review::commit_card(ui, commit, &self.snapshot);
                    }
                    match self.item {
                        Item::Stash => {
                            field(ui, "StashMessage", &mut self.detail, &mut entered);
                            workspace_style::dialog_checkbox(
                                ui,
                                &mut self.include_untracked,
                                strings::text("RepositoryIncludeUntracked"),
                            );
                        }
                        Item::Branch => {
                            field(ui, "RepositoryBranchName", &mut self.name, &mut entered);
                        }
                        Item::Tag => {
                            field(ui, "RepositoryTagName", &mut self.name, &mut entered);
                            if self.fixed_commit.is_none() {
                                field(ui, "RepositoryRevision", &mut self.target, &mut entered);
                            }
                            field(ui, "RepositoryTagMessage", &mut self.detail, &mut entered);
                        }
                        Item::Worktree => {
                            field(ui, "RepositoryBranchName", &mut self.name, &mut entered);
                            field(ui, "RepositoryRevision", &mut self.target, &mut entered);
                            field(ui, "RepositoryWorktreePath", &mut self.destination, &mut entered);
                        }
                        Item::Patch => field(ui, "RepositoryPatchPath", &mut self.destination, &mut entered),
                        Item::FlowInit => {
                            field(ui, "RepositoryProductionBranch", &mut self.name, &mut entered);
                            field(ui, "RepositoryDevelopmentBranch", &mut self.detail, &mut entered);
                        }
                        Item::Feature(_) => field(ui, "RepositoryFeatureName", &mut self.name, &mut entered),
                        Item::LfsPattern(_) => field(ui, "RepositoryLfsPattern", &mut self.name, &mut entered),
                        Item::AddSubmodule => {
                            field(ui, "SubmoduleUrl", &mut self.name, &mut entered);
                            field(ui, "SubmodulePath", &mut self.destination, &mut entered);
                            field(ui, "SubmoduleBranch", &mut self.detail, &mut entered);
                            ui.add(egui::Label::new(strings::text("SubmoduleAddExplanation")).wrap());
                        }
                        Item::Bisect if !is_bisecting => {
                            field(ui, "RepositoryGoodRevision", &mut self.name, &mut entered);
                            field(ui, "RepositoryBadRevision", &mut self.target, &mut entered);
                        }
                        _ => {}
                    }
                    if matches!(self.item, Item::Patch | Item::Worktree)
                        && ui.button(strings::text("InitBrowse")).clicked()
                    {
                        self.browse(ctx, workers);
                    }
                });
                workspace_style::dialog_footer(ui, |ui| {
                    if is_bisecting {
                        for (key, step) in [
                            ("RepositoryBisectReset", Bisect::Reset),
                            ("RepositoryBisectSkip", Bisect::Skip),
                            ("RepositoryBisectBad", Bisect::Bad),
                            ("RepositoryBisectGood", Bisect::Good),
                        ] {
                            if ui.button(strings::text(key)).clicked() {
                                submission = Some(Submission::Repository(Action::Bisect(step)));
                            }
                        }
                    } else if ui
                        .add_enabled(
                            self.submission_ready(),
                            egui::Button::new(strings::text(self.submit_label())),
                        )
                        .clicked()
                        || entered && self.submission_ready()
                    {
                        submission = self.submission();
                    }
                    let cancel = ui.button(strings::text("Cancel"));
                    // A form without fields starts on Cancel, never on its command.
                    workspace_style::dialog_initial_focus(ui, (), &[&cancel]);
                    dismissed = cancel.clicked();
                });
            },
        );
        self.open = (!closed && !dismissed) || self.picking();
        submission
    }

    fn submit_label(&self) -> &'static str {
        match self.item {
            Item::Stash => "ActionTitleStashCreate",
            Item::Branch | Item::Tag | Item::Worktree => "RepositoryCreate",
            Item::Patch => "RepositoryApply",
            Item::Bisect | Item::Feature(false) => "RepositoryStart",
            Item::Feature(true) => "RepositoryMergeFeature",
            Item::FlowInit => "RepositoryConfigure",
            Item::LfsPattern(true) => "FileLfsTrack",
            Item::LfsPattern(false) => "FileLfsUntrack",
            Item::AddSubmodule => "SubmoduleAddConfirm",
            _ => self.item.label(),
        }
    }

    fn submission_ready(&self) -> bool {
        let named = !self.name.trim().is_empty();
        let target = !self.target.trim().is_empty();
        let path = PathBuf::from(self.destination.trim()).is_absolute();
        match self.item {
            Item::Stash => true,
            Item::Branch | Item::Tag | Item::Bisect => named && target,
            Item::Worktree => named && target && path,
            Item::Patch => path,
            Item::FlowInit => {
                named && !self.detail.trim().is_empty() && self.name.trim() != self.detail.trim()
            }
            Item::Feature(_) | Item::LfsPattern(_) => named,
            // A path inside the repository, never an absolute one.
            Item::AddSubmodule => named && !self.destination.trim().is_empty() && !path,
            _ => false,
        }
    }

    fn submission(&self) -> Option<Submission> {
        let name = self.name.trim().to_owned();
        let target = self.target.trim().to_owned();
        let path = PathBuf::from(self.destination.trim());
        let action = match self.item {
            Item::Stash => {
                return Some(Submission::Stash(shovel_core::stashes::Action::Create {
                    message: self.detail.clone(),
                    include_untracked: self.include_untracked,
                }));
            }
            Item::Branch => Action::BranchAt { name, target },
            Item::Tag => Action::Tag {
                name,
                target,
                message: self.detail.clone(),
            },
            Item::Worktree => Action::Worktree {
                path,
                branch: name,
                target,
            },
            Item::Patch => Action::Patch(path),
            Item::Bisect => Action::BisectStart {
                good: name,
                bad: target,
            },
            Item::FlowInit => Action::FlowInit {
                production: name,
                development: self.detail.trim().to_owned(),
            },
            Item::Feature(finish) => Action::Feature { name, finish },
            Item::LfsPattern(track) => Action::LfsPattern {
                pattern: name,
                track,
            },
            Item::AddSubmodule => {
                return Some(Submission::SubmoduleChange(shovel_core::submodules::Change::Add {
                    url: name,
                    path: self.destination.trim().to_owned(),
                    branch: self.detail.trim().to_owned(),
                }));
            }
            _ => return None,
        };
        Some(Submission::Repository(action))
    }
}

/// A labelled text field; the dialog's first field takes initial focus. `entered` says
/// whether Enter was pressed in it: each field overwrites it, so the last field's answer
/// is the one left.
fn field(ui: &mut egui::Ui, label: &str, value: &mut String, entered: &mut bool) {
    let label = ui.label(strings::text(label));
    let field = crate::workspace_style::text_field(
        ui,
        egui::TextEdit::singleline(value)
                .desired_width(f32::INFINITY)
                .char_limit(4096),
        )
        .labelled_by(label.id);
    workspace_style::dialog_initial_focus(ui, (), &[&field]);
    *entered = workspace_style::field_entered(ui, &field);
}

pub(super) fn open_help(ctx: &egui::Context, key: &'static str) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(("help-open", key)), true));
}

pub(super) fn show_help(ctx: &egui::Context) {
    for key in ["HelpShortcuts", "HelpReleaseNotes"] {
        let id = egui::Id::unique(("help-open", key));
        if !ctx.data(|data| data.get_temp::<bool>(id).unwrap_or(false)) {
            continue;
        }
        let mut open = true;
        let title = strings::text(key);
        let window = egui::Window::new(&title)
            .id(egui::Id::unique(("help-window", key)))
            .collapsible(false)
            .default_pos(ctx.content_rect().center() - egui::vec2(300., 205.))
            .default_size(
                (ctx.content_rect().size() - egui::vec2(40., 70.)).min(egui::vec2(650., 470.)),
            );
        crate::workspace_style::show_closable_window(ctx, window, &title, &mut open, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if key == "HelpShortcuts" {
                        egui::Grid::new("workspace-shortcuts")
                            .spacing([36., 10.])
                            .striped(true)
                            .show(ui, |ui| {
                                for &(item, modifiers, key) in SHORTCUTS {
                                    ui.label(strings::text(item.label()));
                                    ui.monospace(shortcut_text(ctx, modifiers, key));
                                    ui.end_row();
                                }
                                for (label, keys) in [
                                    ("HelpNextTab", "Ctrl+Tab"),
                                    ("HelpPreviousTab", "Ctrl+Shift+Tab"),
                                    ("CloseTab", "Ctrl+W"),
                                    ("HelpHistoryNewest", "Home"),
                                    ("HelpHistorySelectCommit", "↑ / ↓"),
                                    ("HelpHistorySwitchRepository", "← / →"),
                                    ("Commit", "Ctrl+Enter"),
                                    ("HelpCommitPush", "Ctrl+Shift+Enter"),
                                    ("HelpStageAll", "Shift"),
                                ] {
                                    ui.label(strings::text(label));
                                    ui.monospace(keys);
                                    ui.end_row();
                                }
                            });
                    } else {
                        let mut releases = 0;
                        for line in include_str!("../../../CHANGELOG.md").lines() {
                            if let Some(title) = line.strip_prefix("## ") {
                                if releases == 12 {
                                    break;
                                }
                                if releases != 0 {
                                    ui.separator();
                                }
                                releases += 1;
                                ui.heading(title);
                            } else if releases > 0 && !line.trim().is_empty() {
                                ui.add(egui::Label::new(line).selectable(true).wrap());
                            }
                        }
                    }
                });
        });
        if !open {
            ctx.data_mut(|data| data.remove::<bool>(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history_view::tests::{Fixture, wait},
        workspace_interaction_tests::{frame, sidebar_click, workspace},
    };

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn tag_shortcut_captures_its_owner_across_tab_selection() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut empty = workspace();
        empty.tabs.clear();
        assert_eq!(
            empty.repository_menu_unavailable(Item::Tag),
            Some("RepositorySelectFirst")
        );

        let first = Fixture::new();
        let second = Fixture::new();
        let mut app = first.app(&ctx);
        let modifiers = egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT);
        let input = vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key: egui::Key::G,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ];
        frame(&ctx, &mut app, input).drop_without_applying_deltas();
        {
            use crate::dialog_keyboard_tests::{assert_reading_order, focused, from_close, names, tab_cycle};
            let mut render = |events| frame(&ctx, &mut app, events);
            let name = strings::text("RepositoryTagName");
            assert_eq!(focused(&mut render).unwrap().name, name, "the first field has focus");
            let cycle = from_close(tab_cycle(&mut render));
            assert_eq!(names(&cycle)[1], name);
            assert_eq!(names(&cycle).last(), Some(&strings::text("Cancel").as_str()));
            assert_reading_order(&cycle);
        }
        let dialog = app
            .repository_dialog
            .as_mut()
            .expect("tag shortcut opened its form");
        assert_eq!(dialog.snapshot.worktree, first.root);
        dialog.name = "keyboard-menu-tag".into();
        app.open(second.root.clone(), &ctx);
        wait(&mut app, &ctx);
        sidebar_click(
            &ctx,
            &mut app,
            &strings::text("RepositoryCreate"),
            egui::PointerButton::Primary,
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            app.receive(&ctx);
            if !app.scheduler.has_accepted_work() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            first.command(&["tag", "--list", "keyboard-menu-tag"], &[]),
            "keyboard-menu-tag"
        );
        assert!(
            second
                .command(&["tag", "--list", "keyboard-menu-tag"], &[])
                .is_empty()
        );
        assert_eq!(app.recent_repositories()[0], second.root);
    }
}
