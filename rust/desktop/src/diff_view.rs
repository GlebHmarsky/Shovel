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
    /// The rows worked out for the last diff shown, kept while the same diff shows in the same layout.
    prepared: Option<std::sync::Arc<Prepared>>,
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
            prepared: None,
        }
    }
}
/// A place in the diff text: a display row and a character of its line's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct TextPoint {
    row: usize,
    column: usize,
}
/// Text picked with the mouse, in the display rows of the layout it was made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextRange {
    paired: bool,
    /// The column it was made in (`Some(true)` is the new side); `None` in the unified layout.
    side: Option<bool>,
    anchor: TextPoint,
    head: TextPoint,
}
impl TextRange {
    fn ordered(&self) -> (TextPoint, TextPoint) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    /// The rows it touches; a selection ending at the very start of a row leaves that row out.
    fn rows(&self) -> std::ops::RangeInclusive<usize> {
        let (low, high) = self.ordered();
        let last = if high.column == 0 && high.row > low.row { high.row - 1 } else { high.row };
        low.row..=last
    }
    /// The picked characters of `row`, whose text has `length` characters, and whether the
    /// selection runs on past its end (its line break is selected too).
    fn columns(&self, row: usize, length: usize) -> Option<(usize, usize, bool)> {
        let (low, high) = self.ordered();
        if self.is_empty() || row < low.row || row > high.row {
            return None;
        }
        let start = if row == low.row { low.column.min(length) } else { 0 };
        let (end, more) = if row == high.row { (high.column.min(length), false) } else { (length, true) };
        (start < end || more).then_some((start, end, more))
    }
}
/// Selected `+`/`-` lines, as indices into `FileDiff::lines`, and the text picked with the mouse.
/// Every line the picked text touches is selected whole.
#[derive(Default)]
pub struct LineSelection {
    lines: std::collections::BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
    text: Option<TextRange>,
    /// A primary-button drag is extending `text`.
    dragging: bool,
    /// The last primary press landed in this diff, so Ctrl+C copies its selection.
    armed: bool,
    /// The keys moved the cursor last, so its outline shows; mouse work hides it.
    keyboard: bool,
    /// The diff `text` belongs to: its [`FileDiff::identity`] and a hash of its lines.
    source: (u64, u64),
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
    /// Whether any of `block` (sorted body line indices, `offset` before `FileDiff::lines`) is
    /// selected; it walks the shorter of the two, as a created file is one block of every line.
    fn holds(&self, block: &[usize], offset: usize) -> bool {
        if self.lines.len() < block.len() {
            self.lines.iter().any(|line| line.checked_sub(offset).is_some_and(|i| block.binary_search(&i).is_ok()))
        } else {
            block.iter().any(|line| self.lines.contains(&(line + offset)))
        }
    }
    /// Drops picked text when the diff's content changes under it.
    fn track(&mut self, diff: u64, lines: &[Line]) {
        use std::hash::{Hash, Hasher};
        if diff == self.source.0 {
            return;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for line in lines {
            (std::mem::discriminant(&line.kind), line.old, line.new, &line.text).hash(&mut hasher);
        }
        let hash = hasher.finish();
        if hash != self.source.1 {
            self.text = None;
            self.dragging = false;
        }
        self.source = (diff, hash);
    }
    /// The changed lines from `from` to `to` in patch order.
    fn range(changed: &[usize], from: usize, to: usize) -> impl Iterator<Item = usize> + '_ {
        let (low, high) = (from.min(to), from.max(to));
        changed.iter().copied().filter(move |line| (low..=high).contains(line))
    }
    /// Selects exactly `lines` (indices into `FileDiff::lines`), as a hunk button does.
    fn select(&mut self, lines: impl IntoIterator<Item = usize>) {
        self.lines = lines.into_iter().collect();
        self.text = None;
        self.anchor = self.lines.first().copied();
        self.cursor = self.anchor;
        self.keyboard = false;
    }
    /// Up/Down move the cursor over changed lines; with `extend` the selection
    /// runs from the anchor to the new cursor.
    fn step(&mut self, changed: &[usize], down: bool, extend: bool) {
        self.text = None;
        self.keyboard = true;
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
        self.text = None;
        self.keyboard = true;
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
    /// The commands in display order with their string keys: for selected lines, or with
    /// `block` for a hovered block of changes (whose keys also have a spoken `…Name`).
    fn commands(self, block: bool) -> impl Iterator<Item = (LineCommand, &'static str)> {
        let (stage, unstage, discard) =
            if block { ("HunkStage", "HunkUnstage", "HunkDiscard") } else { ("LineStage", "LineUnstage", "LineDiscard") };
        let primary = if self.staged { (LineCommand::Unstage, unstage) } else { (LineCommand::Stage, stage) };
        std::iter::once(primary).chain(self.discard.then_some((LineCommand::Discard, discard)))
    }
}
/// A run of adjacent changed lines: what a hovered block's Stage or Discard applies to.
#[derive(Debug, PartialEq, Eq)]
struct Block {
    /// Display rows, in the unified or paired layout.
    rows: std::ops::Range<usize>,
    /// Body line indices in patch order.
    lines: Vec<usize>,
}
/// The blocks of changes; with `whole` (a created or deleted file) all changes are one block.
fn blocks(lines: &[Line], pairs: Option<&[Pair]>, whole: bool) -> Vec<Block> {
    let count = pairs.map_or(lines.len(), <[Pair]>::len);
    let mut blocks: Vec<Block> = vec![];
    for row in 0..count {
        let changed: Vec<usize> = match pairs {
            None => vec![row],
            Some(pairs) if pairs[row].shared => vec![],
            Some(pairs) => [pairs[row].old, pairs[row].new].into_iter().flatten().collect(),
        }
        .into_iter()
        .filter(|i| changed_kind(lines[*i].kind))
        .collect();
        if changed.is_empty() {
            continue;
        }
        match blocks.last_mut() {
            Some(block) if whole || block.rows.end == row => {
                block.rows.end = row + 1;
                block.lines.extend(changed);
            }
            _ => blocks.push(Block { rows: row..row + 1, lines: changed }),
        }
    }
    for block in &mut blocks {
        block.lines.sort_unstable();
    }
    blocks
}
/// The body line shown in display `row` on `side` (`Some(true)` is the new side).
fn line_at(pairs: Option<&[Pair]>, row: usize, side: Option<bool>) -> Option<usize> {
    match pairs {
        None => Some(row),
        Some(pairs) if pairs[row].shared || side != Some(true) => pairs[row].old,
        Some(pairs) => pairs[row].new,
    }
}
/// Where the rows sit in this frame, for mapping the pointer to diff text.
struct Grid<'a> {
    lines: &'a [Line],
    pairs: Option<&'a [Pair]>,
    digits: usize,
    font: f32,
    rows: usize,
    /// The first painted row and its top edge; rows are `stride` apart.
    first: usize,
    top: f32,
    stride: f32,
    left: f32,
    half: f32,
    gap: f32,
    /// The monospace character width.
    advance: f32,
}
impl Grid<'_> {
    fn row_at(&self, y: f32) -> usize {
        let row = self.first as f32 + ((y - self.top) / self.stride).floor();
        row.clamp(0., self.rows.saturating_sub(1) as f32) as usize
    }
    fn row_top(&self, row: usize) -> f32 {
        self.top + (row as f32 - self.first as f32) * self.stride
    }
    /// The column under `x`: `None` in the unified layout.
    fn side_at(&self, x: f32) -> Option<bool> {
        self.pairs.map(|_| x >= self.left + self.half + self.gap / 2.)
    }
    /// The changed line whose gutter (its numbers and marker) is under `pos`: clicking there
    /// selects that whole line for line staging.
    fn gutter(&self, pos: egui::Pos2) -> Option<usize> {
        if pos.y < self.row_top(self.first) || pos.y >= self.row_top(self.rows) {
            return None;
        }
        let row = self.row_at(pos.y);
        let side = self.side_at(pos.x);
        if self.pairs.is_some_and(|pairs| pairs[row].shared) {
            return None;
        }
        let i = line_at(self.pairs, row, side).filter(|i| changed_kind(self.lines[*i].kind))?;
        let cell = if side == Some(true) { self.left + self.half + self.gap } else { self.left };
        // `line_label` puts "old new ± " (unified) or "number ± " (one side) before the text.
        let chars = if side.is_some() { self.digits + 3 } else { 2 * self.digits + 4 };
        (pos.x >= cell && pos.x < cell + TEXT_INSET + chars as f32 * self.advance).then_some(i)
    }
    /// The character of `row`'s text on `side` nearest to `x`.
    fn point(&self, ui: &egui::Ui, row: usize, side: Option<bool>, x: f32) -> TextPoint {
        let column = line_at(self.pairs, row, side).map_or(0, |i| {
            let line = &self.lines[i];
            let cell = if self.pairs.is_some_and(|pairs| pairs[row].shared) { None } else { side };
            let label = line_label(line, cell, self.digits);
            let prefix = label.len() - line.text.len();
            let galley = ui.painter().layout_no_wrap(label, egui::FontId::monospace(self.font), Color32::PLACEHOLDER);
            let left = if cell == Some(true) { self.left + self.half + self.gap } else { self.left } + TEXT_INSET;
            galley.cursor_from_pos(egui::vec2(x - left, 0.)).index.0.saturating_sub(prefix).min(line.text.chars().count())
        });
        TextPoint { row, column }
    }
}
const TEXT_INSET: f32 = 4.;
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
/// What drawing a diff needs from all of its lines, worked out once per diff and layout instead
/// of on every frame: a long diff has up to 20,000 lines and the pointer repaints it constantly.
struct Prepared {
    key: PreparedKey,
    /// Side by side, the old and new line of each display row.
    pairs: Option<Vec<Pair>>,
    /// Side by side, the display row of each body line (each line sits in exactly one row).
    rows_of_lines: Option<Vec<usize>>,
    /// Display rows that start a hunk.
    hunks: Vec<usize>,
    /// Digits of the widest line number, at least 2.
    digits: usize,
    /// The longest line's text, in bytes.
    longest: usize,
    /// Whether any line is added or removed.
    changes: bool,
    /// What line staging needs, made the first time a Local Changes diff asks.
    staging: std::sync::OnceLock<Staging>,
}
/// The diff and layout a [`Prepared`] was made for.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreparedKey {
    diff: u64,
    /// Body lines (from the first hunk) and the header lines before them.
    lines: usize,
    offset: usize,
    paired: bool,
    /// A created or deleted file, whose changes are one block.
    whole: bool,
}
struct Staging {
    /// The changed lines as indices into `FileDiff::lines`, in patch order.
    changed: Vec<usize>,
    blocks: Vec<Block>,
}
impl Prepared {
    fn new(key: PreparedKey, lines: &[Line]) -> Self {
        let pairs = key.paired.then(|| align(lines));
        let rows_of_lines = pairs.as_ref().map(|pairs| {
            let mut rows = vec![0; lines.len()];
            for (row, pair) in pairs.iter().enumerate() {
                for line in [pair.old, pair.new].into_iter().flatten() {
                    rows[line] = row;
                }
            }
            rows
        });
        Self {
            key,
            hunks: hunk_rows(lines, pairs.as_deref()),
            digits: lines.iter().filter_map(|line| line.old.max(line.new)).max().unwrap_or(0).to_string().len().max(2),
            longest: lines.iter().map(|line| line.text.len()).max().unwrap_or(0),
            changes: lines.iter().any(|line| changed_kind(line.kind)),
            pairs,
            rows_of_lines,
            staging: std::sync::OnceLock::new(),
        }
    }
    /// The display row of body line `line`.
    fn row_of(&self, line: usize) -> Option<usize> {
        match &self.rows_of_lines {
            Some(rows) => rows.get(line).copied(),
            None => Some(line),
        }
    }
    /// The changed lines and blocks; `lines` are the body lines this was made for.
    fn staging(&self, lines: &[Line]) -> &Staging {
        self.staging.get_or_init(|| Staging {
            changed: (0..lines.len()).filter(|i| changed_kind(lines[*i].kind)).map(|i| i + self.key.offset).collect(),
            blocks: blocks(lines, self.pairs.as_deref(), self.key.whole),
        })
    }
}
impl View {
    /// The rows of `diff` in the current layout, worked out again only for another diff or layout.
    fn prepared(&mut self, diff: &FileDiff) -> std::sync::Arc<Prepared> {
        let lines = body_lines(&diff.lines);
        let key = PreparedKey {
            diff: diff.identity(),
            lines: lines.len(),
            offset: diff.lines.len() - lines.len(),
            paired: diff.kind == Kind::Text && self.side_by_side,
            whole: diff.old.absent || diff.new.absent,
        };
        match &self.prepared {
            Some(prepared) if prepared.key == key => prepared.clone(),
            _ => self.prepared.insert(std::sync::Arc::new(Prepared::new(key, lines))).clone(),
        }
    }
    /// A diff under a bar with its summary and change navigation (callers that show the file name themselves).
    pub fn show(&mut self, ui: &mut egui::Ui, diff: &FileDiff) {
        if diff.kind == Kind::Text {
            self.bar(ui, Some(diff), None, None);
        }
        self.body(ui, diff, None);
    }
    /// A diff under a fixed-height bar naming the file. The bar stays while the diff loads or fails,
    /// so a status message never moves the content below it. With `actions`, a hovered block of
    /// changes offers its commands in its top-right corner, picked text selects the lines it
    /// touches for the same commands, and the chosen command is returned with
    /// [`View::selection`] holding its lines.
    pub fn show_titled(
        &mut self,
        ui: &mut egui::Ui,
        diff: Option<&FileDiff>,
        title: &str,
        status: Option<egui::WidgetText>,
        actions: Option<LineActions>,
    ) -> Option<LineCommand> {
        if diff.is_none() {
            self.prepared = None;
        }
        let actions = actions.filter(|_| diff.is_some_and(|diff| diff.kind == Kind::Text && self.prepared(diff).changes));
        self.bar(ui, diff, Some(title), status);
        diff.and_then(|diff| self.body(ui, diff, actions))
    }
    fn bar(&mut self, ui: &mut egui::Ui, diff: Option<&FileDiff>, title: Option<&str>, status: Option<egui::WidgetText>) {
        let palette = crate::workspace_style::Palette::current(ui);
        let text_diff = diff.filter(|diff| diff.kind == Kind::Text);
        let prepared = text_diff.map(|diff| self.prepared(diff));
        let hunks = prepared.as_ref().map_or(&[][..], |prepared| &prepared.hunks[..]);
        let frame = egui::Frame::new().fill(palette.panel).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_height(BAR_HEIGHT);
                if let Some(title) = title {
                    file_icon(ui, &palette);
                    ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // One hunk needs no navigation; keep the bar simple for it.
                    if hunks.len() > 1 {
                        self.navigation_buttons(ui, hunks);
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
        if lines.is_empty() {
            if diff.kind == Kind::Text {
                ui.label(text("DiffNoTextChanges"));
            }
            return None;
        }
        let prepared = self.prepared(diff);
        let pairs = prepared.pairs.as_deref();
        let font = self.font_size.clamp(9., 24.);
        // Rows touch: consecutive changed lines read as one solid block with no seams.
        let spacing = egui::vec2(ui.spacing().item_spacing.x, 0.);
        // Whole physical pixels, so every row boundary falls on the same pixel edge.
        let height = ((font + 6.) * ui.pixels_per_point()).round() / ui.pixels_per_point();
        let width = ui.available_width().max(250.);
        let digits = prepared.digits;
        let advance = ui.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(font), '0'));
        // Byte lengths: never shorter than the text, so every background reaches past the longest line.
        let longest = prepared.longest;
        let half = if pairs.is_some() {
            ((width - spacing.x) / 2.).max((longest + digits + 6) as f32 * advance + 8.)
        } else {
            0.
        };
        // Full-width rows share one width, so backgrounds stay whole when scrolled sideways.
        let full = if pairs.is_some() {
            width.max(2. * half + spacing.x)
        } else {
            width.max((longest + 2 * digits + 4) as f32 * advance + TEXT_INSET + 8.)
        };
        let rows = pairs.map_or(lines.len(), <[Pair]>::len);
        // Line staging addresses `diff.lines`; the body starts at the first hunk.
        let offset = diff.lines.len() - lines.len();
        self.selection.track(diff.identity(), lines);
        // A created or deleted file is one block: its buttons take the whole file.
        let staging = actions.map(|_| prepared.staging(lines));
        let (changed, blocks): (&[usize], &[Block]) = staging.map_or((&[], &[]), |staging| (&staging.changed, &staging.blocks));
        let focus = ui.scope_id().with("diff-lines");
        let (focused, key) = match actions {
            Some(actions) => self.line_keys(ui, focus, changed, actions, |line| prepared.row_of(line - offset)),
            None => (false, None),
        };
        let mut command = None;
        if let (Some(actions), Some(key)) = (actions, key) {
            if self.selection.lines.is_empty()
                && let Some(block) = self.selection.cursor.and_then(|cursor| blocks.iter().find(|block| block.lines.contains(&(cursor - offset))))
            {
                // Without a selection the keys act on the block holding the line cursor.
                self.selection.select(block.lines.iter().map(|line| line + offset));
            }
            if actions.enabled && !self.selection.lines.is_empty() {
                command = Some(key);
            }
        }
        let mut scroll = egui::ScrollArea::both().id_salt("diff_rows");
        if let Some(row) = self.navigation.scroll_to.take() {
            // show_rows lays rows out at their height plus the vertical item spacing.
            scroll = scroll.vertical_scroll_offset(row as f32 * (height + spacing.y));
        }
        let paired = pairs.is_some();
        // show_rows strides by the item spacing it finds here; it is restored after.
        let row_spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, spacing.y);
        // Looked up once for every row of the frame.
        let palette = crate::workspace_style::Palette::current(ui);
        scroll.show_rows(ui, height, rows, |ui, range| {
            self.navigation.visible = range.clone();
            let clip = ui.clip_rect();
            let grid = Grid {
                lines,
                pairs,
                digits,
                font,
                rows,
                first: range.start,
                top: ui.cursor().top(),
                stride: height + spacing.y,
                left: ui.cursor().left(),
                half,
                gap: spacing.x,
                advance,
            };
            // One surface under all rows takes the presses and drags that pick text.
            let surface = ui.interact(clip, ui.scope_id().with("diff-text"), egui::Sense::CLICK | egui::Sense::DRAG);
            self.pointer(ui, &surface, &grid, offset, actions.map(|_| focus));
            let picks = self.selection.text.filter(|text| text.paired == paired);
            let hovered = (actions.is_some() && !self.selection.dragging)
                .then(|| ui.ctx().pointer_hover_pos())
                .flatten()
                .filter(|pos| ui.rect_contains_pointer(clip) && pos.y < grid.row_top(rows))
                .and_then(|pos| {
                    let row = grid.row_at(pos.y);
                    blocks.iter().position(|block| block.rows.contains(&row))
                });
            for index in range {
                // A fixed row box: a horizontal layout given the whole remaining height would
                // centre each row in it and open large gaps between rows.
                let size = egui::vec2(ui.available_width(), height);
                ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let line_row = |ui: &mut egui::Ui, i: usize, side: Option<bool>, width: f32| {
                        let line = &lines[i];
                        let mark = actions.filter(|_| changed_kind(line.kind)).map(|_| Mark {
                            selected: self.selection.contains(i + offset),
                            cursor: focused && self.selection.keyboard && self.selection.cursor == Some(i + offset),
                        });
                        let picked = picks
                            .filter(|text| side.is_none() || text.side == side)
                            .and_then(|text| text.columns(index, line.text.chars().count()));
                        row(ui, line, side, font, height, width, digits, mark, picked, &palette);
                    };
                    let Some(pair) = pairs.map(|pairs| &pairs[index]) else {
                        line_row(ui, index, None, full);
                        return;
                    };
                    if pair.shared {
                        line_row(ui, pair.old.unwrap(), None, full);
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
            let Some(actions) = actions else { return };
            let span = |rows: std::ops::Range<usize>| {
                egui::Rect::from_x_y_ranges(clip.x_range(), grid.row_top(rows.start)..=grid.row_top(rows.end) - spacing.y)
            };
            // The selection's buttons sit at its first row; they wait until a drag ends.
            let mut taken = None;
            if !self.selection.dragging && !self.selection.lines.is_empty() {
                // The rows showing a selected line on either side.
                let selected = self.selection.lines.iter().filter_map(|line| {
                    line.checked_sub(offset).filter(|i| *i < lines.len()).and_then(|i| prepared.row_of(i))
                });
                let (first, last) = selected.fold((usize::MAX, 0), |(first, last), row| (first.min(row), last.max(row)));
                if first <= last {
                    let place = span(first..last + 1);
                    taken = Some(first);
                    let count = self.selection.lines.len();
                    command = command.or(block_buttons(ui, place, clip, height, actions, Some(count)));
                }
            }
            if let Some(block) = hovered.map(|index| &blocks[index]) {
                // No outline: the block's own solid background shows what its buttons take.
                let place = span(block.rows.clone());
                // A block holding selected lines offers the selection's buttons instead.
                let holds_selection = self.selection.holds(&block.lines, offset);
                if !holds_selection
                    && taken != Some(block.rows.start)
                    && let Some(chosen) = block_buttons(ui, place, clip, height, actions, None)
                {
                    // The block becomes the selection, so the review and the result show it.
                    self.selection.select(block.lines.iter().map(|line| line + offset));
                    command = Some(chosen);
                }
            }
            if !self.selection.lines.is_empty() {
                let count = self.selection.lines.len();
                crate::context_menu::show_icons(&surface, |ui| {
                    use crate::workspace_style::MenuIcon;
                    for (choice, key) in actions.commands(false) {
                        let label = command_label(key, Some(count));
                        // Discard is the destructive one and always comes last.
                        let item = if matches!(choice, LineCommand::Discard) {
                            crate::context_menu::separator(ui);
                            crate::context_menu::icon_danger_item(ui, MenuIcon::item(key), label, None, actions.enabled)
                        } else {
                            crate::context_menu::icon_item(ui, MenuIcon::item(key), label, None, actions.enabled)
                        };
                        if item.clicked() {
                            command = Some(choice);
                        }
                    }
                });
            }
        });
        ui.spacing_mut().item_spacing.y = row_spacing;
        let copy = ui.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::Copy)));
        if copy
            && self.selection.armed
            && ui.memory(|memory| memory.focused().is_none_or(|id| id == focus))
            && let Some(copied) = self.copied(lines, pairs, offset)
        {
            ui.ctx().copy_text(copied);
        }
        command
    }
    /// The picked text, or the selected lines whole when they were chosen by keyboard.
    fn copied(&self, lines: &[Line], pairs: Option<&[Pair]>, offset: usize) -> Option<String> {
        let paired = pairs.is_some();
        if let Some(text) = self.selection.text.filter(|text| text.paired == paired && !text.is_empty()) {
            let (low, high) = text.ordered();
            let last = high.row.min(pairs.map_or(lines.len(), <[Pair]>::len).saturating_sub(1));
            let parts = (low.row..=last)
                .filter_map(|row| {
                    let i = line_at(pairs, row, text.side)?;
                    if matches!(lines[i].kind, LineKind::Hunk | LineKind::Metadata) {
                        return None;
                    }
                    let line = &lines[i].text;
                    let (start, end, _) = text.columns(row, line.chars().count()).unwrap_or((0, 0, false));
                    Some(line.chars().skip(start).take(end - start).collect::<String>())
                })
                .collect::<Vec<_>>();
            return Some(parts.join("\n"));
        }
        let picked = self.selection.lines.iter().filter_map(|line| lines.get(line.checked_sub(offset)?)).map(|line| line.text.as_str()).collect::<Vec<_>>();
        (!picked.is_empty()).then(|| picked.join("\n"))
    }
    /// Pointer input on the diff text: a press starts picking text (Shift extends it), a drag
    /// extends it, scrolling at the edges, and a right click on an unselected changed line
    /// selects that line for the context menu. With `focus`, picked text selects every changed
    /// line it touches, and a press focuses the line cursor's holder.
    fn pointer(&mut self, ui: &egui::Ui, surface: &egui::Response, grid: &Grid, offset: usize, focus: Option<egui::Id>) {
        let (pressed, down, modifiers) =
            ui.input(|input| (input.pointer.primary_pressed(), input.pointer.primary_down(), input.modifiers));
        let selection = &mut self.selection;
        let mut moved = false;
        if pressed {
            selection.armed = surface.hovered();
        }
        // A changed line's gutter (its numbers and marker) picks that whole line: a click selects
        // just it, Ctrl adds or removes it, Shift extends from the anchor over changed lines.
        let gutter = focus
            .filter(|_| surface.hovered() && !selection.dragging)
            .and(ui.ctx().pointer_interact_pos())
            .and_then(|pos| grid.gutter(pos))
            .map(|i| i + offset);
        if gutter.is_some() && !down {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let Some(line) = gutter.filter(|_| pressed) {
            selection.text = None;
            selection.keyboard = false;
            match selection.anchor {
                _ if modifiers.command => {
                    if !selection.lines.remove(&line) {
                        selection.lines.insert(line);
                    }
                    selection.anchor = Some(line);
                }
                Some(anchor) if modifiers.shift => {
                    let changed = |l: &usize| l.checked_sub(offset).and_then(|i| grid.lines.get(i)).is_some_and(|l| changed_kind(l.kind));
                    selection.lines = (anchor.min(line)..=anchor.max(line)).filter(changed).collect();
                }
                _ => selection.select([line]),
            }
            selection.cursor = Some(line);
            if let Some(focus) = focus {
                ui.memory_mut(|memory| memory.request_focus(focus));
            }
        } else if pressed
            && surface.hovered()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            let paired = grid.pairs.is_some();
            let row = grid.row_at(pos.y);
            match &mut selection.text {
                Some(text) if modifiers.shift && text.paired == paired => text.head = grid.point(ui, row, text.side, pos.x),
                text => {
                    let side = grid.side_at(pos.x);
                    let point = grid.point(ui, row, side, pos.x);
                    *text = Some(TextRange { paired, side, anchor: point, head: point });
                }
            }
            selection.dragging = true;
            moved = true;
            if let Some(focus) = focus {
                ui.memory_mut(|memory| memory.request_focus(focus));
            }
        } else if selection.dragging {
            if !down {
                selection.dragging = false;
                if selection.text.is_some_and(|text| text.is_empty()) {
                    selection.text = None;
                }
            } else if let (Some(pos), Some(text)) = (ui.ctx().pointer_latest_pos(), &mut selection.text) {
                let head = grid.point(ui, grid.row_at(pos.y), text.side, pos.x);
                moved = head != text.head;
                text.head = head;
                // Dragging past the top or bottom edge scrolls toward the pointer.
                let clip = ui.clip_rect();
                let past = if pos.y < clip.top() { clip.top() - pos.y } else { (clip.bottom() - pos.y).min(0.) };
                if past != 0. {
                    ui.scroll_with_delta(egui::vec2(0., past.clamp(-grid.stride * 2., grid.stride * 2.)));
                    ui.ctx().request_repaint();
                }
            }
        }
        let Some(focus) = focus else { return };
        // A click on the unfocusable surface would drop focus on release, so it is asked again.
        if surface.clicked() || surface.drag_stopped() {
            ui.memory_mut(|memory| memory.request_focus(focus));
        }
        if moved && let Some(text) = selection.text {
            selection.lines = if text.is_empty() {
                Default::default()
            } else {
                text.rows()
                    .filter_map(|row| line_at(grid.pairs, row, text.side))
                    .filter(|i| changed_kind(grid.lines[*i].kind))
                    .map(|i| i + offset)
                    .collect()
            };
            selection.anchor = selection.lines.first().copied();
            selection.cursor = selection.anchor;
            selection.keyboard = false;
        }
        if surface.secondary_clicked()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            let row = grid.row_at(pos.y);
            let line = line_at(grid.pairs, row, grid.side_at(pos.x)).filter(|i| changed_kind(grid.lines[*i].kind));
            if let Some(line) = line.map(|i| i + offset).filter(|line| !selection.contains(*line)) {
                selection.select([line]);
            }
            ui.memory_mut(|memory| memory.request_focus(focus));
        }
    }
    /// The focusable holder of the line cursor. While it has focus, Up/Down move the cursor over
    /// changed lines, Shift extends the selection, Space toggles, Enter stages or unstages and
    /// Delete discards. Returns whether it has focus and the command a key chose.
    fn line_keys(
        &mut self,
        ui: &mut egui::Ui,
        focus: egui::Id,
        changed: &[usize],
        actions: LineActions,
        row_of: impl Fn(usize) -> Option<usize>,
    ) -> (bool, Option<LineCommand>) {
        self.lines_focus = Some(focus);
        let response = ui.interact(ui.available_rect_before_wrap(), focus, egui::Sense::focusable_noninteractive());
        let count = self.selection.lines.len();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::List, true, strings::format("DiffLinesAccessible", &[&count.to_string()]))
        });
        // The full mouse and keyboard rules, for screen readers.
        ui.ctx().accesskit_node_builder(focus, |node| node.set_description(text("LineActionKeys")));
        if !response.has_focus() {
            return (false, None);
        }
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(focus, egui::EventFilter { vertical_arrows: true, ..Default::default() })
        });
        let (extend_down, down, extend_up, up, space, enter, delete) = ui.input_mut(|input| {
            use egui::{Key, Modifiers};
            // Plain keys also match with Shift held, so the Shift forms go first.
            (
                input.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::Space),
                input.consume_key(Modifiers::NONE, Key::Enter),
                actions.discard && input.consume_key(Modifiers::NONE, Key::Delete),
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
        let command = if delete {
            Some(LineCommand::Discard)
        } else {
            enter.then_some(if actions.staged { LineCommand::Unstage } else { LineCommand::Stage })
        };
        (true, command)
    }
}
/// What a command's button or menu item says: for `selected` lines "Stage line" or "Stage
/// lines" by their count, for a hovered block (`None`) just "Stage".
fn command_label(key: &str, selected: Option<usize>) -> String {
    if selected == Some(1) { text(&format!("{key}One")) } else { text(key) }
}
/// The Stage / Unstage / Discard buttons in the top-right corner of `place`: a hovered block,
/// or with `selected` the count of selected lines, slightly inset and kept inside the visible
/// part of the diff.
fn block_buttons(
    ui: &mut egui::Ui,
    place: egui::Rect,
    clip: egui::Rect,
    height: f32,
    actions: LineActions,
    selected: Option<usize>,
) -> Option<LineCommand> {
    let block = selected.is_none();
    let top = place.top().max(clip.top()) + 3.;
    if top + height > clip.bottom() || top >= place.bottom() {
        return None;
    }
    let palette = crate::workspace_style::Palette::current(ui);
    let area = egui::Rect::from_min_max(egui::pos2(clip.left(), top), egui::pos2(clip.right() - 14., top + height));
    let mut buttons = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("diff-block-buttons", block))
            .max_rect(area)
            .layout(egui::Layout::right_to_left(egui::Align::Min)),
    );
    buttons.spacing_mut().item_spacing.x = 4.;
    let mut chosen = None;
    let commands = actions.commands(block).collect::<Vec<_>>();
    // Right to left: the last is laid out first so the primary command reads first.
    for (command, key) in commands.into_iter().rev() {
        let label = RichText::new(command_label(key, selected)).size(crate::workspace_style::type_scale::SMALL);
        let label = if command == LineCommand::Discard && !palette.high_contrast { label.color(palette.diff_removed_text) } else { label };
        // Sensing drags too keeps a press on the button from starting a text pick underneath.
        let button = egui::Button::new(label)
            .fill(palette.raised)
            .sense(egui::Sense::click_and_drag());
        let response = buttons.add_enabled(actions.enabled, button);
        if block {
            // "Stage" alone would sound like the file's own button; the name says it is the block.
            let name = text(&format!("{key}Name"));
            buttons.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
        }
        if response.clicked() {
            chosen = Some(command);
        }
    }
    chosen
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
                        .corner_radius(crate::workspace_style::radius::SMALL)
                        .inner_margin(egui::Margin::symmetric(5, 2))
                        .show(ui, |ui| ui.label(badge));
                }
            },
        );
        let width = ui.available_width().clamp(44., 152.);
        let (tile, _) = ui.allocate_exact_size(egui::vec2(width, 105.), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(tile, f32::from(crate::workspace_style::radius::MEDIUM), palette.raised);
        painter.rect_stroke(
            tile,
            f32::from(crate::workspace_style::radius::MEDIUM),
            egui::Stroke::new(1., palette.border),
            egui::StrokeKind::Inside,
        );
        if summary.absent {
            painter.text(
                tile.center(),
                egui::Align2::CENTER_CENTER,
                text("BinaryAbsent"),
                egui::FontId::proportional(crate::workspace_style::type_scale::BODY),
                palette.muted,
            );
        } else {
            crate::workspace_style::paint_icon(
                ui,
                tile.center() - egui::vec2(0., 12.),
                crate::workspace_style::icon::FILE,
                36.,
                palette.text,
            );
            painter.with_clip_rect(tile.intersect(ui.clip_rect())).text(
                tile.center() + egui::vec2(0., 20.),
                egui::Align2::CENTER_CENTER,
                extension
                    .map(str::to_owned)
                    .unwrap_or_else(|| text("BinaryNoExtension")),
                egui::FontId::proportional(crate::workspace_style::type_scale::BODY),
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
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12., 16.), egui::Sense::hover());
    crate::workspace_style::paint_icon(ui, rect.center(), crate::workspace_style::icon::FILE, 16., palette.muted);
}

