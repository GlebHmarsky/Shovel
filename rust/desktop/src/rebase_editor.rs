//! The interactive rebase editor: the commits from a History row to HEAD,
//! oldest first, each with a step. Rows move by dragging or Alt+Up/Down; with
//! the list focused, P, R, E, S, F and D set the selected row's step. Apply
//! hands a `rebase_plan::Plan` to the Activity queue; Git does the rest. The closed
//! editor waits beside the request: when the job refuses the plan before Git rewrites
//! anything, it comes back with the typed messages and the reason.
use super::*;
use crate::strings::{format, plural, text};
use shovel_core::{
    git::{Commit, Entry as HistoryEntry, Snapshot},
    rebase_plan::{self, Entry, Plan, Step},
};
use std::collections::{HashMap, HashSet};

const ROW: f32 = 30.;

/// The commits from `target` to HEAD, oldest first, when the loaded History
/// page shows them as one linear run on the current branch; otherwise the
/// string key that explains why the menu entry is disabled.
pub(super) fn range(
    snapshot: &Snapshot,
    entries: &[HistoryEntry],
    target: &str,
    filtered: bool,
) -> Result<Vec<Commit>, &'static str> {
    if !snapshot.operations.is_empty() {
        return Err("RebaseUnavailableOperation");
    }
    let (Some(_), Some(head)) = (&snapshot.branch, &snapshot.head) else {
        return Err("RebaseUnavailableDetached");
    };
    if filtered {
        return Err("RebaseUnavailableFiltered");
    }
    let commits: HashMap<&str, &Commit> = entries
        .iter()
        .map(|entry| (entry.commit.hash.as_str(), &entry.commit))
        .collect();
    if !commits.contains_key(head.as_str()) {
        return Err("RebaseUnavailableNewest");
    }
    // Topological pages list every commit between HEAD and a loaded ancestor.
    let mut reachable = HashSet::new();
    let mut pending = vec![head.as_str()];
    while let Some(hash) = pending.pop() {
        if let Some(commit) = commits.get(hash)
            && reachable.insert(hash)
        {
            pending.extend(commit.parents.iter().map(String::as_str));
        }
    }
    if !reachable.contains(target) {
        return Err("RebaseUnavailableBranch");
    }
    let mut range = vec![];
    let mut current = head.as_str();
    loop {
        let Some(commit) = commits.get(current) else {
            return Err("RebaseUnavailableMerge");
        };
        if commit.parents.len() > 1 {
            return Err("RebaseUnavailableMerge");
        }
        range.push((*commit).clone());
        if current == target {
            break;
        }
        let Some(parent) = commit.parents.first() else {
            return Err("RebaseUnavailableMerge");
        };
        current = parent;
    }
    range.reverse();
    Ok(range)
}

fn step_label(step: Step) -> String {
    text(match step {
        Step::Pick => "RebaseStepPick",
        Step::Reword => "RebaseStepReword",
        Step::Edit => "RebaseStepEdit",
        Step::Squash => "RebaseStepSquash",
        Step::Fixup => "RebaseStepFixup",
        Step::Drop => "RebaseStepDrop",
    })
}

/// What a step does, in a few words: the choice's tooltip.
fn step_help(step: Step) -> &'static str {
    match step {
        Step::Pick => "RebaseStepPickHelp",
        Step::Reword => "RebaseStepRewordHelp",
        Step::Edit => "RebaseStepEditHelp",
        Step::Squash => "RebaseStepSquashHelp",
        Step::Fixup => "RebaseStepFixupHelp",
        Step::Drop => "RebaseStepDropHelp",
    }
}

fn short(hash: &str) -> &str {
    &hash[..hash.len().min(8)]
}

fn count(commits: usize) -> String {
    plural("RebaseEditorCount", commits as u64, &[&commits.to_string()])
}

struct Row {
    commit: Commit,
    step: Step,
    reword: String,
    /// An edited combined message and the chain it was written for.
    combined: Option<(Vec<String>, String)>,
}

pub(super) enum Decision {
    Visible,
    Close,
    Submit(Plan),
}

