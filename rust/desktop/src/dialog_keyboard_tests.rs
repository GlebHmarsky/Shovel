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
fn workspace_notices_start_on_ok_and_the_exit_review_on_exit() {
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

    // Errors and refusals: one at a time with OK, which Enter answers; the next starts on
    // OK again and Escape answers it. A message still waiting is not repeated.
    for message in ["First fixture error", "Second fixture error", "First fixture error"] {
        app.errors.push(message);
    }
    let order = [close.clone(), text("OK")];
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_keyboard_path(&mut render, &order[1], &order.each_ref().map(String::as_str));
    tap(&mut render, Key::Enter, Modifiers::NONE);
    drop(render);
    assert_eq!(app.errors.current(), Some("Second fixture error"));
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_eq!(focused(&mut render).map(|control| control.name), Some(text("OK")));
    tap(&mut render, Key::Escape, Modifiers::NONE);
    drop(render);
    assert!(!app.errors.is_open());

    // A failed settings save on exit: the exit the user asked for answers Enter,
    // Escape stays open.
    app.confirm_exit_without_save = true;
    let order = [close, text("RustExitWithoutSaving"), text("RustStayOpen")];
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_keyboard_path(&mut render, &order[1], &order.each_ref().map(String::as_str));
    tap(&mut render, Key::Escape, Modifiers::NONE);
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

#[test]
fn a_confirmation_starts_on_its_action_and_escape_cancels() {
    use crate::workspace_style::{dialog_confirm_focus, dialog_footer, show_dialog};
    use std::cell::Cell;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (ready, option, answer) = (Cell::new(true), Cell::new(false), Cell::new(None::<&str>));
    let mut render = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.))),
                events,
                ..Default::default()
            },
            |_ui| {
                if answer.get().is_some() {
                    return;
                }
                let id = egui::Id::unique("confirm-fixture");
                let (_, dismissed) = show_dialog(&ctx, id, "Fixture", 400., true, true, |ui| {
                    let mut value = option.get();
                    ui.checkbox(&mut value, "Option");
                    option.set(value);
                    dialog_footer(ui, |ui| {
                        let confirm = ui.add_enabled(ready.get(), egui::Button::new("Continue"));
                        let cancel = ui.button("Cancel");
                        dialog_confirm_focus(ui, "fixture", &confirm, &cancel);
                        if confirm.clicked() {
                            answer.set(Some("Continue"));
                        } else if cancel.clicked() {
                            answer.set(Some("Cancel"));
                        }
                    });
                });
                if dismissed {
                    answer.set(Some("Escape"));
                }
            },
        )
    };
    let name = |render: &mut dyn FnMut(Vec<Event>) -> egui::FullOutput| {
        focused(&mut |events| render(events)).map(|control| control.name)
    };

    // A fresh Enter continues. One held down from before the dialog opened (the press
    // that opened it) only repeats, and a repeat never answers.
    let enter = |pressed| vec![Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed, repeat: false, modifiers: Modifiers::NONE }];
    answer.set(Some("not open yet"));
    render(enter(true)).drop_without_applying_deltas();
    answer.set(None);
    assert_eq!(name(&mut render).as_deref(), Some("Continue"));
    render(enter(true)).drop_without_applying_deltas();
    assert_eq!(answer.get(), None);
    render(enter(false)).drop_without_applying_deltas();
    tap(&mut render, Key::Enter, Modifiers::NONE);
    assert_eq!(answer.replace(None), Some("Continue"));

    // A review still reading starts on Cancel and moves to its action when it can run.
    ready.set(false);
    assert_eq!(name(&mut render).as_deref(), Some("Cancel"));
    ready.set(true);
    assert_eq!(name(&mut render).as_deref(), Some("Continue"));
    tap(&mut render, Key::Escape, Modifiers::NONE);
    assert_eq!(answer.replace(None), Some("Escape"));

    // A control the user chose meanwhile keeps focus.
    ready.set(false);
    assert_eq!(name(&mut render).as_deref(), Some("Cancel"));
    tap(&mut render, Key::Tab, Modifiers::SHIFT);
    ready.set(true);
    assert_eq!(name(&mut render).as_deref(), Some("Option"));
    tap(&mut render, Key::Escape, Modifiers::NONE);
    assert_eq!(answer.get(), Some("Escape"));
}

/// Every confirmation gives initial focus through `dialog_confirm_focus`, so Enter continues
/// and Escape cancels; `branches::tests::confirm_reviews_start_on_their_action_and_escape_cancels`
/// and each dialog's own keyboard test check them running. A dialog that starts on a
/// Cancel-like answer instead must be listed here with its reason.
#[test]
fn confirmations_start_on_their_action_through_one_helper() {
    // Each file showing confirmations, and its `dialog_confirm_focus` calls.
    let confirmations = [
        ("branches.rs", 1),         // stash drops, abort/skip, merge, rebase, delete branch, checkout
        ("commit_conflict.rs", 1),  // leave the conflict resolver
        ("commit_diff.rs", 1),      // discard lines
        ("commit_file_menu.rs", 2), // ignore, discard files
        ("force_push.rs", 1),       // force push
        ("historical_files.rs", 1), // restore a file from history
        ("history_review.rs", 1),   // cherry-pick, undo last commit, reset
        ("management.rs", 1),       // delete tag, remove or prune worktrees, remove or deinit submodule
        ("rebase_editor.rs", 2),    // drop every commit, discard edited messages
        ("remotes.rs", 2),          // delete remote branch, remove remote
        ("stashes.rs", 1),          // drop from the stash inspector
        ("workspace_ui.rs", 1),     // exit without saving settings
        ("workspaces.rs", 1),       // remove a workspace
    ];
    // Not confirmations, so they start on a Cancel-like answer on purpose.
    let others = [
        ("activity_view.rs", "&[&decline]"),  // an SSH host or credential question from Git
        ("remotes.rs", "&[&cancel]"),         // Manage Remotes with no remote to edit
        ("repository_menu.rs", "&[&cancel]"), // a running bisect: four steps, no single action
        ("updater.rs", "&[&close]"),          // an update offer
        ("workspaces.rs", "&[&close]"),       // Workspaces: Close is its only button
    ];
    let answers = ["&[&cancel", "&[&dismiss", "&[&canceled", "&[&decline", "&[&stay", "&[&close"];
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut found, mut starting_on_answers) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "workspace_style.rs" {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        // Inline test modules come last.
        let code = code.split("mod tests {").next().unwrap();
        let calls = code.matches("dialog_confirm_focus(").count();
        if calls > 0 {
            found.push((name.clone(), calls));
        }
        for call in code.split("dialog_initial_focus(").skip(1) {
            let candidates = call.split_once("&[").map_or(String::new(), |(_, rest)| {
                format!("&[{}", &rest[..=rest.find(']').unwrap()])
            });
            if answers.iter().any(|answer| candidates.starts_with(answer)) {
                starting_on_answers.push((name.clone(), candidates));
            }
        }
    }
    found.sort();
    starting_on_answers.sort();
    let mut expected: Vec<_> = confirmations.iter().map(|(file, calls)| (file.to_string(), *calls)).collect();
    expected.sort();
    assert_eq!(found, expected, "confirmations through dialog_confirm_focus");
    let mut expected: Vec<_> = others.iter().map(|(file, calls)| (file.to_string(), calls.to_string())).collect();
    expected.sort();
    assert_eq!(starting_on_answers, expected, "dialogs starting on a Cancel-like answer");
}
