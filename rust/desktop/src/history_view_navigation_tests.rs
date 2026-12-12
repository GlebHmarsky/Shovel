//! History keyboard and scrolling over one continuous list: Home, arrows,
//! rows reserved for the whole history, and placeholders until rows arrive.
use super::*;
use super::tests::{Fixture, click_label, paint, position, wait};
use crate::workspace_interaction_tests::frame;
use std::time::Duration;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interrupted_refresh_keeps_rows_and_locate_reaches_deep_commits() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let visible = app.tabs[0].rows.as_ref().unwrap().first_hash();
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().len(), 610, "the whole history is listed");
    let target = fixture.command(&["rev-parse", "HEAD~400"], &[]);
    let (started, fail) = crate::history_cache::tests::hold_failed_read(fixture.root.clone());
    app.refresh(&ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    fail.send(()).unwrap();
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.stale);
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().first_hash(), visible);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("RustHistoryWorkerFailed").as_str()));

    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.stale);
    // A commit 400 rows down is selected and scrolled to without another read.
    app.locate(target.clone(), &ctx);
    assert!(!app.tabs[0].loading && app.tabs[0].locating.is_none());
    assert_eq!(app.tabs[0].selected.as_deref(), Some(target.as_str()));
    assert!(app.tabs[0].scroll_selected);
    paint(&mut app, &ctx, vec![]);
    assert!(app.tabs[0].view.offset.y > 390. * history_row::HEIGHT, "{:?}", app.tabs[0].view.offset);
    assert!(app.tabs[0].error.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn home_returns_focused_history_to_the_newest_row() {
    use eframe::App;
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let latest = app.tabs[0].selected.clone();
    let focus_visible_row = |app: &mut Workspace| {
        let hash = app.tabs[0].selected.clone().unwrap();
        let out = frame(&ctx, app, vec![]);
        let label = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                node.label().filter(|label| {
                    node.role() == egui::Role::Button
                        && node.bounds().is_some()
                        && label.contains(&hash)
                })
            })
            .map(str::to_owned);
        out.drop_without_applying_deltas();
        let label = label.unwrap_or_else(|| panic!("missing visible commit {hash}"));
        click_label(app, &ctx, &label);
    };
    let home = |pressed| egui::Event::Key {
        key: egui::Key::Home,
        physical_key: Some(egui::Key::Home),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Home works the same from near the top and from far down the list.
    for (row, top) in [(42, 920.), (452, 452. * history_row::HEIGHT)] {
        position(&mut app, &ctx, row, egui::vec2(0., top));
        focus_visible_row(&mut app);
        position(&mut app, &ctx, row, egui::vec2(0., top + 880.));
        paint(&mut app, &ctx, vec![home(true)]);
        assert!(!app.tabs[0].loading, "Home reads nothing");
        paint(&mut app, &ctx, vec![home(false)]);
        assert_eq!(app.tabs[0].view.offset.y, 0.);
        assert_eq!(app.tabs[0].selected, latest);
    }

    position(&mut app, &ctx, 18, egui::vec2(0., 400.));
    let mut field = String::from("body");
    let search = egui::Id::unique("outside-history");
    for events in [vec![], vec![home(true), egui::Event::Text("*".into())]] {
        let focus = events.is_empty();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("outside-history").show(ui, |ui| {
                    let edit = egui::TextEdit::singleline(&mut field).id(search).show(ui);
                    if focus {
                        edit.response.request_focus();
                    }
                });
                app.ui(ui, &mut eframe::Frame::_new_kittest());
            },
        )
        .drop_without_applying_deltas();
    }
    assert_eq!(field, "*body");
    assert!(app.tabs[0].view.offset.y > 300.);
    assert_ne!(app.tabs[0].selected, latest);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_arrows_activate_commits_and_keep_focus_between_repositories() {
    use eframe::App;
    let first = Fixture::new();
    let second = Fixture::new();
    second.command(
        &["commit", "--allow-empty", "-m", "Second repository tip"],
        &[],
    );
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = first.app(&ctx);
    let second_tab = app.ensure_tab(second.root.clone()).unwrap();
    let key = |key, pressed, repeat| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat,
        modifiers: egui::Modifiers::NONE,
    };
    let arrow = |app: &mut Workspace, key_code| {
        paint(app, &ctx, vec![key(key_code, true, false)]);
        paint(app, &ctx, vec![key(key_code, false, false)]);
    };
    let selected = |app: &Workspace| {
        let tab = &app.tabs[app.selected];
        tab.rows.as_ref().unwrap().position(tab.selected.as_ref().unwrap()).unwrap()
    };
    paint(&mut app, &ctx, vec![]);
    assert_eq!(selected(&app), 0);
    arrow(&mut app, egui::Key::ArrowDown);
    assert_eq!(selected(&app), 1);
    assert_eq!(
        app.tabs[0].comparison.as_ref().unwrap().selected_hash(),
        app.tabs[0].selected.as_deref(),
    );
    arrow(&mut app, egui::Key::ArrowUp);
    assert_eq!(selected(&app), 0);
    paint(
        &mut app,
        &ctx,
        (0..34)
            .map(|i| key(egui::Key::ArrowDown, true, i > 0))
            .collect(),
    );
    paint(
        &mut app,
        &ctx,
        vec![key(egui::Key::ArrowDown, false, false)],
    );
    assert_eq!(selected(&app), 34);
    let first_offset = app.tabs[0].view.offset;
    assert!(first_offset.y > 300.);

    arrow(&mut app, egui::Key::ArrowRight);
    assert_eq!(app.selected, second_tab);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(selected(&app), 0);
    arrow(&mut app, egui::Key::ArrowRight);
    assert_eq!(app.selected, second_tab);
    arrow(&mut app, egui::Key::ArrowDown);
    assert_eq!(selected(&app), 1);
    arrow(&mut app, egui::Key::ArrowLeft);
    assert_eq!(app.selected, 0);
    assert_eq!(selected(&app), 34);
    assert_eq!(app.tabs[0].view.offset, first_offset);
    arrow(&mut app, egui::Key::ArrowUp);
    assert_eq!(selected(&app), 33);

    let mut field = String::from("ab");
    for events in [
        vec![],
        vec![
            key(egui::Key::ArrowLeft, true, false),
            egui::Event::Text("*".into()),
        ],
    ] {
        let focus = events.is_empty();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("history-arrow-text").show(ui, |ui| {
                    let mut edit = egui::TextEdit::singleline(&mut field).show(ui);
                    if focus {
                        edit.response.request_focus();
                        let end = egui::text::CCursor::new(2);
                        edit.state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(end)));
                        edit.state.store(ui.ctx(), edit.response.id);
                    }
                });
                app.ui(ui, &mut eframe::Frame::_new_kittest());
            },
        )
        .drop_without_applying_deltas();
    }
    assert_eq!(field, "a*b");
    assert_eq!(app.selected, 0);
    assert_eq!(selected(&app), 33);
}