pub(super) struct Editor {
    pub(super) snapshot: Snapshot,
    rows: Vec<Row>,
    original: Vec<String>,
    base: Option<String>,
    selected: usize,
    /// Tracked or untracked changes may exist: offer Stash and Rebase.
    local_changes: bool,
    autostash: bool,
    confirming_drop: bool,
    /// Closing would lose typed messages: "Discard your edited messages?" is open.
    confirming_discard: bool,
    drag: Option<usize>,
    reveal: bool,
    list_rect: egui::Rect,
    /// Why the last Apply was refused, until the next Apply.
    refusal: Option<String>,
}

/// A closed editor whose plan waits or runs as `request` in `worktree`.
pub(crate) struct Parked {
    request: u64,
    worktree: std::path::PathBuf,
    editor: Box<Editor>,
    /// Set when the plan was refused: the editor reopens in its repository's tab.
    refusal: Option<String>,
}

impl Editor {
    /// `commits` come from `range`, oldest first.
    pub(super) fn new(snapshot: Snapshot, commits: Vec<Commit>, local_changes: bool) -> Self {
        let base = commits.first().and_then(|commit| commit.parents.first().cloned());
        Self {
            original: commits.iter().map(|commit| commit.hash.clone()).collect(),
            rows: commits
                .into_iter()
                .map(|commit| Row {
                    reword: commit.message.trim_end().to_owned(),
                    commit,
                    step: Step::Pick,
                    combined: None,
                })
                .collect(),
            snapshot,
            base,
            selected: 0,
            local_changes,
            autostash: true,
            confirming_drop: false,
            confirming_discard: false,
            drag: None,
            reveal: false,
            list_rect: egui::Rect::NOTHING,
            refusal: None,
        }
    }

    fn steps(&self) -> Vec<Step> {
        self.rows.iter().map(|row| row.step).collect()
    }

    fn combined(&self, chain: &rebase_plan::Chain, steps: &[Step]) -> String {
        let hashes: Vec<String> = chain
            .members
            .iter()
            .map(|&index| self.rows[index].commit.hash.clone())
            .collect();
        if let Some((written, message)) = &self.rows[chain.last()].combined
            && *written == hashes
        {
            return message.clone();
        }
        self.generated(chain, steps)
    }

    /// The combined message Shovel writes for `chain` until the user edits it.
    fn generated(&self, chain: &rebase_plan::Chain, steps: &[Step]) -> String {
        rebase_plan::combined_message(chain.members.iter().map(|&index| {
            let row = &self.rows[index];
            let message = if steps[index] == Step::Reword {
                row.reword.as_str()
            } else {
                row.commit.message.as_str()
            };
            (steps[index], message)
        }))
    }

    /// Per row, the message Git receives at that step, if Shovel supplies one.
    fn messages(&self) -> Vec<Option<String>> {
        let steps = self.steps();
        let mut messages: Vec<Option<String>> = self
            .rows
            .iter()
            .map(|row| (row.step == Step::Reword).then(|| row.reword.clone()))
            .collect();
        for chain in rebase_plan::chains(&steps) {
            if chain.combines(&steps) {
                messages[chain.last()] = Some(self.combined(&chain, &steps));
            }
        }
        messages
    }

    /// Whether closing would lose typed text: a reword message that differs from the
    /// commit's own, or an edited combined message.
    fn edited(&self) -> bool {
        self.rows.iter().any(|row| row.reword != row.commit.message.trim_end() || row.combined.is_some())
    }

