use super::*;
use file_rows::{Look, ROW_HEIGHT, Staging};
use file_tree::{Pane, PaneModel, Row, ViewMode};
use crate::workspace_style::RowState;
use std::{borrow::Borrow, cmp::Ordering, ops::Bound};

/// A Local Changes selection key, `(group, path)`, by reference: rows look themselves up in
/// the selection every frame without copying their path. Orders as the owned tuple does.
pub(super) trait SelectionKey {
    fn parts(&self) -> (Group, &str);
}
impl SelectionKey for (Group, String) {
    fn parts(&self) -> (Group, &str) {
        (self.0, &self.1)
    }
}
impl SelectionKey for (Group, &str) {
    fn parts(&self) -> (Group, &str) {
        *self
    }
}
impl<'a> Borrow<dyn SelectionKey + 'a> for (Group, String) {
    fn borrow(&self) -> &(dyn SelectionKey + 'a) {
        self
    }
}
impl PartialEq for dyn SelectionKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}
impl Eq for dyn SelectionKey + '_ {}
impl PartialOrd for dyn SelectionKey + '_ {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for dyn SelectionKey + '_ {
    fn cmp(&self, other: &Self) -> Ordering {
        self.parts().cmp(&other.parts())
    }
}

/// A pane's files straight from the snapshot, for Stage All and Unstage All. Conflicts and
/// unstaged files share the Unstaged pane; untracked files sort into it by path.
pub(super) struct FileList<'a> {
    groups: [Vec<&'a Change>; 2],
}
impl<'a> FileList<'a> {
    pub fn new(context: Option<&'a Context>, staged: bool) -> Self {
        Self::from_entries(context.map_or(&[], |context| &context.entries), staged)
    }

    pub fn from_entries(entries: &'a [Change], staged: bool) -> Self {
        let rows = |group| {
            let start = entries.partition_point(|entry| entry.group < group);
            let remaining = &entries[start..];
            &remaining[..remaining.partition_point(|entry| entry.group == group)]
        };
        let groups = if staged {
            [rows(Group::Staged).iter().collect(), vec![]]
        } else {
            // Both groups arrive sorted by path; merge them in that order.
            let (mut unstaged, mut untracked) = (rows(Group::Unstaged).iter().peekable(), rows(Group::Untracked).iter().peekable());
            let mut merged = Vec::with_capacity(unstaged.len() + untracked.len());
            loop {
                let next = match (unstaged.peek(), untracked.peek()) {
                    (Some(a), Some(b)) if b.path < a.path => untracked.next(),
                    (Some(_), _) => unstaged.next(),
                    (None, _) => untracked.next(),
                };
                let Some(entry) = next else { break };
                merged.push(entry);
            }
            [rows(Group::Conflicted).iter().collect(), merged]
        };
        Self { groups }
    }
    pub fn entries(&self) -> impl Iterator<Item = &'a Change> + '_ {
        self.groups.iter().flatten().copied()
    }
    pub fn stageable(&self, staged: bool) -> impl Iterator<Item = &'a Change> {
        self.entries().filter(move |entry| staged || entry.group.can_stage())
    }
}

/// Height of a pane header: the title and its 22-point Stage or Unstage button.
const HEADER_HEIGHT: f32 = 28.;
/// Neither file list gets shorter than three rows by dragging the splitter.
pub(super) const MIN_LIST_HEIGHT: f32 = 3. * ROW_HEIGHT;
/// However high the message block is dragged, the file lists keep their headers and four rows each:
/// the filter bar above the panes (at its open height), then each pane's header and four rows.
pub(super) const FILE_LISTS_MINIMUM: f32 = file_filter::BAR_HEIGHT + 2. * (HEADER_HEIGHT + 4. * ROW_HEIGHT) + 8.;