/// Rows that only the first screen has arrived for, with the rest of a
/// 5,000-row history still streaming.
fn streaming_tab(app: &mut Workspace) {
    let base = chrono::DateTime::parse_from_rfc3339("2026-01-02T03:04:05+00:00").unwrap();
    let hash = |n: usize| format!("{n:08x}{}", "c".repeat(32));
    let commits = (0..201)
        .map(|n| shovel_core::git::Commit {
            hash: hash(n),
            parents: vec![hash(n + 1)],
            author: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            authored: base,
            committer: "Fixture".into(),
            committer_email: "fixture@example.invalid".into(),
            committed: base,
            message: format!("Streamed {n}"),
        })
        .collect::<Vec<_>>();
    let mut index = HistoryIndex::from_commits(&commits, &[]).unwrap();
    index = index.first_screen(200);
    assert!(!index.complete());
    let id = app.next_id;
    app.selected = app.ensure_tab(std::env::temp_dir().join("shovel-streaming-fixture")).unwrap();
    let tab = app.tabs.iter_mut().find(|tab| tab.id == id).unwrap();
    let mut rows = crate::history_rows::Rows::new(index, 7, Cancellation::default());
    rows.expected = Some(5000);
    tab.rows = Some(rows);
    tab.selected = Some(hash(0));
}

#[test]
fn the_list_reserves_every_counted_row_and_draws_placeholders_until_they_stream_in() {
    let ctx = egui::Context::default();
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    streaming_tab(&mut app);
    paint(&mut app, &ctx, vec![]);
    let notice = app.tabs[0].history_notice(&ctx);
    assert!(notice.contains("200") && notice.contains("5,000"), "{notice}");
    // Scrolled near the end: the list is tall enough for all 5,000 rows.
    let bottom = 4990. * history_row::HEIGHT;
    app.tabs[0].view.restore_offset = Some(egui::vec2(0., bottom));
    paint(&mut app, &ctx, vec![]);
    assert!(app.tabs[0].view.offset.y > bottom - 600., "{:?}", app.tabs[0].view.offset);
    let output = frame(&ctx, &mut app, vec![]);
    let repaint = output.viewport_output.values().any(|viewport| viewport.repaint_delay < Duration::from_secs(1));
    output.drop_without_applying_deltas();
    assert!(repaint, "placeholders on screen keep painting until their rows arrive");

    // The stream's end makes the list exactly as long as its rows.
    let generation = app.tabs[0].rows.as_ref().unwrap().stream;
    let id = app.tabs[0].id;
    app.sender.send(Event::RowsDone(id, generation, Ok(()))).unwrap();
    app.receive(&ctx);
    let rows = app.tabs[0].rows.as_ref().unwrap();
    assert!(!rows.streaming && rows.total() == 200);
    paint(&mut app, &ctx, vec![]);
    assert!(app.tabs[0].view.offset.y < 200. * history_row::HEIGHT);
    assert!(app.tabs[0].history_notice(&ctx).contains("200"));
}
