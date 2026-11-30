//! Line selection in a Local Changes diff: pointer, keyboard, highlighting and commands.
use super::*;

const PATCH: &str = "diff --git a/f.txt b/f.txt\nindex 1111111..2222222 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,4 +1,5 @@\n one\n-two\n+TWO\n+extra\n three\n four\n";
const TWO_OLD: &str = "Line 2 removed: two";
const TWO_NEW: &str = "Line 2 added: TWO";
const EXTRA: &str = "Line 3 added: extra";

struct Probe {
    ctx: egui::Context,
    view: View,
    diff: FileDiff,
    actions: LineActions,
    modifiers: egui::Modifiers,
    command: Option<LineCommand>,
}
struct Node {
    label: String,
    role: egui::Role,
    selected: Option<bool>,
    disabled: bool,
    center: egui::Pos2,
}
impl Probe {
    fn new(actions: LineActions) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Self { ctx, view: View::default(), diff: FileDiff::text(PATCH.into()).unwrap(), actions, modifiers: egui::Modifiers::NONE, command: None }
    }
    fn frame(&mut self, mut events: Vec<egui::Event>) -> egui::FullOutput {
        events.insert(0, egui::Event::ModifiersChanged(self.modifiers));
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
    fn nodes(&mut self) -> Vec<Node> {
        let out = self.frame(vec![]);
        let nodes = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter().filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            Some(Node {
                label: node.label()?.to_owned(),
                role: node.role(),
                selected: node.is_selected(),
                disabled: node.is_disabled(),
                center: egui::pos2((bounds.x0 + bounds.x1) as f32 / 2., (bounds.y0 + bounds.y1) as f32 / 2.),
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
    fn point(&mut self, label: &str) -> egui::Pos2 {
        let nodes = self.nodes();
        let found = nodes.iter().find(|node| node.label == label || node.label == label.replacen(" added:", " added, selected:", 1).replacen(" removed:", " removed, selected:", 1));
        found.unwrap_or_else(|| panic!("missing {label}: {:?}", nodes.iter().map(|n| &n.label).collect::<Vec<_>>())).center
    }
    fn press(&mut self, at: egui::Pos2, button: egui::PointerButton) {
        self.frame(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            let event = egui::Event::PointerButton { pos: at, button, pressed, modifiers: self.modifiers };
            self.frame(vec![event]).drop_without_applying_deltas();
        }
    }
    fn click(&mut self, label: &str, modifiers: egui::Modifiers) {
        self.modifiers = modifiers;
        let at = self.point(label);
        self.press(at, egui::PointerButton::Primary);
        self.modifiers = egui::Modifiers::NONE;
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.modifiers = modifiers;
        for pressed in [true, false] {
            let event = egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
            self.frame(vec![event]).drop_without_applying_deltas();
        }
        self.modifiers = egui::Modifiers::NONE;
    }
    fn button(&mut self, label: &str) -> Vec<Node> {
        self.nodes().into_iter().filter(|node| node.role == egui::Role::Button && node.label == label).collect()
    }
}
fn selected(labels: &[&str]) -> Vec<String> {
    let mut labels = labels.iter().map(|label| label.replacen(" added:", " added, selected:", 1).replacen(" removed:", " removed, selected:", 1)).collect::<Vec<_>>();
    labels.sort();
    labels
}

#[test]
fn changed_lines_select_by_pointer_and_keyboard_and_drive_line_commands() {
    let mut p = Probe::new(LineActions { staged: false, discard: true, enabled: true });
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
    // Context lines are never selectable; the line commands wait for a selection.
    let nodes = p.nodes();
    assert!(nodes.iter().filter(|n| n.label.ends_with(" one") || n.label.ends_with(" three")).all(|n| n.selected.is_none()));
    assert!(p.button(&text("LineStage"))[0].disabled && p.button(&text("LineDiscard"))[0].disabled);

    p.click(TWO_NEW, egui::Modifiers::NONE);
    assert_eq!(p.selected(), selected(&[TWO_NEW]));
    // A selected row is painted with the selection colors.
    let out = p.frame(vec![]);
    let fill = crate::workspace_style::Palette::for_mode(p.ctx.global_style().visuals.dark_mode).active_selection;
    let painted = out.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == fill)).count();
    out.drop_without_applying_deltas();
    assert_eq!(painted, 1, "one highlighted row");

    p.click(TWO_OLD, ctrl);
    assert_eq!(p.selected(), selected(&[TWO_OLD, TWO_NEW]), "Ctrl+click adds");
    p.click(TWO_OLD, ctrl);
    assert_eq!(p.selected(), selected(&[TWO_NEW]), "Ctrl+click toggles off");
    p.click(TWO_NEW, egui::Modifiers::NONE);
    p.click(EXTRA, egui::Modifiers::SHIFT);
    assert_eq!(p.selected(), selected(&[TWO_NEW, EXTRA]), "Shift+click extends from the anchor");

    // The diff holds keyboard focus after a click: Up/Down move, Space toggles, Shift extends.
    p.click(TWO_NEW, egui::Modifiers::NONE);
    p.key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    p.key(egui::Key::Space, egui::Modifiers::NONE);
    assert_eq!(p.selected(), selected(&[TWO_NEW, EXTRA]));
    p.key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    p.key(egui::Key::Space, egui::Modifiers::NONE);
    assert_eq!(p.selected(), selected(&[EXTRA]));
    p.key(egui::Key::ArrowUp, egui::Modifiers::SHIFT);
    assert_eq!(p.selected(), selected(&[TWO_OLD, TWO_NEW]), "Shift+Up runs from the anchor to the cursor");

    // Dragging from one changed line to another selects the range.
    let (from, to) = (p.point(TWO_OLD), p.point(EXTRA));
    p.frame(vec![egui::Event::PointerMoved(from)]).drop_without_applying_deltas();
    let press = |pressed, pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    p.frame(vec![press(true, from)]).drop_without_applying_deltas();
    for step in 1..=4 {
        let at = from + (to - from) * step as f32 / 4.;
        p.frame(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
    }
    p.frame(vec![press(false, to)]).drop_without_applying_deltas();
    assert_eq!(p.selected(), selected(&[TWO_OLD, TWO_NEW, EXTRA]));

    // The bar and the context menu return the chosen command.
    let discard = p.button(&text("LineDiscard"))[0].center;
    p.press(discard, egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Discard));
    let at = p.point(EXTRA);
    p.press(at, egui::PointerButton::Secondary);
    let stage = p.button(&text("LineStage"));
    assert_eq!(stage.len(), 2, "bar and context menu");
    let menu = stage.iter().max_by(|a, b| a.center.y.total_cmp(&b.center.y)).unwrap().center;
    p.press(menu, egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Stage));
    assert_eq!(p.view.selection.lines().len(), 3, "a right-click on a selected line keeps the selection");

    // A staged diff unstages and never discards.
    let mut p = Probe::new(LineActions { staged: true, discard: false, enabled: true });
    assert!(p.button(&text("LineDiscard")).is_empty());
    p.click(EXTRA, egui::Modifiers::NONE);
    let unstage = p.button(&text("LineUnstage"))[0].center;
    p.press(unstage, egui::PointerButton::Primary);
    assert_eq!(p.command.take(), Some(LineCommand::Unstage));
}
