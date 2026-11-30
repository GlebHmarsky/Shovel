use super::*;
use file_rows::{Look, ROW_HEIGHT, Staging};
use file_tree::{Pane, PaneModel, Row, ViewMode};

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

/// What a click, key or menu on one row asks for, applied once the rows are drawn.
#[derive(Default)]
struct Picked {
    leave: Option<Leave>,
    toggle: Option<(Pane, u8, String)>,
    stage: Option<Action>,
}

impl Editor {
    /// The filter bar, then the Unstaged and Staged panes (or the one combined pane) with
    /// their Stage and Unstage buttons.
    pub(super) fn show_file_lists(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // A scroll area's content can extend its panel's frame beyond the reserved space.
        // Clip both the egui splitter's paint and its input to the area above the editor.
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
        .show(ui, |ui| ui.scope_builder(egui::UiBuilder::new().scope_id(rows_scope), |ui| {
            let mid = ui.max_rect().center().y;
            self.show_file_toolbar(ui);
            self.prepare_file_rows();
            let Some(mut rows) = self.file_view.rows.take() else { return };
            let mut picked = Picked::default();
            let snapshot = self.context.is_some() || self.preview_rows.is_some();
            let count = rows.panes.len();
            for (index, model) in rows.panes.iter().enumerate() {
                self.pane_header(ui, model, rows.actionable, &ctx);
                let last = index + 1 == count;
                let height = if last {
                    ui.available_height()
                } else {
                    mid - ui.next_widget_position().y
                }
                .max(32.);
                self.pane_rows(ui, rows_scope, (&rows, model), (height, snapshot), &mut picked);
                if !last {
                    ui.separator();
                }
            }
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

    fn pane_header(&mut self, ui: &mut egui::Ui, model: &PaneModel, actionable: [usize; 2], ctx: &egui::Context) {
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
        let header = egui::Frame::new()
            .fill(palette.panel)
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.strong(title);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let sides: &[bool] = match model.pane {
                            Pane::Unstaged => &[false],
                            Pane::Staged => &[true],
                            Pane::Combined => &[true, false],
                        };
                        for &staged in sides {
                            self.stage_button(ui, staged, actionable[usize::from(staged)] > 0, model.pane == Pane::Combined, ctx);
                        }
                    });
                });
            });
        ui.painter().hline(
            header.response.rect.x_range(),
            header.response.rect.bottom(),
            egui::Stroke::new(1., palette.border),
        );
    }

    /// Stage (or Unstage with `staged`) the selection; with Shift, every visible file.
    fn stage_button(&mut self, ui: &mut egui::Ui, staged: bool, any: bool, compact: bool, ctx: &egui::Context) {
        let selected = self.selection.iter().any(|(group, _)| {
            if staged { *group == Group::Staged } else { group.can_stage() }
        });
        let all = ui.input(|i| i.modifiers.shift);
        let key = match (staged, all) {
            (false, false) => "CommitStage",
            (false, true) => "CommitStageAll",
            (true, false) => "CommitUnstage",
            (true, true) => "CommitUnstageAll",
        };
        let width = if compact { 0. } else { 88. };
        if ui
            .add_enabled(
                self.working_ready() && if all { any } else { selected },
                egui::Button::new(text(key)).min_size(egui::vec2(width, 22.)),
            )
            .on_hover_text(text(if staged { "CommitUnstageShift" } else { "CommitStageShift" }))
            .clicked()
        {
            self.stage(staged, all, ctx);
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
                ui.weak(text(if model.total > 0 {
                    "CommitNoMatches"
                } else {
                    match pane {
                        Pane::Unstaged => "CommitNoUnstaged",
                        Pane::Staged => "CommitNoStaged",
                        Pane::Combined => "CommitNoChanges",
                    }
                }));
                return;
            }
            for index in range {
                self.file_row(ui, scope, (rows, model), index, picked);
            }
        });
        self.file_view.set_viewport(pane, output.state.clamped_offset().y, output.inner_rect.height());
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
        let key = |entry: usize| (entries[entry].group, entries[entry].path.clone());
        match row {
            Row::File { entry, partner, .. } => {
                self.selection.contains(&key(entry)) || partner.is_some_and(|p| self.selection.contains(&key(p)))
            }
            Row::Folder { folder, .. } => {
                let members = model.members(folder);
                let prefix = format!("{}/", model.folders[folder].path);
                let groups = match (model.pane, model.folders[folder].section) {
                    (Pane::Staged, _) => &[Group::Staged][..],
                    (_, 0) => &[Group::Conflicted][..],
                    _ => &[Group::Unstaged, Group::Untracked][..],
                };
                let selected = groups.iter().map(|&group| {
                    self.selection
                        .range((group, prefix.clone())..)
                        .take_while(|(g, path)| *g == group && path.starts_with(&prefix))
                        .count()
                }).sum::<usize>();
                !members.is_empty() && selected == members.len()
            }
            Row::Heading(..) => false,
        }
    }

    fn file_row(&mut self, ui: &mut egui::Ui, scope: egui::Id, (rows, model): (&file_filter::Rows, &PaneModel), index: usize, picked: &mut Picked) {
        let entries = rows.entries();
        let row = model.rows[index];
        let id = self.row_id(scope, (rows, model), row);
        let selected = self.row_selected((rows, model), row);
        let blocked = self.working_blocked();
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
                let response = ui.scope(|ui| {
                    if blocked {
                        ui.disable();
                    }
                    file_rows::file_row(ui, id, &entries[entry], selected, look)
                }).inner;
                (response, Some(look))
            }
            Row::Folder { folder, depth, expanded } => {
                let files = model.members(folder).len();
                let response = ui.scope(|ui| {
                    if blocked {
                        ui.disable();
                    }
                    file_rows::folder_row(ui, id, &model.folders[folder], (depth, expanded), selected, (model.pane, files))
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
        if response.secondary_clicked() && !self.action_busy() {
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
