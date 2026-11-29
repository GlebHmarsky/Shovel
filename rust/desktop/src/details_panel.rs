//! Lower details pane under History (commit details and changed files).
use super::*;
use workspace_split::Divider;

impl Workspace {
    pub(super) fn show_details(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags, height: f32, inline_editor: Option<usize>) {
        let FrameFlags { modal_open, palette, .. } = flags;
        let details_panel = egui::Panel::bottom("details")
            .frame(workspace_style::pane(palette.panel, 6, 3))
            .exact_size(Divider::Details.size(ui, &self.settings, height))
            .resizable(false);
        let details = inline_editor.is_none().then(|| {
            details_panel.show(ui, |ui| {
                let bounds = ui.max_rect();
                let mut content = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
                content.set_clip_rect(ui.clip_rect().intersect(bounds));
                let ui = &mut content;
                if modal_open {
                    ui.disable();
                }
                if let Some(tab) = self.tabs.get_mut(self.selected)
                    && let Some(commit) = tab
                        .page
                        .as_ref()
                        .and_then(|p| {
                            p.entries
                                .iter()
                                .find(|e| Some(&e.commit.hash) == tab.selected.as_ref())
                        })
                        .map(|e| e.commit.clone())
                {
                    if tab.view.preview.is_some() || tab.view.initial_history {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| comparison::metadata(ui, &commit, &tab.path));
                        return;
                    }
                    if tab.comparison.is_none()
                        && let Some(git) = &self.git
                    {
                        prime_comparison(tab, git, &self.settings, &self.read_workers, &ctx);
                    }
                    if let Some(pane) = &mut tab.comparison {
                        if let Some(history) = &tab.history {
                            pane.actions.configure(history.snapshot.clone(), self.scheduler.clone(), Some(self.sender.clone()));
                        }
                        pane.view.font_size = self
                            .settings
                            .get("DiffFontSize")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(12.) as f32;
                        pane.select(&commit, &ctx);
                        let before = pane.details_index;
                        let changed = ui
                            .push_id(("details-viewport", tab.id), |ui| {
                                pane.show_history(ui, &mut self.settings)
                            })
                            .inner;
                        self.preferences_dirty |= changed;
                        if before != pane.details_index {
                            self.settings
                                .set("RustDetailsTab", serde_json::json!(pane.details_index));
                            self.preferences_dirty = true;
                        }
                    }
                }
            })
        });
        if let Some(details) = details {
            self.preferences_dirty |=
                Divider::Details.handle(ui, details.response.rect, height, &mut self.settings);
        }
    }
}