/// The Unstaged list's height for its saved share of `lists`, leaving both lists their
/// minimum height when there is room for it.
fn unstaged_height(lists: f32, share: f32) -> f32 {
    let min = MIN_LIST_HEIGHT.min(lists / 2.);
    (lists * share).clamp(min, lists - min)
}

/// What a click, key or menu on one row asks for, applied once the rows are drawn.
#[derive(Default)]
struct Picked {
    leave: Option<Leave>,
    toggle: Option<(Pane, u8, String)>,
    stage: Option<Action>,
}

impl Editor {
    /// The left column: the filter bar, then the Unstaged and Staged panes (or the one
    /// combined pane) with their Stage and Unstage buttons, and the message block under them.
    pub(super) fn show_file_lists(&mut self, ui: &mut egui::Ui, commit_shortcut: Option<bool>) {
        let ctx = ui.ctx().clone();
        // A scroll area's content can extend its panel's frame beyond the reserved space.
        // Clip both the egui splitter's paint and its input to the Local Changes area.
        let clip = ui.clip_rect();
        ui.shrink_clip_rect(ui.available_rect_before_wrap());
        // The status-error panel above only appears on failure and would shift the
        // automatic IDs below it; a fixed scope keeps file rows focused across it.
        let rows_scope = egui::Id::unique(("commit-file-rows", self.inline, &self.path));
        let files = egui::Panel::left(if self.inline {
            "inline_commit_files"
        } else {
            "commit_files"
        })
        .default_size(self.files_width)
        .max_size((ui.available_width() - 200.).max(220.))
        .min_size(220.)
        .resizable(true)
        // No inner margin: the filter bar and the pane headers span the pane edge to edge.
        .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(0))
        .show(ui, |ui| ui.scope_builder(egui::UiBuilder::new().scope_id(rows_scope), |ui| {
            self.show_message_panel(ui, commit_shortcut);
            // Headers and lists are placed at exact rectangles below the filter bar, so each
            // header sits flush against what is above it and nothing moves with the content.
            let mut region = ui.available_rect_before_wrap();
            region.min.y += self.show_file_toolbar(ui);
            self.prepare_file_rows();
            let Some(mut rows) = self.file_view.rows.take() else { return };
            let mut picked = Picked::default();
            let snapshot = self.context.is_some() || self.preview_rows.is_some();
            // Last known rows stay drawn until the first read replaces them in place; they dim
            // only once that read has lasted, so a quick read never flashes.
            let unconfirmed = crate::recovery_ui::checking_waited(
                &mut self.preview_since,
                self.context.is_none() && self.preview_rows.is_some(),
                &ctx,
            );
            let count = rows.panes.len();
            let lists = (region.height() - count as f32 * HEADER_HEIGHT).max(0.);
            let mut first = if count == 2 { unstaged_height(lists, self.unstaged_share) } else { lists };
            if count == 2 {
                first = self.split_drag(ui, region, lists, first, rows_scope.with("staged-split"));
            }
            let mut top = region.top();
            for (index, model) in rows.panes.iter().enumerate() {
                let header = egui::Rect::from_min_size(egui::pos2(region.left(), top), egui::vec2(region.width(), HEADER_HEIGHT));
                self.pane_header(ui, header, model, rows.actionable, &ctx);
                let height = if index == 0 { first } else { lists - first };
                let list = egui::Rect::from_min_size(header.left_bottom(), egui::vec2(region.width(), height));
                ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                    if unconfirmed {
                        ui.multiply_opacity(crate::comparison::STALE_OPACITY);
                    }
                    self.pane_rows(ui, rows_scope, (&rows, model), (height, snapshot), &mut picked);
                });
                top = list.bottom();
            }
            ui.advance_cursor_after_rect(region);
            if let Some((pane, section, path)) = picked.toggle {
                self.file_view.toggle(&mut rows, pane, section, path);
            }
            self.file_view.rows = Some(rows);
            if let Some(action) = picked.stage.filter(|_| self.working_ready()) {
                self.submit(action, &ctx);
            }
            if let Some(next) = picked.leave {
                self.request_leave(next, &ctx);
            }
        }));
        ui.set_clip_rect(clip);
        self.files_width = files.response.rect.width();
    }

    /// The Staged header is the splitter between the lists: dragging it moves the boundary,
    /// keeping both lists at least [`MIN_LIST_HEIGHT`] tall. Returns the Unstaged list height.
    fn split_drag(&mut self, ui: &egui::Ui, region: egui::Rect, lists: f32, first: f32, id: egui::Id) -> f32 {
        let lists_top = region.top() + HEADER_HEIGHT;
        let header = egui::Rect::from_min_size(egui::pos2(region.left(), lists_top + first), egui::vec2(region.width(), HEADER_HEIGHT));
        // Registered before the header's buttons, which stay on top of it.
        let response = ui.interact(header, id, egui::Sense::drag());
        let name = strings::text("CommitResizeLists");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, ui.is_enabled(), &name));
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) else { return first };
        // Where the header was grabbed, so it follows the pointer without jumping.
        if response.drag_started() {
            ui.data_mut(|data| data.insert_temp(id, pointer.y - header.top()));
        }
        let grab = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(0.);
        let height = unstaged_height(lists, (pointer.y - grab - lists_top) / lists.max(1.));
        self.unstaged_share = if lists > 0. { height / lists } else { 0.5 };
        height
    }

    fn pane_header(&mut self, ui: &mut egui::Ui, rect: egui::Rect, model: &PaneModel, actionable: [usize; 2], ctx: &egui::Context) {
        let palette = crate::workspace_style::Palette::current(ui);
        let filtered = !self.file_view.filter.is_empty();
        let (count, filtered_count) = match model.pane {
            Pane::Unstaged => ("CommitUnstagedCount", "CommitUnstagedFiltered"),
            Pane::Staged => ("CommitStagedCount", "CommitStagedFiltered"),
            Pane::Combined => ("CommitChangesCount", "CommitChangesFiltered"),
        };
        let title = if filtered {
            strings::format(filtered_count, &[&model.shown.to_string(), &model.total.to_string()])
        } else {
            strings::format(count, &[&model.total.to_string()])
        };
        ui.painter().rect_filled(rect, 0., palette.panel);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1., palette.border));
        let inner = rect.shrink2(egui::vec2(6., 0.));
        let sides: &[bool] = match model.pane {
            Pane::Unstaged => &[false],
            Pane::Staged => &[true],
            Pane::Combined => &[true, false],
        };
        // The pane with untracked rows says when Git collapsed their folders; the note sits in
        // the header's spare room beside the title, so it never moves the rows.
        let collapsed = model.pane != Pane::Staged
            && self.context.as_ref().is_some_and(|context| context.collapsed_untracked);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
            let room = ui.available_width() - (96. + crate::workspace_style::SPLIT_CHEVRON) * sides.len() as f32;
            if collapsed && room > 24. {
                ui.allocate_ui(egui::vec2(room, inner.height()), |ui| {
                    let note = egui::RichText::new(text("CommitUntrackedCollapsed"))
                        .size(crate::workspace_style::type_scale::SMALL)
                        .color(palette.muted);
                    ui.add(egui::Label::new(note).truncate());
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for &staged in sides {
                    self.stage_button(ui, staged, actionable[usize::from(staged)] > 0, model.pane == Pane::Combined, ctx);
                }
            });
        });
    }

    /// Stage (or Unstage with `staged`) the selection, a split button whose chevron offers
    /// Stage All (Unstage All): every visible file. Shift turns the button itself into it.
    fn stage_button(&mut self, ui: &mut egui::Ui, staged: bool, any: bool, compact: bool, ctx: &egui::Context) {
        let selected = self.selection.iter().any(|(group, _)| {
            if staged { *group == Group::Staged } else { group.can_stage() }
        });
        let shift = ui.input(|i| i.modifiers.shift);
        let (one, all) = if staged { ("CommitUnstage", "CommitUnstageAll") } else { ("CommitStage", "CommitStageAll") };
        let ready = self.working_ready();
        let width = if compact { 0. } else { 88. + crate::workspace_style::SPLIT_CHEVRON };
        let mut every = false;
        let action = crate::workspace_style::split_button(
            ui,
            &text(if shift { all } else { one }),
            ready && if shift { any } else { selected },
            egui::vec2(width, 22.),
            &text(if staged { "CommitUnstageMenu" } else { "CommitStageMenu" }),
            |ui| {
                let icon = crate::workspace_style::MenuIcon::item(all);
                every = crate::context_menu::icon_item(ui, icon, text(all), None, ready && any).clicked();
            },
        );
        let tip = text(if staged { "CommitUnstageShift" } else { "CommitStageShift" });
        if action.on_hover_text(&tip).on_disabled_hover_text(tip).clicked() {
            self.stage(staged, shift, ctx);
        } else if every {
            self.stage(staged, true, ctx);
        }
    }

    fn pane_rows(
        &mut self,
        ui: &mut egui::Ui,
        scope: egui::Id,
        (rows, model): (&file_filter::Rows, &PaneModel),
        (height, snapshot): (f32, bool),
        picked: &mut Picked,
    ) {
        // Rows touch, so a multi-selection reads as one block.
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let pane = model.pane;
            let empty = model.rows.is_empty() && snapshot;
            let step = ROW_HEIGHT + ui.spacing().item_spacing.y;
            let mut area = egui::ScrollArea::vertical()
                .id_salt(("files", pane as u8))
                .auto_shrink([false, false])
                .max_height(height)
                .min_scrolled_height(height);
            if let Some((_, target)) = self.file_view.scroll_to.take_if(|(target, _)| *target == pane)
                && let Some((offset, view)) = self.file_view.viewport(pane)
            {
                let top = target as f32 * step;
                if top < offset {
                    area = area.vertical_scroll_offset(top);
                } else if top + ROW_HEIGHT > offset + view {
                    area = area.vertical_scroll_offset(top + ROW_HEIGHT - view);
                }
            }
            let output = area.show_rows(ui, ROW_HEIGHT, model.rows.len() + usize::from(empty), |ui, range| {
                if empty {
                    // Lined up with the header titles; the pane itself has no margin.
                    if model.total > 0 {
                        ui.horizontal(|ui| {
                            ui.add_space(6.);
                            ui.weak(text("CommitNoMatches"));
                        });
                    } else {
                        crate::workspace_style::empty_state(ui, &text(match pane {
                            Pane::Unstaged => "CommitNoUnstaged",
                            Pane::Staged => "CommitNoStaged",
                            Pane::Combined => "CommitNoChanges",
                        }));
                    }
                    return;
                }
                // Each row's selection is read once, with the rows just outside for joining:
                // a folder's means counting its selected files, and a selected row also
                // looks at both neighbours. Rows record clicks in `picked`, so the selection
                // stays as read until the list is drawn.
                let read = range.start.saturating_sub(1)..(range.end + 1).min(model.rows.len());
                let flags: Vec<bool> = read.clone().map(|index| self.row_selected((rows, model), model.rows[index])).collect();
                let selected = |index: usize| index.checked_sub(read.start).and_then(|at| flags.get(at)).copied().unwrap_or(false);
                for index in range {
                    let state = RowState {
                        selected: selected(index),
                        current: false,
                        joined_above: selected(index) && index > 0 && selected(index - 1),
                        joined_below: selected(index) && selected(index + 1),
                    };
                    self.file_row(ui, scope, (rows, model), (index, state), picked);
                }
            });
            self.file_view.set_viewport(pane, output.state.clamped_offset().y, output.inner_rect.height());
        });
    }

    fn row_id(&self, scope: egui::Id, (rows, model): (&file_filter::Rows, &PaneModel), row: Row) -> egui::Id {
        let entries = rows.entries();
        match row {
            // The combined list keys rows by path, which stays put as its side changes.
            Row::File { entry, .. } if model.pane == Pane::Combined => scope.with(("path", &entries[entry].path)),
            Row::File { entry, .. } => scope.with((model.pane, entries[entry].group as u8, &entries[entry].path)),
            Row::Folder { folder, .. } => {
                let folder = &model.folders[folder];
                scope.with((model.pane, folder.section, &folder.path))
            }
            Row::Heading(group, _) => scope.with((model.pane, group as u8)),
        }
    }

    /// Whether a row is selected: a file when its key is, a folder when all its files are.
    fn row_selected(&self, (rows, model): (&file_filter::Rows, &PaneModel), row: Row) -> bool {
        let entries = rows.entries();
        // Every drawn row asks every frame: its key is borrowed, never copied.
        let selected = |entry: usize| {
            self.selection.contains(&(entries[entry].group, entries[entry].path.as_str()) as &dyn SelectionKey)
        };
        match row {
            Row::File { entry, partner, .. } => selected(entry) || partner.is_some_and(selected),
            Row::Folder { folder, .. } => {
                let members = model.members(folder);
                let prefix = format!("{}/", model.folders[folder].path);
                let groups = match (model.pane, model.folders[folder].section) {
                    (Pane::Staged, _) => &[Group::Staged][..],
                    (_, 0) => &[Group::Conflicted][..],
                    _ => &[Group::Unstaged, Group::Untracked][..],
                };
                let selected = groups.iter().map(|&group| {
                    let start: &dyn SelectionKey = &(group, prefix.as_str());
                    self.selection
                        .range::<dyn SelectionKey, _>((Bound::Included(start), Bound::Unbounded))
                        .take_while(|(g, path)| *g == group && path.starts_with(&prefix))
                        .count()
                }).sum::<usize>();
                !members.is_empty() && selected == members.len()
            }
            Row::Heading(..) => false,
        }
    }

    /// Row `index`, drawn as `state` says.
    fn file_row(&mut self, ui: &mut egui::Ui, scope: egui::Id, (rows, model): (&file_filter::Rows, &PaneModel), (index, state): (usize, RowState), picked: &mut Picked) {
        let entries = rows.entries();
        let row = model.rows[index];
        let id = self.row_id(scope, (rows, model), row);
        let selected = state.selected;
        let blocked = self.rows_blocked();
        let (response, look) = match row {
            Row::Heading(group, count) => {
                file_rows::heading(ui, group, count);
                return;
            }
            Row::File { entry, partner, depth } => {
                let look = match (rows.mode(), partner) {
                    (ViewMode::Combined, Some(_)) => Look::Combined(Staging::Partial),
                    (ViewMode::Combined, None) if entries[entry].group == Group::Staged => Look::Combined(Staging::Staged),
                    (ViewMode::Combined, None) if entries[entry].group != Group::Conflicted => Look::Combined(Staging::Unstaged),
                    (ViewMode::Tree, _) => Look::Tree(depth),
                    _ => Look::List,
                };
                // A row a stash push takes stays, dimmed and marked, until the stash ends.
                let stashed = self.being_stashed(&entries[entry]);
                let response = ui.scope(|ui| {
                    if blocked || stashed {
                        ui.disable();
                    }
                    file_rows::file_row(ui, id, &entries[entry], state, look, stashed)
                }).inner;
                (response, Some(look))
            }
            Row::Folder { folder, depth, expanded } => {
                let files = model.members(folder).len();
                let response = ui.scope(|ui| {
                    if blocked {
                        ui.disable();
                    }
                    file_rows::folder_row(ui, id, &model.folders[folder], (depth, expanded), state, (model.pane, files))
                }).inner;
                (response, None)
            }
        };
        let Some(first) = model.entries(row).next() else { return };
        let keys = || model.entries(row).map(|entry| (entries[entry].group, entries[entry].path.clone()));
        let modifiers = ui.input(|input| input.modifiers);
        let control = file_rows::control(response.rect, look, row.depth())
            .zip(response.interact_pointer_pos())
            .is_some_and(|(zone, pointer)| zone.contains(pointer.x));
        if response.clicked() && control {
            match row {
                Row::Folder { folder, .. } => {
                    let folder = &model.folders[folder];
                    picked.toggle = Some((model.pane, folder.section, folder.path.clone()));
                }
                Row::File { .. } => {
                    // The check box stages or unstages this row alone, keeping the selection.
                    let entry = &entries[first];
                    picked.stage = match entry.group {
                        Group::Staged => Some(Action::Unstage(vec![entry.clone()])),
                        group if group.can_stage() => Some(Action::Stage(vec![entry.clone()])),
                        _ => None,
                    };
                }
                Row::Heading(..) => {}
            }
        } else if response.clicked() {
            response.request_focus();
            self.files_focus = Some(response.id);
            let range = self.selection_anchor.as_ref()
                .filter(|_| modifiers.shift)
                .and_then(|anchor| self.range_keys((rows, model), anchor, index));
            let move_anchor = range.is_none();
            let mut selection = if modifiers.ctrl { self.selection.clone() } else { BTreeSet::new() };
            if let Some(range) = range {
                selection.extend(range);
            } else if selected && modifiers.ctrl && !modifiers.shift {
                for key in keys() {
                    selection.remove(&key);
                }
            } else {
                selection.extend(keys());
            }
            picked.leave = Some(Leave::Select { entry: Box::new(entries[first].clone()), selection, move_anchor, stage: false });
        }
        if response.double_clicked() && modifiers.is_none() && !control {
            let group = entries[first].group;
            picked.leave = Some(Leave::Select {
                entry: Box::new(entries[first].clone()),
                selection: keys().collect(),
                move_anchor: true,
                stage: group == Group::Staged || group.can_stage(),
            });
        }
        if response.secondary_clicked() && !self.action_busy() && !self.stash_holding() {
            response.request_focus();
            self.files_focus = Some(response.id);
            if let Some(context) = self.context.clone() {
                let staged = entries[first].group == Group::Staged;
                let chosen = if selected {
                    self.selected_entries(&context, staged)
                } else {
                    model.entries(row)
                        .filter(|&entry| (entries[entry].group == Group::Staged) == staged)
                        .map(|entry| entries[entry].clone())
                        .collect()
                };
                picked.leave = Some(Leave::Menu(Box::new(file_menu::Menu {
                    selected: file_menu::Selection { context, entries: chosen },
                    entry: entries[first].clone(),
                    position: response.interact_pointer_pos().unwrap_or(response.rect.left_bottom()),
                    layer: ui.layer_id(),
                })));
            }
        }
        if response.has_focus() {
            self.row_keys(ui, scope, (rows, model), index, response.id, picked);
        }
    }

    /// Keys of every file from the anchor's row to `index`, folders included whole.
    fn range_keys(&self, (rows, model): (&file_filter::Rows, &PaneModel), anchor: &(Group, String), index: usize) -> Option<Vec<(Group, String)>> {
        let entries = rows.entries();
        let anchor = entries.iter().position(|entry| entry.group == anchor.0 && entry.path == anchor.1)?;
        let start = model.position(anchor)?;
        let entries = rows.entries();
        Some(
            model.rows[start.min(index)..=start.max(index)]
                .iter()
                .flat_map(|&row| model.entries(row))
                .map(|entry| (entries[entry].group, entries[entry].path.clone()))
                .collect(),
        )
    }

    /// Up and Down move the selection (Shift extends it). In the tree, Left closes a
    /// folder or moves to its parent, and Right opens a folder or moves into it.
    fn row_keys(&mut self, ui: &mut egui::Ui, scope: egui::Id, (rows, model): (&file_filter::Rows, &PaneModel), index: usize, id: egui::Id, picked: &mut Picked) {
        // The rows handle arrows themselves instead of egui's spatial focus moves.
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        }));
        let key = ui.input_mut(|input| {
            [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight]
                .into_iter()
                .find_map(|key| {
                    // A pattern without Shift also matches a shifted key, so test Shift first.
                    if input.consume_key(egui::Modifiers::SHIFT, key) {
                        Some((key, true))
                    } else {
                        input.consume_key(egui::Modifiers::NONE, key).then_some((key, false))
                    }
                })
        });
        let Some((key, shift)) = key else { return };
        // A row focused last frame has no lock yet; cancel egui's own move for this key.
        ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        let row = model.rows[index];
        let selectable = |row: &Row| !matches!(row, Row::Heading(..));
        let target = match (key, row) {
            (egui::Key::ArrowUp, _) => model.rows[..index].iter().rposition(selectable),
            (egui::Key::ArrowDown, _) => model.rows[index + 1..].iter().position(selectable).map(|offset| index + 1 + offset),
            (_, _) if shift => None,
            (egui::Key::ArrowLeft, Row::Folder { folder, expanded: true, .. }) | (egui::Key::ArrowRight, Row::Folder { folder, expanded: false, .. }) => {
                let folder = &model.folders[folder];
                picked.toggle = Some((model.pane, folder.section, folder.path.clone()));
                None
            }
            (egui::Key::ArrowLeft, _) => model.parent(index),
            (egui::Key::ArrowRight, Row::Folder { .. }) => Some(index + 1).filter(|&next| model.rows.get(next).is_some_and(|child| child.depth() > row.depth())),
            _ => None,
        };
        let Some(target) = target else { return };
        let entries = rows.entries();
        let target_row = model.rows[target];
        let Some(first) = model.entries(target_row).next() else { return };
        let target_id = self.row_id(scope, (rows, model), target_row);
        ui.memory_mut(|memory| memory.request_focus(target_id));
        self.files_focus = Some(target_id);
        self.file_view.scroll_to = Some((model.pane, target));
        let range = self.selection_anchor.as_ref()
            .filter(|_| shift)
            .and_then(|anchor| self.range_keys((rows, model), anchor, target));
        let move_anchor = range.is_none();
        let selection = range.unwrap_or_else(|| {
            model.entries(target_row).map(|entry| (entries[entry].group, entries[entry].path.clone())).collect()
        });
        picked.leave = Some(Leave::Select {
            entry: Box::new(entries[first].clone()),
            selection: selection.into_iter().collect(),
            move_anchor,
            stage: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_selection_keys_find_and_range_as_owned_keys_do() {
        let owned = |group, path: &str| (group, path.to_owned());
        let selection = BTreeSet::from([
            owned(Group::Unstaged, "dir/a.txt"),
            owned(Group::Unstaged, "dir/sub/b.txt"),
            owned(Group::Unstaged, "dir-x.txt"),
            owned(Group::Untracked, "dir/c.txt"),
        ]);
        let key = |group, path| (group, path);
        for (group, path) in [(Group::Unstaged, "dir/a.txt"), (Group::Untracked, "dir/c.txt"), (Group::Untracked, "dir/a.txt"), (Group::Unstaged, "dir")] {
            assert_eq!(selection.contains(&key(group, path) as &dyn SelectionKey), selection.contains(&owned(group, path)), "{path}");
        }
        let start: &dyn SelectionKey = &(Group::Unstaged, "dir/");
        let under: Vec<_> = selection
            .range::<dyn SelectionKey, _>((Bound::Included(start), Bound::Unbounded))
            .take_while(|(group, path)| *group == Group::Unstaged && path.starts_with("dir/"))
            .map(|(_, path)| path.as_str())
            .collect();
        assert_eq!(under, ["dir/a.txt", "dir/sub/b.txt"]);
    }
}
