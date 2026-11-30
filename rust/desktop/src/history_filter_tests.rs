use super::*;
use crate::history_view::tests::{Fixture, click_label, page, paint, wait};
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

#[test]
fn ctrl_f_focuses_the_named_filter_fields_and_escape_clears_them() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let tab = app.tabs[app.selected].id;
    let names = labels(&ctx, &mut app);
    for name in ["Branch filter", "Author", "Message", "Path", "Clear filter", "All Commits"] {
        assert!(names.iter().any(|label| label == name), "{name} in {names:?}");
    }
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(field_id(tab, "message")));
    paint(&mut app, &ctx, vec![egui::Event::Text("fix".into())]);
    let state = &app.tabs[app.selected].view.filter;
    assert_eq!(state.message, "fix");
    assert!(state.pending(std::path::Path::new("Bravo")) && !state.filtered());
    press(&mut app, &ctx, egui::Key::Escape, egui::Modifiers::NONE);
    let state = &app.tabs[app.selected].view.filter;
    assert!(state.message.is_empty() && !state.pending(std::path::Path::new("Bravo")));
    assert_ne!(ctx.memory(|memory| memory.focused()), Some(field_id(tab, "message")));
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

/// Types into the focused filter field and waits until its page is shown.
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
        if !tab.loading && !tab.view.filter.pending(&tab.path) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "filter did not settle");
        thread::sleep(Duration::from_millis(10));
    }
}

fn subjects(app: &Workspace) -> Vec<String> {
    app.tabs[0].page.as_ref().unwrap().entries.iter().map(|entry| entry.commit.subject().to_owned()).collect()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn typed_filters_page_cancel_on_retype_and_clear_back_to_all_commits() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let all = subjects(&app);
    let kept = app.tabs[0].page.as_ref().unwrap().entries[5].commit.hash.clone();
    app.tabs[0].selected = Some(kept.clone());
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    filter(&mut app, &ctx, vec![egui::Event::Text("COMMIT 60".into())]);
    let expected = (600..=609).rev().chain([60]).map(|n| format!("Commit {n}")).collect::<Vec<_>>();
    assert_eq!(subjects(&app), expected);
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&kept), "a listed selection stays selected");
    assert!(labels(&ctx, &mut app).iter().any(|label| label == "Filtered commits"));

    // Retyping while a read runs cancels it; only the newest filter's page shows.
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

    // Paging past 200 rows keeps the filter.
    for _ in 0.."COMMIT 605".len() {
        press(&mut app, &ctx, egui::Key::Backspace, egui::Modifiers::NONE);
    }
    filter(&mut app, &ctx, vec![egui::Event::Text("Commit".into())]);
    assert!(app.tabs[0].view.filter.filtered() && app.tabs[0].page.as_ref().unwrap().next.is_some());
    page(&mut app, &ctx, true);
    let second = app.tabs[0].page.as_ref().unwrap();
    assert_eq!((second.cursor.offset, second.entries.len()), (200, 200));
    assert!(second.entries.iter().all(|entry| entry.graph.node == 0 && entry.graph.lines.is_empty()));

    // An empty result offers Clear, which shows All Commits again.
    filter(&mut app, &ctx, vec![egui::Event::Text(" no such text".into())]);
    assert!(subjects(&app).is_empty());
    assert!(labels(&ctx, &mut app).iter().any(|label| label == "No commits match"));
    click_label(&mut app, &ctx, "Clear");
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].view.filter.filtered());
    assert_eq!(subjects(&app), all);

    // Finding a commit the filter hides clears the filter.
    press(&mut app, &ctx, egui::Key::F, egui::Modifiers::CTRL);
    filter(&mut app, &ctx, vec![egui::Event::Text("Commit 1".into())]);
    assert!(app.tabs[0].view.filter.filtered());
    let hidden = fixture.command(&["rev-parse", "main~310"], b"");
    app.locate(hidden.clone(), &ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.filter.filtered() && app.tabs[0].view.filter.message.is_empty());
    assert_eq!(app.tabs[0].selected, Some(hidden));
}