    /// The string key of the first reason Apply is disabled.
    fn problem(&self) -> Option<&'static str> {
        let steps = self.steps();
        let messages = self.messages();
        if let Some(problem) = rebase_plan::problem(&steps, messages.iter().map(Option::as_deref)) {
            return Some(problem.code());
        }
        if steps.iter().all(|step| *step == Step::Pick)
            && self.rows.iter().map(|row| &row.commit.hash).eq(self.original.iter())
        {
            return Some("RebaseEditorUnchanged");
        }
        (self.local_changes && !self.autostash).then_some("RebasePlanLocalChanges")
    }

    fn plan(&self) -> Plan {
        Plan {
            branch: self.snapshot.branch.clone().unwrap_or_default(),
            head: self.snapshot.head.clone().unwrap_or_default(),
            base: self.base.clone(),
            entries: self
                .rows
                .iter()
                .zip(self.messages())
                .map(|(row, message)| Entry {
                    commit: row.commit.hash.clone(),
                    step: row.step,
                    message,
                })
                .collect(),
            autostash: self.local_changes && self.autostash,
        }
    }

    fn move_row(&mut self, from: usize, to: usize) {
        if from != to && from < self.rows.len() && to < self.rows.len() {
            let row = self.rows.remove(from);
            self.rows.insert(to, row);
            self.selected = to;
            self.reveal = true;
        }
    }

    /// Arrow keys, Alt+arrows and the step keys while the list has focus.
    fn keyboard(&mut self, ctx: &egui::Context, list: egui::Id) {
        use egui::{Key, Modifiers};
        ctx.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                list,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        let last = self.rows.len().saturating_sub(1);
        let (moved, step) = ctx.input_mut(|input| {
            let moved = if input.consume_key(Modifiers::ALT, Key::ArrowUp) {
                Some((true, -1))
            } else if input.consume_key(Modifiers::ALT, Key::ArrowDown) {
                Some((true, 1))
            } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                Some((false, -1))
            } else if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                Some((false, 1))
            } else {
                None
            };
            let step = [
                (Key::P, Step::Pick),
                (Key::R, Step::Reword),
                (Key::E, Step::Edit),
                (Key::S, Step::Squash),
                (Key::F, Step::Fixup),
                (Key::D, Step::Drop),
            ]
            .into_iter()
            .find(|(key, _)| input.consume_key(Modifiers::NONE, *key))
            .map(|(_, step)| step);
            (moved, step)
        });
        if let Some((reorder, offset)) = moved {
            let next = self.selected.saturating_add_signed(offset).min(last);
            if reorder {
                self.move_row(self.selected, next);
            } else {
                self.selected = next;
                self.reveal = true;
            }
            // Egui would also treat the arrow as spatial focus traversal.
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        if let Some(step) = step
            && let Some(row) = self.rows.get_mut(self.selected)
        {
            row.step = step;
        }
    }

    fn row(&mut self, ui: &mut egui::Ui, index: usize, focused: bool) -> egui::Response {
        let palette = workspace_style::Palette::current(ui);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), ROW),
            egui::Sense::click_and_drag(),
        );
        let selected = index == self.selected;
        let row = &mut self.rows[index];
        // History's selected row: an inset rounded block; hover stays full width.
        let hovered = !selected && response.hovered();
        if selected {
            let fill = if focused { palette.active_selection } else { palette.selected };
            let (block, corners) = workspace_style::paint_row_selection(ui, rect, (false, false), fill);
            if focused {
                ui.painter().rect_stroke(block, corners, egui::Stroke::new(1.5, palette.focus), egui::StrokeKind::Inside);
            }
        } else if hovered {
            ui.painter().rect_filled(rect, 0., palette.row_hover);
        }
        let on_selection = selected && focused;
        // On the system highlight (any selection or hover in high contrast) text takes highlight text.
        let on_highlight = on_selection || palette.high_contrast && (selected || hovered);
        let foreground = if on_highlight {
            palette.selection_text
        } else if hovered {
            palette.row_hover_text(palette.text)
        } else {
            palette.text
        };
        // Secondary text (grip, hash, a dropped subject) keeps its contrast on the active selection.
        let secondary = if on_highlight { foreground } else { palette.muted };
        // A grip: rows can be dragged.
        let grip = egui::pos2(rect.left() + 12., rect.center().y);
        let grip_color = secondary;
        workspace_style::paint_icon(ui, grip, workspace_style::icon::DOTS_SIX_VERTICAL, 16., grip_color);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.with_min_x(rect.left() + 26.).shrink2(egui::vec2(0., 2.)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let sha = short(&row.commit.hash).to_owned();
        let step = egui::ComboBox::from_id_salt(("rebase-step", &row.commit.hash)).icon(crate::workspace_style::combo_caret)
            .width(96.)
            .selected_text(step_label(row.step))
            .show_ui(&mut child, |ui| {
                for step in Step::ALL {
                    ui.selectable_value(&mut row.step, step, step_label(step))
                        .on_hover_text(text(step_help(step)));
                }
            })
            .response;
        let name = format("RebaseEditorStepFor", &[&step_label(row.step), &sha]);
        step.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &name));
        step.on_hover_text(text(step_help(row.step)));
        // Part of the row (its name says the hash), not text to select: dragging moves the row.
        child.add(egui::Label::new(RichText::new(&sha).monospace().color(secondary)).selectable(false));
        let mut subject = RichText::new(row.commit.subject()).color(foreground);
        if row.step == Step::Drop {
            subject = subject.strikethrough().color(secondary);
        }
        child.add(egui::Label::new(subject).truncate().selectable(false));
        let label = format("RebaseEditorRow", &[&step_label(row.step), &sha, row.commit.subject()]);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, true, &label));
        workspace_style::report_selected(ui.ctx(), response.id, selected);
        if selected && std::mem::take(&mut self.reveal) {
            response.scroll_to_me(None);
        }
        response
    }

    fn list(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let id = ui.scope_id().with("rebase-rows");
        // Registered before the rows, at last frame's size, so Tab reaches the list first.
        if !self.list_rect.is_positive() {
            self.list_rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(1., 1.));
        }
        let list = ui.interact(self.list_rect, id, egui::Sense::focusable_noninteractive());
        let label = text("RebaseEditorRows");
        list.widget_info(|| egui::WidgetInfo::labeled(egui::Role::List, true, &label));
        let focused = list.has_focus();
        if focused {
            self.keyboard(ui.ctx(), id);
        }
        let steps = self.steps();
        let combining: HashMap<usize, rebase_plan::Chain> = rebase_plan::chains(&steps)
            .into_iter()
            .filter(|chain| chain.combines(&steps))
            .map(|chain| (chain.last(), chain))
            .collect();
        let start = ui.cursor().min;
        let mut rects = vec![];
        for index in 0..self.rows.len() {
            let response = self.row(ui, index, focused);
            rects.push(response.rect);
            if response.clicked() || response.drag_started() {
                self.selected = index;
                ui.ctx().memory_mut(|memory| memory.request_focus(id));
            }
            if response.drag_started() {
                self.drag = Some(index);
            }
            let sha = short(&self.rows[index].commit.hash).to_owned();
            if self.rows[index].step == Step::Reword {
                let label = format("RebaseEditorNewMessage", &[&sha]);
                let field = egui::TextEdit::multiline(&mut self.rows[index].reword)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY);
                crate::workspace_style::text_field(ui, field).widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, &label));
            } else if let Some(chain) = combining.get(&index) {
                let hashes: Vec<String> =
                    chain.members.iter().map(|&i| self.rows[i].commit.hash.clone()).collect();
                let mut message = self.combined(chain, &steps);
                ui.weak(format("RebaseEditorCombinedMessage", &[&sha]));
                let field = egui::TextEdit::multiline(&mut message)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY);
                let label = format("RebaseEditorCombinedMessage", &[&sha]);
                let response = crate::workspace_style::text_field(ui, field);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, &label));
                if response.changed() {
                    // Typed back to Shovel's text, the message is unedited again.
                    let edited = message != self.generated(chain, &steps);
                    self.rows[index].combined = edited.then_some((hashes, message));
                }
            }
        }
        self.list_rect = egui::Rect::from_min_max(start, egui::pos2(start.x + ui.available_width().max(1.), ui.cursor().min.y));
        if let Some(from) = self.drag {
            let pointer = ui.ctx().pointer_interact_pos();
            let gap = pointer.map(|p| rects.iter().filter(|rect| rect.center().y < p.y).count());
            if let Some(gap) = gap {
                let y = rects.get(gap).map_or(self.list_rect.bottom(), |rect| rect.top());
                let palette = workspace_style::Palette::current(ui);
                ui.painter().line_segment(
                    [egui::pos2(self.list_rect.left(), y), egui::pos2(self.list_rect.right(), y)],
                    egui::Stroke::new(2., palette.accent),
                );
            }
            if ui.input(|input| !input.pointer.any_down()) {
                self.drag = None;
                if let Some(gap) = gap {
                    self.move_row(from, if gap > from { gap - 1 } else { gap });
                }
            }
        }
        list
    }

    /// "5 commits → 3", with an arrow icon, then why Apply is disabled or was refused.
    fn status(&self, ui: &mut egui::Ui, problem: Option<&'static str>) {
        let problem = problem.map(text).or_else(|| self.refusal.clone());
        let palette = workspace_style::Palette::current(ui);
        let before = self.rows.len();
        let after = rebase_plan::chains(&self.steps()).len();
        ui.horizontal(|ui| {
            ui.set_min_height(22.);
            let summary = plural("RebaseEditorResult", before as u64, &[&before.to_string(), &after.to_string()]);
            ui.label(count(before)).on_hover_text(&summary);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(20., 14.), egui::Sense::hover());
            workspace_style::paint_icon(ui, rect.center(), workspace_style::icon::ARROW_RIGHT, 16., palette.text);
            ui.label(after.to_string()).on_hover_text(&summary);
            if let Some(problem) = problem {
                ui.add_space(8.);
                ui.add(
                    egui::Label::new(RichText::new(&problem).color(palette.diff_removed_text))
                        .truncate(),
                )
                .on_hover_text(&problem);
            }
        });
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, enabled: bool) -> Decision {
        let branch = self.snapshot.branch.clone().unwrap_or_default();
        let title = format("RebaseEditorTitle", &[&branch]);
        let (decision, closed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("rebase-editor"),
            &title,
            780.,
            enabled,
            true,
            |ui| {
                ui.label(match &self.base {
                    Some(base) => format("RebaseEditorIntro", &[short(base)]),
                    None => text("RebaseEditorIntroRoot"),
                });
                let list = workspace_style::dialog_body(ui, |ui| self.list(ui));
                let problem = self.problem();
                self.status(ui, problem);
                if self.local_changes {
                    workspace_style::dialog_checkbox(ui, &mut self.autostash, text("RebaseEditorStash"));
                }
                workspace_style::dialog_footer(ui, |ui| {
                    let size = egui::vec2(94., 29.);
                    let label = if self.local_changes && self.autostash {
                        "RebaseEditorStashApply"
                    } else {
                        "RebaseEditorApply"
                    };
                    let apply = ui.add_enabled(problem.is_none(), egui::Button::new(text(label)).min_size(size));
                    let cancel = ui.add(egui::Button::new(text("ActionCancel")).min_size(size));
                    workspace_style::dialog_initial_focus(ui, "rebase-editor", &[&list, &cancel]);
                    if cancel.clicked() {
                        Decision::Close
                    } else if apply.clicked() && problem.is_none() {
                        if self.rows.iter().all(|row| row.step == Step::Drop) {
                            self.confirming_drop = true;
                            Decision::Visible
                        } else {
                            self.refusal = None;
                            Decision::Submit(self.plan())
                        }
                    } else {
                        Decision::Visible
                    }
                })
            },
        );
        // Escape (also from a message field), the close button and Cancel ask before
        // discarding typed messages; an unedited editor closes at once.
        if (closed || matches!(decision, Decision::Close)) && !self.confirming_discard {
            if !self.edited() {
                return Decision::Close;
            }
            self.confirming_discard = true;
        }
        if self.confirming_drop {
            return self.confirm_drop(ctx, enabled, &branch);
        }
        if self.confirming_discard {
            return self.confirm_discard(ctx, enabled, &title);
        }
        decision
    }

    /// "Discard your edited messages?" over the editor: Discard closes it, Keep editing,
    /// Escape or the close button return to the messages.
    fn confirm_discard(&mut self, ctx: &egui::Context, enabled: bool, title: &str) -> Decision {
        let ((discard, keep), closed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("rebase-discard-messages"),
            title,
            420.,
            enabled,
            true,
            |ui| {
                workspace_style::dialog_body(ui, |ui| ui.label(text("RebaseDiscardQuestion")));
                workspace_style::dialog_footer(ui, |ui| {
                    let discard = workspace_style::danger_button(ui, true, text("RebaseDiscardConfirm"));
                    let keep = ui.button(text("RebaseKeepEditing"));
                    workspace_style::dialog_confirm_focus(ui, "rebase-discard-messages", &discard, &keep);
                    (discard.clicked(), keep.clicked())
                })
            },
        );
        if discard {
            return Decision::Close;
        }
        if keep || closed {
            self.confirming_discard = false;
        }
        Decision::Visible
    }

    /// Dropping every commit moves the branch back to the base: ask once more.
    fn confirm_drop(&mut self, ctx: &egui::Context, enabled: bool, branch: &str) -> Decision {
        let base = self.base.as_deref().map_or_else(|| text("RebaseDropAllRoot"), |base| short(base).to_owned());
        let ((drop, cancel), closed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("rebase-drop-all"),
            &text("RebaseDropAllTitle"),
            460.,
            enabled,
            true,
            |ui| {
                ui.label(plural("RebaseDropAllQuestion", self.rows.len() as u64, &[&self.rows.len().to_string(), branch, &base]));
                workspace_style::dialog_footer(ui, |ui| {
                    let drop = workspace_style::danger_button(ui, true, text("RebaseDropAllConfirm"));
                    let cancel = ui.add(egui::Button::new(text("ActionCancel")));
                    workspace_style::dialog_confirm_focus(ui, "rebase-drop-all", &drop, &cancel);
                    (drop.clicked(), cancel.clicked())
                })
            },
        );
        if drop {
            self.confirming_drop = false;
            self.refusal = None;
            return Decision::Submit(self.plan());
        }
        if cancel || closed {
            self.confirming_drop = false;
        }
        Decision::Visible
    }
}