/// One painted line, `height` tall: its background fills the whole row box, so consecutive
/// changed lines join into one solid block. `picked` is the range of its text's characters
/// picked with the mouse and whether the pick runs past its end.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    line: &Line,
    side: Option<bool>,
    font: f32,
    height: f32,
    width: f32,
    digits: usize,
    mark: Option<Mark>,
    picked: Option<(usize, usize, bool)>,
    palette: &crate::workspace_style::Palette,
) -> egui::Response {
    let (mut color, mut fill) = line_colors(palette, line.kind);
    let label = line_label(line, side, digits);
    let selected = mark.is_some_and(|mark| mark.selected);
    if selected && palette.high_contrast {
        // The +/- marker stays, so the change kind never depends on color alone.
        (color, fill) = (palette.selection_text, palette.active_selection);
    } else if selected {
        // A deeper shade of the line's own color and an accent bar: the change kind stays readable.
        fill = fill.lerp_to_gamma(color, 0.2);
    }
    let prefix = label.len() - line.text.len();
    let galley = ui.painter().layout_no_wrap(label, egui::FontId::monospace(font), color);
    let width = if side.is_none() { width.max(galley.size().x + 8.) } else { width };
    // The diff's surface takes presses and drags; the line cursor's holder takes keyboard focus.
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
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
    if selected && !palette.high_contrast {
        painter.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(3., rect.height())), 0., palette.accent);
    }
    let origin = egui::pos2(rect.left() + TEXT_INSET, rect.center().y - galley.size().y / 2.);
    if let Some((start, end, more)) = picked {
        let x = |column: usize| origin.x + galley.pos_from_cursor(egui::text::CCursor::new(prefix + column)).min.x;
        // A pick running on to the next line also covers this line's break.
        let right = x(end) + if more { font * 0.5 } else { 0. };
        // Translucent, so the line's own text color stays readable over it.
        let pick = ui.visuals().selection.bg_fill.gamma_multiply(if ui.visuals().dark_mode { 0.75 } else { 0.35 });
        painter.rect_filled(egui::Rect::from_x_y_ranges(x(start)..=right, rect.y_range()), 0., pick);
    }
    painter.galley(origin, galley, color);
    if let Some(mark) = mark.filter(|mark| mark.cursor) {
        let stroke = if mark.selected { palette.selection_text } else { palette.focus };
        painter.rect_stroke(rect.shrink(0.5), 0., egui::Stroke::new(1., stroke), egui::StrokeKind::Inside);
    }
    response
}

