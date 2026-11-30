//! Keyboard and screen-reader checks shared by the dialog tests: accessible
//! names, Tab order, initial focus, Enter and Escape.
use eframe::egui::{self, Event, Key, Modifiers, Rect, Role, accesskit};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Control {
    pub role: Role,
    pub name: String,
    pub rect: Rect,
}

const INTERACTIVE: [Role; 10] = [
    Role::Button,
    Role::CheckBox,
    Role::RadioButton,
    Role::TextInput,
    Role::MultilineTextInput,
    Role::PasswordInput,
    Role::ComboBox,
    Role::Tab,
    Role::Slider,
    Role::SpinButton,
];

fn rect(node: &accesskit::Node) -> Rect {
    let bounds = node.bounds().unwrap_or_default();
    Rect::from_min_max(
        egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
        egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
    )
}

fn name(tree: &accesskit::TreeUpdate, node: &accesskit::Node) -> String {
    let own = node.label().unwrap_or_default().trim();
    if !own.is_empty() {
        return own.to_owned();
    }
    node.labelled_by()
        .iter()
        .filter_map(|id| tree.nodes.iter().find(|(candidate, _)| candidate == id))
        .filter_map(|(_, label)| label.label().or(label.value()))
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

/// Every visible interactive control and the focused one. Releases the frame
/// first, then fails on a control without an accessible name.
pub(crate) fn controls(output: egui::FullOutput) -> (Vec<Control>, Option<Control>) {
    let tree = output
        .platform_output
        .accesskit_update
        .clone()
        .expect("accessibility is enabled");
    output.drop_without_applying_deltas();
    let control = |node: &accesskit::Node| Control {
        role: node.role(),
        name: name(&tree, node),
        rect: rect(node),
    };
    let all: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, node)| INTERACTIVE.contains(&node.role()) && node.bounds().is_some())
        .map(|(_, node)| control(node))
        .collect();
    let unnamed: Vec<_> = all.iter().filter(|c| c.name.is_empty()).collect();
    assert!(unnamed.is_empty(), "controls without an accessible name: {unnamed:?}");
    let focused = tree
        .nodes
        .iter()
        .find(|(id, node)| *id == tree.focus && INTERACTIVE.contains(&node.role()))
        .map(|(_, node)| control(node));
    (all, focused)
}

/// Press and release `key` in two frames, as a keyboard does.
pub(crate) fn tap(
    render: &mut impl FnMut(Vec<Event>) -> egui::FullOutput,
    key: Key,
    modifiers: Modifiers,
) {
    for pressed in [true, false] {
        render(vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        }])
        .drop_without_applying_deltas();
    }
}

/// The focused control after a few idle frames.
pub(crate) fn focused(render: &mut impl FnMut(Vec<Event>) -> egui::FullOutput) -> Option<Control> {
    for _ in 0..2 {
        render(vec![]).drop_without_applying_deltas();
    }
    controls(render(vec![])).1
}

/// Tab through the dialog from its current focus until focus returns to where
/// it started, then check that Shift+Tab walks the same cycle backwards.
pub(crate) fn tab_cycle(render: &mut impl FnMut(Vec<Event>) -> egui::FullOutput) -> Vec<Control> {
    let start = focused(render).expect("the dialog has initial focus");
    let mut cycle = vec![start.clone()];
    loop {
        tap(render, Key::Tab, Modifiers::NONE);
        let next = focused(render).expect("Tab keeps focus inside the dialog");
        if next == start {
            break;
        }
        assert!(cycle.len() < 40, "Tab never returns to {start:?}: {cycle:?}");
        cycle.push(next);
    }
    for expected in cycle.iter().rev() {
        tap(render, Key::Tab, Modifiers::SHIFT);
        assert_eq!(focused(render).as_ref(), Some(expected), "Shift+Tab order");
    }
    cycle
}

/// Tab order reads like the dialog: down the rows, left to right within one.
pub(crate) fn assert_reading_order(controls: &[Control]) {
    for pair in controls.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let same_row = a.rect.top() < b.rect.bottom() - 2. && b.rect.top() < a.rect.bottom() - 2.;
        let follows = if same_row {
            b.rect.left() >= a.rect.left()
        } else {
            b.rect.top() >= a.rect.bottom() - 2.
        };
        assert!(follows, "{b:?} comes after {a:?} in Tab order but not in reading order");
    }
}

/// Rotate a cycle so it starts at the dialog's close button, the first control.
pub(crate) fn from_close(mut cycle: Vec<Control>) -> Vec<Control> {
    let close = crate::strings::text("WindowClose");
    let index = cycle
        .iter()
        .position(|control| control.name == close)
        .expect("the dialog has a close button in the Tab order");
    cycle.rotate_left(index);
    cycle
}

pub(crate) fn names(controls: &[Control]) -> Vec<&str> {
    controls.iter().map(|control| control.name.as_str()).collect()
}

/// The common dialog contract: every control is named, focus starts on
/// `initial`, and Tab visits `order` (close button first) in reading order and
/// Shift+Tab in reverse. Leaves focus on `initial`.
pub(crate) fn assert_keyboard_path(
    render: &mut impl FnMut(Vec<Event>) -> egui::FullOutput,
    initial: &str,
    order: &[&str],
) {
    let start = focused(render).expect("the dialog has initial focus");
    assert_eq!(start.name, initial, "initial focus");
    let cycle = from_close(tab_cycle(render));
    assert_eq!(names(&cycle), order, "Tab order");
    assert_reading_order(&cycle);
}

#[test]
fn workspace_notices_start_on_their_safe_answer() {
    use crate::workspace_interaction_tests::{frame, workspace};
    use crate::strings::text;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    let close = text("WindowClose");

    // Open In failure: OK, not the Settings shortcut, answers Enter.
    app.tool_error = Some("Fixture tool failed".into());
    let order = [close.clone(), text("ToolErrorOpenSettings"), text("OK")];
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_keyboard_path(&mut render, &order[2], &order.each_ref().map(String::as_str));
    tap(&mut render, Key::Enter, Modifiers::NONE);
    drop(render);
    assert!(app.tool_error.is_none() && app.settings_dialog.is_none());

    // A failed settings save on exit: Stay open, not Exit, answers Enter.
    app.confirm_exit_without_save = true;
    let order = [close, text("RustExitWithoutSaving"), text("RustStayOpen")];
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_keyboard_path(&mut render, &order[2], &order.each_ref().map(String::as_str));
    tap(&mut render, Key::Enter, Modifiers::NONE);
    drop(render);
    assert!(!app.confirm_exit_without_save && !app.closing && !app.exit_ready);
}

#[test]
fn workspace_dialogs_return_focus_to_their_owner() {
    use crate::workspace_interaction_tests::{frame, workspace};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let mut render = |events| frame(&ctx, &mut app, events);
    tap(&mut render, Key::Tab, Modifiers::NONE);
    let owner = focused(&mut render).expect("Tab focuses a workspace control");
    drop(render);
    app.tool_error = Some("Fixture tool failed".into());
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_eq!(focused(&mut render).map(|control| control.name), Some(crate::strings::text("OK")));
    tap(&mut render, Key::Escape, Modifiers::NONE);
    assert_eq!(focused(&mut render), Some(owner), "Escape returns focus to the owner");
    drop(render);
    assert!(app.tool_error.is_none());
}
