use super::*;
use crate::workspace_interaction_tests::{frame, workspace};

#[test]
fn activity_and_failure_show_bidi_paths_and_copy_the_exact_target() {
    use crate::workspace_interaction_tests::sidebar_point;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.activity_open = true;
    app.tabs.clear();
    let root = r"C:\Git\לקוח\שלום";
    let second = r"C:\Git\צוות\שלום";
    for path in [root, second] {
        app.operations
            .record_local(path.into(), "fixture".into(), String::new(), None);
    }
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    let out = frame(&ctx, &mut app, vec![]);
    let painted = |label: &str| {
        out.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == label)
        })
    };
    assert!(painted("םולש · Commit · fixture"));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    for path in [root, second] {
        let expected = format!("\u{2066}{path}\u{2069} · Commit · fixture");
        assert!(
            nodes.iter().any(|(_, node)| node.value() == Some(expected.as_str()))
        );
    }
    out.drop_without_applying_deltas();

    app.operations.record_local(
        root.into(),
        text("ActionFailedShort"),
        String::new(),
        Some("Commit"),
    );
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    let (pos, disabled) = sidebar_point(&ctx, &mut app, &text("FileMenuCopyFull")).unwrap();
    assert!(!disabled);
    frame(&ctx, &mut app, vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
    let click = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut app, vec![click(true)]).drop_without_applying_deltas();
    let out = frame(&ctx, &mut app, vec![click(false)]);
    assert!(out.platform_output.commands.iter().any(|cmd| {
        matches!(cmd, egui::OutputCommand::CopyText(path) if path == root)
    }));
    out.drop_without_applying_deltas();
}

