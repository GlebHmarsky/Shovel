//! A file menu owns one immutable selection. Opening/confirming it uses only the
//! displayed snapshot; execution and required validation belong to the worker.
use super::*;
use shovel_core::{
    file_rules::{self, Action as RuleAction, Scope, Target},
    files, operation,
};

#[derive(Clone)]
pub(super) struct Selection {
    pub context: Arc<Context>,
    pub entries: Vec<Change>,
}
pub(super) struct Menu {
    pub selected: Selection,
    pub entry: Change,
    pub position: egui::Pos2,
    pub layer: egui::LayerId,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FileAction {
    Discard,
    Stash,
    ExternalDiff,
    Rules(RuleAction),
    /// Ignore rules written to a chosen file of this scope.
    Ignore(RuleAction, Scope),
}
impl FileAction {
    pub(super) fn phase(self) -> &'static str {
        match self {
            Self::Discard => "CommitPhaseDiscard",
            Self::Stash => "CommitPhaseStashFiles",
            Self::ExternalDiff => "CommitPhaseExternalDiff",
            Self::Rules(action) | Self::Ignore(action, _) => match action {
                RuleAction::IgnorePaths => "CommitPhaseIgnoreFiles",
                RuleAction::IgnoreExtensions => "CommitPhaseIgnoreExtension",
                RuleAction::LfsTrack => "CommitPhaseLfsTrack",
                RuleAction::LfsUntrack => "CommitPhaseLfsUntrack",
            },
        }
    }
    fn succeeded(self) -> &'static str {
        match self {
            Self::Discard => "CommitSucceededDiscard",
            Self::Stash => "CommitSucceededStashFiles",
            Self::ExternalDiff => "CommitSucceededExternalDiff",
            // Exclude files are never staged, so there is nothing to review in Local Changes.
            Self::Ignore(_, Scope::Exclude | Scope::Global) => "CommitSucceededIgnoreLocal",
            Self::Rules(action) | Self::Ignore(action, _) => match action {
                RuleAction::IgnorePaths => "CommitSucceededIgnoreFiles",
                RuleAction::IgnoreExtensions => "CommitSucceededIgnoreExtension",
                RuleAction::LfsTrack => "CommitSucceededLfsTrack",
                RuleAction::LfsUntrack => "CommitSucceededLfsUntrack",
            },
        }
    }
    fn partial(self) -> &'static str {
        match self {
            Self::Discard => "RustDiscardPartial",
            Self::Stash => "RustFileStashPartial",
            Self::ExternalDiff => "RustFileDiffPartial",
            Self::Rules(_) | Self::Ignore(..) => "RustFileRulesPartial",
        }
    }
}
pub(super) struct Confirmation {
    pub selection: Selection,
    pub action: FileAction,
    pub message: String,
    /// The Ignore dialog's rule file choice, in place of a discard or stash review.
    pub ignore: Option<IgnoreForm>,
}
impl Confirmation {
    fn new(selection: Selection, action: FileAction) -> Self {
        Self {
            selection,
            action,
            message: String::new(),
            ignore: None,
        }
    }
}
/// The rule files Ignore can write to, read by a worker when the dialog opens.
pub(super) struct IgnoreForm {
    rules: RuleAction,
    loading: Option<mpsc::Receiver<Result<Vec<Target>, String>>>,
    targets: Vec<Target>,
    error: Option<String>,
    pub choice: usize,
}
impl IgnoreForm {
    fn poll(&mut self) {
        let Some(receiver) = &self.loading else {
            return;
        };
        match receiver.try_recv() {
            Ok(Ok(targets)) => self.targets = targets,
            Ok(Err(error)) => self.error = Some(error),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => self.error = Some(text("ActionReadFailed")),
        }
        self.loading = None;
    }
    pub(super) fn chosen(&self) -> Option<&Target> {
        self.targets.get(self.choice)
    }
}
/// A rule file as the Ignore dialog names it.
fn target_label(target: &Target) -> String {
    let file = target.file.to_string_lossy().replace('/', "\\");
    match target.scope {
        Scope::Root => text("FileIgnoreTargetRoot"),
        Scope::Nested if target.exists => {
            strings::format("FileIgnoreTargetNearest", &[&format!("{}/.gitignore", target.folder)])
        }
        Scope::Nested => strings::format("FileIgnoreTargetFolder", &[&format!("{}/.gitignore", target.folder)]),
        Scope::Exclude => text("FileIgnoreTargetExclude"),
        Scope::Global => strings::format("FileIgnoreTargetGlobal", &[&file]),
    }
}
impl Editor {
    pub(super) fn selected_entries(&self, context: &Context, staged: bool) -> Vec<Change> {
        self.selection
            .iter()
            .filter(|(group, _)| (*group == Group::Staged) == staged && *group != Group::Ignored)
            .filter_map(|(group, path)| context.change(*group, path).cloned())
            .collect()
    }
    pub(super) fn file_selection_current(&self, selection: &Selection) -> bool {
        self.snapshot_error.is_none()
            && self.context.as_ref().is_some_and(|context| {
                let reviewed = &selection.context;
                Arc::ptr_eq(context, reviewed)
                    || context.repository.identity == reviewed.repository.identity
                        && context.repository.head == reviewed.repository.head
                        && context.repository.branch == reviewed.repository.branch
                        && context.repository.operations == reviewed.repository.operations
                        && context.index_stamp == reviewed.index_stamp
                        && context.config_stamp == reviewed.config_stamp
                        && selection
                            .entries
                            .iter()
                            .all(|entry| context.change(entry.group, &entry.path) == Some(entry))
            })
    }
    pub(super) fn begin_file_menu(&mut self, menu: Menu) {
        if self
            .conflict
            .as_ref()
            .is_some_and(|p| p.path != menu.entry.path || menu.entry.group != Group::Conflicted)
        {
            self.conflict = None;
        }
        let key = (menu.entry.group, menu.entry.path.clone());
        if !self.selection.contains(&key) {
            self.selection_anchor = Some(key);
        }
        self.selection = menu
            .selected
            .entries
            .iter()
            .map(|e| (e.group, e.path.clone()))
            .collect();
        self.set_diff_target(menu.entry.clone());
        self.diff_deferred = true;
        self.file_menu = Some(menu);
    }
    fn copy_paths(&self, selection: &Selection, full: bool, ctx: &egui::Context) {
        let paths = selection
            .entries
            .iter()
            .map(|e| {
                if full {
                    working::path(&selection.context.repository.worktree, &e.path)
                        .map(|p| p.to_string_lossy().replace('/', "\\"))
                } else {
                    Ok(e.path.clone())
                }
            })
            .collect::<Result<Vec<_>, working::Error>>();
        if let Ok(paths) = paths {
            ctx.copy_text(paths.join("\r\n"));
        }
    }
    pub(super) fn show_file_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.file_menu.take() else {
            return;
        };
        let current = self.file_selection_current(&menu.selected);
        let enabled = current && !self.action_busy();
        let reason = text(if !current {
            "FileMenuStale"
        } else {
            "CommitWaitForRead"
        });
        let staged = menu.entry.group == Group::Staged;
        // Amend's staged rows can be unstaged, opened and inspected; the rest needs the
        // ordinary Staged list (they compare with the last commit's parent, not HEAD).
        let amend_rows = staged && self.amend_shown().is_some();
        let changes = enabled && !amend_rows;
        let change_reason = if enabled && amend_rows { text("CommitAmendStagedOnly") } else { reason.clone() };
        let can_stage = |entry: &Change| {
            if staged {
                entry.group == Group::Staged
            } else {
                entry.group.can_stage()
            }
        };
        let mut open = true;
        let mut action = None;
        // Order: stage, open and inspect, copy, rules and patches, then Stash and
        // Discard last; hints name the file list's own shortcuts.
        use crate::context_menu::{header, icon_danger_item, icon_item, icon_submenu, item, keys, separator, submenu};
        use crate::workspace_style::MenuIcon;
        // An item labelled by the string `key`, with that key's icon.
        let keyed = |ui: &mut egui::Ui, key: &str, shortcut: Option<&str>, enabled: bool| {
            icon_item(ui, MenuIcon::item(key), text(key), shortcut, enabled)
        };
        use egui::{Key, Modifiers};
        crate::context_menu::popup(egui::Popup::new(
            egui::Id::unique("change-file-menu"),
            ctx.clone(),
            menu.position,
            menu.layer,
        ))
        .open_bool(&mut open)
        .show(|ui| {
            let _column = crate::context_menu::IconColumn::begin(ui);
            let single = menu.selected.entries.len() == 1;
            let count = menu.selected.entries.len();
            header(ui, strings::plural("FileMenuSelection", count as u64, &[&count.to_string()]));
            let deleted = menu.entry.code == 'D';
            let supported = files::supported(&menu.selected.entries);
            let stage_keys = text("FileMenuStageKeys");
            let all_keys = keys(ui.ctx(), Modifiers::SHIFT, Key::Enter);
            let discard_keys = keys(ui.ctx(), Modifiers::NONE, Key::Delete);
            if keyed(
                ui,
                if staged { "CommitUnstage" } else { "CommitStage" },
                Some(&stage_keys),
                self.working_ready() && menu.selected.entries.iter().any(can_stage),
            )
            .on_disabled_hover_text(&reason)
            .clicked()
            {
                action = Some(0);
            }
            if keyed(
                ui,
                if staged { "CommitUnstageAll" } else { "CommitStageAll" },
                Some(&all_keys),
                self.working_ready()
                    && super::file_list::FileList::new(Some(&menu.selected.context), staged)
                        .stageable(staged)
                        .any(|entry| self.file_view.shows(&entry.path)),
            )
            .on_disabled_hover_text(&reason)
            .clicked()
            {
                action = Some(1);
            }
            separator(ui);
            if keyed(ui, "FileMenuOpen", Some(&text("FileMenuOpenKeys")), enabled && single && !deleted)
                .on_hover_text(text("FileMenuOpenHelp"))
                .on_disabled_hover_text(if !enabled {
                    reason.clone()
                } else if !single {
                    text("FileMenuSingle")
                } else {
                    text("FileMenuDeleted")
                })
                .clicked()
            {
                action = Some(12);
            }
            if keyed(ui, "FileMenuExplorer", None, enabled && single)
                .on_hover_text(text("FileMenuExplorerHelp"))
                .on_disabled_hover_text(if !enabled {
                    reason.clone()
                } else {
                    text("FileMenuSingle")
                })
                .clicked()
            {
                action = Some(13);
            }
            if keyed(ui, "FileExternalDiff", None, changes && single && supported)
                .on_hover_text(text("FileDiffToolHelp"))
                .on_disabled_hover_text(if !changes {
                    change_reason.clone()
                } else if !single {
                    text("FileMenuSingle")
                } else {
                    text("FileActionUnsupported")
                })
                .clicked()
            {
                action = Some(6);
            }
            separator(ui);
            for (id, key, available) in [
                (14, "FileHistoryMenu", true),
                (
                    15,
                    "FileBlameMenu",
                    menu.selected.context.repository.head.is_some(),
                ),
            ] {
                if keyed(ui, key, None, enabled && single && available)
                    .on_hover_text(text("FileHistoryHelp"))
                    .on_disabled_hover_text(if !enabled {
                        reason.clone()
                    } else if !single {
                        text("FileMenuSingle")
                    } else {
                        text("FileBlameNoHead")
                    })
                    .clicked()
                {
                    action = Some(id);
                }
            }
            separator(ui);
            let any = !menu.selected.entries.is_empty();
            if keyed(ui, "FileMenuCopy", Some(&text("FileMenuCopyKeys")), any).clicked() {
                action = Some(2);
            }
            if keyed(ui, "FileMenuCopyFull", Some(&text("FileMenuCopyFullKeys")), any).clicked() {
                action = Some(3);
            }
            separator(ui);
            if keyed(ui, "FilePatchMenu", None, changes && supported)
                .on_hover_text(text("FilePatchHelp"))
                .on_disabled_hover_text(if !changes {
                    change_reason.clone()
                } else {
                    text("FileActionUnsupported")
                })
                .clicked()
            {
                action = Some(11);
            }
            let untracked = menu
                .selected
                .entries
                .iter()
                .all(|e| e.group == Group::Untracked);
            icon_submenu(ui, MenuIcon::item("FileIgnoreMenu"), text("FileIgnoreMenu"), enabled && supported && untracked, |ui| {
                if item(ui, text("FileIgnorePaths"), None, true)
                    .on_hover_text(text("FileIgnoreHelp"))
                    .clicked()
                {
                    action = Some(7);
                }
                let extensions = menu
                    .selected
                    .entries
                    .iter()
                    .all(|e| file_rules::extension(&e.path).is_some());
                if item(ui, text("FileIgnoreExtensions"), None, extensions)
                    .on_hover_text(text("FileIgnoreExtensionHelp"))
                    .on_disabled_hover_text(text("FileIgnoreNoExtension"))
                    .clicked()
                {
                    action = Some(8);
                }
            })
            .on_disabled_hover_text(if !enabled {
                reason.clone()
            } else if !supported {
                text("FileActionUnsupported")
            } else {
                text("FileIgnoreTracked")
            });
            submenu(ui, text("FileLfsMenu"), enabled && supported, |ui| {
                if item(ui, text("FileLfsTrack"), None, true)
                    .on_hover_text(text("FileLfsHelp"))
                    .clicked()
                {
                    action = Some(9);
                }
                if item(ui, text("FileLfsUntrack"), None, true)
                    .on_hover_text(text("FileLfsHelp"))
                    .clicked()
                {
                    action = Some(10);
                }
            })
            .on_disabled_hover_text(if !enabled {
                reason.clone()
            } else {
                text("FileActionUnsupported")
            });
            separator(ui);
            let stash_reason = if !supported {
                "FileActionUnsupported"
            } else if menu.selected.context.repository.head.is_none() {
                "StashNeedsCommit"
            } else {
                "ActionSequence"
            };
            if icon_item(
                ui,
                MenuIcon::item("FileStashLabel"),
                strings::format("FileStashLabel", &[&menu.selected.entries.len().to_string()]),
                None,
                changes
                    && supported
                    && menu.selected.context.repository.head.is_some()
                    && menu.selected.context.repository.operations.is_empty(),
            )
            .on_disabled_hover_text(if changes {
                text(stash_reason)
            } else {
                change_reason.clone()
            })
            .clicked()
            {
                action = Some(5);
            }
            if icon_danger_item(
                ui,
                MenuIcon::item("FileDiscardMenu"),
                text("FileDiscardMenu"),
                Some(&discard_keys),
                changes && supported,
            )
            .on_disabled_hover_text(if changes {
                text("FileActionUnsupported")
            } else {
                change_reason.clone()
            })
            .clicked()
            {
                action = Some(4);
            }
        });
        if let Some(action) = action {
            match action {
                0 | 1 => {
                    let entries = if action == 0 {
                        menu.selected
                            .entries
                            .iter()
                            .filter(|entry| can_stage(entry))
                            .cloned()
                            .collect()
                    } else {
                        super::file_list::FileList::new(Some(&menu.selected.context), staged)
                            .stageable(staged)
                            .filter(|entry| self.file_view.shows(&entry.path))
                            .cloned()
                            .collect()
                    };
                    self.submit_captured(
                        if staged {
                            Action::Unstage(entries)
                        } else {
                            Action::Stage(entries)
                        },
                        menu.selected.context.clone(),
                        None,
                        queue::After::Nothing,
                        ctx,
                    );
                }
                2 | 3 => self.copy_paths(&menu.selected, action == 3, ctx),
                4 | 5 => {
                    self.file_confirmation = Some(Confirmation::new(
                        menu.selected.clone(),
                        if action == 4 {
                            FileAction::Discard
                        } else {
                            FileAction::Stash
                        },
                    ))
                }
                6 => self.submit_file_action(
                    Confirmation::new(menu.selected.clone(), FileAction::ExternalDiff),
                    ctx,
                ),
                7 | 8 => self.begin_ignore(
                    menu.selected.clone(),
                    if action == 7 { RuleAction::IgnorePaths } else { RuleAction::IgnoreExtensions },
                    ctx,
                ),
                9 | 10 => self.submit_file_action(
                    Confirmation::new(
                        menu.selected.clone(),
                        FileAction::Rules(if action == 9 {
                            RuleAction::LfsTrack
                        } else {
                            RuleAction::LfsUntrack
                        }),
                    ),
                    ctx,
                ),
                11 => self.begin_patch(menu.selected.clone(), ctx),
                12 | 13 => self.begin_shell(menu.selected.clone(), action == 13, ctx),
                14 | 15 => {
                    let inspector = crate::file_history::Inspector::new(
                        menu.selected.context.clone(),
                        menu.selected.entries[0].clone(),
                        self.git.clone(),
                        action == 15,
                    )
                    .with_read_workers(self.read_workers.clone());
                    if let Some(previous) = self.inspector.take()
                        && previous.open
                    {
                        self.additional_inspectors.push(previous);
                    }
                    self.inspector = Some(inspector);
                    ctx.request_repaint();
                }
                _ => unreachable!(),
            }
            open = false;
        }
        if open {
            self.file_menu = Some(menu);
        }
    }
    /// Opens the Ignore dialog; a worker finds the rule files it offers.
    pub(super) fn begin_ignore(&mut self, selection: Selection, rules: RuleAction, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        let lease = self.read_workers.start_required();
        let (git, context, paths, repaint) = (
            self.git.clone(),
            selection.context.clone(),
            files::paths(&selection.entries),
            ctx.clone(),
        );
        thread::spawn(move || {
            let _lease = lease;
            let result = git
                .ignore_targets(&context, &paths, &Cancellation::default())
                .map_err(|e| text(&e.code()));
            let _ = sender.send(result);
            repaint.request_repaint();
        });
        let mut confirmation = Confirmation::new(selection, FileAction::Ignore(rules, Scope::Root));
        confirmation.ignore = Some(IgnoreForm {
            rules,
            loading: Some(receiver),
            targets: vec![],
            error: None,
            choice: 0,
        });
        self.file_confirmation = Some(confirmation);
    }
    fn show_ignore_confirmation(&mut self, ctx: &egui::Context, mut confirmation: Confirmation) {
        let current = self.file_selection_current(&confirmation.selection);
        let busy = self.action_busy();
        let paths = files::paths(&confirmation.selection.entries);
        let Some(form) = confirmation.ignore.as_mut() else {
            return;
        };
        form.poll();
        // The review opens once its rule files are found, or after a short wait.
        let dialog = egui::Id::unique("ignore-files");
        let ready = form.loading.is_none();
        if !crate::workspace_style::review_dialog_ready(ctx, dialog, ready) {
            self.file_confirmation = Some(confirmation);
            return;
        }
        let mut accept = false;
        let mut cancel = false;
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx,
            dialog,
            &text("FileIgnoreTitle"),
            480.,
            true,
            true,
            |ui| {
                crate::workspace_style::dialog_body(ui, |ui| {
                    let wrap = |ui: &mut egui::Ui, line: String| {
                        ui.add(egui::Label::new(line).wrap());
                    };
                    ui.label(text("FileIgnoreTargetHeading"));
                    if let Some(error) = &form.error {
                        wrap(ui, error.clone());
                    } else if form.loading.is_some() {
                        crate::workspace_style::dialog_pending_line(ui, text("FileIgnoreTargetsLoading"));
                    }
                    for (index, target) in form.targets.iter().enumerate() {
                        ui.radio_value(&mut form.choice, index, target_label(target))
                            .on_hover_text(target.file.to_string_lossy().replace('/', "\\"));
                    }
                    if let Some(target) = form.targets.get(form.choice) {
                        ui.add_space(4.);
                        // Who the rule affects, in one line.
                        wrap(ui, text(match target.scope {
                            Scope::Root | Scope::Nested => "FileIgnoreShared",
                            Scope::Exclude => "FileIgnoreClone",
                            Scope::Global => "FileIgnoreGlobal",
                        }));
                        match file_rules::ignore_rules(&paths, form.rules, &target.folder) {
                            Ok(rules) => {
                                ui.label(text("FileIgnoreRulesHeading"));
                                egui::ScrollArea::vertical()
                                    .id_salt("ignore-rules")
                                    .max_height(120.)
                                    .show(ui, |ui| {
                                        for rule in &rules {
                                            ui.add(egui::Label::new(egui::RichText::new(rule).monospace()).truncate());
                                        }
                                    });
                            }
                            Err(error) => wrap(ui, text(&error.code())),
                        }
                    }
                    if !current {
                        ui.label(text("FileMenuStale"));
                    }
                });
                let enabled = current && !busy && form.chosen().is_some();
                crate::workspace_style::dialog_footer(ui, |ui| {
                    let primary = ui.add_enabled(enabled, egui::Button::new(text("FileIgnoreButton")));
                    let dismiss = ui.button(text("ActionCancel"));
                    // Choices that arrive later move focus from Cancel to Ignore.
                    crate::workspace_style::dialog_confirm_focus(ui, "ignore", &primary, &dismiss);
                    accept = primary.clicked();
                    cancel = dismiss.clicked();
                });
            },
        );
        let chosen = form.chosen().map(|target| FileAction::Ignore(form.rules, target.scope));
        if accept || cancel || dismissed {
            if let Some(id) = self.files_focus {
                crate::workspace_style::return_focus(ctx, id);
            }
            if accept && let Some(action) = chosen {
                confirmation.action = action;
                self.submit_file_action(confirmation, ctx);
            }
        } else {
            self.file_confirmation = Some(confirmation);
        }
    }
    pub(super) fn show_file_confirmation(&mut self, ctx: &egui::Context) {
        let Some(mut confirmation) = self.file_confirmation.take() else {
            return;
        };
        if confirmation.ignore.is_some() {
            self.show_ignore_confirmation(ctx, confirmation);
            return;
        }
        let selection = &confirmation.selection;
        let stash = confirmation.action == FileAction::Stash;
        let current = self.file_selection_current(selection);
        let mut accept = false;
        let mut cancel = false;
        let title = text(if stash {
            "FileStashTitle"
        } else {
            "FileDiscardTitle"
        });
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx,
            egui::Id::unique("discard-files"),
            &title,
            460.,
            true,
            true,
            |ui| {
                let field = crate::workspace_style::dialog_body(ui, |ui| {
                    let repository = &selection.context.repository;
                    let root = repository.worktree.to_string_lossy();
                    let root = crate::path_text::PathText::new(ctx, &root);
                    ui.label(text(if stash {
                        "FileStashExplanation"
                    } else {
                        "FileDiscardExplanation"
                    }));
                    crate::path_text::label(
                        ui,
                        root.visual().to_owned(),
                        root.reordered().then(|| root.spoken().to_owned()),
                    );
                    egui::ScrollArea::vertical().max_height(260.).show_rows(
                        ui,
                        19.,
                        selection.entries.len(),
                        |ui, range| {
                            for index in range {
                                let entry = &selection.entries[index];
                                let path = crate::path_text::PathText::new(ctx, &entry.path);
                                let old = entry
                                    .original
                                    .as_ref()
                                    .filter(|_| entry.code == 'R')
                                    .map(|p| crate::path_text::PathText::new(ctx, p));
                                let key = if stash {
                                    "FileStashTarget"
                                } else if entry.group == Group::Untracked
                                    || entry.group == Group::Staged
                                        && selection.context.repository.head.is_none()
                                {
                                    "FileDiscardNewTarget"
                                } else if entry.group == Group::Staged {
                                    "FileDiscardStagedTarget"
                                } else {
                                    "FileDiscardWorktreeTarget"
                                };
                                let message = |path: &str, old: Option<&str>| match old {
                                    Some(old) => strings::format(
                                        key,
                                        &[&strings::format("FileActionPath", &[path, old])],
                                    ),
                                    None => strings::format(key, &[path]),
                                };
                                let reordered =
                                    path.reordered() || old.as_ref().is_some_and(|p| p.reordered());
                                let target =
                                    message(path.visual(), old.as_ref().map(|p| p.visual()));
                                let response = ui
                                    .add(egui::Label::new(&target).truncate());
                                if reordered {
                                    ctx.accesskit_node_builder(response.id, |node| {
                                        node.set_value(message(
                                            path.spoken(),
                                            old.as_ref().map(|p| p.spoken()),
                                        ));
                                    });
                                }
                            }
                        },
                    );
                    if !current {
                        ui.label(text("FileMenuStale"));
                    }
                    stash.then(|| {
                        let label = ui.label(text("StashMessage"));
                        let field = crate::workspace_style::text_field(
                            ui,
                            egui::TextEdit::singleline(&mut confirmation.message)
                                    .char_limit(4096)
                                    .hint_text(text("StashMessage")),
                            )
                            .labelled_by(label.id);
                        if confirmation.message.len() > 4096 || confirmation.message.contains('\0')
                        {
                            ui.label(text("StashMessageLimit"));
                        }
                        field
                    })
                });
                let enabled = current
                    && !self.action_busy()
                    && (!stash
                        || confirmation.message.len() <= 4096
                            && !confirmation.message.contains('\0'));
                crate::workspace_style::dialog_footer(ui, |ui| {
                    let primary = if stash {
                        ui.add_enabled(enabled, egui::Button::new(text("FileStashButton")))
                    } else {
                        crate::workspace_style::danger_button(ui, enabled, text("FileDiscardButton"))
                    };
                    let dismiss = ui.button(text("ActionCancel"));
                    // A stash starts on its message. A discard starts on its red Discard,
                    // so a fresh plain Enter discards (the window drops held and Ctrl+Enter
                    // presses while a review is open); stale targets move focus to Cancel.
                    match &field {
                        Some(field) => {
                            crate::workspace_style::dialog_initial_focus(ui, "stash", &[field])
                        }
                        None => crate::workspace_style::dialog_confirm_focus(ui, "discard", &primary, &dismiss),
                    }
                    accept = primary.clicked();
                    cancel = dismiss.clicked();
                });
            },
        );
        if accept || cancel || dismissed {
            if !stash && let Some(id) = self.files_focus {
                crate::workspace_style::return_focus(ctx, id);
            }
            if accept {
                self.submit_file_action(confirmation, ctx);
            }
        } else {
            self.file_confirmation = Some(confirmation);
        }
    }
    fn submit_file_action(&mut self, confirmation: Confirmation, ctx: &egui::Context) {
        let target = confirmation.ignore.as_ref().and_then(IgnoreForm::chosen).cloned();
        let Confirmation {
            selection,
            action,
            message,
            ..
        } = confirmation;
        if !self.file_selection_current(&selection) || self.action_busy() {
            self.status = Some(text("FileMenuStale"));
            return;
        }
        let shown_ctx = ctx.clone();
        let (git, tx, dropped, ctx, drop_ctx) = (
            self.git.clone(),
            self.sender.clone(),
            self.sender.clone(),
            ctx.clone(),
            ctx.clone(),
        );
        // Amend draws its own Staged rows over the real snapshot; file actions run on the real one.
        let context = match self.real_context() {
            Some(real) if self.amend_shown().is_some() => real.clone(),
            _ => selection.context,
        };
        let entries = selection.entries;
        let shown = (action == FileAction::Discard).then(|| entries.clone());
        let (request, accepted) = self.scheduler.reserve(
            context.repository.identity.fingerprint.clone(),
            shovel_core::case::path_key(&context.repository.common_directory),
            match action {
                FileAction::Discard => files::discard_key(&context, &entries),
                FileAction::Stash => files::stash_key(&context, &entries, &message),
                FileAction::ExternalDiff => {
                    format!("diff-tool:{}", files::discard_key(&context, &entries))
                }
                FileAction::Rules(action) => format!(
                    "file-rules:{action:?}:{}",
                    files::discard_key(&context, &entries)
                ),
                FileAction::Ignore(action, _) => format!(
                    "file-rules:{action:?}:{:?}:{}",
                    target.as_ref().map(|target| &target.file),
                    files::discard_key(&context, &entries)
                ),
            },
            Lane::WorkingCopy,
            move |_| {
                let _ = dropped.send(Event::Removed);
                drop_ctx.request_repaint();
            },
        );
        if !accepted {
            return;
        }
        // A discard reports Git LFS downloads to the header and Activity under its request.
        let progress = self.progress.clone().filter(|_| action == FileAction::Discard);
        let key = crate::header_status::Key::Request(request);
        // Git LFS may download while a discard writes files; its server's sign-in reaches
        // the same prompt as network actions, under this request's Activity entry.
        let authentication = self
            .authentication
            .clone()
            .filter(|_| action == FileAction::Discard && context.lfs_filter());
        self.scheduler.activate(request, move || {
            let _ = tx.send(Event::FileStarted(action));
            ctx.request_repaint();
            let observer = progress.as_ref().map(|board| board.observe(key.clone(), &ctx, None));
            let result = match action {
                FileAction::Discard => (|| {
                    let root = context.repository.worktree.clone();
                    let Some(authentication) = authentication else {
                        return git.discard_files_observed(&context, &entries, observer);
                    };
                    // The session lives until the discard returns.
                    let auth = authentication.start(request, root.clone(), action.phase(), &ctx)?;
                    git.authenticated_commands(&root, &auth, &Cancellation::default())?
                        .discard_files_observed(&context, &entries, observer)
                })(),
                FileAction::Stash => git.stash_files(&context, &entries, &message),
                FileAction::ExternalDiff => git.external_file_diff(&context, &entries),
                FileAction::Rules(action) => git.edit_file_rules(&context, &entries, action),
                FileAction::Ignore(action, _) => match &target {
                    Some(target) => git.edit_ignore_rules(&context, &entries, action, target),
                    None => Err(operation::Error::Code("FileIgnoreTargetChanged")),
                },
            };
            if let Some(board) = &progress {
                board.forget(&key);
            }
            let outcome = if result.as_ref().is_ok_and(files::Completed::succeeded) {
                Outcome::Succeeded
            } else {
                Outcome::Failed
            };
            let _ = tx.send(Event::FileCompleted(action, Box::new(result)));
            ctx.request_repaint();
            outcome
        });
        self.busy = true;
        self.scanned_during_work = false;
        self.status = Some(text("OperationWaiting"));
        self.output.clear();
        self.operation_output.clear();
        if let Some(entries) = shown {
            // The rows go at once; the discard itself runs exactly as reviewed.
            self.begin_optimistic(super::optimistic::Owner::File, super::optimistic::Kind::Discard, entries, &shown_ctx);
        }
        if action == FileAction::Discard {
            self.start_file_activity(crate::commit::OwnedActivity {
                request,
                label: action.phase(),
                status: text("OperationWaiting"),
                output: String::new(),
                done: false,
                failed: false,
                reopen_commit: None,
                inline: false,
            });
        }
    }
    pub(super) fn file_completed(
        &mut self,
        action: FileAction,
        result: Result<files::Completed, operation::Error>,
        ctx: &egui::Context,
    ) {
        self.busy = false;
        self.refresh_history = true;
        // The rows come back only if the discard brings no newer snapshot (see `settle_optimistic`).
        let settled = self.settle_optimistic(super::optimistic::Owner::File);
        let mut applied = false;
        self.failed_operation = (!result
            .as_ref()
            .is_ok_and(|r| r.succeeded() && r.updated.is_ok()))
        .then_some(action.phase());
        let inline = matches!(result, Err(operation::Error::Working(shovel_core::working::Error::IndexLocked(_))));
        match result {
            Ok(result) => {
                let partial = !result.succeeded()
                    && (!result.commands.is_empty() || result.filesystem_changes > 0);
                self.status = Some(text(if result.succeeded() {
                    if result.warning.is_some() {
                        "ActionCompletedShort"
                    } else {
                        action.succeeded()
                    }
                } else {
                    result.message.as_deref().unwrap_or("ActionFailedShort")
                }));
                self.output = result.output;
                if let Some(error) = &result.lfs_prefetch {
                    let detail = match error {
                        operation::Error::Git(shovel_core::git::Error::Command { code, output, .. }) => {
                            crate::operations::git_error_message(&strings::format("ActivityExitCode", &[&code.to_string()]), output)
                        }
                        error => crate::operations::error_status(error),
                    };
                    if !self.output.is_empty() && !self.output.ends_with('\n') {
                        self.output.push('\n');
                    }
                    self.output.push_str(&format!("{}\n{detail}\n", text("RustDiscardLfsPrefetchFailed")));
                }
                if let Some(warning) = result.warning {
                    self.status = Some(format!(
                        "{}\n{}",
                        self.status.as_deref().unwrap_or_default(),
                        text(warning)
                    ));
                }
                if partial {
                    self.status = Some(format!(
                        "{}\n{}",
                        self.status.as_deref().unwrap_or_default(),
                        text(action.partial())
                    ));
                }
                if let Some(saved) = &result.saved_stash {
                    self.status = Some(format!(
                        "{}\n{}",
                        self.status.as_deref().unwrap_or_default(),
                        strings::format("RustFileStashSaved", &[saved])
                    ));
                }
                if result.output_truncated {
                    self.output
                        .push_str(&format!("\n{}", text("ActivityOutputLimit")));
                }
                self.operation_output = self.output.clone();
                match result.updated {
                    Ok(context) => {
                        applied = self.apply(context, ctx);
                        self.refresh_pending |= self.needs_full_read(result.needs_full_scan);
                    }
                    Err(error) => self.failed_reinspection(error_text(error)),
                }
            }
            Err(error) => {
                self.status = Some(crate::operations::error_status(&error));
                self.output = crate::operations::error_log(&error);
                self.refresh(ctx);
            }
        }
        self.finish_optimistic(settled, applied, ctx);
        // A discard's own Activity entry records the outcome a local record would have.
        if self.owns_file_activity() {
            let failed = self.failed_operation.take().is_some();
            let status = self.status.clone().unwrap_or_default();
            let output = shovel_core::network::redact(&self.output);
            self.update_file_activity(|activity| {
                activity.status = status;
                activity.output = output;
                activity.failed = failed;
                activity.inline = inline;
                activity.done = true;
            });
        }
    }
    pub(super) fn file_shortcuts(&mut self, ctx: &egui::Context) {
        if self.action_busy()
            || self.leave.is_some()
            || self.file_menu.is_some()
            || self.file_confirmation.is_some()
            || self.files_focus.is_none()
            || ctx.memory(|m| m.focused()) != self.files_focus
        {
            return;
        }
        if !self.working_blocked()
            && let Some(focus) = &self.focused
            && ctx.input_mut(|input| {
                input.modifiers.ctrl
                    && !input.modifiers.shift
                    && !input.modifiers.alt
                    && !input.modifiers.mac_cmd
                    && input.consume_key(egui::Modifiers::CTRL, egui::Key::A)
            })
        {
            // Select All takes what the focused pane shows: the filter's matches.
            self.selection = self.visible_files(focus.group == Group::Staged);
            return;
        }
        enum Shortcut {
            Open,
            Discard,
            Copy(bool),
            Stage(bool),
        }
        let shortcut = ctx.input_mut(|input| {
            let modifiers = input.modifiers;
            if let Some(index) = input
                .events
                .iter()
                .position(|event| matches!(event, egui::Event::Copy))
            {
                // egui-winit replaces the native Ctrl+C / Ctrl+Insert keydown with Copy.
                input.events.remove(index);
                Some(Shortcut::Copy(false))
            } else if modifiers.ctrl
                && modifiers.shift
                && modifiers.alt
                && input.consume_key(modifiers, egui::Key::O)
            {
                Some(Shortcut::Open)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Delete) {
                Some(Shortcut::Discard)
            } else if modifiers.ctrl && !modifiers.alt && input.consume_key(modifiers, egui::Key::C)
            {
                Some(Shortcut::Copy(modifiers.shift))
            } else if !modifiers.ctrl
                && !modifiers.alt
                && input.consume_key(modifiers, egui::Key::Enter)
            {
                Some(Shortcut::Stage(modifiers.shift))
            } else if modifiers.ctrl
                && modifiers.shift
                && modifiers.alt
                && input.consume_key(modifiers, egui::Key::S)
            {
                Some(Shortcut::Stage(false))
            } else {
                None
            }
        });
        let (Some(shortcut), Some(context), Some(focus)) =
            (shortcut, self.context.as_ref(), self.focused.as_ref())
        else {
            return;
        };
        let staged = focus.group == Group::Staged;
        let entries = self.selected_entries(context, staged);
        if entries.is_empty() {
            return;
        }
        let selection = Selection {
            context: context.clone(),
            entries,
        };
        if self.snapshot_error.is_some() && !matches!(shortcut, Shortcut::Copy(_)) {
            return;
        }
        match shortcut {
            // Rows a stash push takes are neither discarded nor staged meanwhile.
            Shortcut::Discard | Shortcut::Stage(_) if self.stash_holding() => {}
            Shortcut::Open => self.begin_shell(selection, false, ctx),
            Shortcut::Discard if files::supported(&selection.entries) && !(staged && self.amend_shown().is_some()) => {
                self.file_confirmation = Some(Confirmation::new(selection, FileAction::Discard));
            }
            Shortcut::Discard => {}
            Shortcut::Copy(full) => self.copy_paths(&selection, full, ctx),
            Shortcut::Stage(all) => self.stage(staged, all, ctx),
        }
    }
}
