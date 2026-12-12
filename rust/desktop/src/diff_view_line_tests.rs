//! Hunk and line staging in a Local Changes diff: hovered blocks, picked text, keys and commands.
use super::*;

/// Two blocks of changes: `two` / `TWO` / `extra`, then `four` / `FOUR`.
const PATCH: &str = "diff --git a/f.txt b/f.txt\nindex 1111111..2222222 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,5 +1,6 @@\n one\n-two\n+TWO\n+extra\n three\n-four\n+FOUR\n five\n";
const TWO_OLD: &str = "Line 2 removed: two";
const TWO_NEW: &str = "Line 2 added: TWO";
const EXTRA: &str = "Line 3 added: extra";
const FOUR_NEW: &str = "Line 5 added: FOUR";

struct Probe {
    ctx: egui::Context,
    view: View,
    diff: FileDiff,
    actions: LineActions,
    command: Option<LineCommand>,
}
struct Node {
    label: String,
    role: egui::Role,
    selected: Option<bool>,
    rect: egui::Rect,
}
impl Probe {
    fn new(actions: LineActions) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Self { ctx, view: View::default(), diff: FileDiff::text(PATCH.into()).unwrap(), actions, command: None }
    }
    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 500.))),
            events,
            focused: true,
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let command = self.view.show_titled(ui, Some(&self.diff), "f.txt", None, Some(self.actions));
                self.command = self.command.or(command);
            });
        });
        out.textures_delta.clear();
        out
    }
    fn step(&mut self, events: Vec<egui::Event>) {
        self.frame(events).drop_without_applying_deltas();
    }
    fn nodes(&mut self) -> Vec<Node> {
        let out = self.frame(vec![]);
        let nodes = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter().filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            Some(Node {
                label: node.label()?.to_owned(),
                role: node.role(),
                selected: node.is_selected(),
                rect: egui::Rect::from_min_max(egui::pos2(bounds.x0 as f32, bounds.y0 as f32), egui::pos2(bounds.x1 as f32, bounds.y1 as f32)),
            })
        }).collect();
        out.drop_without_applying_deltas();
        nodes
    }
    /// The selected changed lines by their accessible names, which say "selected".
    fn selected(&mut self) -> Vec<String> {
        let mut labels = self.nodes().into_iter().filter(|node| node.selected == Some(true)).map(|node| node.label).collect::<Vec<_>>();
        labels.sort();
        labels
    }
    fn row(&mut self, label: &str) -> egui::Rect {
        let nodes = self.nodes();
        let found = nodes.iter().find(|node| node.label == label || node.label == selected(&[label])[0]);
        found.unwrap_or_else(|| panic!("missing {label}: {:?}", nodes.iter().map(|n| &n.label).collect::<Vec<_>>())).rect
    }
    /// Where character `column` of a unified row's text starts (after its numbers and marker).
    fn character(&mut self, label: &str, column: usize) -> egui::Pos2 {
        let rect = self.row(label);
        let advance = self.ctx.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(12.), '0'));
        let prefix = if self.view.side_by_side { 5 } else { 8 };
        egui::pos2(rect.left() + TEXT_INSET + (prefix + column) as f32 * advance + 1., rect.center().y)
    }
    fn press(&mut self, at: egui::Pos2, button: egui::PointerButton) {
        self.step(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.step(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE }]);
        }
    }
    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        let press = |pressed, pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        self.step(vec![egui::Event::PointerMoved(from)]);
        self.step(vec![press(true, from)]);
        for step in 1..=4 {
            self.step(vec![egui::Event::PointerMoved(from + (to - from) * step as f32 / 4.)]);
        }
        self.step(vec![press(false, to)]);
    }
    fn key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.step(vec![egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
    }
    fn buttons(&mut self, label: &str) -> Vec<Node> {
        self.nodes().into_iter().filter(|node| node.role == egui::Role::Button && node.label == label).collect()
    }
    fn hover(&mut self, label: &str) {
        let at = self.row(label).center();
        self.step(vec![egui::Event::PointerMoved(at)]);
    }
}
fn selected(labels: &[&str]) -> Vec<String> {
    let mut labels = labels.iter().map(|label| label.replacen(" added:", " added, selected:", 1).replacen(" removed:", " removed, selected:", 1)).collect::<Vec<_>>();
    labels.sort();
    labels
}

