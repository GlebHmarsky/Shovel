//! The bar above the Local Changes file panes, plus the cached rows it produces (see
//! `file_tree`). Compact, it shows a magnifier and the view mode button at its right.
//! The magnifier or Ctrl+F opens the path filter: the bar grows to [`BAR_HEIGHT`] and
//! the magnifier slides left to lead the field (at once under Windows "reduce
//! animations"). Esc, or leaving the field while it is empty, folds it back; a typed
//! filter keeps it open so a filtered list is never hidden.
use super::*;
use crate::workspace_style::{Palette, icon, paint_icon};
use file_tree::{Pane, PaneModel, ViewMode};
use std::collections::HashSet;

/// Height of the bar while the filter field shows.
pub(super) const BAR_HEIGHT: f32 = 28.;
/// Height of the bar with the field folded away.
pub(super) const COMPACT_HEIGHT: f32 = 18.;
/// Duration of the bar's growth and the magnifier's slide.
const SLIDE_SECONDS: f32 = 0.12;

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
    pub search_focused: bool,
    /// The magnifier or Ctrl+F opened the field; a typed filter keeps it open as well.
    search_open: bool,
    /// Give the field focus when it is next drawn.
    focus_search: bool,
    /// The last open or fold happens at once (Windows "reduce animations").
    instant: bool,
}
impl State {
    /// Whether the bar shows the filter field.
    pub fn search_shown(&self) -> bool {
        self.search_open || !self.filter.is_empty()
    }
    /// Shows the field and focuses it (the magnifier, Ctrl+F).
    pub fn open_search(&mut self) {
        if !self.search_shown() {
            self.instant = crate::header_status::reduced_motion();
        }
        self.search_open = true;
        self.focus_search = true;
    }
    /// Clears the filter and folds the field away.
    fn close_search(&mut self) {
        if self.search_shown() {
            self.instant = crate::header_status::reduced_motion();
        }
        self.search_open = false;
        self.focus_search = false;
        self.search_focused = false;
        self.filter.clear();
    }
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
    /// Ctrl+F in Local Changes: show the filter field and focus it.
    pub(super) fn open_file_search(&mut self, ctx: &egui::Context) {
        self.file_view.open_search();
        ctx.request_repaint();
    }
    /// Esc in the open filter field clears and folds it instead of closing the Commit window.
    pub(super) fn filter_takes_escape(&self, ctx: &egui::Context) -> bool {
        self.file_view.search_shown()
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

    /// The bar: compact, or growing to [`BAR_HEIGHT`] while the filter field shows.
    /// Returns its height this frame.
    pub(super) fn show_file_toolbar(&mut self, ui: &mut egui::Ui) -> f32 {
        let p = Palette::current(ui);
        let id = State::search_id(&self.path, self.inline);
        let focused = self.file_view.search_focused || ui.memory(|memory| memory.has_focus(id));
        if self.file_view.search_shown() && focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.file_view.close_search();
            ui.memory_mut(|memory| memory.surrender_focus(id));
        }
        let duration = if self.file_view.instant { 0. } else { SLIDE_SECONDS };
        // Asked every frame, folded too, so the first opening already slides.
        let shown = ui.ctx().animate_bool_with_time_and_easing(id.with("slide"), self.file_view.search_shown(), duration, egui::emath::easing::cubic_out);
        let height = egui::lerp(COMPACT_HEIGHT..=BAR_HEIGHT, shown);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0., p.panel);
        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1., p.border));
        let menu = egui::Rect::from_center_size(egui::pos2(rect.right() - 18., rect.center().y), egui::vec2(28., 16.));
        // The field keeps 4 points above and below at full height and grows with the bar.
        let half = (height - 8.) / 2.;
        let field = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 5., rect.center().y - half),
            egui::pos2(menu.left() - 6., rect.center().y + half),
        );
        self.filter_field(ui, (rect, field, menu), shown, &p);
        self.mode_menu(ui, menu, &p);
        height
    }

    /// The magnifier button while folded; the field it leads while open. `shown` runs
    /// from 0 (folded) to 1 (open) as the bar grows.
    fn filter_field(&mut self, ui: &mut egui::Ui, (bar, field, menu): (egui::Rect, egui::Rect, egui::Rect), shown: f32, p: &Palette) {
        let id = State::search_id(&self.path, self.inline);
        let corner = egui::pos2(menu.left() - 12., bar.center().y);
        let glass = corner.lerp(egui::pos2(field.left() + 11., field.center().y), shown);
        let focused = self.file_view.search_focused || ui.memory(|memory| memory.has_focus(id));
        if shown > 0. {
            let mut painter = ui.painter().with_clip_rect(bar.intersect(ui.clip_rect()));
            painter.set_opacity(shown);
            painter.rect(field, f32::from(crate::workspace_style::radius::SMALL), p.input, egui::Stroke::new(1., if focused { p.focus } else { p.border }), egui::StrokeKind::Inside);
        }
        if !self.file_view.search_shown() {
            self.file_view.search_focused = false;
            let button = ui.interact(egui::Rect::from_center_size(glass, egui::vec2(20., 16.)), id.with("open"), egui::Sense::click());
            let name = text("CommitFilterOpen");
            let keys = crate::context_menu::keys(ui.ctx(), egui::Modifiers::CTRL, egui::Key::F);
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
            ui.ctx().accesskit_node_builder(button.id, |node| node.set_keyboard_shortcut(keys.as_str()));
            hover_fill(ui, &button, false, p);
            let color = if !ui.is_enabled() { p.disabled } else if button.hovered() { p.text } else { p.muted };
            paint_icon(ui, glass, icon::MAGNIFYING_GLASS, 13., color);
            if button.on_hover_text(format!("{name} ({keys})")).clicked() {
                self.file_view.open_search();
                ui.ctx().request_repaint();
            }
            return;
        }
        paint_icon(ui, glass, icon::MAGNIFYING_GLASS, 13., p.muted);
        let clear = egui::Rect::from_center_size(egui::pos2(field.right() - 11., field.center().y), egui::vec2(18., 18.));
        let text_rect = egui::Rect::from_min_max(egui::pos2(field.left() + 20., field.top() + 1.), egui::pos2(clear.left() - 2., field.bottom() - 1.));
        if std::mem::take(&mut self.file_view.focus_search) {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let hint = text("CommitFilterHint");
        let opacity = ui.opacity();
        ui.set_opacity(opacity * shown);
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
        ui.set_opacity(opacity);
        let had_focus = std::mem::replace(&mut self.file_view.search_focused, response.has_focus());
        let label = text("CommitFilterName");
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
        if self.file_view.filter.is_empty() {
            // Leaving an empty field folds it.
            if had_focus && !response.has_focus() {
                self.file_view.close_search();
            }
            return;
        }
        // The clear control occupies reserved space, so the field never changes size.
        let clear = ui.interact(clear, id.with("clear"), egui::Sense::click());
        let name = text("CommitFilterClear");
        clear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
        hover_fill(ui, &clear, false, p);
        let color = if clear.hovered() { p.text } else { p.muted };
        paint_icon(ui, clear.rect.center(), icon::X, 13., color);
        if clear.on_hover_text(name).clicked() {
            self.file_view.filter.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }

    /// A small icon button with a caret; its dropdown lists each mode with its icon and
    /// name, the current one checked.
    fn mode_menu(&mut self, ui: &mut egui::Ui, rect: egui::Rect, p: &Palette) {
        let id = egui::Id::unique(("commit-file-view", &self.path, self.inline));
        let response = ui.interact(rect, id, egui::Sense::click());
        let current = self.file_view.mode;
        let label = strings::format("CommitViewMenu", &[&text(current.label())]);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        hover_fill(ui, &response, open, p);
        let color = if !ui.is_enabled() { p.disabled } else if open || response.hovered() { p.text } else { p.muted };
        paint_icon(ui, egui::pos2(rect.left() + 10., rect.center().y), mode_glyph(current), 14., color);
        paint_icon(ui, egui::pos2(rect.right() - 7., rect.center().y + 1.), icon::CARET_DOWN, 8., color);
        let response = response.on_hover_text(&label);
        let chosen = crate::context_menu::dropdown(&response, |ui| {
            let names = ViewMode::ALL.map(|mode| text(mode.label()));
            let font = egui::TextStyle::Button.resolve(ui.style());
            let widest = names.iter().map(|name| ui.fonts_mut(|fonts| fonts.layout_no_wrap(name.clone(), font.clone(), egui::Color32::PLACEHOLDER).size().x)).fold(0., f32::max);
            let mut chosen = None;
            for (mode, name) in ViewMode::ALL.into_iter().zip(names) {
                if mode_item(ui, mode, &name, mode == current, widest).clicked() {
                    chosen = Some(mode);
                    ui.close();
                }
            }
            chosen
        })
        .flatten();
        if let Some(mode) = chosen.filter(|mode| *mode != current) {
            self.file_view.mode = mode;
            self.file_view.mode_changed = true;
            ui.ctx().request_repaint();
        }
    }
}

/// The hover, pressed and focus look of the bar's small buttons.
fn hover_fill(ui: &egui::Ui, response: &egui::Response, open: bool, p: &Palette) {
    let radius = f32::from(crate::workspace_style::radius::SMALL);
    let rect = response.rect;
    if ui.is_enabled() && (open || response.hovered() || response.is_pointer_button_down_on()) {
        ui.painter().rect_filled(rect, radius, if open || response.is_pointer_button_down_on() { p.pressed } else { p.hover });
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, radius, egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
    }
}

/// One mode in the dropdown: a check on the current one, the mode's icon, its name.
fn mode_item(ui: &mut egui::Ui, mode: ViewMode, name: &str, selected: bool, widest: f32) -> egui::Response {
    let height = ui.spacing().interact_size.y.max(22.);
    // Sized to the longest name; the menu shrinks around it.
    let width = widest + 58.;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, name));
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    }
    let color = visuals.text_color();
    if selected {
        paint_icon(ui, egui::pos2(rect.left() + 11., rect.center().y), icon::CHECK, 12., color);
    }
    paint_icon(ui, egui::pos2(rect.left() + 31., rect.center().y), mode_glyph(mode), 14., color);
    let font = egui::TextStyle::Button.resolve(ui.style());
    ui.painter().text(egui::pos2(rect.left() + 44., rect.center().y), egui::Align2::LEFT_CENTER, name, font, color);
    response
}

/// Each mode's icon: a list, a tree, or a list with check marks.
fn mode_glyph(mode: ViewMode) -> char {
    match mode {
        ViewMode::List => icon::LIST,
        ViewMode::Tree => icon::TREE_VIEW,
        ViewMode::Combined => icon::LIST_CHECKS,
    }
}