/// The text and fill colors of a line of `kind`.
fn line_colors(p: &crate::workspace_style::Palette, kind: LineKind) -> (Color32, Color32) {
    match kind {
        LineKind::Added => (p.diff_added_text, p.diff_added_background),
        LineKind::Removed => (p.diff_removed_text, p.diff_removed_background),
        LineKind::Hunk => (p.muted, p.raised),
        _ => (p.text, Color32::TRANSPARENT),
    }
}

/// A line as its row shows it: "old new ± text" (unified) or "number ± text" (one side), the
/// numbers padded to `digits`. Every drawn row builds one each frame, in one allocation; the
/// part before the text is ASCII, so its length in bytes is its length in characters.
fn line_label(line: &Line, side: Option<bool>, digits: usize) -> String {
    use std::fmt::Write as _;
    let marker = match line.kind {
        LineKind::Added => '+',
        LineKind::Removed => '-',
        _ => ' ',
    };
    let mut label = String::with_capacity(2 * digits + 6 + line.text.len());
    let mut number = |number: Option<u32>| {
        let _ = match number {
            Some(number) => write!(label, "{number:<digits$} "),
            None => write!(label, "{:digits$} ", ""),
        };
    };
    match side {
        None => {
            number(line.old);
            number(line.new);
        }
        Some(new_side) => number(if new_side { line.new } else { line.old }),
    }
    label.push(marker);
    label.push(' ');
    label.push_str(&line.text);
    label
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
                    // Rows touch, as in a real diff.
                    ui.spacing_mut().item_spacing = egui::vec2(4., 0.);
                    let cell = |ui: &mut egui::Ui, line: &Line, side, width| {
                        let (color, fill) = line_colors(&p, line.kind);
                        let label = line_label(line, side, 1);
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
    fn line_labels_pad_their_numbers_and_keep_an_ascii_prefix() {
        let lines = shovel_core::diff::parse_lines("@@ -9,2 +9,3 @@\n context\n-old\n+néw\n").unwrap();
        let labels: Vec<_> = lines.iter().map(|line| line_label(line, None, 3)).collect();
        assert_eq!(labels[1..4], ["9   9     context", "10      - old", "    10  + néw"]);
        assert_eq!(line_label(&lines[3], Some(true), 2), "10 + néw");
        assert_eq!(line_label(&lines[3], Some(false), 2), "   + néw");
        let label = line_label(&lines[3], None, 3);
        assert_eq!(label.len() - lines[3].text.len(), label.chars().count() - lines[3].text.chars().count());
    }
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

#[cfg(test)]
#[path = "diff_view_frame_tests.rs"]
mod frame_tests;