#[test]
fn a_hovered_block_offers_its_commands_in_both_layouts_and_selects_exactly_its_lines() {
    let mut p = Probe::new(LineActions { staged: false, discard: true, enabled: true });
    // The diff reads clean: no line is selected and no command shows until a block is hovered.
    assert!(p.selected().is_empty());
    assert!(p.buttons(&text("HunkStageName")).is_empty() && p.buttons(&text("LineStage")).is_empty());

    p.hover(EXTRA);
    let stage = p.buttons(&text("HunkStageName"));
    let discard = p.buttons(&text("HunkDiscardName"));
    assert_eq!((stage.len(), discard.len()), (1, 1));
    // Top-right of the block's first row, Stage before Discard.
    let first = p.row(TWO_OLD);
    assert!(stage[0].rect.left() < discard[0].rect.left() && discard[0].rect.right() > first.center().x);
    assert!((first.top()..first.bottom()).contains(&stage[0].rect.top()), "{:?} in {first:?}", stage[0].rect);
    p.press(stage[0].rect.center(), egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Stage));
    assert_eq!(p.selected(), selected(&[TWO_OLD, TWO_NEW, EXTRA]), "the block, not FOUR");

    // Side by side, the other block's Discard takes only its own pair.
    p.view.side_by_side = true;
    p.hover(FOUR_NEW);
    let discard = p.buttons(&text("HunkDiscardName"));
    assert_eq!(discard.len(), 1);
    p.press(discard[0].rect.center(), egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Discard));
    assert_eq!(p.selected(), selected(&["Line 4 removed: four", FOUR_NEW]));

    // A staged diff unstages and never discards.
    let mut p = Probe::new(LineActions { staged: true, discard: false, enabled: true });
    p.hover(TWO_NEW);
    assert!(p.buttons(&text("HunkDiscardName")).is_empty());
    let unstage = p.buttons(&text("HunkUnstageName"))[0].rect.center();
    p.press(unstage, egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Unstage));

    // Another diff of as many lines in the same view gets its own blocks.
    p.diff = FileDiff::text(
        "diff --git a/f.txt b/f.txt\nindex 1111111..3333333 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,7 +1,7 @@\n-one\n+ONE\n two\n three\n four\n five\n six\n seven\n".into(),
    )
    .unwrap();
    p.view.selection.clear();
    p.hover("Line 1 added: ONE");
    let unstage = p.buttons(&text("HunkUnstageName"))[0].rect.center();
    p.press(unstage, egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Unstage));
    assert_eq!(p.selected(), selected(&["Line 1 removed: one", "Line 1 added: ONE"]));
}

#[test]
fn picked_text_selects_every_line_it_touches_copies_and_drives_line_commands() {
    let mut p = Probe::new(LineActions { staged: false, discard: true, enabled: true });
    // From inside "TWO" to inside "extra": both lines whole, the removed "two" not at all.
    let (from, to) = (p.character(TWO_NEW, 1), p.character(EXTRA, 2));
    p.drag(from, to);
    assert_eq!(p.selected(), selected(&[TWO_NEW, EXTRA]));
    let out = p.frame(vec![egui::Event::Copy]);
    let copied = out.platform_output.commands.iter().find_map(|command| match command {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    out.drop_without_applying_deltas();
    assert_eq!(copied.as_deref(), Some("WO\nex"), "Ctrl+C copies the picked characters");

    // The selection's own buttons and the context menu use the selected lines.
    let stage = p.buttons(&text("LineStage"));
    assert_eq!(stage.len(), 1);
    p.press(stage[0].rect.center(), egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Stage));
    assert_eq!(p.selected(), selected(&[TWO_NEW, EXTRA]));
    let at = p.row(EXTRA).center();
    p.press(at, egui::PointerButton::Secondary);
    let discard = p.buttons(&text("LineDiscard"));
    let menu = discard.iter().max_by(|a, b| a.rect.top().total_cmp(&b.rect.top())).unwrap().rect.center();
    p.press(menu, egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Discard));
    assert_eq!(p.view.selection.lines().len(), 2, "a right-click on a selected line keeps the selection");

    // Part of one line picks that line; a plain click clears the pick.
    let (from, to) = (p.character(FOUR_NEW, 1), p.character(FOUR_NEW, 3));
    p.drag(from, to);
    assert_eq!(p.selected(), selected(&[FOUR_NEW]));
    let at = p.character(EXTRA, 1);
    p.press(at, egui::PointerButton::Primary);
    assert!(p.selected().is_empty());

    // The keyboard path: the diff keeps focus after a click; Down, Space and Enter stage.
    p.key(egui::Key::ArrowDown);
    p.key(egui::Key::Space);
    assert_eq!(p.selected(), selected(&[TWO_OLD]));
    p.key(egui::Key::ArrowDown);
    p.key(egui::Key::ArrowDown);
    p.key(egui::Key::Space);
    assert_eq!(p.selected(), selected(&[TWO_OLD, EXTRA]));
    p.key(egui::Key::Enter);
    assert_eq!(p.command.take(), Some(LineCommand::Stage));
    p.key(egui::Key::Delete);
    assert_eq!(p.command.take(), Some(LineCommand::Discard));
}

