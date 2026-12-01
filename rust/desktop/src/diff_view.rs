//! Shared virtualized unified and paired diff presentation.
use crate::strings::{self, text};
use eframe::egui::{self, Color32, RichText};
use shovel_core::diff::{FileDiff, Kind, Line, LineKind, Summary};

pub struct View {
    pub side_by_side: bool,
    pub font_size: f32,
    navigation: Navigation,
    /// Changed lines picked for line staging; only Local Changes diffs use it.
    pub selection: LineSelection,
    /// The widget holding the line cursor, for returning focus after a review.
    pub lines_focus: Option<egui::Id>,
    /// Image previews for binary image changes; bound to Git by the owning pane.
    pub images: crate::image_diff::Previews,
}
impl Default for View {
    fn default() -> Self {
        Self {
            side_by_side: false,
            font_size: 12.,
            navigation: Navigation::default(),
            selection: LineSelection::default(),
            lines_focus: None,
            images: Default::default(),
        }
    }
}
/// Selected `+`/`-` lines, as indices into `FileDiff::lines`.
#[derive(Default)]
pub struct LineSelection {
    lines: std::collections::BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
    /// The line a primary-button drag started on.
    drag: Option<usize>,
}
impl LineSelection {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn lines(&self) -> Vec<usize> {
        self.lines.iter().copied().collect()
    }
    pub fn contains(&self, line: usize) -> bool {
        self.lines.contains(&line)
    }
    /// The changed lines from `from` to `to` in patch order.
    fn range(changed: &[usize], from: usize, to: usize) -> impl Iterator<Item = usize> + '_ {
        let (low, high) = (from.min(to), from.max(to));
        changed.iter().copied().filter(move |line| (low..=high).contains(line))
    }
    /// A pointer press on changed line `line` with the given modifiers.
    fn click(&mut self, changed: &[usize], line: usize, modifiers: egui::Modifiers) {
        if modifiers.shift {
            let anchor = self.anchor.unwrap_or(line);
            if !modifiers.command {
                self.lines.clear();
            }
            self.lines.extend(Self::range(changed, anchor, line));
            self.anchor = Some(anchor);
        } else {
            if modifiers.command {
                if !self.lines.remove(&line) {
                    self.lines.insert(line);
                }
            } else {
                self.lines = [line].into();
            }
            self.anchor = Some(line);
        }
        self.cursor = Some(line);
    }
    /// Up/Down move the cursor over changed lines; with `extend` the selection
    /// runs from the anchor to the new cursor.
    fn step(&mut self, changed: &[usize], down: bool, extend: bool) {
        let next = match self.cursor {
            Some(cursor) if down => changed.iter().copied().find(|line| *line > cursor).or(Some(cursor)),
            Some(cursor) => changed.iter().copied().rev().find(|line| *line < cursor).or(Some(cursor)),
            None => changed.first().copied(),
        };
        let Some(next) = next else { return };
        if extend {
            let anchor = self.anchor.or(self.cursor).unwrap_or(next);
            self.lines = Self::range(changed, anchor, next).collect();
            self.anchor = Some(anchor);
        }
        self.cursor = Some(next);
    }
    fn toggle_cursor(&mut self) {
        if let Some(cursor) = self.cursor {
            if !self.lines.remove(&cursor) {
                self.lines.insert(cursor);
            }
            self.anchor = Some(cursor);
        }
    }
}
/// What a Local Changes diff offers for its selected lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineActions {
    /// The diff compares HEAD with the index, so lines are unstaged instead of staged.
    pub staged: bool,
    /// Whether the worktree side may be discarded (unstaged and untracked rows).
    pub discard: bool,
    /// False while a fresh diff or the repository is not ready.
    pub enabled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCommand {
    Stage,
    Unstage,
    Discard,
}
impl LineActions {
    fn commands(self) -> impl Iterator<Item = (LineCommand, &'static str)> {
        let primary = if self.staged { (LineCommand::Unstage, "LineUnstage") } else { (LineCommand::Stage, "LineStage") };
        std::iter::once(primary).chain(self.discard.then_some((LineCommand::Discard, "LineDiscard")))
    }
}
/// Previous/Next Change state, in display rows (paired rows differ from line indices).
#[derive(Default)]
struct Navigation {
    /// Rows painted in the last frame; the position when the user scrolled themself.
    visible: std::ops::Range<usize>,
    /// Hunk row reached by the last jump and its layout; wins while still visible,
    /// so a jump near the end, where the header cannot reach the top, still advances.
    cursor: Option<(usize, bool)>,
    scroll_to: Option<usize>,
}
impl Navigation {
    fn target(&self, hunks: &[usize], side_by_side: bool, next: bool) -> Option<usize> {
        // Without a visible jump cursor, a header in the top quarter of the view
        // (such as the first one, below the file's metadata rows) is the current hunk.
        let (at, slack) = match self.cursor {
            Some((row, paired)) if paired == side_by_side && self.visible.contains(&row) => (row, 0),
            _ => (self.visible.start, self.visible.len() / 4),
        };
        if next {
            hunks.iter().copied().find(|row| *row > at + slack)
        } else {
            hunks.iter().copied().rev().find(|row| *row < at)
        }
    }
}
const NEXT_CHANGE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F7);
const PREVIOUS_CHANGE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::F7);
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pair {
    old: Option<usize>,
    new: Option<usize>,
    shared: bool,
}
fn align(lines: &[Line]) -> Vec<Pair> {
    let mut pairs = vec![];
    let mut i = 0;
    while i < lines.len() {
        if matches!(lines[i].kind, LineKind::Removed | LineKind::Added) {
            let mut removed = vec![];
            let mut added = vec![];
            while i < lines.len() && matches!(lines[i].kind, LineKind::Removed | LineKind::Added) {
                if lines[i].kind == LineKind::Removed {
                    removed.push(i);
                } else {
                    added.push(i);
                }
                i += 1;
            }
            for n in 0..removed.len().max(added.len()) {
                pairs.push(Pair {
                    old: removed.get(n).copied(),
                    new: added.get(n).copied(),
                    shared: false,
                });
            }
        } else {
            pairs.push(Pair {
                old: Some(i),
                new: Some(i),
                shared: matches!(lines[i].kind, LineKind::Metadata | LineKind::Hunk),
            });
            i += 1;
        }
    }
    pairs
}
impl View {
    /// A diff under a bar with its summary and change navigation (callers that show the file name themselves).
    pub fn show(&mut self, ui: &mut egui::Ui, diff: &FileDiff) {
        if diff.kind == Kind::Text {
            self.bar(ui, Some(diff), None, None, None);
        }
        self.body(ui, diff, None);
    }
    /// A diff under a fixed-height bar naming the file. The bar stays while the diff loads or fails,
    /// so a status message never moves the content below it. With `actions`, changed lines can be
    /// selected and the bar and context menu offer the line commands; a chosen command is returned.
    pub fn show_titled(
        &mut self,
        ui: &mut egui::Ui,
        diff: Option<&FileDiff>,
        title: &str,
        status: Option<egui::WidgetText>,
        actions: Option<LineActions>,
    ) -> Option<LineCommand> {
        let actions = actions.filter(|_| {
            diff.is_some_and(|diff| diff.kind == Kind::Text && diff.lines.iter().any(|line| changed_kind(line.kind)))
        });
        let mut command = self.bar(ui, diff, Some(title), status, actions);
        if let Some(diff) = diff {
            command = command.or(self.body(ui, diff, actions));
        }
        command
    }
    fn bar(
        &mut self,
        ui: &mut egui::Ui,
        diff: Option<&FileDiff>,
        title: Option<&str>,
        status: Option<egui::WidgetText>,
        actions: Option<LineActions>,
    ) -> Option<LineCommand> {
        let mut command = None;
        let palette = crate::workspace_style::Palette::current(ui);
        let text_diff = diff.filter(|diff| diff.kind == Kind::Text);
        let hunks = text_diff.map(|diff| {
            let lines = body_lines(&diff.lines);
            let pairs = self.side_by_side.then(|| align(lines));
            hunk_rows(lines, pairs.as_deref())
        }).unwrap_or_default();
        let frame = egui::Frame::new().fill(palette.panel).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_height(BAR_HEIGHT);
                if let Some(title) = title {
                    file_icon(ui, &palette);
                    ui.add(egui::Label::new(RichText::new(title).strong()).truncate()).on_hover_text(title);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // One hunk needs no navigation; keep the bar simple for it.
                    if hunks.len() > 1 {
                        self.navigation_buttons(ui, &hunks);
                    }
                    if let Some(actions) = actions {
                        // Always shown for a selectable diff, so selecting never moves the bar.
                        let count = self.selection.lines.len();
                        let help = strings::format("LineActionHelp", &[&count.to_string()]);
                        let buttons = actions.commands().collect::<Vec<_>>();
                        for (choice, key) in buttons.into_iter().rev() {
                            let button = ui
                                .add_enabled(actions.enabled && count > 0, egui::Button::new(text(key)).small())
                                .on_hover_text(&help)
                                .on_disabled_hover_text(&help);
                            if button.clicked() {
                                command = Some(choice);
                            }
                        }
                    }
                    if let Some(diff) = text_diff {
                        ui.label(RichText::new(strings::format(
                            "DiffSummaryText",
                            &[&size(&diff.old), &size(&diff.new), &diff.added.to_string(), &diff.removed.to_string()],
                        )).small().color(palette.muted));
                    }
                    if let Some(status) = status {
                        ui.add(egui::Label::new(status).truncate());
                    }
                });
            });
        });
        ui.painter().hline(frame.response.rect.x_range(), frame.response.rect.bottom(), egui::Stroke::new(1., palette.border));
        command
    }
    fn body(&mut self, ui: &mut egui::Ui, diff: &FileDiff, actions: Option<LineActions>) -> Option<LineCommand> {
        match &diff.image {
            Some(sources) if diff.kind == Kind::Binary => {
                if !self.images.show(ui, diff, sources) {
                    return None;
                }
            }
            _ => self.images.clear(),
        }
        if diff.kind == Kind::Binary {
            if diff.old.absent && !diff.new.absent {
                card(ui, false, &diff.new, diff.new_extension.as_deref());
                return None;
            }
            ui.columns(2, |columns| {
                card(
                    &mut columns[0],
                    true,
                    &diff.old,
                    diff.old_extension.as_deref(),
                );
                card(
                    &mut columns[1],
                    false,
                    &diff.new,
                    diff.new_extension.as_deref(),
                );
            });
            return None;
        }
        let reason = match diff.kind {
            Kind::Directory => Some("DiffSummaryDirectory"),
            Kind::UnsupportedPath => Some("DiffSummaryUnsupportedPath"),
            Kind::UnsupportedEncoding => Some("DiffSummaryUnsupportedEncoding"),
            Kind::TooLarge => Some("DiffSummaryTooLarge"),
            Kind::Submodule => Some("DiffSummarySubmodule"),
            _ => None,
        };
        if let Some(reason) = reason {
            ui.label(strings::format(
                reason,
                &[&size(&diff.old), &size(&diff.new)],
            ));
        }
        let lines = body_lines(&diff.lines);
        let pairs = (diff.kind == Kind::Text && self.side_by_side).then(|| align(lines));
        if lines.is_empty() {
            if diff.kind == Kind::Text {
                ui.label(text("DiffNoTextChanges"));
            }
            return None;
        }
        let font = self.font_size.clamp(9., 24.);
        let spacing = ui.spacing().item_spacing;
        let height = font + 6.;
        let width = ui.available_width().max(250.);
        let digits = lines.iter().filter_map(|line| line.old.max(line.new)).max().unwrap_or(0).to_string().len().max(2);
        let half = if pairs.is_some() {
            let chars = lines.iter().map(|line| line.text.len()).max().unwrap_or(0) + digits + 6;
            let advance = ui.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(font), '0'));
            ((width - spacing.x) / 2.).max(chars as f32 * advance + 8.)
        } else {
            0.
        };
        let rows = pairs.as_ref().map_or(lines.len(), Vec::len);
        // Line staging addresses `diff.lines`; the body starts at the first hunk.
        let offset = diff.lines.len() - lines.len();
        let changed = if actions.is_some() {
            (0..lines.len()).filter(|i| changed_kind(lines[*i].kind)).map(|i| i + offset).collect()
        } else {
            vec![]
        };
        let focus = ui.scope_id().with("diff-lines");
        let focused = actions.is_some() && self.line_keys(ui, focus, &changed, |line| {
            let line = line - offset;
            match &pairs {
                Some(pairs) => pairs.iter().position(|pair| pair.old == Some(line) || pair.new == Some(line)),
                None => Some(line),
            }
        });
        let mut scroll = egui::ScrollArea::both().id_salt("diff_rows");
        if let Some(row) = self.navigation.scroll_to.take() {
            // show_rows lays rows out at their height plus the vertical item spacing.
            scroll = scroll.vertical_scroll_offset(row as f32 * (height + spacing.y));
        }
        let mut command = None;
        scroll.show_rows(ui, height, rows, |ui, range| {
            self.navigation.visible = range.clone();
            for index in range {
                // A fixed row box: a horizontal layout given the whole remaining height would
                // centre each row in it and open large gaps between rows.
                let size = egui::vec2(ui.available_width(), height);
                ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let mut line_row = |ui: &mut egui::Ui, i: usize, side: Option<bool>, width: f32| {
                        let line = &lines[i];
                        let actions = actions.filter(|_| changed_kind(line.kind));
                        let mark = actions.map(|_| Mark {
                            selected: self.selection.contains(i + offset),
                            cursor: focused && self.selection.cursor == Some(i + offset),
                        });
                        let response = row(ui, line, side, font, width, digits, mark);
                        if let Some(actions) = actions {
                            let chosen = self.line_input(ui, &response, i + offset, &changed, actions, focus, side.is_some());
                            command = command.or(chosen);
                        }
                    };
                    let Some(pair) = pairs.as_ref().map(|pairs| &pairs[index]) else {
                        line_row(ui, index, None, width);
                        return;
                    };
                    if pair.shared {
                        line_row(ui, pair.old.unwrap(), None, width);
                    } else {
                        for (side, line) in [(false, pair.old), (true, pair.new)] {
                            if let Some(i) = line {
                                line_row(ui, i, Some(side), half);
                            } else {
                                ui.allocate_space(egui::vec2(half, height));
                            }
                        }
                    }
                });
            }
        });
        command
    }
    /// The focusable holder of the line cursor. While it has focus, Up/Down move the cursor over
    /// changed lines, Shift extends the selection and Space toggles. Returns whether it has focus.
    fn line_keys(&mut self, ui: &mut egui::Ui, focus: egui::Id, changed: &[usize], row_of: impl Fn(usize) -> Option<usize>) -> bool {
        self.lines_focus = Some(focus);
        let response = ui.interact(ui.available_rect_before_wrap(), focus, egui::Sense::focusable_noninteractive());
        let count = self.selection.lines.len();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::List, true, strings::format("DiffLinesAccessible", &[&count.to_string()]))
        });
        if !response.has_focus() {
            return false;
        }
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(focus, egui::EventFilter { vertical_arrows: true, ..Default::default() })
        });
        let (extend_down, down, extend_up, up, space) = ui.input_mut(|input| {
            use egui::{Key, Modifiers};
            // Plain keys also match with Shift held, so the Shift forms go first.
            (
                input.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::Space),
            )
        });
        if down || extend_down || up || extend_up {
            self.selection.step(changed, down || extend_down, extend_down || extend_up);
            // Keep the cursor row in view, entering from the nearer edge.
            let visible = self.navigation.visible.clone();
            if let Some(row) = self.selection.cursor.and_then(&row_of)
                && !visible.is_empty()
                && !(visible.start + 1..visible.end.saturating_sub(1)).contains(&row)
            {
                self.navigation.scroll_to = Some(if row <= visible.start { row.saturating_sub(1) } else { (row + 2).saturating_sub(visible.len()) });
            }
            ui.ctx().request_repaint();
        }
        if space {
            if self.selection.cursor.is_none() {
                self.selection.step(changed, true, false);
            }
            self.selection.toggle_cursor();
        }
        true
    }
    /// Pointer input on one changed line: click, Shift/Ctrl+click, drag and the context menu.
    #[allow(clippy::too_many_arguments)]
    fn line_input(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        line: usize,
        changed: &[usize],
        actions: LineActions,
        focus: egui::Id,
        paired: bool,
    ) -> Option<LineCommand> {
        let modifiers = ui.input(|input| input.modifiers);
        if response.drag_started_by(egui::PointerButton::Primary) || response.clicked() {
            self.selection.click(changed, line, modifiers);
            if response.drag_started_by(egui::PointerButton::Primary) && !modifiers.shift && !modifiers.command {
                self.selection.drag = Some(line);
            }
            ui.memory_mut(|memory| memory.request_focus(focus));
        }
        if let Some(start) = self.selection.drag {
            if !ui.input(|input| input.pointer.primary_down()) {
                self.selection.drag = None;
            } else if ui.ctx().pointer_latest_pos().is_some_and(|pointer| {
                if paired { response.rect.contains(pointer) } else { response.rect.y_range().contains(pointer.y) }
            }) {
                self.selection.lines = LineSelection::range(changed, start, line).collect();
                self.selection.anchor = Some(start);
                self.selection.cursor = Some(line);
            }
        }
        if response.secondary_clicked() {
            if !self.selection.contains(line) {
                self.selection.click(changed, line, egui::Modifiers::NONE);
            }
            ui.memory_mut(|memory| memory.request_focus(focus));
        }
        let mut command = None;
        crate::context_menu::show(response, |ui| {
            for (choice, key) in actions.commands() {
                // Discard is the destructive one and always comes last.
                let item = if matches!(choice, LineCommand::Discard) {
                    crate::context_menu::separator(ui);
                    crate::context_menu::danger_item(ui, text(key), None, actions.enabled)
                } else {
                    crate::context_menu::item(ui, text(key), None, actions.enabled)
                };
                if item.clicked() {
                    command = Some(choice);
                }
            }
        });
        command
    }
}
fn changed_kind(kind: LineKind) -> bool {
    matches!(kind, LineKind::Added | LineKind::Removed)
}
/// The line-staging state painted on a changed row.
#[derive(Clone, Copy)]
struct Mark {
    selected: bool,
    cursor: bool,
}
impl View {
    fn navigation_buttons(&mut self, ui: &mut egui::Ui, hunks: &[usize]) {
        let paired = self.side_by_side;
        // Right to left: Next is laid out first so Previous reads first.
        let mut jump = None;
        for (next, key, shortcut) in [(true, "DiffNextHunk", NEXT_CHANGE), (false, "DiffPreviousHunk", PREVIOUS_CHANGE)] {
            let target = self.navigation.target(hunks, paired, next);
            // F7 means nothing to the message fields, so it works while they have focus.
            let pressed = ui.is_enabled()
                && target.is_some()
                && ui.input_mut(|input| input.consume_shortcut(&shortcut));
            let clicked = ui
                .add_enabled(target.is_some(), egui::Button::new(text(key)).small())
                .on_hover_text(ui.ctx().format_shortcut(&shortcut))
                .clicked();
            if pressed || clicked {
                jump = target;
            }
        }
        if let Some(row) = jump {
            self.navigation.cursor = Some((row, paired));
            self.navigation.scroll_to = Some(row);
            ui.ctx().request_repaint();
        }
    }
}
/// Display rows that start a hunk, in the unified or paired layout.
fn hunk_rows(lines: &[Line], pairs: Option<&[Pair]>) -> Vec<usize> {
    let hunk = |line: Option<usize>| line.is_some_and(|i| lines[i].kind == LineKind::Hunk);
    match pairs {
        Some(pairs) => pairs.iter().enumerate().filter(|(_, p)| p.shared && hunk(p.old)).map(|(row, _)| row).collect(),
        None => (0..lines.len()).filter(|i| hunk(Some(*i))).collect(),
    }
}
fn size(summary: &Summary) -> String {
    summary
        .bytes
        .map(|n| n.to_string())
        .unwrap_or_else(|| text("CountUnavailable"))
}
pub(super) fn binary_size(bytes: u64) -> String {
    let units = [
        (1 << 40, "BinaryTiB"),
        (1 << 30, "BinaryGiB"),
        (1 << 20, "BinaryMiB"),
        (1 << 10, "BinaryKiB"),
    ];
    if let Some((unit, key)) = units.into_iter().find(|(unit, _)| bytes >= *unit) {
        strings::format(
            "BinarySizeCompact",
            &[&(bytes / unit).to_string(), &text(key), &bytes.to_string()],
        )
    } else {
        strings::format("BinaryExactBytes", &[&bytes.to_string()])
    }
}

