//! Local Changes line staging: selected diff lines stage and discard through the queue.
use super::*;

impl Harness {
    /// Clicks the enabled control or diff line whose accessible name is `label`.
    fn press(&mut self, label: &str) {
        let out = self.render(vec![]);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let found = nodes.iter().find(|(_, node)| node.label() == Some(label) && !node.is_disabled() && node.bounds().is_some());
        let Some(bounds) = found.and_then(|(_, node)| node.bounds()) else {
            let names = nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect::<Vec<_>>();
            out.drop_without_applying_deltas();
            panic!("missing enabled {label}: {names:?}");
        };
        out.drop_without_applying_deltas();
        let at = egui::pos2((bounds.x0 + bounds.x1) as f32 / 2., (bounds.y0 + bounds.y1) as f32 / 2.);
        self.render(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            let event = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: self.modifiers };
            self.render(vec![event]).drop_without_applying_deltas();
        }
    }
    fn lines_diff(&mut self, expected: &str) {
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
fn selected_diff_lines_stage_and_discard_after_a_review_that_starts_on_discard() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    let mut h = Harness::new();
    let file = h.editor.path.join("lines.txt");
    fs::write(&file, "a\nb\nc\n").unwrap();
    h.git(&["add", "lines.txt"]);
    h.git(&["commit", "-m", "lines"]);
    fs::write(&file, "a\nB\nb\nc\nd\n").unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "lines.txt").is_some()));
    h.click("Unstaged · Modified · lines.txt");
    h.lines_diff("B");

    // One added line of two is staged; the worktree keeps both.
    h.press("Line 2 added: B");
    h.press(&text("LineStage"));
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Staged, "lines.txt").is_some()));
    assert_eq!(h.git(&["show", ":lines.txt"]), "a\nB\nb\nc");
    assert_eq!(fs::read_to_string(&file).unwrap(), "a\nB\nb\nc\nd\n");

    // Discard asks once with the file and line count and starts on Discard.
    h.click("Unstaged · Modified · lines.txt");
    h.lines_diff("d");
    h.press("Line 5 added: d");
    h.press(&text("LineDiscard"));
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
    assert_eq!(fs::read_to_string(&file).unwrap(), "a\nB\nb\nc\nd\n", "Escape keeps the file");

    // The selection survives the review; Enter on its Discard removes only that line.
    h.press(&text("LineDiscard"));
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
    assert_eq!(fs::read_to_string(&file).unwrap(), "a\nB\nb\nc\n");
    assert_eq!(h.git(&["show", ":lines.txt"]), "a\nB\nb\nc");
    // lines.txt left Unstaged: the next file there takes the focus, with its own diff.
    h.until(|e| e.diff_current);
    assert_eq!(h.editor.displayed_file, Some((Group::Unstaged, "one.txt".into())));
}