#[test]
fn activity_filters_user_background_and_repository_independently() {
    use crate::workspace_interaction_tests::{frame, workspace};
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.activity_open = true;
    for (path, message) in [("Alpha", "alpha run"), ("Bravo", "bravo run")] {
        app.operations
            .record_local(path.into(), message.into(), String::new(), None);
    }
    for path in ["Alpha", "brAVo"] {
        app.operations
            .record_background(crate::auto_fetch::Finished {
                path: path.into(),
                succeeded: false,
                status: "RustAutoFetchFailed",
                output: "fixture fetch https://user:private@work.example/repo".into(),
            });
    }
    assert_eq!(app.operations.background_count(), 2);
    assert!(app.operations.failure_path().is_none());
    assert!(
        app.operations
            .summary(Path::new("Bravo"))
            .unwrap()
            .contains("bravo run")
    );
    assert!(
        app.operations
            .runs
            .last()
            .unwrap()
            .output
            .contains("work.example")
    );
    assert!(
        !app.operations
            .runs
            .last()
            .unwrap()
            .output
            .contains("private")
    );
    let rows = |app: &mut crate::Workspace| {
        frame(&ctx, app, vec![]).drop_without_applying_deltas();
        let frame = frame(&ctx, app, vec![]);
        let drawn = frame
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>();
        frame.drop_without_applying_deltas();
        drawn
    };
    let click = |app: &mut crate::Workspace, label: &str| {
        let output = frame(&ctx, app, vec![]);
        let point = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(tag) if tag.galley.text() == label => {
                    Some(tag.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("control {label}"));
        output.drop_without_applying_deltas();
        for pressed in [true, false] {
            frame(
                &ctx,
                app,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .drop_without_applying_deltas();
        }
    };
    let visible =
        |rows: &[String], prefix: &str| rows.iter().any(|line| line.starts_with(prefix));
    let selected = rows(&mut app);
    assert!(visible(&selected, "Bravo · Commit · bravo run"));
    assert!(visible(&selected, "brAVo · Automatic fetch"));
    assert!(!visible(&selected, "Alpha · Automatic fetch"));
    click(&mut app, &text("ActivityBackground"));
    let background = rows(&mut app);
    assert!(visible(&background, "brAVo · Automatic fetch"));
    assert!(!visible(&background, "Bravo · Commit · bravo run"));
    click(&mut app, &text("ActivityAllRepositories"));
    let all_repos = rows(&mut app);
    assert!(visible(&all_repos, "Alpha · Automatic fetch"));
    click(&mut app, &text("ActivityUser"));
    let user = rows(&mut app);
    assert!(visible(&user, "Alpha · Commit · alpha run"));
    assert!(visible(&user, "Bravo · Commit · bravo run"));
    assert!(!visible(&user, "Alpha · Automatic fetch"));
    for _ in 0..130 {
        app.operations
            .record_background(crate::auto_fetch::Finished {
                path: "Alpha".into(),
                succeeded: true,
                status: "RustAutoFetchDone",
                output: String::new(),
            });
    }
    assert_eq!(app.operations.runs.len(), 128);
    assert_eq!(app.operations.background_count(), 128);
}

#[test]
fn activity_opens_below_header_then_moves_resizes_and_closes() {
    use crate::workspace_interaction_tests::{frame, sidebar_click, sidebar_point, workspace};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.operations.record_local(
        "Bravo".into(),
        "Warning from the selected run".into(),
        "Full warning output".into(),
        None,
    );
    let render = |app: &mut crate::Workspace, events| {
        frame(&ctx, app, events).drop_without_applying_deltas();
    };
    render(&mut app, vec![]);
    let (header, _) = sidebar_point(&ctx, &mut app, &text("ActivityTitle")).unwrap();
    sidebar_click(
        &ctx,
        &mut app,
        &text("ActivityTitle"),
        egui::PointerButton::Primary,
    );
    render(&mut app, vec![]);
    let area = || {
        ctx.memory(|memory| memory.area_rect(egui::Id::unique("workspace-activity")))
            .unwrap()
    };
    let original = area();
    assert!(original.top() > header.y && original.x_range().contains(header.x));
    let frame_with_output = frame(&ctx, &mut app, vec![]);
    assert!(
        frame_with_output
            .shapes
            .iter()
            .any(|shape| matches!(&shape.shape,
        egui::Shape::Text(label) if label.galley.text().contains("Full warning output")))
    );
    frame_with_output.drop_without_applying_deltas();
    let drag = |app: &mut crate::Workspace, from: egui::Pos2, to: egui::Pos2| {
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        render(app, vec![egui::Event::PointerMoved(from)]);
        render(app, vec![pointer(from, true)]);
        render(app, vec![egui::Event::PointerMoved(to)]);
        render(app, vec![pointer(to, false)]);
        render(app, vec![]);
    };
    let title = original.center_top() + egui::vec2(0., 14.);
    drag(&mut app, title, title + egui::vec2(18., 28.));
    let moved = area();
    assert!(
        moved.top() > original.top() + 15.,
        "{original:?} -> {moved:?}"
    );
    let grip = moved.right_bottom() - egui::vec2(2., 2.);
    drag(&mut app, grip, grip + egui::vec2(30., 45.));
    let resized = area();
    assert!(
        resized.height() > moved.height() + 16.,
        "{moved:?} -> {resized:?}"
    );
    sidebar_click(&ctx, &mut app, "Close window", egui::PointerButton::Primary);
    assert!(!app.activity_open);
}

#[test]
fn retained_operation_output_does_not_push_down_repository_tabs() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let tab_y = |app: &mut crate::Workspace| {
        let output = frame(&ctx, app, vec![]);
        let y = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Bravo"))
            .unwrap()
            .1
            .bounds()
            .unwrap()
            .y0;
        output.drop_without_applying_deltas();
        y
    };
    let before = tab_y(&mut app);
    app.tabs[app.selected].loading = true;
    assert_eq!(before, tab_y(&mut app));
    app.tabs[app.selected].loading = false;
    for seq in 1..=8 {
        app.operations.runs.push(Run {
            target: None,
            background: false,
            sequence: seq,
            request: seq,
            path: "Bravo".into(),
            label: "Fetch",
            status: "complete".into(),
            output: "command output\n".repeat(20),
            done: true,
            dialog_open: false,
            reopen_commit: None,
            show_failure: false,
        });
    }
    let after = tab_y(&mut app);
    assert_eq!(before, after);
    app.activity_open = true;
    assert_eq!(tab_y(&mut app), after);
}

#[test]
fn header_block_clears_the_repository_tabs_and_its_corner_menu_opens_activity() {
    use crate::workspace_interaction_tests::sidebar_click;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let output = frame(&ctx, &mut app, vec![]);
    let bounds = |label: &str| {
        output.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
            .filter(|(_, n)| n.label() == Some(label))
            .find_map(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    let (block, tab, menu) = (bounds(&text("ActivityTitle")), bounds("Bravo"), bounds(&text("ActivityMenu")));
    output.drop_without_applying_deltas();
    assert!(tab.y0 - block.y1 >= f64::from(crate::workspace_style::CONTROL_GAP), "{block:?} touches {tab:?}");
    assert!(menu.x1 <= block.x1 && menu.y0 >= block.y0 && menu.x0 > (block.x0 + block.x1) / 2., "{menu:?} outside {block:?}");
    sidebar_click(&ctx, &mut app, &text("ActivityMenu"), egui::PointerButton::Primary);
    assert!(app.activity_open);
    assert!(app.operations.runs.is_empty(), "the menu opens Activity only");
}