fn card(ui: &mut egui::Ui, old: bool, summary: &Summary, extension: Option<&str>) {
    let palette = crate::workspace_style::Palette::current(ui);
    let color = if old {
        palette.diff_removed_text
    } else {
        palette.diff_added_text
    };
    let title = RichText::new(text(if old { "DiffOldSide" } else { "DiffNewSide" }))
        .strong()
        .color(color);
    let badge = summary.lfs.then(|| {
        RichText::new(text("BinaryLfs"))
            .small()
            .strong()
            .color(palette.selection_text)
    });
    let width = |label: &RichText| {
        egui::WidgetText::from(label.clone())
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
            .size()
            .x
    };
    let heading_width = width(&title)
        + badge
            .as_ref()
            .map_or(0., |label| width(label) + 10. + ui.spacing().item_spacing.x);
    ui.vertical_centered(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(heading_width, 0.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(title);
                if let Some(badge) = badge {
                    egui::Frame::new()
                        .fill(palette.active_selection)
                        .corner_radius(3)
                        .inner_margin(egui::Margin::symmetric(5, 2))
                        .show(ui, |ui| ui.label(badge));
                }
            },
        );
        let width = ui.available_width().clamp(44., 152.);
        let (tile, _) = ui.allocate_exact_size(egui::vec2(width, 105.), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(tile, 5., palette.raised);
        painter.rect_stroke(
            tile,
            5.,
            egui::Stroke::new(1., palette.border),
            egui::StrokeKind::Inside,
        );
        if summary.absent {
            painter.text(
                tile.center(),
                egui::Align2::CENTER_CENTER,
                text("BinaryAbsent"),
                egui::FontId::proportional(13.),
                palette.muted,
            );
        } else {
            let origin = tile.center() - egui::vec2(12., 27.);
            let points = [
                (0., 0.),
                (15., 0.),
                (24., 9.),
                (24., 30.),
                (0., 30.),
                (0., 0.),
            ];
            let stroke = egui::Stroke::new(1.5, palette.text);
            let point = |(x, y)| origin + egui::vec2(x, y);
            painter.add(egui::Shape::line(points.map(point).to_vec(), stroke));
            painter.add(egui::Shape::line(
                [(15., 0.), (15., 9.), (24., 9.)].map(point).to_vec(),
                stroke,
            ));
            painter.with_clip_rect(tile.intersect(ui.clip_rect())).text(
                tile.center() + egui::vec2(0., 20.),
                egui::Align2::CENTER_CENTER,
                extension
                    .map(str::to_owned)
                    .unwrap_or_else(|| text("BinaryNoExtension")),
                egui::FontId::proportional(13.),
                palette.muted,
            );
            if let Some(bytes) = summary.bytes {
                ui.label(binary_size(bytes));
            }
        }
    });
}
const BAR_HEIGHT: f32 = 20.;

