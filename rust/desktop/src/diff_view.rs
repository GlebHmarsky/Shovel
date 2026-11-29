//! Shared virtualized unified and paired diff presentation.
use crate::strings::{self, text};
use eframe::egui::{self, Color32, RichText};
use shovel_core::diff::{FileDiff, Kind, Line, LineKind, Summary};

pub struct View {
    pub side_by_side: bool,
    pub font_size: f32,
    navigation: Navigation,
}
impl Default for View {
    fn default() -> Self {
        Self {
            side_by_side: false,
            font_size: 12.,
            navigation: Navigation::default(),
        }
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
            self.bar(ui, Some(diff), None, None);
        }
        self.body(ui, diff);
    }
    /// A diff under a fixed-height bar naming the file. The bar stays while the diff loads or fails,
    /// so a status message never moves the content below it.
    pub fn show_titled(
        &mut self,
        ui: &mut egui::Ui,
        diff: Option<&FileDiff>,
        title: &str,
        status: Option<egui::WidgetText>,
    ) {
        self.bar(ui, diff, Some(title), status);
        if let Some(diff) = diff {
            self.body(ui, diff);
        }
    }
    fn bar(&mut self, ui: &mut egui::Ui, diff: Option<&FileDiff>, title: Option<&str>, status: Option<egui::WidgetText>) {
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
    fn body(&mut self, ui: &mut egui::Ui, diff: &FileDiff) {
        if diff.kind == Kind::Binary {
            if diff.old.absent && !diff.new.absent {
                card(ui, false, &diff.new, diff.new_extension.as_deref());
                return;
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
            return;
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
            return;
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
        let mut scroll = egui::ScrollArea::both().id_salt("diff_rows");
        if let Some(row) = self.navigation.scroll_to.take() {
            // show_rows lays rows out at their height plus the vertical item spacing.
            scroll = scroll.vertical_scroll_offset(row as f32 * (height + spacing.y));
        }
        scroll.show_rows(ui, height, rows, |ui, range| {
            self.navigation.visible = range.clone();
            for index in range {
                // A fixed row box: a horizontal layout given the whole remaining height would
                // centre each row in it and open large gaps between rows.
                let size = egui::vec2(ui.available_width(), height);
                ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let Some(pair) = pairs.as_ref().map(|pairs| &pairs[index]) else {
                        row(ui, &lines[index], None, font, width, digits);
                        return;
                    };
                    if pair.shared {
                        row(ui, &lines[pair.old.unwrap()], None, font, width, digits);
                    } else {
                        for (side, line) in [(false, pair.old), (true, pair.new)] {
                            if let Some(i) = line {
                                row(ui, &lines[i], Some(side), font, half, digits);
                            } else {
                                ui.allocate_space(egui::vec2(half, height));
                            }
                        }
                    }
                });
            }
        });
    }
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

fn row(ui: &mut egui::Ui, line: &Line, side: Option<bool>, font: f32, width: f32, digits: usize) {
    let (label, color, fill) = line_style(ui, line, side, digits);
    let galley = ui.painter().layout_no_wrap(label, egui::FontId::monospace(font), color);
    let width = if side.is_none() { width.max(galley.size().x + 8.) } else { width };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, font + 6.), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, galley.text()));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0., fill);
    let origin = egui::pos2(rect.left() + 4., rect.center().y - galley.size().y / 2.);
    painter.galley(origin, galley, color);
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
