use super::*;
use crate::workspace_interaction_tests::{accessibility, frame, workspace};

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
    let mut out = frame(&ctx, &mut app, vec![]);
    let (shapes, tree) = (std::mem::take(&mut out.shapes), out.platform_output.accesskit_update.take());
    out.drop_without_applying_deltas();
    let painted = |label: &str| {
        shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == label)
        })
    };
    // With no repository selected the list spans all of them, so each row names its own.
    assert!(painted("םולש") && painted("Commit") && painted("fixture"));
    let nodes = &tree.unwrap().nodes;
    for path in [root, second] {
        let expected = format!("fixture · \u{2066}{path}\u{2069}");
        assert!(
            nodes.iter().any(|(_, node)| node.value().is_some_and(|value| value.starts_with(&expected)))
        );
    }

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
    let mut out = frame(&ctx, &mut app, vec![click(false)]);
    let commands = std::mem::take(&mut out.platform_output.commands);
    out.drop_without_applying_deltas();
    assert!(commands.iter().any(|cmd| {
        matches!(cmd, egui::OutputCommand::CopyText(path) if path == root)
    }));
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
                remote: Some(format!("{path}-remote")),
                ..Default::default()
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
            });
        output.drop_without_applying_deltas();
        let point = point.unwrap_or_else(|| panic!("control {label}"));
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
    // Each entry is its title over its result; the remote names an automatic fetch.
    let (alpha_fetch, bravo_fetch) = ("Automatic fetch 'Alpha-remote'", "Automatic fetch 'brAVo-remote'");
    let selected = rows(&mut app);
    assert!(visible(&selected, "bravo run") && visible(&selected, bravo_fetch));
    assert!(!visible(&selected, alpha_fetch) && !visible(&selected, "alpha run"));
    click(&mut app, &text("ActivityBackground"));
    let background = rows(&mut app);
    assert!(visible(&background, bravo_fetch));
    assert!(!visible(&background, "bravo run"));
    click(&mut app, &text("ActivityAllRepositories"));
    let all_repos = rows(&mut app);
    assert!(visible(&all_repos, alpha_fetch));
    click(&mut app, &text("ActivityUser"));
    let user = rows(&mut app);
    assert!(visible(&user, "alpha run"));
    assert!(visible(&user, "bravo run"));
    assert!(!visible(&user, alpha_fetch));
    for _ in 0..130 {
        app.operations
            .record_background(crate::auto_fetch::Finished {
                path: "Alpha".into(),
                succeeded: true,
                status: "RustAutoFetchDone",
                output: String::new(),
                ..Default::default()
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
    let output_shown = frame_with_output
        .shapes
        .iter()
        .any(|shape| matches!(&shape.shape,
        egui::Shape::Text(label) if label.galley.text().contains("Full warning output")));
    frame_with_output.drop_without_applying_deltas();
    assert!(output_shown);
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
    // Moving and resizing kept it open; it has no close button and closes like a context menu.
    assert!(app.activity_open);
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    render(&mut app, vec![escape]);
    assert!(!app.activity_open, "Escape closes Activity");
    let open = |app: &mut crate::Workspace| {
        drag(app, header, header);
        assert!(app.activity_open);
    };
    open(&mut app);
    // Its header toggles it closed rather than closing it on press and reopening it on release.
    drag(&mut app, header, header);
    assert!(!app.activity_open, "the header toggles Activity closed");
    open(&mut app);
    let outside = egui::pos2(area().left().min(200.) / 2., 600.);
    assert!(!area().contains(outside));
    drag(&mut app, outside, outside);
    assert!(!app.activity_open, "a click outside closes Activity");
}

#[test]
fn activity_keeps_its_size_across_tabs_and_an_empty_list() {
    use crate::workspace_interaction_tests::{frame, sidebar_click, workspace};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    // Only an automatic fetch, so the User tab is empty.
    app.operations.record_background(crate::auto_fetch::Finished {
        path: "Bravo".into(),
        succeeded: true,
        status: "RustAutoFetchDone",
        output: String::new(),
        ..Default::default()
    });
    let render = |app: &mut crate::Workspace, events| {
        frame(&ctx, app, events).drop_without_applying_deltas();
    };
    app.activity_open = true;
    render(&mut app, vec![]);
    render(&mut app, vec![]);
    let area = || ctx.memory(|memory| memory.area_rect(egui::Id::unique("workspace-activity"))).unwrap();
    let opened = area();
    for tab in ["ActivityUser", "ActivityBackground", "ActivityUser"] {
        sidebar_click(&ctx, &mut app, &text(tab), egui::PointerButton::Primary);
        render(&mut app, vec![]);
        render(&mut app, vec![]);
        assert_eq!(area().size(), opened.size(), "{tab}");
    }
    // The empty tab paints no placeholder text; screen readers still hear that it is empty.
    let mut output = frame(&ctx, &mut app, vec![]);
    let painted = output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == text("ActivityEmpty"))
    });
    let tree = output.platform_output.accesskit_update.take().unwrap();
    output.drop_without_applying_deltas();
    assert!(!painted, "the empty User tab shows only its background");
    assert!(
        tree.nodes.iter().any(|(_, node)| node.value() == Some(text("ActivityEmpty").as_str())),
        "the empty User tab is described for screen readers"
    );
    // The empty User tab still resizes down from the grip to no less than the minimum.
    let grip = area().right_bottom() - egui::vec2(2., 2.);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    let to = grip - egui::vec2(0., 120.);
    render(&mut app, vec![egui::Event::PointerMoved(grip)]);
    render(&mut app, vec![pointer(grip, true)]);
    render(&mut app, vec![egui::Event::PointerMoved(to)]);
    render(&mut app, vec![pointer(to, false)]);
    render(&mut app, vec![]);
    let smaller = area();
    assert!((smaller.height() - (opened.height() - 120.)).abs() < 4., "{opened:?} -> {smaller:?}");
    render(&mut app, vec![pointer(smaller.right_bottom() - egui::vec2(2., 2.), true)]);
    let tiny = smaller.right_bottom() - egui::vec2(0., 600.);
    render(&mut app, vec![egui::Event::PointerMoved(tiny)]);
    render(&mut app, vec![pointer(tiny, false)]);
    render(&mut app, vec![]);
    assert!(area().height() >= 200., "{:?}", area());
}