impl Workspace {
    pub(super) fn open_rebase_editor(&mut self, snapshot: Snapshot, commits: Vec<Commit>) {
        let local_changes = self.rebase_local_changes();
        if !self.repository_form_open() {
            self.rebase_editor = Some(Box::new(Editor::new(snapshot, commits, local_changes)));
        }
    }

    /// Whether the selected tab has local changes as far as its marker knows.
    fn rebase_local_changes(&self) -> bool {
        self.tabs
            .get(self.selected)
            .is_none_or(|tab| self.tab_markers.status(tab) != tab_markers::Status::Clean)
    }

    /// Interactive rebases that ended: one that ran drops its parked editor; a refused one
    /// marks it to reopen.
    pub(super) fn receive_rebase_outcomes(&mut self) {
        for (request, refusal) in self.operations.take_rebase_outcomes() {
            let Some(index) = self.parked_rebase_editors.iter().position(|parked| parked.request == request) else {
                continue;
            };
            match refusal {
                Some(reason) => self.parked_rebase_editors[index].refusal = Some(reason),
                None => drop(self.parked_rebase_editors.remove(index)),
            }
        }
    }

    /// A refused plan's editor, back in its repository's tab when no other form is open.
    fn reopen_refused_rebase(&mut self) {
        if self.rebase_editor.is_some() || self.closing || self.repository_form_open() {
            return;
        }
        let Some(tab) = self.tabs.get(self.selected) else {
            return;
        };
        let Some(index) = self
            .parked_rebase_editors
            .iter()
            .position(|parked| parked.refusal.is_some() && tab.matches_path(&parked.worktree))
        else {
            return;
        };
        let local_changes = self.rebase_local_changes();
        let parked = self.parked_rebase_editors.remove(index);
        let mut editor = parked.editor;
        // Changes the plan did not expect may be why it was refused: offer Stash and Rebase.
        editor.local_changes |= local_changes;
        editor.refusal = parked.refusal;
        self.rebase_editor = Some(editor);
    }

    pub(super) fn show_rebase_editor(&mut self, ctx: &egui::Context) {
        self.reopen_refused_rebase();
        let Some(editor) = &mut self.rebase_editor else {
            return;
        };
        let enabled = !self.closing && !self.operations.authentication_open();
        match editor.show(ctx, enabled) {
            Decision::Visible => {}
            Decision::Close => self.rebase_editor = None,
            Decision::Submit(plan) => {
                let snapshot = editor.snapshot.clone();
                let Some(editor) = self.rebase_editor.take() else {
                    return;
                };
                if let Some(git) = self.git.clone()
                    && let Some(request) = self.operations.submit_rebase_plan(plan, &snapshot, git, &self.scheduler, ctx)
                {
                    self.parked_rebase_editors.push(Parked {
                        request,
                        worktree: snapshot.worktree,
                        editor,
                        refusal: None,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "rebase_editor_tests.rs"]
mod tests;
