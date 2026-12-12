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
                // A parent link clicked in the Commit tab; History selects it below.
                let mut jump = None;
                if let Some(tab) = self.tabs.get_mut(self.selected)
                    && let Some(commit) = tab.selected_commit()
                {
                    if tab.view.preview.is_some() || tab.view.initial_history {
                        // Unchecked rows read no files yet, but the pane keeps the layout
                        // it has once they are checked, so nothing jumps when they are.
                        let saved = self.settings.get("RustDetailsTab").and_then(|value| value.as_u64());
                        let mut index = tab.comparison.as_ref().map_or(saved.unwrap_or(0).min(1) as usize, |pane| pane.details_index);
                        let before = index;
                        let parents = listed_parents(tab, &commit);
                        let resized = ui
                            .push_id(("details-viewport", tab.id), |ui| {
                                comparison::show_unverified(ui, &commit, &parents, &tab.path, &mut index, &mut self.settings, &mut jump)
                            })
                            .inner;
                        self.preferences_dirty |= resized;
                        if before != index {
                            if let Some(pane) = &mut tab.comparison {
                                pane.details_index = index;
                            }
                            self.settings.set("RustDetailsTab", serde_json::json!(index));
                            self.preferences_dirty = true;
                        }
                        if let Some(parent) = jump {
                            self.locate(parent, &ctx);
                        }
                        return;
                    }
                    if tab.comparison.is_none()
                        && let Some(git) = &self.git
                    {
                        prime_comparison(tab, git, &self.settings, &self.read_workers, &ctx);
                    }
                    if let Some(pane) = &mut tab.comparison {
                        // The file actions keep their own copy of the snapshot, taken again only
                        // when a read replaced it: with thousands of refs, copying it each frame
                        // costs time.
                        if let Some(history) = &tab.history {
                            let snapshot = (tab.view.history_revision, history.snapshot.references.as_ptr() as usize);
                            if pane.configured != Some(snapshot) {
                                pane.configured = Some(snapshot);
                                pane.actions.configure(history.snapshot.clone(), self.scheduler.clone(), Some(self.sender.clone()));
                            }
                        }
                        pane.view.font_size = self
                            .settings
                            .get("DiffFontSize")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(12.) as f32;
                        let rows = &tab.rows;
                        pane.known_parents(&commit, |hash| rows.as_ref()?.commit(hash));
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
                        jump = pane.take_jump();
                    }
                    if let Some(parent) = jump {
                        self.locate(parent, &ctx);
                    }
                } else if !self.tabs.is_empty() {
                    workspace_style::empty_state(ui, &strings::text("SelectCommit"));
                }
            })
        });
        if let Some(details) = details {
            self.preferences_dirty |=
                Divider::Details.handle(ui, details.response.rect, height, &mut self.settings);
        }
    }
}

/// The parents of `commit` that the tab's History lists, for the parent links' cards.
fn listed_parents(tab: &Tab, commit: &shovel_core::git::Commit) -> Vec<shovel_core::git::Commit> {
    let Some(rows) = &tab.rows else { return vec![] };
    commit.parents.iter().filter_map(|hash| rows.commit(hash)).collect()
}
