use super::*;
use crate::history_view::tests::{Fixture, click_label, paint, wait};
use crate::workspace_interaction_tests::{accessibility, workspace};

/// Presses and releases `key` in two frames, as a person would.
fn press(app: &mut Workspace, ctx: &egui::Context, key: egui::Key, modifiers: egui::Modifiers) {
    for (pressed, modifiers) in [(true, modifiers), (false, egui::Modifiers::NONE)] {
        paint(app, ctx, vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers },
        ]);
    }
}

fn labels(ctx: &egui::Context, app: &mut Workspace) -> Vec<String> {
    accessibility(ctx, app, vec![])
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
        .collect()
}

const BAR: [&str; 7] = ["History filter", "Branch filter", "Author", "Message", "Path", "Clear filter", "Close filter"];

/// One frame's History list top and the bottom of the bar's Message field, if shown.
fn layout(ctx: &egui::Context, app: &mut Workspace, events: Vec<egui::Event>) -> (f64, Option<f64>, Vec<String>) {
    let tree = accessibility(ctx, app, events);
    let bounds = |label: &str| {
        tree.nodes.iter().find(|(_, node)| node.label() == Some(label)).and_then(|(_, node)| node.bounds())
    };
    let list = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == egui::accesskit::Role::List)
        .and_then(|(_, node)| node.bounds())
        .expect("History list");
    let names = tree.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect();
    (list.y0, bounds("Message").map(|field| field.y1), names)
}

fn pin_animations(reduced: bool) {
    crate::header_status::REDUCED_MOTION.with(|setting| setting.set(Some(reduced)));
}

#[test]
fn ctrl_f_slides_the_hidden_bar_down_and_escape_slides_it_away() {
    pin_animations(false);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let tab = app.tabs[app.selected].id;
    let (top, field, names) = layout(&ctx, &mut app, vec![]);
    assert!(field.is_none() && !BAR.iter().any(|name| names.iter().any(|label| label == name)), "{names:?}");
    assert_eq!(layout(&ctx, &mut app, vec![]).0, top, "a closed bar takes no space");

    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(field_id(tab, "message")));
    // Each frame is 1/60 s; the slide pushes the list down over several of them.
    let mut tops = vec![];
    let (end, bottom, names) = loop {
        let (now, field, names) = layout(&ctx, &mut app, vec![]);
        if tops.last() == Some(&now) {
            break (now, field.unwrap(), names);
        }
        tops.push(now);
        assert!(tops.len() < 30, "the slide never settled: {tops:?}");
    };
    assert!(tops.len() >= 4 && tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
    assert!(tops[0] > top && end >= bottom, "list {end} starts below the bar {bottom}");
    for name in BAR {
        assert!(names.iter().any(|label| label == name), "{name} in {names:?}");
    }

    // Ctrl+F while open only focuses Message again.
    paint(&mut app, &ctx, vec![egui::Event::Text("fix".into())]);
    let state = &app.tabs[app.selected].view.filter;
    assert_eq!(state.message, "fix");
    assert!(state.pending(std::path::Path::new("Bravo")) && !state.filtered());
    ctx.memory_mut(|memory| memory.surrender_focus(field_id(tab, "message")));
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(field_id(tab, "message")));
    assert_eq!(layout(&ctx, &mut app, vec![]).0, end);

    // Esc in the bar closes it, clears the filter and gives the list focus.
    press(&mut app, &ctx, egui::Key::Escape, egui::Modifiers::NONE);
    let state = &app.tabs[app.selected].view.filter;
    assert!(!state.open && state.message.is_empty() && !state.pending(std::path::Path::new("Bravo")));
    assert_ne!(ctx.memory(|memory| memory.focused()), Some(field_id(tab, "message")));
    let mut tops = vec![];
    while tops.last() != Some(&top) {
        tops.push(layout(&ctx, &mut app, vec![]).0);
        assert!(tops.len() < 30, "the bar never closed: {tops:?}");
    }
    assert!(tops.len() >= 3 && tops.windows(2).all(|pair| pair[0] > pair[1]), "{tops:?}");
    let names = layout(&ctx, &mut app, vec![]).2;
    assert!(!BAR.iter().any(|name| names.iter().any(|label| label == name)), "{names:?}");
}

