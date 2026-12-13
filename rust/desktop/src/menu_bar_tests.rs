//! Top menu bar: after a click opens a menu and hovering switches to another, one click
//! outside, one click on the open title, Escape or focus loss closes it.
use crate::workspace_interaction_tests::{button, frame, sidebar_point, workspace};
use crate::{Workspace, caption, egui, strings::text};

#[test]
fn open_menu_closes_on_one_click_outside_or_on_its_title_escape_and_focus_loss() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let run = |app: &mut Workspace, events| frame(&ctx, app, events).drop_without_applying_deltas();
    let point = |app: &mut Workspace, key: &str| sidebar_point(&ctx, app, &text(key)).map(|(pos, _)| pos);
    let click = |app: &mut Workspace, pos| {
        for event in [egui::Event::PointerMoved(pos), button(pos, true), button(pos, false)] {
            run(app, vec![event]);
        }
    };
    run(&mut app, vec![]);
    let (file, view) = (point(&mut app, "FileMenu").unwrap(), point(&mut app, "ViewMenu").unwrap());
    // Over the empty strip beside the menus Windows drags the window, unless a menu is open.
    let [left, top, right, bottom] = caption::drag_region().expect("drag strip");
    let strip = egui::pos2((left + right) as f32 / 2., (top + bottom) as f32 / 2.);
    // A File item and a View item, each painted only while its menu is open.
    let shown = |app: &mut Workspace| (point(app, "SettingsMenu").is_some(), point(app, "RefreshRepository").is_some());
    let closed = |app: &mut Workspace, how: &str| {
        assert!(!egui::Popup::is_any_open(&ctx), "{how}");
        assert_eq!(shown(app), (false, false), "{how}");
        assert!(caption::drag_region().is_some(), "{how}");
        // Hovering the titles afterwards does not bring a menu back.
        for pos in [file, view] {
            run(app, vec![egui::Event::PointerMoved(pos)]);
            assert!(!egui::Popup::is_any_open(&ctx), "{how}: hover reopened a menu");
        }
    };
    let open_then_switch = |app: &mut Workspace| {
        click(app, file);
        assert_eq!(shown(app), (true, false));
        run(app, vec![egui::Event::PointerMoved(view)]);
        assert_eq!(shown(app), (false, true));
        assert_eq!(caption::drag_region(), None, "the strip must reach the open menu");
    };

    open_then_switch(&mut app);
    click(&mut app, strip);
    closed(&mut app, "click on the caption strip");

    open_then_switch(&mut app);
    click(&mut app, egui::pos2(450., 450.));
    closed(&mut app, "click in the workspace");

    open_then_switch(&mut app);
    click(&mut app, view);
    closed(&mut app, "click on the open title");

    open_then_switch(&mut app);
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    run(&mut app, vec![escape]);
    closed(&mut app, "Escape");

    open_then_switch(&mut app);
    run(&mut app, vec![egui::Event::WindowFocused(false)]);
    closed(&mut app, "focus moved to another window");
}

/// At the tab limit File → Open… is disabled like New and Clone, and a folder the picker
/// returns anyway is refused with the limit's notice, as every new tab is. The File and View
/// menus name the Ctrl+W and F5 shortcuts the tab menu shows.
#[test]
fn open_is_refused_at_the_tab_limit_and_menus_show_their_shortcuts() {
    use shovel_core::settings::MAX_TABS;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    for index in app.tabs.len()..MAX_TABS {
        app.ensure_tab(std::path::PathBuf::from(format!("Limit{index}"))).unwrap();
    }
    assert_eq!(app.ensure_tab("Alpha".into()), Some(0), "an open repository is still found");
    let tree = |app: &mut Workspace, events| crate::workspace_interaction_tests::accessibility(&ctx, app, events);
    let node = |tree: &egui::accesskit::TreeUpdate, key: &str| {
        tree.nodes.iter().find(|(_, n)| n.label() == Some(text(key).as_str()) && n.bounds().is_some()).map(|(_, n)| n.clone())
    };
    tree(&mut app, vec![]);
    let file = sidebar_point(&ctx, &mut app, &text("FileMenu")).unwrap().0;
    for event in [egui::Event::PointerMoved(file), button(file, true), button(file, false)] {
        tree(&mut app, vec![event]);
    }
    let menu = tree(&mut app, vec![]);
    let open = node(&menu, "OpenRepository").expect("File → Open…");
    assert!(open.is_disabled(), "Open… waits for a free tab");
    assert!(node(&menu, "NewRepository").unwrap().is_disabled());
    let close = node(&menu, "CloseTab").unwrap();
    assert_eq!(close.keyboard_shortcut(), Some(ctx.format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::CTRL, egui::Key::W)).as_str()));
    let view = sidebar_point(&ctx, &mut app, &text("ViewMenu")).unwrap().0;
    // Hovering View switches the open menu to it.
    tree(&mut app, vec![egui::Event::PointerMoved(view)]);
    let menu = tree(&mut app, vec![]);
    let refresh = node(&menu, "RefreshRepository").expect("View → Refresh");
    assert_eq!(refresh.keyboard_shortcut(), Some(ctx.format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F5)).as_str()));
    tree(&mut app, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);

    // The picker's result arrives as any other new tab would open: refused, with the notice.
    app.begin_repository_picker(&ctx, || Some(std::path::PathBuf::from("Beyond")));
    let start = std::time::Instant::now();
    while app.repository_picker.is_some() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "the picker thread answers");
        app.receive(&ctx);
    }
    assert_eq!(app.tabs.len(), MAX_TABS);
    assert!(!app.tabs.iter().any(|tab| tab.path.ends_with("Beyond")));
    assert_eq!(app.errors.current(), Some(text("TooManyRepositories").as_str()));
}
