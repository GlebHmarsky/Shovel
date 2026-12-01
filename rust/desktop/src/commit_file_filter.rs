//! The bar above the Local Changes file panes: a path filter at the left and the view
//! mode menu at the right, plus the cached rows they produce (see `file_tree`).
use super::*;
use crate::workspace_style::{Palette, paint_icon};
use file_tree::{Pane, PaneModel, ViewMode};
use std::collections::HashSet;

/// Height of the bar; it never changes, filtered or not.
pub(super) const BAR_HEIGHT: f32 = 28.;

#[derive(Clone)]
enum Source {
    Context(Arc<Context>),
    Preview(Arc<[Change]>),
}
impl Source {
    fn entries(&self) -> &[Change] {
        match self {
            Self::Context(context) => &context.entries,
            Self::Preview(rows) => rows,
        }
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Context(a), Self::Context(b)) => Arc::ptr_eq(a, b),
            (Self::Preview(a), Self::Preview(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Rows built from one snapshot for one mode and filter. Holding the snapshot keeps its
/// address from being reused, so a new snapshot always rebuilds.
pub(super) struct Rows {
    source: Option<Source>,
    mode: ViewMode,
    filter: String,
    /// Lower-case paths, kept while the snapshot stays the same.
    lowered: Vec<String>,
    pub panes: Vec<PaneModel>,
    /// Visible files that Stage (index 0) or Unstage (index 1) can take.
    pub actionable: [usize; 2],
}
impl Rows {
    pub fn entries(&self) -> &[Change] {
        self.source.as_ref().map_or(&[], Source::entries)
    }
    pub fn mode(&self) -> ViewMode {
        self.mode
    }
}

#[derive(Default)]
pub(super) struct State {
    pub mode: ViewMode,
    pub filter: String,
    /// Folders collapsed this session, by pane, section and path. While a filter is typed
    /// every matching folder starts open and collapses in the second set.
    collapsed: HashSet<(Pane, u8, String)>,
    filter_collapsed: HashSet<(Pane, u8, String)>,
    pub rows: Option<Rows>,
    /// The mode menu chose a new mode for the workspace to save.
    pub mode_changed: bool,
    /// A keyboard move to scroll into view on the next frame.
    pub scroll_to: Option<(Pane, usize)>,
    /// Each pane's last scroll offset and height.
    viewports: Vec<(Pane, f32, f32)>,
    /// The filter box ended the last frame focused. An Esc right after a click arrives
    /// before egui applies the box's lock, which would drop its focus first.
    search_focused: bool,
}
impl State {
    fn lowered_filter(&self) -> String {
        self.filter.to_lowercase()
    }
    /// Whether the filter shows `path`: plain case-insensitive substring matching.
    pub fn shows(&self, path: &str) -> bool {
        self.filter.is_empty() || path.to_lowercase().contains(&self.lowered_filter())
    }
    /// Rebuilds the rows when the snapshot, mode or filter changed; true when it did.
    fn prepare(&mut self, context: Option<&Arc<Context>>, preview: Option<&Arc<[Change]>>) -> bool {
        let source = context.cloned().map(Source::Context).or_else(|| preview.cloned().map(Source::Preview));
        let filter = self.lowered_filter();
        let same_source = |rows: &Rows| match (&rows.source, &source) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if self.rows.as_ref().is_some_and(|rows| same_source(rows) && rows.mode == self.mode && rows.filter == filter) {
            return false;
        }
        if filter.is_empty() || self.rows.as_ref().is_some_and(|rows| rows.filter.is_empty() || !rows.filter.contains(&filter)) {
            // A new or wider filter opens every matching folder again.
            self.filter_collapsed.clear();
        }
        let entries = source.as_ref().map_or(&[][..], Source::entries);
        let lowered = match self.rows.take() {
            Some(rows) if same_source(&rows) && !rows.lowered.is_empty() => rows.lowered,
            _ if filter.is_empty() => vec![],
            _ => entries.iter().map(|entry| entry.path.to_lowercase()).collect(),
        };
        let shown = |entry: usize| filter.is_empty() || lowered[entry].contains(&filter);
        let mut panes = file_tree::build(entries, self.mode, &shown);
        let mut actionable = [0; 2];
        for pane in &mut panes {
            self.flatten(pane);
            for entry in pane.files() {
                let group = entries[entry].group;
                actionable[usize::from(group == Group::Staged)] += usize::from(group.can_stage() || group == Group::Staged);
            }
        }
        self.rows = Some(Rows { source, mode: self.mode, filter, lowered, panes, actionable });
        true
    }
    fn flatten(&self, pane: &mut PaneModel) {
        let set = if self.filter.is_empty() { &self.collapsed } else { &self.filter_collapsed };
        let kind = pane.pane;
        pane.flatten(&|section, path| set.contains(&(kind, section, path.to_owned())));
    }
    /// Opens or closes a folder in `rows` (taken out of `self` while drawn).
    pub fn toggle(&mut self, rows: &mut Rows, pane: Pane, section: u8, path: String) {
        let set = if self.filter.is_empty() { &mut self.collapsed } else { &mut self.filter_collapsed };
        let key = (pane, section, path);
        if !set.remove(&key) {
            set.insert(key);
        }
        for model in rows.panes.iter_mut().filter(|model| model.pane == pane) {
            self.flatten(model);
        }
    }
    pub fn viewport(&self, pane: Pane) -> Option<(f32, f32)> {
        self.viewports.iter().find(|(p, ..)| *p == pane).map(|(_, offset, height)| (*offset, *height))
    }
    pub fn set_viewport(&mut self, pane: Pane, offset: f32, height: f32) {
        self.viewports.retain(|(p, ..)| *p != pane);
        self.viewports.push((pane, offset, height));
    }
    fn search_id(path: &std::path::Path, inline: bool) -> egui::Id {
        egui::Id::unique(("commit-file-filter", path, inline))
    }
}

impl Editor {
    pub fn apply_file_view(&mut self, settings: &shovel_core::settings::Settings) {
        self.file_view.mode = ViewMode::from_id(settings.commit_file_view());
    }
    /// The mode the menu chose since the last call, as its setting id.
    pub fn take_file_view_change(&mut self) -> Option<&'static str> {
        std::mem::take(&mut self.file_view.mode_changed).then(|| self.file_view.mode.id())
    }
    /// Esc in a filled filter box clears it instead of closing the Commit window.
    pub(super) fn filter_takes_escape(&self, ctx: &egui::Context) -> bool {
        !self.file_view.filter.is_empty()
            && (self.file_view.search_focused
                || ctx.memory(|memory| memory.has_focus(State::search_id(&self.path, self.inline))))
    }
    /// Brings the cached rows up to date. A rebuild drops files the filter hides from the
    /// selection, and in the combined list selects both sides of a selected path.
    pub(super) fn prepare_file_rows(&mut self) {
        if !self.file_view.prepare(self.context.as_ref(), self.preview_rows.as_ref()) {
            return;
        }
        if !self.file_view.filter.is_empty() {
            let shown = |path: &str| self.file_view.shows(path);
            self.selection.retain(|(_, path)| shown(path));
            if self.selection_anchor.as_ref().is_some_and(|(_, path)| !shown(path)) {
                self.selection_anchor = None;
            }
        }
        if self.file_view.mode == ViewMode::Combined && let Some(rows) = &self.file_view.rows {
            let entries = rows.entries();
            let paths = self.selection.iter().filter(|(group, _)| *group != Group::Conflicted).map(|(_, path)| path.clone()).collect::<Vec<_>>();
            for path in paths {
                for group in [Group::Staged, Group::Unstaged, Group::Untracked] {
                    let start = entries.partition_point(|entry| (entry.group, entry.path.as_str()) < (group, path.as_str()));
                    if entries.get(start).is_some_and(|entry| entry.group == group && entry.path == path) {
                        self.selection.insert((group, path.clone()));
                    }
                }
            }
        }
    }
    /// Every file the focused pane shows (both sides in the combined list), for Ctrl+A.
    pub(super) fn visible_files(&self, staged: bool) -> BTreeSet<(Group, String)> {
        let Some(rows) = &self.file_view.rows else {
            return BTreeSet::new();
        };
        let entries = rows.entries();
        let wanted = if staged { Pane::Staged } else { Pane::Unstaged };
        rows.panes
            .iter()
            .filter(|model| model.pane == wanted || model.pane == Pane::Combined)
            .flat_map(PaneModel::files)
            .map(|entry| (entries[entry].group, entries[entry].path.clone()))
            .collect()
    }

    /// The filter box and the mode menu, in a bar of fixed height.
    pub(super) fn show_file_toolbar(&mut self, ui: &mut egui::Ui) {
        let p = Palette::current(ui);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), BAR_HEIGHT), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0., p.panel);
        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1., p.border));
        let menu = egui::Rect::from_center_size(egui::pos2(rect.right() - 20., rect.center().y), egui::vec2(32., 22.));
        let field = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 5., rect.center().y - 11.),
            egui::pos2(menu.left() - 6., rect.center().y + 11.),
        );
        self.filter_field(ui, field, &p);
        self.mode_menu(ui, menu, &p);
    }

    fn filter_field(&mut self, ui: &mut egui::Ui, field: egui::Rect, p: &Palette) {
        let id = State::search_id(&self.path, self.inline);
        let focused = self.file_view.search_focused || ui.memory(|memory| memory.has_focus(id));
        if focused && !self.file_view.filter.is_empty() && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.file_view.filter.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let painter = ui.painter().with_clip_rect(field.intersect(ui.clip_rect()));
        painter.rect(field, f32::from(crate::workspace_style::radius::SMALL), p.input, egui::Stroke::new(1., if focused { p.focus } else { p.border }), egui::StrokeKind::Inside);
        // A drawn magnifier: a ring and its handle.
        let lens = egui::pos2(field.left() + 11., field.center().y - 1.);
        let ink = egui::Stroke::new(1.4, p.muted);
        painter.circle_stroke(lens, 4., ink);
        painter.line_segment([lens + egui::vec2(2.9, 2.9), lens + egui::vec2(6., 6.)], ink);
        let clear = egui::Rect::from_center_size(egui::pos2(field.right() - 11., field.center().y), egui::vec2(18., 18.));
        let text_rect = egui::Rect::from_min_max(egui::pos2(field.left() + 20., field.top() + 1.), egui::pos2(clear.left() - 2., field.bottom() - 1.));
        let hint = text("CommitFilterHint");
        let response = ui.put(
            text_rect,
            egui::TextEdit::singleline(&mut self.file_view.filter)
                .id(id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::LEFT_CENTER)
                .char_limit(512)
                .hint_text(hint)
                // Keep focus on Esc so it reaches this box; egui otherwise drops focus first.
                .event_filter(egui::EventFilter { horizontal_arrows: true, escape: true, ..Default::default() })
                .desired_width(text_rect.width()),
        );
        self.file_view.search_focused = response.has_focus();
        let label = text("CommitFilterName");
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
        if self.file_view.filter.is_empty() {
            return;
        }
        // The clear control occupies reserved space, so the field never changes size.
        let clear = ui.interact(clear, id.with("clear"), egui::Sense::click());
        let name = text("CommitFilterClear");
        clear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
        if clear.hovered() || clear.has_focus() {
            ui.painter().rect_filled(clear.rect.shrink(1.), f32::from(crate::workspace_style::radius::SMALL), if clear.is_pointer_button_down_on() { p.pressed } else { p.hover });
        }
        if clear.has_focus() {
            ui.painter().rect_stroke(clear.rect.shrink(1.), f32::from(crate::workspace_style::radius::SMALL), egui::Stroke::new(1., p.focus), egui::StrokeKind::Inside);
        }
        let center = clear.rect.center();
        let color = if clear.hovered() { p.text } else { p.muted };
        for direction in [egui::vec2(3.5, 3.5), egui::vec2(3.5, -3.5)] {
            ui.painter().line_segment([center - direction, center + direction], egui::Stroke::new(1.4, color));
        }
        if clear.on_hover_text(name).clicked() {
            self.file_view.filter.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }

    fn mode_menu(&mut self, ui: &mut egui::Ui, rect: egui::Rect, p: &Palette) {
        let id = egui::Id::unique(("commit-file-view", &self.path, self.inline));
        let response = ui.interact(rect, id, egui::Sense::click());
        let current = self.file_view.mode;
        let label = strings::format("CommitViewMenu", &[&text(current.label())]);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        if ui.is_enabled() && (open || response.hovered() || response.is_pointer_button_down_on()) {
            ui.painter().rect_filled(rect, f32::from(crate::workspace_style::radius::SMALL), if open || response.is_pointer_button_down_on() { p.pressed } else { p.hover });
        }
        if response.has_focus() {
            ui.painter().rect_stroke(rect, f32::from(crate::workspace_style::radius::SMALL), egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        let color = if ui.is_enabled() { p.text } else { p.disabled };
        mode_glyph(ui, egui::pos2(rect.left() + 11., rect.center().y), current, color);
        paint_icon(ui, egui::pos2(rect.right() - 8., rect.center().y + 1.), crate::workspace_style::icon::CARET_DOWN, 9., color);
        let response = response.on_hover_text(&label);
        let mut chosen = None;
        egui::Popup::menu(&response).show(|ui| {
            for mode in ViewMode::ALL {
                if ui.add(egui::Button::selectable(mode == current, text(mode.label()))).clicked() {
                    chosen = Some(mode);
                }
            }
        });
        if let Some(mode) = chosen.filter(|mode| *mode != current) {
            self.file_view.mode = mode;
            self.file_view.mode_changed = true;
            ui.ctx().request_repaint();
        }
    }
}

/// Each mode's picture, drawn as lines: a list, an indented tree, or check boxes.
fn mode_glyph(ui: &egui::Ui, center: egui::Pos2, mode: ViewMode, color: egui::Color32) {
    let painter = ui.painter();
    let stroke = egui::Stroke::new(1.4, color);
    let line = |x0: f32, x1: f32, y: f32| {
        painter.line_segment([center + egui::vec2(x0, y), center + egui::vec2(x1, y)], stroke);
    };
    match mode {
        ViewMode::List => {
            for y in [-4., 0., 4.] {
                line(-6., 6., y);
            }
        }
        ViewMode::Tree => {
            line(-6., 6., -4.);
            line(-2., 6., 0.);
            line(-2., 6., 4.);
            painter.line_segment([center + egui::vec2(-5., -3.), center + egui::vec2(-5., 4.)], egui::Stroke::new(1., color));
        }
        ViewMode::Combined => {
            for y in [-3., 3.] {
                painter.rect_stroke(
                    egui::Rect::from_center_size(center + egui::vec2(-4., y), egui::Vec2::splat(4.)),
                    1.,
                    egui::Stroke::new(1., color),
                    egui::StrokeKind::Middle,
                );
                line(0., 6., y);
            }
        }
    }
}
