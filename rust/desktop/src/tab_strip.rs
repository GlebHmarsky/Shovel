//! Repository tab strip above the workspace.
use super::*;

/// Height of one repository tab, and of the strip: no band above or below the tabs.
const TAB_HEIGHT: f32 = 21.;
/// Room for one ahead or behind arrow before its count, and the gap between the counts.
const COUNT_ARROW: f32 = 10.;
const COUNT_GAP: f32 = 4.;
/// The ahead/behind counts hide when the name would keep less room than this.
const COUNTS_TITLE_ROOM: f32 = 48.;
/// A tab not shown keeps this much room at its right end for its spinner or badge, mirroring
/// the marker dot on the left; narrower tabs show neither.
const INDICATOR_ROOM: f32 = 19.;
const INDICATOR_MIN_WIDTH: f32 = 40.;
/// The badge's disc.
const BADGE_RADIUS: f32 = 5.5;

/// What a tab not shown says about its repository's own commands, at its right end.
enum Indicator {
    /// A user command waits or runs there: a spinner, and the action and Git's progress.
    Working(String),
    /// One ended there while another tab was shown: a check or a cross until the tab is opened.
    Finished { failed: bool, text: String },
}

/// Tab `tab`'s indicator. A spinner appears only once its command has gone on
/// [`header_status::HOUSEKEEPING_DELAY`], so a quick one never flashes it.
fn tab_indicator(
    operations: &crate::operations::Controller,
    markers: &tab_markers::Controller,
    tab: &Tab,
    records: &[shovel_core::scheduler::Record],
    ctx: &egui::Context,
) -> Option<Indicator> {
    #[cfg(test)]
    let pinned = markers.pinned_work.get(&tab.id).cloned();
    #[cfg(not(test))]
    let pinned = None;
    if let Some(work) = pinned.or_else(|| operations.tab_work(&tab.path, records)) {
        let waited = (chrono::Utc::now() - work.started).to_std().unwrap_or_default();
        let delay = std::time::Duration::from_secs_f64(header_status::HOUSEKEEPING_DELAY);
        if waited >= delay {
            return Some(Indicator::Working(work.text));
        }
        ctx.request_repaint_after(delay - waited);
    }
    let (outcome, left) = markers.outcome(tab.id)?;
    if let Some(left) = left {
        ctx.request_repaint_after(left);
    }
    Some(Indicator::Finished { failed: outcome.failed, text: outcome.text.clone() })
}