/// The lines a reader needs: Git's file header (`diff --git`, `index`, `---`, `+++`) is dropped
/// before the first hunk. A diff without hunks (a mode change) keeps its header lines.
fn body_lines(lines: &[Line]) -> &[Line] {
    lines.iter().position(|line| line.kind == LineKind::Hunk).map_or(lines, |start| &lines[start..])
}

fn file_icon(ui: &mut egui::Ui, palette: &crate::workspace_style::Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10., 13.), egui::Sense::hover());
    let o = rect.min;
    let p = |x: f32, y: f32| o + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1., palette.muted);
    ui.painter().add(egui::Shape::line(vec![p(0.5, 0.5), p(6.5, 0.5), p(9.5, 3.5), p(9.5, 12.5), p(0.5, 12.5), p(0.5, 0.5)], stroke));
    ui.painter().add(egui::Shape::line(vec![p(6.5, 0.5), p(6.5, 3.5), p(9.5, 3.5)], stroke));
}

fn row(ui: &mut egui::Ui, line: &Line, side: Option<bool>, font: f32, width: f32, digits: usize, mark: Option<Mark>) -> egui::Response {
    let (label, mut color, mut fill) = line_style(ui, line, side, digits);
    let palette = crate::workspace_style::Palette::current(ui);
    if mark.is_some_and(|mark| mark.selected) {
        // The +/- marker stays, so the change kind never depends on color alone.
        (color, fill) = (palette.selection_text, palette.active_selection);
    }
    let galley = ui.painter().layout_no_wrap(label, egui::FontId::monospace(font), color);
    let width = if side.is_none() { width.max(galley.size().x + 8.) } else { width };
    // Rows take clicks and drags but not Tab focus; the diff's line cursor holds keyboard focus.
    let sense = if mark.is_some() { egui::Sense::CLICK | egui::Sense::DRAG } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, font + 6.), sense);
    match mark {
        Some(mark) => {
            response.widget_info(|| {
                let (key, number) = if line.kind == LineKind::Added { ("DiffLineAdded", line.new) } else { ("DiffLineRemoved", line.old) };
                let number = number.map(|n| n.to_string()).unwrap_or_default();
                let key = if mark.selected { format!("{key}Selected") } else { key.to_owned() };
                egui::WidgetInfo::labeled(egui::Role::ListItem, ui.is_enabled(), strings::format(&key, &[&number, &line.text]))
            });
            // A list item's selection, not a toggle state.
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(mark.selected));
        }
        None => response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, galley.text())),
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0., fill);
    let origin = egui::pos2(rect.left() + 4., rect.center().y - galley.size().y / 2.);
    painter.galley(origin, galley, color);
    if let Some(mark) = mark.filter(|mark| mark.cursor) {
        let stroke = if mark.selected { palette.selection_text } else { palette.focus };
        painter.rect_stroke(rect.shrink(0.5), 0., egui::Stroke::new(1., stroke), egui::StrokeKind::Inside);
    }
    response
}