/// Clicks the node named `name`, as a pointer would.
fn click_named(app: &mut Workspace, ctx: &egui::Context, name: &str) -> (f64, Option<f64>, Vec<String>) {
    let tree = accessibility(ctx, app, vec![]);
    let bounds = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(name))
        .and_then(|(_, node)| node.bounds())
        .unwrap_or_else(|| panic!("missing {name}"));
    let pos = egui::pos2(((bounds.x0 + bounds.x1) / 2.) as f32, ((bounds.y0 + bounds.y1) / 2.) as f32);
    paint(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    paint(app, ctx, vec![crate::workspace_interaction_tests::button(pos, true)]);
    // The release frame's layout.
    layout(ctx, app, vec![crate::workspace_interaction_tests::button(pos, false)])
}

#[test]
fn repository_filter_and_close_button_switch_the_bar_at_once_per_tab() {
    pin_animations(true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let tab = app.tabs[app.selected].id;
    let (top, ..) = layout(&ctx, &mut app, vec![]);
    click_named(&mut app, &ctx, &strings::text("RepositoryMenu"));
    let tree = accessibility(&ctx, &mut app, vec![]);
    let item = tree
        .nodes
        .iter()
        .find_map(|(_, node)| node.label().filter(|label| label.starts_with("Filter")))
        .unwrap()
        .to_owned();
    assert!(item.starts_with(&strings::text("RepositoryFilter")));
    // The click's own frame shows the whole bar; with animations off nothing slides.
    let (opened, bottom, _) = click_named(&mut app, &ctx, &item);
    assert!(app.tabs[app.selected].view.filter.open);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(field_id(tab, "message")));
    assert!(opened >= bottom.unwrap() && opened > top);
    assert_eq!(layout(&ctx, &mut app, vec![]).0, opened);
    paint(&mut app, &ctx, vec![egui::Event::Text("fix".into())]);

    // Open or closed belongs to the tab.
    let first = app.selected;
    app.selected = (first + 1) % app.tabs.len();
    let (_, field, _) = layout(&ctx, &mut app, vec![]);
    assert!(field.is_none() && !app.tabs[app.selected].view.filter.open);
    app.selected = first;
    assert_eq!(layout(&ctx, &mut app, vec![]).0, opened);

    click_named(&mut app, &ctx, "Close filter");
    let state = &app.tabs[first].view.filter;
    assert!(!state.open && state.message.is_empty() && state.wanted(&app.tabs[first].path).is_none());
    // Gone from the first frame after the click.
    let (closed, field, _) = layout(&ctx, &mut app, vec![]);
    assert!(field.is_none() && closed == top);
}

#[test]
fn read_results_settle_the_filter_state() {
    let root = std::path::Path::new(r"C:\repo");
    let mut state = State { message: "x".into(), ..State::default() };
    let wanted = state.wanted(root);
    state.reading = true;
    state.requested = wanted.clone();
    state.read_failed();
    assert!(!state.pending(root), "a failed filter is not retried until edited");
    state.edited();
    assert!(state.pending(root));
    state.reading = true;
    state.requested = wanted.clone();
    state.loaded();
    assert_eq!((state.applied(), state.pending(root)), (wanted.as_ref(), false));
    state.clear();
    assert!(state.pending(root) && state.filtered());
    state.forget();
    assert!(!state.pending(root) && !state.filtered());
}

/// Types into the focused filter field and waits until its rows are listed.
fn filter(app: &mut Workspace, ctx: &egui::Context, events: Vec<egui::Event>) {
    paint(app, ctx, events);
    settle(app, ctx);
}