#[test]
fn changed_lines_paint_one_solid_block_and_a_gutter_click_picks_one_whole_line() {
    let mut p = Probe::new(LineActions { staged: false, discard: true, enabled: true });
    for scale in [1., 1.5] {
        p.ctx.set_pixels_per_point(scale);
        let out = p.frame(vec![]);
        let palette = crate::workspace_style::Palette::current_in(&p.ctx);
        let fills = [palette.diff_added_background, palette.diff_removed_background];
        let mut strips = out.shapes.iter().filter_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(rect) if fills.contains(&rect.fill) => Some(rect.rect),
            _ => None,
        }).collect::<Vec<_>>();
        out.drop_without_applying_deltas();
        strips.sort_by(|a, b| a.top().total_cmp(&b.top()));
        // -two, +TWO, +extra, then (after the unchanged "three") -four, +FOUR.
        assert_eq!(strips.len(), 5, "{strips:?}");
        for pair in strips[..3].windows(2).chain(strips[3..].windows(2)) {
            assert_eq!(pair[0].bottom(), pair[1].top(), "no gap between changed lines at {scale}: {strips:?}");
        }
        assert!(strips.iter().all(|strip| strip.x_range() == strips[0].x_range()), "full width, one edge: {strips:?}");
    }
    p.ctx.set_pixels_per_point(1.);

    // A click on a changed line's numbers selects just that line; its buttons say "line".
    let gutter = |p: &mut Probe, label: &str| {
        let row = p.row(label);
        egui::pos2(row.left() + 3., row.center().y)
    };
    let at = gutter(&mut p, TWO_OLD);
    p.press(at, egui::PointerButton::Primary);
    assert_eq!(p.selected(), selected(&[TWO_OLD]));
    assert!(p.buttons(&text("HunkStageName")).is_empty(), "the hovered block offers the line's buttons instead");
    let stage = p.buttons(&text("LineStageOne"));
    assert_eq!(stage.len(), 1);
    p.press(stage[0].rect.center(), egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Stage));
    assert_eq!(p.selected(), selected(&[TWO_OLD]));

    // Ctrl+click adds a line; the buttons count them again.
    let at = gutter(&mut p, EXTRA);
    let ctrl = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::COMMAND };
    p.step(vec![egui::Event::PointerMoved(at)]);
    p.step(vec![egui::Event::ModifiersChanged(egui::Modifiers::COMMAND), ctrl(true)]);
    p.step(vec![ctrl(false), egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    assert_eq!(p.selected(), selected(&[TWO_OLD, EXTRA]));
    assert_eq!(p.buttons(&text("LineStage")).len(), 1);

    // Side by side, the new column's gutter takes the added line, not the removed one beside it.
    p.view.side_by_side = true;
    let at = gutter(&mut p, FOUR_NEW);
    p.press(at, egui::PointerButton::Primary);
    assert_eq!(p.selected(), selected(&[FOUR_NEW]));
    let (stage, row) = (p.buttons(&text("LineStageOne")), p.row(FOUR_NEW));
    assert!(stage.len() == 1 && (row.top()..row.bottom()).contains(&stage[0].rect.top()), "its buttons sit on its row: {:?}", stage.first().map(|node| node.rect));
}