fn line_style(
    ui: &egui::Ui,
    line: &Line,
    side: Option<bool>,
    digits: usize,
) -> (String, Color32, Color32) {
    let p = crate::workspace_style::Palette::current(ui);
    let (color, fill) = match line.kind {
        LineKind::Added => (p.diff_added_text, p.diff_added_background),
        LineKind::Removed => (p.diff_removed_text, p.diff_removed_background),
        LineKind::Hunk => (p.muted, p.raised),
        _ => (p.text, Color32::TRANSPARENT),
    };
    let old = line.old.map(|n| n.to_string()).unwrap_or_default();
    let new = line.new.map(|n| n.to_string()).unwrap_or_default();
    let marker = match line.kind {
        LineKind::Added => '+',
        LineKind::Removed => '-',
        _ => ' ',
    };
    let label = match side {
        None => format!("{old:<digits$} {new:<digits$} {marker} {}", line.text),
        Some(new_side) => format!(
            "{:<digits$} {marker} {}",
            if new_side { new } else { old },
            line.text
        ),
    };
    (label, color, fill)
}

/// A local example painted with the same line numbers, markers and colors as a real patch.
pub(super) fn settings_preview(ui: &mut egui::Ui, paired: bool, font: f32) {
    static SAMPLE: std::sync::LazyLock<Vec<Line>> = std::sync::LazyLock::new(|| {
        shovel_core::diff::parse_lines("@@ -1,3 +1,3 @@\n fn limit() -> u8 {\n-    10\n+    60\n }")
            .expect("valid built-in patch")
    });
    let p = crate::workspace_style::Palette::current(ui);
    egui::Frame::new()
        .fill(p.canvas)
        .stroke((1., p.border))
        .inner_margin(8)
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_min_width(width);
            ui.label(
                RichText::new("config.rs")
                    .monospace()
                    .small()
                    .color(p.muted),
            );
            ui.separator();
            egui::ScrollArea::horizontal()
                .id_salt("settings-diff-sample")
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4., 1.);
                    let cell = |ui: &mut egui::Ui, line: &Line, side, width| {
                        let (label, color, fill) = line_style(ui, line, side, 1);
                        let label = RichText::new(label).monospace().size(font).color(color);
                        egui::Frame::new().fill(fill).show(ui, |ui| {
                            ui.set_min_width(width);
                            ui.add(egui::Label::new(label).extend().selectable(false));
                        });
                    };
                    if paired {
                        // Size both columns for the longest numbered sample line at the chosen font.
                        let example = "1   fn limit() -> u8 {";
                        let minimum = ui
                            .painter()
                            .layout_no_wrap(example.into(), egui::FontId::monospace(font), p.text)
                            .size()
                            .x;
                        let half = ((width - ui.spacing().item_spacing.x) / 2.).max(minimum);
                        for pair in align(&SAMPLE) {
                            if pair.shared {
                                cell(ui, &SAMPLE[pair.old.unwrap()], None, width);
                            } else {
                                ui.horizontal(|ui| {
                                    for (side, index) in [(false, pair.old), (true, pair.new)] {
                                        if let Some(index) = index {
                                            cell(ui, &SAMPLE[index], Some(side), half);
                                        } else {
                                            ui.allocate_space(egui::vec2(half, font));
                                        }
                                    }
                                });
                            }
                        }
                    } else {
                        for line in SAMPLE.iter() {
                            cell(ui, line, None, width);
                        }
                    }
                });
        });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_starts_from_the_visible_rows_and_stops_at_the_ends() {
        let hunks = [4, 40, 90];
        let mut nav = Navigation { visible: 0..30, ..Default::default() };
        assert_eq!(nav.target(&hunks, false, true), Some(40), "the first hunk is already near the top");
        assert_eq!(nav.target(&hunks, false, false), None);
        nav.visible = 50..80;
        assert_eq!(nav.target(&hunks, false, false), Some(40), "Previous returns to the hunk above the view");
        // The last header cannot scroll to the top; the jump cursor still counts as the position.
        nav.visible = 70..100;
        nav.cursor = Some((90, false));
        assert_eq!(nav.target(&hunks, false, true), None);
        assert_eq!(nav.target(&hunks, false, false), Some(40));
        assert_eq!(nav.target(&hunks, true, false), Some(40), "a cursor from the other layout is ignored");
        nav.visible = 0..30;
        assert_eq!(nav.target(&hunks, false, true), Some(40), "after the user scrolls away the view wins");
    }
    #[test]
    fn paired_hunk_rows_follow_padded_rows() {
        let lines = shovel_core::diff::parse_lines(
            "@@ -1,2 +1,3 @@\n-old\n+new one\n+new two\n same\n@@ -9,1 +10,1 @@\n-x\n+y\n",
        )
        .unwrap();
        assert_eq!(hunk_rows(&lines, None), vec![0, 5]);
        assert_eq!(hunk_rows(&lines, Some(&align(&lines))), vec![0, 4]);
    }
    #[test]
    fn unequal_replacements_keep_numbered_context_and_padding() {
        let lines = shovel_core::diff::parse_lines(
            "@@ -1,3 +1,4 @@\n same\n-old\n+new one\n+new two\n end\n",
        )
        .unwrap();
        let rows = align(&lines);
        assert_eq!(
            rows[2],
            Pair {
                old: Some(2),
                new: Some(3),
                shared: false
            }
        );
        assert_eq!(
            rows[3],
            Pair {
                old: None,
                new: Some(4),
                shared: false
            }
        );
        assert_eq!(lines[rows[4].old.unwrap()].old, Some(3));
        assert_eq!(lines[rows[4].new.unwrap()].new, Some(4));
    }
}

#[cfg(test)]
mod long_diff_tests {
    use super::*;
    /// Commit details shows diffs inline inside its own scroll area; a long diff must still
    /// draw only the rows in view.
    #[test]
    fn a_long_inline_diff_draws_only_the_rows_in_view() {
        let patch: String = std::iter::once("@@ -0,0 +1,2000 @@
".to_owned())
            .chain((0..2000).map(|i| format!("+added line {i}
")))
            .collect();
        let diff = FileDiff::text(patch).unwrap();
        let ctx = egui::Context::default();
        let mut view = View::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 800.));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let out = ctx.run_ui(input, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| view.show(ui, &diff));
        });
        let drawn = out.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("added line"))).count();
        out.drop_without_applying_deltas();
        assert!((10..80).contains(&drawn), "{drawn} of 2000 rows drawn");
    }
}

#[cfg(test)]
#[path = "diff_view_line_tests.rs"]
mod line_tests;
