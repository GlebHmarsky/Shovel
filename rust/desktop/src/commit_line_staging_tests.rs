//! Local Changes hunk and line staging: hovered blocks and picked lines stage and discard through the queue.
use super::*;

impl Harness {
    /// The bounds of the (enabled, with `enabled`) control or diff line whose accessible name is `label`.
    fn bounds(&mut self, label: &str, enabled: bool) -> egui::Rect {
        let out = self.render(vec![]);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let found = nodes.iter().find(|(_, node)| node.label() == Some(label) && !(enabled && node.is_disabled()) && node.bounds().is_some());
        let Some(bounds) = found.and_then(|(_, node)| node.bounds()) else {
            let names = nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect::<Vec<_>>();
            out.drop_without_applying_deltas();
            panic!("missing {label}: {names:?}");
        };
        out.drop_without_applying_deltas();
        egui::Rect::from_min_max(egui::pos2(bounds.x0 as f32, bounds.y0 as f32), egui::pos2(bounds.x1 as f32, bounds.y1 as f32))
    }
    /// Clicks the enabled control or diff line whose accessible name is `label`.
    fn press(&mut self, label: &str) {
        let at = self.bounds(label, true).center();
        self.render(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            let event = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: self.modifiers };
            self.render(vec![event]).drop_without_applying_deltas();
        }
    }
    /// Rests the pointer on the diff line `label`, as hovering its block does.
    fn hover(&mut self, label: &str) {
        let at = self.bounds(label, false).center();
        self.render(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
    }
    /// Drags across characters `from..to` of the text of unified diff line `label`.
    fn pick(&mut self, label: &str, from: usize, to: usize) {
        let row = self.bounds(label, false);
        let font = egui::FontId::monospace(self.editor.diff_view.font_size);
        let advance = self.ctx.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        // Two-digit old and new numbers and the marker come before the text.
        let at = |column: usize| egui::pos2(row.left() + 4. + (8 + column) as f32 * advance + 1., row.center().y);
        let press = |pressed, pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        self.render(vec![egui::Event::PointerMoved(at(from))]).drop_without_applying_deltas();
        self.render(vec![press(true, at(from))]).drop_without_applying_deltas();
        for column in from + 1..=to {
            self.render(vec![egui::Event::PointerMoved(at(column))]).drop_without_applying_deltas();
        }
        self.render(vec![press(false, at(to))]).drop_without_applying_deltas();
    }
    /// Clicks the gutter (line numbers) of the diff line `label`, which selects that whole line.
    fn gutter(&mut self, label: &str) {
        let row = self.bounds(label, false);
        let at = egui::pos2(row.left() + 3., row.center().y);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        self.render(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
        self.render(vec![press(true)]).drop_without_applying_deltas();
        self.render(vec![press(false)]).drop_without_applying_deltas();
    }
    /// The index's patch against HEAD from its first hunk header, as `git diff --cached` prints it.
    fn cached(&self) -> String {
        let diff = self.git(&["diff", "--cached", "--", "lines.txt"]);
        diff.find("@@").map_or(String::new(), |start| diff[start..].to_owned())
    }
    /// Waits for a settled diff of the shown file that has (or, with `!present`, lacks) a `kind` line `text`.
    fn diff_line(&mut self, kind: shovel_core::diff::LineKind, text: &str, present: bool) {
        let text = text.to_owned();
        self.until(move |e| {
            e.diff_current
                && !e.busy
                && !e.loading
                && e.diff.as_ref().is_some_and(|diff| diff.lines.iter().any(|line| line.kind == kind && line.text == text) == present)
        });
    }    fn lines_diff(&mut self, expected: &str) {
        let expected = expected.to_owned();
        self.until(move |e| {
            e.diff_current
                && !e.busy
                && !e.loading
                && e.diff.as_ref().is_some_and(|diff| diff.lines.iter().any(|line| line.text == expected))
        });
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_hovered_block_and_partly_picked_lines_stage_and_discard_exactly_those_lines() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    let mut h = Harness::new();
    let file = h.editor.path.join("lines.txt");
    fs::write(&file, "alpha\nbeta\ngamma\n").unwrap();
    h.git(&["add", "lines.txt"]);
    h.git(&["commit", "-m", "lines"]);
    let changed = "alpha\nBETA one\nbeta\ngamma\ndelta two\nepsilon\n";
    fs::write(&file, changed).unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "lines.txt").is_some()));
    h.click("Unstaged · Modified · lines.txt");
    h.lines_diff("BETA one");

    // The first block's Stage takes that block only; the worktree keeps everything.
    h.hover("Line 2 added: BETA one");
    h.press(&text("HunkStageName"));
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Staged, "lines.txt").is_some()));
    assert_eq!(h.git(&["show", ":lines.txt"]), "alpha\nBETA one\nbeta\ngamma");
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);

    // Part of "delta two" stages that whole line, not "epsilon" beside it in the same block.
    h.click("Unstaged · Modified · lines.txt");
    h.lines_diff("delta two");
    h.pick("Line 5 added: delta two", 2, 5);
    h.press(&text("LineStageOne"));
    // The diff updates as soon as Git finishes: "delta two" is no longer an unstaged change.
    h.until(|e| {
        !e.busy
            && e.diff_current
            && e.diff.as_ref().is_some_and(|diff| {
                !diff.lines.iter().any(|line| line.kind == shovel_core::diff::LineKind::Added && line.text == "delta two")
            })
    });
    assert_eq!(h.git(&["show", ":lines.txt"]), "alpha\nBETA one\nbeta\ngamma\ndelta two");
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);

    // Discard asks once with the file and line count and starts on Discard.
    h.click("Unstaged · Modified · lines.txt");
    h.lines_diff("epsilon");
    h.pick("Line 6 added: epsilon", 1, 3);
    h.press(&text("LineDiscardOne"));
    assert!(h.editor.line_discard.is_some());
    let out = h.render(vec![]);
    let names = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
        .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned)).collect::<Vec<_>>();
    out.drop_without_applying_deltas();
    assert!(names.contains(&"lines.txt".to_owned()) && names.contains(&strings::format("LineDiscardCount", &["1"])), "{names:?}");
    let (close, discard, cancel) = (text("WindowClose"), text("LineDiscardButton"), text("ActionCancel"));
    let mut render = |events| h.render(events);
    assert_keyboard_path(&mut render, &discard, &[&*close, &*discard, &*cancel]);
    tap(&mut render, egui::Key::Escape, egui::Modifiers::NONE);
    drop(render);
    assert!(h.editor.line_discard.is_none() && !h.editor.busy);
    assert_eq!(fs::read_to_string(&file).unwrap(), changed, "Escape keeps the file");

    // The selection survives the review; Enter on its Discard removes only that line.
    h.press(&text("LineDiscardOne"));
    let buttons = |h: &mut Harness| {
        let out = h.render(vec![]);
        let count = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
            .filter(|(_, node)| node.label() == Some(&*discard) && node.role() == egui::Role::Button && !node.is_disabled())
            .count();
        out.drop_without_applying_deltas();
        count
    };
    assert_eq!(buttons(&mut h), 1, "only the review's button is live behind the modal");
    tap(&mut |events| h.render(events), egui::Key::Enter, egui::Modifiers::NONE);
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "lines.txt").is_none()));
    assert_eq!(fs::read_to_string(&file).unwrap(), "alpha\nBETA one\nbeta\ngamma\ndelta two\n");
    assert_eq!(h.git(&["show", ":lines.txt"]), "alpha\nBETA one\nbeta\ngamma\ndelta two");
    // lines.txt left Unstaged: the next file there takes the focus, with its own diff.
    h.until(|e| e.diff_current);
    assert_eq!(h.editor.displayed_file, Some((Group::Unstaged, "one.txt".into())));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_gutter_click_stages_and_unstages_one_removed_and_one_added_line() {
    use shovel_core::diff::LineKind::Removed;
    let mut h = Harness::new();
    let file = h.editor.path.join("lines.txt");
    fs::write(&file, "alpha\nbeta\ngamma\n").unwrap();
    h.git(&["add", "lines.txt"]);
    h.git(&["commit", "-m", "lines"]);
    let changed = "alpha\nBETA\ngamma\n";
    fs::write(&file, changed).unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "lines.txt").is_some()));
    h.click("Unstaged · Modified · lines.txt");
    h.lines_diff("BETA");

    // The removed line alone: "beta" leaves the index, "BETA" is not added.
    h.gutter("Line 2 removed: beta");
    h.press(&text("LineStageOne"));
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Staged, "lines.txt").is_some()));
    assert_eq!(h.cached(), "@@ -1,3 +1,2 @@\n alpha\n-beta\n gamma");
    assert_eq!(h.git(&["show", ":lines.txt"]), "alpha\ngamma");

    // Then the added line alone: the index matches the worktree.
    h.click("Unstaged · Modified · lines.txt");
    h.diff_line(Removed, "beta", false);
    h.gutter("Line 2 added: BETA");
    h.press(&text("LineStageOne"));
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "lines.txt").is_none()));
    assert_eq!(h.cached(), "@@ -1,3 +1,3 @@\n alpha\n-beta\n+BETA\n gamma");

    // Unstaging the removed line alone puts "beta" back and keeps "BETA" staged.
    h.click("Staged · Modified · lines.txt");
    h.diff_line(Removed, "beta", true);
    h.gutter("Line 2 removed: beta");
    h.press(&text("LineUnstageOne"));
    h.diff_line(Removed, "beta", false);
    assert_eq!(h.cached(), "@@ -1,3 +1,4 @@\n alpha\n beta\n+BETA\n gamma");

    // Unstaging the added line alone leaves nothing staged; the worktree never changed.
    h.gutter("Line 3 added: BETA");
    h.press(&text("LineUnstageOne"));
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Staged, "lines.txt").is_none()));
    assert_eq!(h.cached(), "");
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
}