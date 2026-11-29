//! The diff pane beside the file lists: the selected file's comparison, or the
//! conflict resolver for a conflicted row.
use super::*;
impl Editor {
    pub(super) fn set_diff_target(&mut self, entry: Change) {
        self.diff_cancel.cancel();
        self.diff_generation += 1;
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
            let result = git.file_diff_preview(&context, &entry, &cancel);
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
            let status: Option<egui::WidgetText> = if self.diff_error.is_some() {
                Some(egui::RichText::new(text("CommitDiffUnavailable")).color(ui.visuals().error_fg_color).into())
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
            if let Some(title) = title {
                ui.push_id(("local-diff", self.displayed_file.as_ref().map(|(_, path)| path.as_str())), |ui| {
                    let response = ui.scope(|ui| self.diff_view.show_titled(ui, self.diff.as_ref(), &title, status)).response;
                    if let Some(error) = &self.diff_error {
                        response.on_hover_text(error);
                    }
                });
            }
        });
    }
}