#[test]
fn retained_operation_output_does_not_push_down_repository_tabs() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let tab_y = |app: &mut crate::Workspace| {
        accessibility(&ctx, app, vec![])
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Bravo"))
            .unwrap()
            .1
            .bounds()
            .unwrap()
            .y0
    };
    let before = tab_y(&mut app);
    app.tabs[app.selected].loading = true;
    assert_eq!(before, tab_y(&mut app));
    app.tabs[app.selected].loading = false;
    for seq in 1..=8 {
        app.operations.runs.push(Run {
            status: "complete".into(),
            output: "command output\n".repeat(20),
            done: true,
            ..Run::new(seq, seq, "Bravo".into(), "Fetch", false)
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
    let tree = accessibility(&ctx, &mut app, vec![]);
    let bounds = |label: &str| {
        tree.nodes.iter()
            .filter(|(_, n)| n.label() == Some(label))
            .find_map(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    let (block, tab, menu) = (bounds(&text("ActivityTitle")), bounds("Bravo"), bounds(&text("ActivityMenu")));
    assert!(tab.y0 - block.y1 >= f64::from(crate::workspace_style::CONTROL_GAP), "{block:?} touches {tab:?}");
    assert!(menu.x1 <= block.x1 && menu.y0 >= block.y0 && menu.x0 > (block.x0 + block.x1) / 2., "{menu:?} outside {block:?}");
    sidebar_click(&ctx, &mut app, &text("ActivityMenu"), egui::PointerButton::Primary);
    assert!(app.activity_open);
    assert!(app.operations.runs.is_empty(), "the menu opens Activity only");
}
