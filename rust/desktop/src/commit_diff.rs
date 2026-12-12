//! The diff pane beside the file lists: the selected file's comparison, or the
//! conflict resolver for a conflicted row.
use super::*;
impl Editor {
    pub(super) fn set_diff_target(&mut self, entry: Change) {
        self.diff_cancel.cancel();
        self.diff_generation += 1;
        if self.focused.as_ref().is_none_or(|old| old.group != entry.group || old.path != entry.path) {
            self.held_line = None;
        }
        self.focused = Some(entry);
        self.diff_current = false;
        self.diff_error = None;
    }

    pub(super) fn show_diff(&mut self, entry: Change, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        self.set_diff_target(entry.clone());
        if self.file_menu.is_some()
            || self.file_confirmation.is_some()
            || self.line_discard.is_some()
            || self.patch_picking
            || self.has_working_queue()
        {
            self.diff_deferred = true;
            return;
        }
        self.diff_deferred = false;
        if entry.group == Group::Conflicted {
            self.open_conflict();
            return;
        }
        let Some(context) = self.context.clone() else {
            self.diff_deferred = true;
            return;
        };
        let base = self.diff_base(&entry);
        let generation = self.diff_generation;
        self.diff_cancel = Cancellation::default();
        let cancel = self.diff_cancel.clone();
        let git = self.git.clone();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&context.repository.worktree);
            let git = git.as_ref().clone().with_foreground_reads(true);
            let result = match &base {
                Some(base) => git.file_diff_preview_against(&context, &entry, base, &cancel),
                None => git.file_diff_preview(&context, &entry, &cancel),
            };
            let _ = tx.send(Event::Diff(generation, result));
            ctx.request_repaint();
        });
    }
    pub(super) fn show_diff_pane(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(pane) = &mut self.conflict {
                let ready = !self.busy && self.snapshot_error.is_none();
                ui.add_enabled_ui(ready, |ui| pane.show(ui));
                return;
            }
            if self.focused.as_ref().is_some_and(|entry| entry.group == Group::Conflicted) {
                ui.heading(text("ConflictHeading"));
                if let Some(error) = &self.snapshot_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                } else {
                    ui.weak(text("ConflictLoading"));
                }
                return;
            }
            // A re-read that lands within `CHECKING_DELAY` (a stage, a file switch, a
            // refresh) keeps the shown diff and its actions as they are: no status flashes.
            let waited = crate::recovery_ui::checking_waited(
                &mut self.diff_stale_since,
                !self.diff_current && self.diff_error.is_none(),
                ui.ctx(),
            );
            if self.held_line.is_some() && self.line_allowed() {
                if let Some(command) = self.held_line.take() {
                    self.line_command(command, ui.ctx());
                }
            } else if self.diff_error.is_some() || self.diff_view.selection.lines().is_empty() {
                self.held_line = None;
            }
            let status: Option<egui::WidgetText> = if self.diff_error.is_some() {
                Some(egui::RichText::new(text("CommitDiffUnavailable")).color(ui.visuals().error_fg_color).into())
            } else if !waited {
                None
            } else if self.diff.is_some() && !self.diff_current {
                Some(egui::RichText::new(text(if self.focused.is_none() {
                    "DiffNoLongerChanged"
                } else {
                    "CommitDiffPrevious"
                })).weak().into())
            } else if self.diff.is_none() && self.focused.is_some() {
                Some(egui::RichText::new(text("DiffLoading")).weak().into())
            } else {
                None
            };
            let title = self.displayed_file.as_ref().map(|(_, path)| path.clone())
                .or_else(|| self.focused.as_ref().map(|entry| entry.path.clone()));
            let actions = self.line_actions();
            self.diff_view.images.bind(&self.git, &self.read_workers);
            if let Some(title) = title {
                let mut command = None;
                ui.push_id(("local-diff", self.displayed_file.as_ref().map(|(_, path)| path.as_str())), |ui| {
                    let response = ui.scope(|ui| {
                        command = self.diff_view.show_titled(ui, self.diff.as_ref(), &title, status, actions);
                    }).response;
                    if let Some(error) = &self.diff_error {
                        response.on_hover_text(error);
                    }
                });
                if let Some(command) = command {
                    self.line_command(command, ui.ctx());
                }
            } else {
                crate::workspace_style::empty_state(ui, &text("DiffChooseFile"));
            }
        });
    }
    /// Whether the displayed diff is the focused line-capable row's.
    fn diff_shows_focus(&self) -> bool {
        self.focused.as_ref().is_some_and(|entry| {
            working::line_candidate(entry)
                && self.displayed_file.as_ref().is_some_and(|(group, path)| *group == entry.group && *path == entry.path)
        })
    }
    /// Line actions may run: the diff is fresh for the focused row and no other change is queued.
    fn line_allowed(&self) -> bool {
        self.diff_current && self.diff_shows_focus() && self.working_ready() && !self.has_working_queue()
    }
    /// The same row's diff is being read again for less than `CHECKING_DELAY`: its actions
    /// stay drawn enabled, and a click is held until the re-read matches (`held_line`).
    fn line_rechecking(&self) -> bool {
        !self.diff_current
            && self.diff_error.is_none()
            && self.diff_shows_focus()
            && self.working_ready()
            && self.diff_stale_since.is_none_or(|since| since.elapsed() < crate::recovery_ui::CHECKING_DELAY)
    }
    /// Line staging for the displayed diff: offered for a line-capable row, enabled while
    /// the diff is fresh for that row and no other change is queued, or briefly rechecked.
    /// Not for Amend's staged rows, which compare with the last commit's parent.
    pub(super) fn line_actions(&self) -> Option<crate::diff_view::LineActions> {
        let entry = self.focused.as_ref().filter(|entry| {
            working::line_candidate(entry) && (entry.group != Group::Staged || self.amend_shown().is_none())
        })?;
        let staged = entry.group == Group::Staged;
        Some(crate::diff_view::LineActions {
            staged,
            discard: !staged,
            enabled: self.line_allowed() || self.line_rechecking(),
        })
    }
    fn line_command(&mut self, command: crate::diff_view::LineCommand, ctx: &egui::Context) {
        use crate::diff_view::LineCommand;
        let target = match command {
            LineCommand::Stage => working::LineTarget::Stage,
            LineCommand::Unstage => working::LineTarget::Unstage,
            LineCommand::Discard => working::LineTarget::Discard,
        };
        let lines = self.diff_view.selection.lines();
        let (Some(context), Some(entry), Some(diff)) = (self.context.clone(), self.focused.clone(), self.diff.clone()) else {
            return;
        };
        if lines.is_empty() || !target.accepts(&entry) || self.line_actions().is_none() {
            return;
        }
        if !self.line_allowed() {
            // The re-read decides: the click runs only if the diff it lands is the same.
            if self.line_rechecking() {
                self.held_line = Some(command);
            }
            return;
        }
        let action = Action::Lines { change: Box::new(entry), diff: Arc::new(diff), lines, target };
        if target == working::LineTarget::Discard {
            self.line_discard = Some(LineDiscard { context, action });
        } else {
            self.submit_captured(action, context, None, queue::After::Nothing, ctx);
        }
    }
    /// The one confirmation for Discard lines, naming the file and the number of lines.
    pub(super) fn show_line_discard(&mut self, ctx: &egui::Context) {
        let Some(review) = self.line_discard.take() else {
            return;
        };
        let Action::Lines { change, lines, .. } = &review.action else {
            return;
        };
        let current = self.snapshot_error.is_none()
            && self.context.as_ref().is_some_and(|context| {
                context.index_stamp == review.context.index_stamp
                    && context.change(change.group, &change.path) == Some(&**change)
            });
        let enabled = current && !self.action_busy();
        let (mut accept, mut cancel) = (false, false);
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx,
            egui::Id::unique("discard-lines"),
            &text("LineDiscardTitle"),
            460.,
            true,
            true,
            |ui| {
                crate::workspace_style::dialog_body(ui, |ui| {
                    ui.label(text("LineDiscardExplanation"));
                    let path = crate::path_text::PathText::new(ctx, &change.path);
                    crate::path_text::label(ui, path.visual().to_owned(), path.reordered().then(|| path.spoken().to_owned()));
                    ui.label(strings::format("LineDiscardCount", &[&lines.len().to_string()]));
                    if !current {
                        ui.label(text("FileMenuStale"));
                    }
                });
                crate::workspace_style::dialog_footer(ui, |ui| {
                    let primary = crate::workspace_style::danger_button(ui, enabled, text("LineDiscardButton"));
                    let dismiss = ui.button(text("ActionCancel"));
                    // The review starts on its red Discard, so a fresh plain Enter discards (the
                    // window drops held and Ctrl+Enter presses); stale lines move focus to Cancel.
                    crate::workspace_style::dialog_confirm_focus(ui, "discard-lines", &primary, &dismiss);
                    accept = primary.clicked();
                    cancel = dismiss.clicked();
                });
            },
        );
        if !(accept || cancel || dismissed) {
            self.line_discard = Some(review);
            return;
        }
        if let Some(focus) = self.diff_view.lines_focus {
            ctx.memory_mut(|memory| memory.request_focus(focus));
        }
        if accept {
            let LineDiscard { context, action } = review;
            self.submit_captured(action, context, None, queue::After::Nothing, ctx);
        }
    }
}
/// A reviewed Discard lines request: the captured Local Changes and its action.
pub(super) struct LineDiscard {
    context: Arc<Context>,
    action: Action,
}
