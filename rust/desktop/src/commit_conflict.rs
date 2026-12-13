//! Conflict routing: opening the resolver for a conflicted row, Continue for a
//! paused sequence, and the prompt that protects unsaved conflict edits.
use super::*;
pub(super) enum Leave {
    Close,
    Exit,
    Menu(Box<file_menu::Menu>),
    Select {
        entry: Box<Change>,
        selection: BTreeSet<(Group, String)>,
        move_anchor: bool,
        stage: bool,
    },
}
impl Editor {
    pub fn unsaved_conflict(&self) -> bool {
        self.conflict
            .as_ref()
            .is_some_and(crate::conflict::Pane::unsaved)
    }
    pub fn confirm_exit(&mut self, ctx: &egui::Context) {
        self.file_menu = None;
        self.file_confirmation = None;
        self.line_discard = None;
        self.open |= !self.inline;
        self.request_leave(Leave::Exit, ctx);
    }
    pub fn take_exit_cancelled(&mut self) -> bool {
        std::mem::take(&mut self.exit_cancelled)
    }
    pub fn exit_prompt_open(&self) -> bool {
        matches!(self.leave, Some(Leave::Exit))
    }
    pub(super) fn answer_leave(&mut self, discard: bool, ctx: &egui::Context) {
        if let Some(next) = self.leave.take() {
            if discard {
                self.conflict = None;
                self.finish_leave(next, ctx);
            } else if matches!(next, Leave::Exit) {
                self.exit_cancelled = true;
            }
        }
    }
    pub(super) fn request_leave(&mut self, next: Leave, ctx: &egui::Context) {
        if let Some(notice) = self.picker_notice() {
            self.status = Some(notice);
            if matches!(next, Leave::Exit) {
                self.exit_cancelled = true;
            }
            return;
        }
        if (matches!(next, Leave::Select { .. }) && self.working_blocked())
            || (matches!(next, Leave::Menu(_)) && self.action_busy())
        {
            return;
        }
        let leaving = match &next {
            Leave::Menu(menu) => self.conflict.as_ref().is_some_and(|p| {
                p.path != menu.entry.path || menu.entry.group != Group::Conflicted
            }),
            Leave::Select { entry, .. } => self
                .conflict
                .as_ref()
                .is_some_and(|p| p.path != entry.path || entry.group != Group::Conflicted),
            _ => true,
        };
        if leaving && self.unsaved_conflict() {
            self.leave = Some(next);
        } else {
            self.finish_leave(next, ctx);
        }
    }
    pub(super) fn finish_leave(&mut self, next: Leave, ctx: &egui::Context) {
        match next {
            Leave::Menu(menu) => self.begin_file_menu(*menu),
            Leave::Close | Leave::Exit => {
                self.leave = None;
                self.file_confirmation = None;
                self.refresh_pending = true;
                self.suspend(ctx);
            }
            Leave::Select {
                entry,
                selection,
                move_anchor,
                stage,
            } => {
                if self
                    .conflict
                    .as_ref()
                    .is_some_and(|p| p.path != entry.path || entry.group != Group::Conflicted)
                {
                    self.conflict = None;
                }
                self.selection = selection;
                if move_anchor {
                    self.selection_anchor = Some((entry.group, entry.path.clone()));
                }
                let staged = entry.group == Group::Staged;
                self.show_diff(*entry, ctx);
                if stage {
                    self.stage(staged, false, ctx);
                }
            }
        }
    }
    pub(crate) fn observe_stash_conflict(
        &mut self,
        origin: Option<Arc<shovel_core::stashes::ConflictOrigin>>,
    ) {
        match (&self.stash_conflict, &origin) {
            (None, None) => return,
            (Some(previous), Some(origin)) if Arc::ptr_eq(previous, origin) => return,
            _ => {}
        }
        self.stash_conflict.clone_from(&origin);
        if let Some(pane) = &mut self.conflict {
            pane.observe_stash_conflict(origin);
        }
    }

    pub(crate) fn reveal_conflict(&mut self) {
        self.reveal_conflict = true;
    }

    pub(crate) fn take_continue_request(&mut self) -> Option<Arc<Context>> {
        self.continue_request.take()
    }

    pub(super) fn recovery_kind(&self) -> Option<shovel_core::recovery::Kind> {
        self.context
            .as_ref()?
            .repository
            .recovery
            .as_ref()
            .map(|state| state.kind)
    }

    pub(super) fn can_continue(&self) -> bool {
        self.working_ready()
            && !self.loading
            && !self.refresh_pending
            && !self.has_working_queue()
            && !self.has_prompt()
            && self.file_menu.is_none()
            && self.context.as_ref().is_some_and(|context| {
                context.repository.recovery.as_ref().is_some_and(|state| state.can_continue())
                    && context.group(Group::Conflicted).is_empty()
                    && !crate::recovery_ui::sequence_busy(&context.repository, &self.scheduler)
            })
    }

    pub(super) fn open_conflict(&mut self) {
        if !self.working_ready() {
            return;
        }
        let Some(context) = self.context.clone() else {
            return;
        };
        let Some(change) = self
            .focused
            .clone()
            .filter(|c| c.group == Group::Conflicted)
        else {
            return;
        };
        if self
            .conflict
            .as_ref()
            .is_some_and(|p| p.path == change.path && !p.resolved)
        {
            return;
        }
        self.diff_cancel.cancel();
        self.diff_generation += 1;
        self.diff_current = false;
        self.diff_error = None;
        self.conflict = Some(
            crate::conflict::Pane::new(
                context,
                change,
                self.git.clone(),
                self.scheduler.clone(),
                self.external_merge_tool.clone(),
            )
            .with_read_workers(self.read_workers.clone())
            .with_stash_conflict(self.stash_conflict.clone()),
        );
    }

    pub fn show_leave_prompt(&mut self, ctx: &egui::Context) {
        if self.leave.is_some() {
            let mut answer = None;
            let (_, dismissed) = crate::workspace_style::show_dialog(
                ctx, egui::Id::unique("conflict_leave"), &text("ConflictResolve"),
                420., true, true, |ui| {
                    crate::workspace_style::dialog_body(ui, |ui| {
                        if let Some(pane) = &self.conflict {
                            ui.label(strings::format("ConflictCloseEdits", &[&pane.path]));
                        }
                    });
                    crate::workspace_style::dialog_footer(ui, |ui| {
                        let discard = crate::workspace_style::danger_button(ui, true, text("RustDiscardConflictText"));
                        let cancel = ui.button(text("ActionCancel"));
                        crate::workspace_style::dialog_confirm_focus(ui, (), &discard, &cancel);
                        if discard.clicked() {
                            answer = Some(true);
                        }
                        if cancel.clicked() {
                            answer = Some(false);
                        }
                    });
                },
            );
            if dismissed && answer.is_none() {
                answer = Some(false);
            }
            if let Some(discard) = answer {
                self.answer_leave(discard, ctx);
            }
        }
    }
}
