//! Repository tab strip above the workspace.
use super::*;

/// Height of one repository tab, and of the strip: no band above or below the tabs.
const TAB_HEIGHT: f32 = 21.;

impl Workspace {
    pub(super) fn show_repository_tabs(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags) {
        let FrameFlags { modal_open, palette, .. } = flags;
        // With no repository open there is nothing to show, not even an empty near-black band.
        if self.tabs.is_empty() {
            self.tab_drag = None;
            return;
        }
        // The strip is near-black in both themes, so its inactive tabs use the dark palette.
        let strip = if palette.high_contrast { palette } else { workspace_style::Palette::for_mode(true) };
        // The strip is exactly one tab tall. The selected tab is the workspace's own gray and
        // flows into it: no line or gap below.
        egui::Panel::top("repository-tabs")
            .frame(workspace_style::pane(palette.tab_strip, 0, 0))
            .exact_size(TAB_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .show(ui, |ui| {
                // Fills keep full strength under a modal so the selected tab still matches the
                // workspace below it; only the text dims with the rest of the disabled window.
                let fills = ui.painter().clone();
                if modal_open {
                    ui.disable();
                }
                ui.spacing_mut().item_spacing.x = 0.;
                let count = self.tabs.len();
                let width = ui.available_width() / count as f32;
                let mut selected = None;
                let pointer = ctx.input(|i| {
                    i.pointer
                        .interact_pos()
                        .filter(|_| !modal_open && (i.pointer.primary_down() || self.tab_drag.is_some()))
                });
                let mut nearest: Option<(f32, usize, egui::Rect)> = None;
                let mut action = None;
                ui.horizontal(|ui| {
                    ctx.accesskit_node_builder(ui.unique_id(), |node| {
                        node.set_role(egui::Role::TabList);
                        node.set_label(strings::text("RepositoryTabs"));
                    });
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
                        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), egui::Sense::click_and_drag());
                        let active = index == self.selected;
                        let hovered = response.hovered() || response.has_focus();
                        // Selected and hovered highlights fill the whole strip height, rounded on
                        // their top corners only so the selected tab flows into the workspace.
                        // The selected tab keeps the same shape and fill when hovered.
                        let r = workspace_style::radius::MEDIUM;
                        let corners = egui::CornerRadius { nw: r, ne: r, sw: 0, se: 0 };
                        let fill = match (active, palette.high_contrast) {
                            (true, true) => Some(palette.selected),
                            (true, false) => Some(palette.sidebar),
                            (false, _) => hovered.then_some(strip.hover),
                        };
                        if let Some(fill) = fill {
                            fills.with_clip_rect(rect.intersect(ui.clip_rect())).rect_filled(rect, corners, fill);
                        }
                        if response.has_focus() {
                            let focus = if active { palette.focus } else { strip.focus };
                            ui.painter().rect_stroke(rect.shrink(1.), corners, egui::Stroke::new(1., focus), egui::StrokeKind::Inside);
                        }
                        let mut title_rect = rect.shrink2(egui::vec2(4., 0.));
                        if marker.is_some() && width > 20. {
                            title_rect.min.x = rect.left() + 19.;
                            if width >= 64. { title_rect.max.x = rect.right() - 19.; }
                        }
                        let color = match (active, palette.high_contrast) {
                            (true, true) => palette.selection_text,
                            (true, false) => palette.text,
                            (false, true) if hovered => strip.selection_text,
                            (false, _) if hovered => strip.text,
                            (false, _) => strip.muted,
                        };
                        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                        let mut job = egui::text::LayoutJob::simple_singleline(name.visual().to_owned(), egui::FontId::proportional(workspace_style::type_scale::SMALL), color);
                        job.wrap.max_width = title_rect.width().max(1.);
                        job.wrap.max_rows = 1;
                        let galley = painter.layout_job(job);
                        painter.galley(title_rect.center() - galley.size()/2., galley, color);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, ui.is_enabled(), name.spoken()));
                        workspace_style::report_selected(&ctx, response.id, active);
                        if let Some(color) = marker {
                            tab_markers::paint_marker(ui.painter(), response.rect.left_center() + egui::vec2(10., 0.), color, status);
                        }
                        // Dividers part neighbouring inactive tabs only; the selected tab needs none.
                        if index + 1 < count && !active && index + 1 != self.selected {
                            ui.painter().vline(
                                response.rect.right() - 0.5,
                                (response.rect.top() + 4.)..=(response.rect.bottom() - 4.),
                                egui::Stroke::new(1., strip.border),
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
                        context_menu::show(&response, |ui| {
                            use workspace_tabs::TabAction;
                            use egui::{Key, Modifiers};
                            // Shortcuts act on the selected tab, so only its menu shows them.
                            let ctx = ui.ctx().clone();
                            let keys = |modifiers, key| active.then(|| context_menu::keys(&ctx, modifiers, key));
                            let close = keys(Modifiers::CTRL, Key::W);
                            let groups = [
                                vec![
                                    ("RefreshRepository", TabAction::Refresh(tab.id), true, keys(Modifiers::NONE, Key::F5)),
                                    ("RepositoryOpenExplorer", TabAction::OpenTool(tab.id, "Explorer"), true,
                                        keys(Modifiers::CTRL | Modifiers::ALT, Key::O)),
                                    ("RepositoryOpenConsole", TabAction::OpenTool(tab.id, "Bash"), true,
                                        keys(Modifiers::CTRL | Modifiers::ALT, Key::T)),
                                ],
                                vec![
                                    ("MoveLeft", TabAction::Move(tab.id, -1), index > 0, None),
                                    ("MoveRight", TabAction::Move(tab.id, 1), index + 1 < count, None),
                                ],
                            ];
                            for (n, group) in groups.into_iter().enumerate() {
                                if n > 0 {
                                    context_menu::separator(ui);
                                }
                                for (key, command, enabled, shortcut) in group {
                                    if context_menu::item(ui, strings::text(key), shortcut.as_deref(), enabled).clicked() {
                                        action = Some(command);
                                    }
                                }
                            }
                            if let Some(color) = tab_markers::picker(ui, marker) {
                                action = Some(TabAction::Marker(tab.id, color));
                                ui.close();
                            }
                            context_menu::separator(ui);
                            if context_menu::item(ui, strings::text("CloseTab"), close.as_deref(), true).clicked() {
                                action = Some(TabAction::Close(tab.id));
                            }
                            if context_menu::item(ui, strings::text("CloseOtherTabs"), None, count > 1).clicked() {
                                action = Some(TabAction::CloseOthers(tab.id));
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_interaction_tests::{frame, workspace};

    /// The strip is exactly one tab tall at any tab count. Selected and hovered highlights fill
    /// that height with rounded top corners only; the selected tab is the workspace's gray, meets
    /// the workspace with no line or gap, and keeps its shape when hovered. Light, Dark and
    /// high contrast.
    #[test]
    fn strip_is_one_tab_tall_and_highlights_round_their_top_corners() {
        let medium = workspace_style::radius::MEDIUM;
        let top_only = egui::CornerRadius { nw: medium, ne: medium, sw: 0, se: 0 };
        for (dark, contrast) in [(true, None), (false, None), (true, Some(workspace_style::ContrastColors::AQUATIC))] {
            workspace_style::force_contrast(contrast);
            let case = format!("dark: {dark}, high contrast: {}", contrast.is_some());
            let ctx = egui::Context::default();
            let mut app = workspace();
            app.settings.set("Appearance", serde_json::json!(u64::from(!dark)));
            theme(&ctx, &app.settings);
            app.selected = 1;
            // What a frame painted, read after the frame is released.
            let painted = |app: &mut Workspace, events| {
                let mut output = frame(&ctx, app, events);
                let shapes = std::mem::take(&mut output.shapes);
                output.drop_without_applying_deltas();
                shapes
                    .into_iter()
                    .filter_map(|s| match s.shape {
                        egui::Shape::Rect(rect) => Some(rect),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            painted(&mut app, vec![]);
            let rects = painted(&mut app, vec![]);
            let palette = ctx
                .data(|d| d.get_temp::<workspace_style::Palette>(egui::Id::unique("workspace-palette")))
                .unwrap();
            assert_eq!(palette.high_contrast, contrast.is_some(), "{case}");
            let strip_palette = if palette.high_contrast { palette } else { workspace_style::Palette::for_mode(true) };
            let selected_fill = if palette.high_contrast { palette.selected } else { palette.sidebar };
            let highlights = |rects: &[egui::epaint::RectShape], fill| -> Vec<egui::epaint::RectShape> {
                rects.iter().filter(|r| r.fill == fill && r.rect.height() == TAB_HEIGHT && r.rect.width() == 300.).cloned().collect()
            };
            let selected = highlights(&rects, selected_fill);
            assert_eq!(selected.len(), 1, "the selected tab shows its highlight unhovered, {case}");
            let tab = &selected[0];
            assert_eq!(tab.rect.center().x, 450., "the middle of three tabs");
            assert_eq!(tab.corner_radius, top_only, "{case}");
            let strip = |rects: &[egui::epaint::RectShape]| {
                rects
                    .iter()
                    .find(|r| r.fill == palette.tab_strip && r.rect.width() == 900. && r.rect.bottom() == tab.rect.bottom())
                    .map(|r| r.rect)
                    .unwrap_or_else(|| panic!("strip behind the tabs, {case}"))
            };
            assert_eq!(strip(&rects), egui::Rect::from_x_y_ranges(0.0..=900., tab.rect.y_range()), "no band above or below, {case}");
            if !palette.high_contrast {
                assert_eq!(palette.tab_strip, egui::Color32::from_gray(16));
            }
            let sidebar = rects
                .iter()
                .find(|r| r.fill == palette.sidebar && r.rect.left() == 0. && r.rect.top() >= tab.rect.top() && r.rect.height() > TAB_HEIGHT)
                .expect("sidebar panel");
            assert_eq!(sidebar.rect.top(), tab.rect.bottom(), "no gap under the strip, {case}");
            // Hovering an inactive tab fills the full strip height, rounded on top only.
            let first = egui::pos2(150., tab.rect.center().y);
            painted(&mut app, vec![egui::Event::PointerMoved(first)]);
            let rects = painted(&mut app, vec![]);
            // In high contrast the hover and selected fills can be the same color.
            let hover: Vec<_> = highlights(&rects, strip_palette.hover).into_iter().filter(|r| r.rect != tab.rect).collect();
            assert_eq!(hover.len(), 1, "{case}");
            assert_eq!((hover[0].rect.center().x, hover[0].rect.y_range()), (150., tab.rect.y_range()), "{case}");
            assert_eq!(hover[0].corner_radius, top_only, "{case}");
            assert!(highlights(&rects, selected_fill).contains(tab), "{case}");
            // Hovering the selected tab changes neither its shape nor its size.
            painted(&mut app, vec![egui::Event::PointerMoved(tab.rect.center())]);
            let rects = painted(&mut app, vec![]);
            assert_eq!(highlights(&rects, selected_fill), selected, "{case}");
            assert!(highlights(&rects, strip_palette.hover).iter().all(|r| r.rect == tab.rect), "{case}");
            // One tab spans the window; the strip is still exactly one tab tall.
            app.tabs.truncate(1);
            app.selected = 0;
            painted(&mut app, vec![egui::Event::PointerGone]);
            let rects = painted(&mut app, vec![]);
            assert_eq!(strip(&rects).height(), TAB_HEIGHT, "{case}");
        }
        workspace_style::force_contrast(None);
    }
}
