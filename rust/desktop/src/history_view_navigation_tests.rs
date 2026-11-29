//! History keyboard, paging and scrolling: Home, arrows, page edges and bounded page views.
use super::*;
use super::tests::{Fixture, click_label, page, paint, position, wait};
use crate::workspace_interaction_tests::frame;
use std::{fs, time::Duration};

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interrupted_page_and_locate_keep_the_visible_history_available() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let visible = app.tabs[0].page.as_ref().unwrap().entries[0].commit.hash.clone();
    let target = fixture.command(&["rev-parse", "HEAD~400"], &[]);
    let (started, fail) = crate::history_cache::tests::hold_failed_read(fixture.root.clone());
    app.page(true, &ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    fail.send(()).unwrap();
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.stale);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().entries[0].commit.hash, visible);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("RustHistoryWorkerFailed").as_str()));

    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.stale);
    let (started, fail) = crate::history_cache::tests::hold_failed_read(fixture.root.clone());
    app.locate(target.clone(), &ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    fail.send(()).unwrap();
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().entries[0].commit.hash, visible);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("RustHistoryWorkerFailed").as_str()));
    app.locate(target.clone(), &ctx);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].selected.as_deref(), Some(target.as_str()));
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
    for older in [false, true] {
        if older {
            page(&mut app, &ctx, true);
            assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
        }
        position(&mut app, &ctx, 42, egui::vec2(0., 920.));
        focus_visible_row(&mut app);
        position(&mut app, &ctx, 42, egui::vec2(0., 1800.));
        paint(&mut app, &ctx, vec![home(true)]);
        wait(&mut app, &ctx);
        paint(&mut app, &ctx, vec![home(false)]);
        assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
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
    let second_tab = app.ensure_tab(second.root.clone());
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
        tab.page
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .position(|entry| Some(&entry.commit.hash) == tab.selected.as_ref())
            .unwrap()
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

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn scrolling_across_page_edges_returns_to_the_first_history_page() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let wheel = |delta| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., delta),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    position(&mut app, &ctx, 199, egui::vec2(0., 4600.));
    paint(&mut app, &ctx, vec![egui::Event::PointerMoved(egui::pos2(600., 260.))]);
    paint(&mut app, &ctx, vec![wheel(-1.)]);
    assert!(app.tabs[0].loading, "scrolling past the last row requests an older page");
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    assert!(app.tabs[0].view.offset.y < 40., "the next page opens near its first row");

    paint(&mut app, &ctx, vec![wheel(4.)]);
    assert!(app.tabs[0].loading, "scrolling above row 201 requests the first page");
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
    assert!(app.tabs[0].view.offset.y > 3000.);

    page(&mut app, &ctx, true);
    position(&mut app, &ctx, 0, egui::Vec2::ZERO);
    app.tabs[0].view.stale = true;
    paint(&mut app, &ctx, vec![wheel(1.)]);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refresh_and_keyboard_pages_preserve_real_selection_scroll_and_row_allocation() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let config = fs::read(fixture.root.join(".git/config")).unwrap();
    let head = fixture.command(&["rev-parse", "HEAD"], &[]);
    assert!(!fixture.root.join(".git/index").exists());
    app.settings.set("SidebarWidth", serde_json::json!(420.));
    app.settings
        .set("RustSidebarRatio", serde_json::json!(0.46));
    paint(&mut app, &ctx, vec![]);
    let first = position(&mut app, &ctx, 34, egui::vec2(20., 700.));
    page(&mut app, &ctx, true);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    let second = position(&mut app, &ctx, 52, egui::vec2(30., 1100.));
    assert!(second.1.y > 1000., "{second:?}");
    assert!(
        first.1.x > 0. && second.1.x > 0.,
        "horizontal offsets: {first:?}, {second:?}"
    );
    let allocation = app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize;
    paint(
        &mut app,
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::F5,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(app.tabs[0].loading);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize,
        allocation
    );
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        second
    );
    assert_eq!(app.tabs[0].previous.len(), 1);
    page(&mut app, &ctx, true);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 400);
    page(&mut app, &ctx, false);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        second
    );
    page(&mut app, &ctx, false);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        first
    );
    page(&mut app, &ctx, true);
    click_label(&mut app, &ctx, "View");
    // The menu item's accessible name includes its shortcut text.
    let first_page = format!("{} {}", strings::text("FirstHistoryPage"), strings::text("HistoryFirstShortcut"));
    click_label(&mut app, &ctx, &first_page);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        first
    );
    assert_eq!(fs::read(fixture.root.join(".git/config")).unwrap(), config);
    assert_eq!(fixture.command(&["rev-parse", "HEAD"], &[]), head);
    assert!(!fixture.root.join(".git/index").exists());
}

#[test]
fn page_views_and_backward_cursors_are_bounded_without_total_history_ceiling() {
    let mut state = State::default();
    let mut cursors = Vec::new();
    for index in 0..140 {
        let cursor = Cursor {
            offset: index * 200,
            ..Default::default()
        };
        let page = Page {
            entries: vec![],
            cursor: cursor.clone(),
            next: None,
        };
        state.remember(Some(&page), &None);
        push_cursor(&mut cursors, cursor);
    }
    assert_eq!(cursors.len(), 128);
    assert_eq!(state.views.len(), 128);
    assert_eq!(cursors[0].offset, 12 * 200);
    assert_eq!(cursors.last().unwrap().offset, 139 * 200);
}