fn settle(app: &mut Workspace, ctx: &egui::Context) {
    let start = std::time::Instant::now();
    loop {
        app.receive(ctx);
        paint(app, ctx, vec![]);
        let tab = &app.tabs[0];
        if !tab.loading
            && !tab.view.filter.pending(&tab.path)
            && !tab.rows.as_ref().is_some_and(|rows| rows.streaming)
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "filter did not settle");
        thread::sleep(Duration::from_millis(10));
    }
}

fn subjects(app: &Workspace) -> Vec<String> {
    let rows = &app.tabs[0].rows.as_ref().unwrap().index;
    (0..rows.len()).map(|row| rows.subject(row).to_owned()).collect()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn typed_filters_stream_cancel_on_retype_and_clear_back_to_all_commits() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let all = subjects(&app);
    let kept = app.tabs[0].rows.as_ref().unwrap().hash(5).unwrap();
    app.tabs[0].selected = Some(kept.clone());
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    filter(&mut app, &ctx, vec![egui::Event::Text("COMMIT 60".into())]);
    let expected = (600..=609).rev().chain([60]).map(|n| format!("Commit {n}")).collect::<Vec<_>>();
    assert_eq!(subjects(&app), expected);
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&kept), "a listed selection stays selected");
    assert!(labels(&ctx, &mut app).iter().any(|label| label == "Filtered commits"));

    // Retyping while a read runs cancels it; only the newest filter's rows show.
    let worktree = app.tabs[0].history.as_ref().unwrap().snapshot.worktree.clone();
    let (started, release) = history_cache::tests::hold_read(worktree);
    press(&mut app, &ctx, egui::Key::Backspace, egui::Modifiers::NONE);
    let start = std::time::Instant::now();
    while started.try_recv().is_err() {
        assert!(start.elapsed() < Duration::from_secs(20), "held read did not start");
        paint(&mut app, &ctx, vec![]);
        thread::sleep(Duration::from_millis(10));
    }
    let superseded = app.tabs[0].view.filter.cancel.clone();
    paint(&mut app, &ctx, vec![egui::Event::Text("05".into())]);
    assert!(superseded.is_cancelled());
    release.send(()).unwrap();
    settle(&mut app, &ctx);
    assert_eq!(subjects(&app), ["Commit 605"]);

    // A filter matching more than the first screen streams every match.
    for _ in 0.."COMMIT 605".len() {
        press(&mut app, &ctx, egui::Key::Backspace, egui::Modifiers::NONE);
    }
    filter(&mut app, &ctx, vec![egui::Event::Text("Commit".into())]);
    let rows = &app.tabs[0].rows.as_ref().unwrap().index;
    assert!(app.tabs[0].view.filter.filtered() && rows.complete() && rows.len() == 610);
    assert!(rows.entries(300..340).iter().all(|entry| entry.graph.node == 0 && entry.graph.lines.is_empty()));

    // An empty result offers Clear, which shows All Commits again.
    filter(&mut app, &ctx, vec![egui::Event::Text(" no such text".into())]);
    assert!(subjects(&app).is_empty());
    assert!(labels(&ctx, &mut app).iter().any(|label| label == "No commits match"));
    click_label(&mut app, &ctx, "Clear");
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].view.filter.filtered());
    assert_eq!(subjects(&app), all);

    // Closing the bar clears its filter back to All Commits.
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    filter(&mut app, &ctx, vec![egui::Event::Text("Commit 7".into())]);
    assert!(app.tabs[0].view.filter.filtered());
    click_label(&mut app, &ctx, "Close filter");
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].view.filter.filtered() && !app.tabs[0].view.filter.open);
    assert_eq!(subjects(&app), all);

    // Finding a commit the filter hides clears the filter.
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    filter(&mut app, &ctx, vec![egui::Event::Text("Commit 1".into())]);
    assert!(app.tabs[0].view.filter.filtered());
    let hidden = fixture.command(&["rev-parse", "main~310"], b"");
    app.locate(hidden.clone(), &ctx);
    wait(&mut app, &ctx);
    let state = &app.tabs[0].view.filter;
    assert!(!state.filtered() && !state.open && state.message.is_empty());
    assert_eq!(app.tabs[0].selected, Some(hidden));
}
