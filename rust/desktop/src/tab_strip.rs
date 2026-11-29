//! Repository tab strip above the workspace.
use super::*;

impl Workspace {
    pub(super) fn show_repository_tabs(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags) {
        let FrameFlags { modal_open, palette, .. } = flags;
        egui::Panel::top("repository-tabs")
            .frame(workspace_style::pane(
                if palette.high_contrast { palette.tab_strip } else { egui::Color32::from_gray(16) },
                0, 0,
            ))
            .show(ui, |ui| {
                if modal_open {
                    ui.disable();
                }
                ui.spacing_mut().item_spacing.x = 0.;
                let count = self.tabs.len();
                let width = if count == 0 {
                    0.
                } else {
                    ui.available_width() / count as f32
                };
                let mut selected = None;
                let pointer = ctx.input(|i| {
                    i.pointer
                        .interact_pos()
                        .filter(|_| !modal_open && (i.pointer.primary_down() || self.tab_drag.is_some()))
                });
                let mut nearest: Option<(f32, usize, egui::Rect)> = None;
                let mut action = None;
                ui.horizontal(|ui| {
                    for (index, tab) in self.tabs.iter().enumerate() {
                        let name = tab.name();
                        let name = path_text::PathText::new(&ctx, &name);
                        let root = tab.path.to_string_lossy();
                        let root = path_text::PathText::new(&ctx, &root);
                        let marker = tab_markers::color(&self.settings, &tab.path);
                        let status = if self.git.is_some() {
                            self.tab_markers.status(tab)
                        } else {
                            tab_markers::Status::Unavailable
                        };
                        let (rect, response) = ui.allocate_exact_size(egui::vec2(width,26.), egui::Sense::click_and_drag());
                        let active = index == self.selected;
                        if active || response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(rect, 0., if active { palette.selected } else { palette.hover });
                        }
                        let mut title_rect = rect.shrink2(egui::vec2(4., 0.));
                        if marker.is_some() && width > 20. {
                            title_rect.min.x = rect.left() + 19.;
                            if width >= 64. { title_rect.max.x = rect.right() - 19.; }
                        }
                        let color = if palette.high_contrast && (active || response.hovered() || response.has_focus()) {
                            palette.selection_text
                        } else if palette.high_contrast { palette.text } else { egui::Color32::from_gray(225) };
                        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                        let mut job = egui::text::LayoutJob::simple_singleline(name.visual().to_owned(), egui::FontId::proportional(13.), color);
                        job.wrap.max_width = title_rect.width().max(1.);
                        job.wrap.max_rows = 1;
                        let galley = painter.layout_job(job);
                        painter.galley(title_rect.center() - galley.size()/2., galley, color);
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name.spoken()));
                        if let Some(color) = marker {
                            tab_markers::paint_marker(ui.painter(), response.rect.left_center() + egui::vec2(10., 0.), color, status);
                        }
                        if index + 1 < count {
                            ui.painter().vline(
                                response.rect.right() - 0.5,
                                (response.rect.top() + 4.)..=(response.rect.bottom() - 4.),
                                egui::Stroke::new(1., palette.border),
                            );
                        }
                        ctx.accesskit_node_builder(response.id, |node| {
                            if name.reordered() {
                                node.set_label(name.spoken());
                            }
                            node.set_description(root.spoken());
                        });
                        if response.drag_started() {
                            self.tab_drag =
                                Some((tab.id, self.tabs.iter().map(|t| t.id).collect()));
                        }
                        if let Some(pointer) = pointer {
                            let distance = (response.rect.center().x - pointer.x).abs();
                            if nearest.is_none_or(|(previous, _, _)| distance < previous) {
                                nearest = Some((distance, index, response.rect));
                            }
                        }
                        if response.clicked() {
                            selected = Some(index);
                        }
                        if response.clicked_by(egui::PointerButton::Middle) {
                            action = Some(workspace_tabs::TabAction::Close(tab.id));
                        }
                        response.context_menu(|ui| {
                            use workspace_tabs::TabAction;
                            for (key, command, enabled) in [
                                ("RepositoryOpenExplorer", TabAction::OpenTool(tab.id, "Explorer"), true),
                                ("RepositoryOpenConsole", TabAction::OpenTool(tab.id, "Bash"), true),
                                ("RefreshRepository", TabAction::Refresh(tab.id), true),
                                ("MoveLeft", TabAction::Move(tab.id, -1), index > 0),
                                ("MoveRight", TabAction::Move(tab.id, 1), index + 1 < count),
                                ("CloseTab", TabAction::Close(tab.id), true),
                                ("CloseOtherTabs", TabAction::CloseOthers(tab.id), count > 1),
                            ] {
                                if ui
                                    .add_enabled(enabled, egui::Button::new(strings::text(key)))
                                    .clicked()
                                {
                                    action = Some(command);
                                    ui.close();
                                }
                            }
                            if let Some(color) = tab_markers::picker(ui, marker) {
                                action = Some(TabAction::Marker(tab.id, color));
                                ui.close();
                            }
                        });
                        if marker.is_some() {
                            response.on_hover_text(format!(
                                "{}\n{}",
                                root.visual(),
                                strings::text(status.label())
                            ));
                        } else {
                            response.on_hover_text(root.visual());
                        }
                    }
                });
                if let Some((drag, original)) = &self.tab_drag {
                    let active = self.tabs.get(self.selected).map(|t| t.id);
                    if modal_open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.tabs.sort_by_key(|t| {
                            original
                                .iter()
                                .position(|id| *id == t.id)
                                .unwrap_or(usize::MAX)
                        });
                        self.tab_drag = None;
                    } else {
                        let target = nearest.map(|(_, index, _)| index);
                        if let (Some(target), Some(from)) =
                            (target, self.tabs.iter().position(|t| t.id == *drag))
                            && target != from
                        {
                            let moved = self.tabs.remove(from);
                            self.tabs.insert(target, moved);
                        }
                        if ctx.input(|i| i.pointer.primary_down()) {
                            if let (Some((_, _, slot)), Some(pointer), Some(tab)) =
                                (nearest, pointer, self.tabs.iter().find(|t| t.id == *drag))
                            {
                                workspace_tabs::paint_drag(
                                    &ctx,
                                    slot,
                                    pointer,
                                    &tab.name(),
                                    palette,
                                );
                            }
                        } else {
                            self.tab_drag = None;
                            self.settings.set(
                                "RepositoryPaths",
                                serde_json::json!(
                                    self.tabs.iter().map(|t| &t.path).collect::<Vec<_>>()
                                ),
                            );
                            self.preferences_dirty = true;
                        }
                    }
                    if let Some(index) = self.tabs.iter().position(|t| Some(t.id) == active) {
                        self.selected = index;
                    }
                    selected = None;
                }
                if let Some(action) = action {
                    self.tab_action(action, &ctx);
                } else if let Some(index) = selected {
                    self.select_tab(index, &ctx);
                }
            });
        if !self.tabs.is_empty() {
            egui::Panel::top("workspace-top-gap")
                .exact_size(workspace_style::CONTROL_GAP)
                .resizable(false)
                .frame(egui::Frame::new().fill(palette.canvas))
                .show(ui, |_| {});
        }
    }
}