/// The spinner, or the badge: a green disc with a check, or a red one with a cross.
fn paint_indicator(ui: &egui::Ui, painter: &egui::Painter, center: egui::Pos2, indicator: &Indicator, color: egui::Color32, strip: &workspace_style::Palette) {
    match indicator {
        Indicator::Working(_) => {
            let rect = egui::Rect::from_center_size(center, egui::Vec2::splat(header_status::SMALL_SPINNER));
            header_status::paint_spinner(ui.ctx(), painter, rect, color);
        }
        Indicator::Finished { failed, .. } => {
            // Fixed status colors, as file badges use; high contrast keeps its own two.
            let (fill, glyph) = match (strip.high_contrast, failed) {
                (true, _) => (strip.text, strip.tab_strip),
                (false, true) => (workspace_style::Palette::change_status('D', true), strip.tab_strip),
                (false, false) => (workspace_style::Palette::change_status('A', true), strip.tab_strip),
            };
            painter.circle_filled(center, BADGE_RADIUS, fill);
            let icon = if *failed { workspace_style::icon::X } else { workspace_style::icon::CHECK };
            workspace_style::paint_icon(ui, center, icon, 9., glyph);
        }
    }
}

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
        // The shown tab's badge has been seen; its header shows its own commands.
        if let Some(tab) = self.tabs.get(self.selected) {
            self.tab_markers.seen(tab.id);
        }
        let records = self.scheduler.active_records();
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
                        let counts_on = tab_markers::counts_shown(&self.settings, &tab.path);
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
                        let color = match (active, palette.high_contrast) {
                            (true, true) => palette.selection_text,
                            (true, false) => palette.text,
                            (false, true) if hovered => strip.selection_text,
                            (false, _) if hovered => strip.text,
                            (false, _) => strip.muted,
                        };
                        let summary = self.tab_markers.summary(tab);
                        // Counts are opt-in per repository from the tab's context menu.
                        let (behind, ahead) = if counts_on { summary.counts() } else { (0, 0) };
                        // Only a chosen marker color shows a dot; it fills while there are local changes.
                        let dot = width > 20. && marker.is_some();
                        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                        // ↓behind ↑ahead right after the dot, a zero count left out. They hide when
                        // the name would keep less than COUNTS_TITLE_ROOM on a narrow tab.
                        let small = egui::FontId::proportional(workspace_style::type_scale::SMALL);
                        let counts: Vec<_> = [(true, behind), (false, ahead)]
                            .into_iter()
                            .filter(|(_, count)| *count > 0)
                            .map(|(down, count)| (down, painter.layout_no_wrap(count.to_string(), small.clone(), color)))
                            .collect();
                        let counts_left = rect.left() + if dot { 17. } else { 5. };
                        let counts_width: f32 = counts.iter().map(|(_, g)| COUNT_ARROW + g.size().x).sum::<f32>()
                            + COUNT_GAP * counts.len().saturating_sub(1) as f32;
                        let lead = if dot { 19. } else { 4. };
                        let counted_lead = counts_left - rect.left() + counts_width + 5.;
                        let show_counts = !counts.is_empty() && width - 2. * counted_lead >= COUNTS_TITLE_ROOM;
                        let lead = if show_counts { counted_lead } else { lead };
                        let mut title_rect = rect.shrink2(egui::vec2(4., 0.));
                        title_rect.min.x = rect.left() + lead;
                        if lead > 4. && width >= 64. {
                            title_rect.max.x = rect.right() - lead;
                        }
                        let indicator = (!active && width >= INDICATOR_MIN_WIDTH)
                            .then(|| tab_indicator(&self.operations, &self.tab_markers, tab, &records, &ctx))
                            .flatten();
                        // The indicator's room is kept on both sides where the name is centred,
                        // so the name never moves when a spinner or badge comes or goes.
                        if indicator.is_some() {
                            title_rect.max.x = title_rect.max.x.min(rect.right() - INDICATOR_ROOM);
                            if width >= 64. {
                                title_rect.min.x = title_rect.min.x.max(rect.left() + INDICATOR_ROOM);
                            }
                        }
                        if show_counts {
                            let mut x = counts_left;
                            for (down, galley) in counts {
                                let arrow = if down { workspace_style::icon::ARROW_DOWN } else { workspace_style::icon::ARROW_UP };
                                workspace_style::paint_icon(ui, egui::pos2(x + COUNT_ARROW / 2., rect.center().y), arrow, 11., color);
                                x += COUNT_ARROW;
                                let size = galley.size();
                                painter.galley(egui::pos2(x, rect.center().y - size.y / 2.), galley, color);
                                x += size.x + COUNT_GAP;
                            }
                        }
                        let mut job = egui::text::LayoutJob::simple_singleline(name.visual().to_owned(), egui::FontId::proportional(workspace_style::type_scale::SMALL), color);
                        job.wrap.max_width = title_rect.width().max(1.);
                        job.wrap.max_rows = 1;
                        let galley = painter.layout_job(job);
                        painter.galley(title_rect.center() - galley.size()/2., galley, color);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, ui.is_enabled(), name.spoken()));
                        workspace_style::report_selected(&ctx, response.id, active);
                        let dot_center = response.rect.left_center() + egui::vec2(10., 0.);
                        if let Some(color) = marker {
                            tab_markers::paint_marker(ui.painter(), dot_center, color, status);
                        }
                        if let Some(indicator) = &indicator {
                            let center = response.rect.right_center() - egui::vec2(10., 0.);
                            paint_indicator(ui, &painter, center, indicator, color, &strip);
                        }
                        let indicator_text = indicator.map(|indicator| match indicator {
                            Indicator::Working(text) | Indicator::Finished { text, .. } => text,
                        });
                        // Dividers part neighbouring inactive tabs only; the selected tab needs none.
                        if index + 1 < count && !active && index + 1 != self.selected {
                            ui.painter().vline(
                                response.rect.right() - 0.5,
                                (response.rect.top() + 4.)..=(response.rect.bottom() - 4.),
                                egui::Stroke::new(1., strip.border),
                            );
                        }
                        // The spoken counts and the tooltip below are built only when asked for,
                        // not for every tab every frame.
                        let spoken_counts = || {
                            [("SidebarBehind", behind), ("SidebarAhead", ahead)]
                                .into_iter()
                                .filter(|(_, count)| *count > 0)
                                .map(|(key, count)| strings::format(key, &[&count.to_string()]))
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        ctx.accesskit_node_builder(response.id, |node| {
                            if name.reordered() {
                                node.set_label(name.spoken());
                            }
                            let spoken_counts = spoken_counts();
                            let description = [Some(root.spoken().to_owned()), (!spoken_counts.is_empty()).then_some(spoken_counts), indicator_text.clone()];
                            node.set_description(description.into_iter().flatten().collect::<Vec<_>>().join(", "));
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
                        context_menu::show_icons(&response, |ui| {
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
                                vec![("TabCopyPath", TabAction::CopyPath(tab.id), true, None)],
                            ];
                            for (n, group) in groups.into_iter().enumerate() {
                                if n > 0 {
                                    context_menu::separator(ui);
                                }
                                for (key, command, enabled, shortcut) in group {
                                    let icon = workspace_style::MenuIcon::item(key);
                                    if context_menu::icon_item(ui, icon, strings::text(key), shortcut.as_deref(), enabled).clicked() {
                                        action = Some(command);
                                    }
                                }
                            }
                            if let Some(color) = tab_markers::picker(ui, marker) {
                                action = Some(TabAction::Marker(tab.id, color));
                                ui.close();
                            }
                            if check_item(ui, strings::text("TabShowCounts"), counts_on).clicked() {
                                action = Some(TabAction::Counts(tab.id, !counts_on));
                            }
                            let icon = workspace_style::MenuIcon::item("RepoSettingsMenu");
                            if context_menu::icon_item(ui, icon, strings::text("RepoSettingsMenu"), None, true).clicked() {
                                action = Some(TabAction::Settings(tab.id));
                            }
                            context_menu::separator(ui);
                            let icon = workspace_style::MenuIcon::item("CloseTab");
                            if context_menu::icon_item(ui, icon, strings::text("CloseTab"), close.as_deref(), true).clicked() {
                                action = Some(TabAction::Close(tab.id));
                            }
                            if context_menu::item(ui, strings::text("CloseOtherTabs"), None, count > 1).clicked() {
                                action = Some(TabAction::CloseOthers(tab.id));
                            }
                        });
                        // Path; with counts on the branch, ahead/behind and Git's last fetch; then a
                        // marked tab's local changes.
                        workspace_style::lazy_hover_text(response, || {
                            let mut tip = vec![root.visual().to_owned()];
                            tip.extend(indicator_text.clone());
                            if counts_on {
                                if let Some(branch) = &summary.branch {
                                    tip.push(strings::format("TabStatusBranch", &[branch]));
                                }
                                if let shovel_core::divergence::State::Available { .. } = summary.state {
                                    let spoken_counts = spoken_counts();
                                    tip.push(if spoken_counts.is_empty() { strings::text("TabStatusInSync") } else { spoken_counts });
                                }
                                match summary.fetched {
                                    Some(Some(time)) => tip.push(strings::format(
                                        "TabStatusLastFetch",
                                        &[&dates::local(&ctx, &chrono::DateTime::<chrono::Utc>::from(time))],
                                    )),
                                    Some(None) => tip.push(strings::text("TabStatusNeverFetched")),
                                    None => {}
                                }
                            }
                            if marker.is_some() {
                                tip.push(strings::text(status.label()));
                            }
                            tip.join("\n")
                        });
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

/// A menu item that turns a setting on or off: a check at its right end while on, spoken
/// as a checked menu item. Choosing it closes the menu.
fn check_item(ui: &mut egui::Ui, label: String, checked: bool) -> egui::Response {
    let response = context_menu::item(ui, label.as_str(), None, true);
    if checked {
        let center = egui::pos2(response.rect.right() - 10., response.rect.center().y);
        let color = ui.style().interact(&response).text_color();
        workspace_style::paint_icon(ui, center, workspace_style::icon::CHECK, 13., color);
    }
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::Role::MenuItemCheckBox);
        node.set_toggled(checked.into());
    });
    response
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

    /// Pull/push counts are off by default and turned on per repository from the tab's
    /// context menu, remembered across restarts. With them on a tab shows ↓behind ↑ahead from
    /// the last automatic fetch, a zero count left out and nothing when in sync; they hide when
    /// the tabs get too narrow. Local changes never draw a dot on a tab without a marker color.
    #[test]
    fn counts_show_only_when_turned_on_and_unmarked_tabs_have_no_dot() {
        use crate::workspace_interaction_tests::{accessibility, sidebar_click};
        use shovel_core::divergence::State;
        use std::path::Path;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = workspace();
        app.settings.set("Appearance", serde_json::json!(0));
        theme(&ctx, &app.settings);
        let mut git = shovel_core::git::Git::discover(None, &Cancellation::default()).unwrap();
        // Isolated from the owner's Git configuration.
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some("NUL".into()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        app.git = Some(Arc::new(git));
        app.selected = 1;
        let counts = |ahead, behind| crate::auto_fetch::Counts { branch: Some("main".into()), state: State::Available { ahead, behind } };
        app.tab_markers.record_fetch(1, Some(counts(1, 3)), None);
        app.tab_markers.record_fetch(2, Some(counts(0, 0)), None);
        app.tab_markers.record_fetch(3, Some(counts(0, 2)), None);
        for (id, status) in [(1, tab_markers::Status::Changed), (2, tab_markers::Status::Clean), (3, tab_markers::Status::Changed)] {
            app.tab_markers.observe(id, status);
        }
        // The strip's texts left to right, and its filled dots, read after the frame is released.
        let painted = |app: &mut Workspace| {
            let mut output = frame(&ctx, app, vec![]);
            let shapes = std::mem::take(&mut output.shapes);
            output.drop_without_applying_deltas();
            let strip = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == egui::Color32::from_gray(16) && r.rect.width() == 900. => Some(r.rect),
                    _ => None,
                })
                .expect("the tab strip");
            let mut texts = Vec::new();
            let mut dots = Vec::new();
            for shape in shapes {
                match shape.shape {
                    egui::Shape::Text(text) if strip.y_range().contains(text.pos.y) => texts.push((text.pos.x, text.galley.text().to_owned())),
                    egui::Shape::Circle(circle) if strip.contains(circle.center) && circle.fill != egui::Color32::TRANSPARENT => dots.push(circle.center.x),
                    _ => {}
                }
            }
            texts.sort_by(|a, b| a.0.total_cmp(&b.0));
            (texts.into_iter().map(|(_, t)| t).collect::<Vec<_>>(), dots)
        };
        painted(&mut app);
        let (texts, dots) = painted(&mut app);
        assert_eq!(texts, ["Alpha", "Bravo", "Charlie"], "counts are off by default");
        assert!(dots.is_empty(), "no dot without a marker color, even with local changes");
        // Turn counts on for Alpha and Bravo; Charlie keeps them off.
        for name in ["Alpha", "Bravo"] {
            sidebar_click(&ctx, &mut app, name, egui::PointerButton::Secondary);
            let tree = accessibility(&ctx, &mut app, vec![]);
            let item = tree.nodes.iter().find(|(_, n)| n.label() == Some("Show pull/push counts")).map(|(_, n)| (n.role(), n.toggled()));
            assert_eq!(item, Some((egui::Role::MenuItemCheckBox, Some(false.into()))), "{name}");
            sidebar_click(&ctx, &mut app, "Show pull/push counts", egui::PointerButton::Primary);
        }
        assert!(tab_markers::counts_shown(&app.settings, Path::new("Alpha")));
        assert!(!tab_markers::counts_shown(&app.settings, Path::new("Charlie")));
        let (texts, dots) = painted(&mut app);
        // Headless frames have no icon font, so the arrows are not painted here.
        assert_eq!(texts, ["3", "1", "Alpha", "Bravo", "Charlie"], "in sync shows nothing, a zero count is left out");
        assert!(dots.is_empty());
        // Remembered across restarts; the menu shows it checked and turns it off again.
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().to_owned());
        store.load().unwrap();
        store.save(&app.settings).unwrap();
        let restored = SettingsStore::new(temp.path().to_owned()).load().unwrap();
        assert!(tab_markers::counts_shown(&restored, Path::new("Alpha")));
        assert!(!tab_markers::counts_shown(&restored, Path::new("Charlie")));
        sidebar_click(&ctx, &mut app, "Bravo", egui::PointerButton::Secondary);
        let tree = accessibility(&ctx, &mut app, vec![]);
        let toggled = tree.nodes.iter().find(|(_, n)| n.label() == Some("Show pull/push counts")).and_then(|(_, n)| n.toggled());
        assert_eq!(toggled, Some(true.into()));
        sidebar_click(&ctx, &mut app, "Show pull/push counts", egui::PointerButton::Primary);
        assert!(!tab_markers::counts_shown(&app.settings, Path::new("Bravo")));
        // Thirteen tabs are too narrow for counts.
        for index in 4..=13 {
            let index = app.ensure_tab(PathBuf::from(format!("Tab{index}"))).unwrap();
            let id = app.tabs[index].id;
            app.tab_markers.observe(id, tab_markers::Status::Clean);
        }
        let (texts, _) = painted(&mut app);
        assert!(!texts.iter().any(|t| ["1", "2", "3"].contains(&t.as_str())), "{texts:?}");
        // A closed tab forgets its last fetch's counts and time with the rest of its status.
        app.tab_markers.record_fetch(1, None, Some(std::time::SystemTime::now()));
        app.close_tab(1, &ctx);
        let closed = app.retained_tabs.iter().find(|tab| tab.id == 1).unwrap();
        let summary = app.tab_markers.summary(closed);
        assert_eq!((summary.counts(), summary.fetched), ((0, 0), None));
    }

    /// A tab not shown spins while a command of its repository runs, but only once it has
    /// gone on a quarter second, so a quick one never flashes; the shown tab never spins (its
    /// header does). A badge takes the spinner's place after the command ends there and stays
    /// until the tab is opened. Neither moves the name.
    #[test]
    fn background_tabs_spin_late_and_keep_a_badge_until_opened() {
        use crate::operations::TabWork;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = workspace();
        app.selected = 1;
        let red = workspace_style::Palette::change_status('D', true);
        // Spinner centres, badge discs and the first tab's name position and description.
        let painted = |app: &mut Workspace| {
            let output = crate::workspace_interaction_tests::released(frame(&ctx, app, vec![]));
            let strip = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == egui::Color32::from_gray(16) && r.rect.width() == 900. => Some(r.rect),
                    _ => None,
                })
                .expect("the tab strip");
            let mut spinners = Vec::new();
            let mut discs = Vec::new();
            let mut alpha = None;
            for shape in &output.shapes {
                match &shape.shape {
                    egui::Shape::Path(path) if path.points.len() == 16 && strip.contains(path.points[0]) => {
                        spinners.push(egui::Rect::from_points(&path.points).center().x);
                    }
                    egui::Shape::Circle(circle) if strip.contains(circle.center) => discs.push((circle.center.x, circle.fill)),
                    egui::Shape::Text(text) if text.galley.text() == "Alpha" => alpha = Some(text.pos.x),
                    _ => {}
                }
            }
            let tree = output.platform_output.accesskit_update.expect("accessibility is on");
            let description = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == egui::Role::Tab && n.label() == Some("Alpha"))
                .and_then(|(_, n)| n.description().map(str::to_owned))
                .unwrap_or_default();
            (spinners, discs, alpha.expect("Alpha's name"), description)
        };
        let (_, _, resting, _) = painted(&mut app);
        let (alpha, bravo) = (app.tabs[0].id, app.tabs[1].id);
        let work = |ago| TabWork { text: "Push: Writing objects: 60% (9/15)".into(), started: chrono::Utc::now() - chrono::Duration::milliseconds(ago) };
        app.tab_markers.pinned_work.insert(alpha, work(0));
        let (spinners, _, name, description) = painted(&mut app);
        assert!(spinners.is_empty(), "a command that just started shows no spinner yet");
        assert!(!description.contains("Push"), "{description}");
        assert_eq!(name, resting);
        app.tab_markers.pinned_work.insert(alpha, work(1000));
        // The shown tab's own command spins in its header, not on its tab.
        app.tab_markers.pinned_work.insert(bravo, work(1000));
        let (spinners, discs, name, description) = painted(&mut app);
        assert_eq!(spinners.len(), 1, "only the tab not shown spins");
        assert!(spinners[0] > 250. && spinners[0] < 300., "at the first tab's right end: {spinners:?}");
        assert!(discs.is_empty());
        assert!(description.contains("Push: Writing objects: 60% (9/15)"), "{description}");
        assert_eq!(name, resting, "the name does not move for the spinner");
        // It ended: the badge takes the spinner's place, and stays until the tab is opened.
        app.tab_markers.pinned_work.clear();
        app.tab_markers.finished(alpha, true, "Push origin/main: Failed: rejected".into());
        app.tab_markers.finished(alpha, false, "Fetch origin: Already up to date".into());
        let (spinners, discs, name, description) = painted(&mut app);
        assert!(spinners.is_empty());
        assert_eq!(discs.len(), 1);
        assert_eq!(discs[0].1, red, "a later success does not hide an unseen failure");
        assert!((discs[0].0 - 290.).abs() < 0.5, "where the spinner was: {discs:?}");
        assert!(description.contains("Failed: rejected"), "{description}");
        assert_eq!(name, resting);
        app.select_tab(0, &ctx);
        painted(&mut app);
        app.select_tab(1, &ctx);
        let (_, discs, _, _) = painted(&mut app);
        assert!(discs.is_empty(), "opening the tab cleared its badge");
    }

    /// A tab's menu copies the repository's full local path and has no Move items: tabs are
    /// reordered by dragging only.
    #[test]
    fn tab_menu_copies_the_full_repository_path_and_has_no_move_items() {
        use crate::workspace_interaction_tests::{accessibility, button, sidebar_click, sidebar_point};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = workspace();
        let path = PathBuf::from(r"C:\Users\Someone\Source Code\Bravo");
        app.tabs[1].path = path.clone();
        let labels = |app: &mut Workspace| -> Vec<String> {
            accessibility(&ctx, app, vec![]).nodes.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
        };
        sidebar_click(&ctx, &mut app, "Bravo", egui::PointerButton::Secondary);
        let copy = strings::text("TabCopyPath");
        assert_eq!(copy, "Copy repository path");
        let menu = labels(&mut app);
        assert!(menu.contains(&copy), "the tab menu offers {copy}: {menu:?}");
        assert!(menu.contains(&strings::text("CloseTab")), "{menu:?}");
        assert!(!menu.iter().any(|l| l.starts_with("Move ")), "no Move items, tabs reorder by dragging: {menu:?}");
        let (point, disabled) = sidebar_point(&ctx, &mut app, &copy).unwrap();
        assert!(!disabled);
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
        let mut copied = Vec::new();
        for pressed in [true, false] {
            let mut output = frame(&ctx, &mut app, vec![button(point, pressed)]);
            copied.extend(std::mem::take(&mut output.platform_output.commands).into_iter().filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text),
                _ => None,
            }));
            output.drop_without_applying_deltas();
        }
        assert_eq!(copied, [path.to_string_lossy().into_owned()]);
        assert!(!labels(&mut app).contains(&copy), "choosing the item closes the menu");
    }
}
