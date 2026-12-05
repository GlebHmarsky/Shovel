use super::*;
use crate::workspace_interaction_tests::workspace;
use shovel_core::{history_index::HistoryIndex, scheduler::Lane};
use std::time::{Duration, Instant};

/// Gives tab `index` a complete 610-row history owned by repository `fingerprint`.
fn load(app: &mut Workspace, index: usize, fingerprint: &str) {
    let base = chrono::DateTime::parse_from_rfc3339("2026-01-02T03:04:05+00:00").unwrap();
    let hash = |n: usize| format!("{n:08x}{fingerprint}{}", "d".repeat(30));
    let commits = (0..610)
        .map(|n| shovel_core::git::Commit {
            hash: hash(n),
            parents: if n + 1 < 610 { vec![hash(n + 1)] } else { vec![] },
            author: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            authored: base,
            committer: "Fixture".into(),
            committer_email: "fixture@example.invalid".into(),
            committed: base,
            message: format!("Commit {n}"),
        })
        .collect::<Vec<_>>();
    let mut rows = HistoryIndex::from_commits(&commits, &[]).unwrap();
    rows.set_complete();
    let tab = &mut app.tabs[index];
    let path = tab.path.to_string_lossy().into_owned();
    tab.owner_snapshot = Some(
        serde_json::from_value(serde_json::json!({
            "identity": {"root": path, "git": path, "common": path, "fingerprint": fingerprint},
            "worktree": path, "git_directory": path, "common_directory": path,
            "branch": null, "head": null, "upstream": null, "remotes": [], "operations": [],
            "shallow": false, "fingerprint": fingerprint, "references": [],
        }))
        .unwrap(),
    );
    tab.rows = Some(crate::history_rows::Rows::fixed(rows));
    tab.selected = Some(hash(400));
    tab.view.offset = egui::vec2(0., 300. * crate::history_row::HEIGHT);
    tab.estimate_cache();
}

fn rows(app: &Workspace, index: usize) -> usize {
    app.tabs[index].rows.as_ref().unwrap().len()
}

#[test]
fn a_left_tab_keeps_its_history_until_it_turns_idle_and_then_keeps_its_first_screen() {
    let ctx = egui::Context::default();
    let mut app = workspace();
    for index in 0..3 {
        load(&mut app, index, &format!("{index:02}"));
    }
    let shown = app.tabs[1].selected.clone();
    let full = app.tabs[1].rows.as_ref().unwrap().index.clone();
    let left = Instant::now();
    app.select_tab(0, &ctx);
    assert_eq!(app.tabs[1].view.tier, Tier::Recent);
    assert_eq!(rows(&app, 1), 610, "a recently used tab keeps its whole index");

    app.update_tab_memory(left + RECENT_FOR - Duration::from_secs(1), &ctx);
    assert_eq!((app.tabs[1].view.tier, rows(&app, 1)), (Tier::Recent, 610));

    app.update_tab_memory(left + RECENT_FOR + Duration::from_secs(1), &ctx);
    let tab = &app.tabs[1];
    assert_eq!((tab.view.tier, rows(&app, 1)), (Tier::Idle, FIRST_ROWS));
    assert!(tab.view.stale, "the rest is read again once the tab is shown");
    assert_eq!(tab.selected, shown, "the selection survives the cut");
    let (anchor, _) = tab.view.anchor.clone().unwrap();
    assert!(anchor.starts_with("0000012c"), "the view returns to row 300: {anchor}");
    assert!(tab.view.bytes < app.tabs[0].view.bytes / 2);
    assert!(app.operations.titles().contains(&strings::text("ActivityTabMemory")));
    assert_eq!(tab.rows.as_ref().unwrap().total(), 610, "the list keeps its size");

    // Shown again, the first screen is there at once and the tab is Active. The
    // view paints placeholders at its own position, not the top rows.
    app.select_tab(1, &ctx);
    assert_eq!((app.tabs[1].view.tier, rows(&app, 1)), (Tier::Active, FIRST_ROWS));
    let deep = 300. * crate::history_row::HEIGHT;
    crate::history_view::tests::paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[1].view.offset.y, deep);

    // The reload's first rows and then the rest replace the snapshot in place.
    let history = shovel_core::git::History { snapshot: app.tabs[1].owner_snapshot.clone().unwrap(), stashes: vec![] };
    let read = crate::history_view::Read::Rows(Box::new(history), Box::new(full.first_screen(FIRST_ROWS)), None);
    app.tabs[1].publish_history(read, false);
    crate::history_view::tests::paint(&mut app, &ctx, vec![]);
    assert!(app.tabs[1].rows.as_ref().unwrap().streaming);
    assert_eq!((app.tabs[1].view.offset.y, rows(&app, 1)), (deep, FIRST_ROWS));
    let tab = &mut app.tabs[1];
    let listed = tab.rows.as_mut().unwrap();
    listed.index = full;
    listed.finish(Ok(()));
    tab.rows_arrived();
    crate::history_view::tests::paint(&mut app, &ctx, vec![]);
    assert_eq!((app.tabs[1].view.offset.y, rows(&app, 1)), (deep, 610));
    assert_eq!(app.tabs[1].selected, shown, "the selection is listed again");
}

#[test]
fn over_budget_the_least_recently_used_tab_goes_idle_unless_accepted_work_needs_it() {
    let ctx = egui::Context::default();
    let mut app = workspace();
    for index in 0..3 {
        load(&mut app, index, &format!("{index:02}"));
    }
    app.tabs.push(crate::workspace_interaction_tests::workspace().tabs.remove(0));
    app.tabs[3].id = 9;
    app.tabs[3].path = PathBuf::from("Delta");
    load(&mut app, 3, "03");
    app.selected = 0;
    let now = Instant::now();
    for (index, age) in [(1, 30), (2, 20), (3, 10)] {
        let tab = &mut app.tabs[index];
        tab.view.tier = Tier::Recent;
        tab.view.last_use = Some(now - Duration::from_secs(age));
        tab.view.bytes = BACKGROUND_BYTES / 5 * 2;
    }
    // Bravo, the least recently used, has an accepted request waiting.
    let (held, _) = app.scheduler.reserve("01".into(), "01".into(), "held".into(), Lane::WorkingCopy, |_| {});

    app.update_tab_memory(now, &ctx);
    let tiers: Vec<_> = (1..4).map(|index| (app.tabs[index].view.tier, rows(&app, index))).collect();
    assert_eq!(tiers, [(Tier::Recent, 610), (Tier::Idle, FIRST_ROWS), (Tier::Recent, 610)]);

    // Past the timeout it still keeps its rows while the request waits.
    app.update_tab_memory(now + RECENT_FOR, &ctx);
    assert_eq!((app.tabs[1].view.tier, rows(&app, 1)), (Tier::Recent, 610));
    assert_eq!(app.tabs[3].view.tier, Tier::Idle);
    assert!(app.scheduler.fail_reserved(held));
    app.update_tab_memory(now + RECENT_FOR, &ctx);
    assert_eq!((app.tabs[1].view.tier, rows(&app, 1)), (Tier::Idle, FIRST_ROWS));
}

/// A refresh whose refs changed lists its rows again from the top. Scrolled
/// to row 300 with row 400 selected, the rows in view and the selected
/// commit stay drawn from the old listing until the new stream reaches them.
#[test]
fn a_refresh_keeps_the_rows_in_view_and_the_selected_commit_until_the_stream_reaches_them() {
    let ctx = egui::Context::default();
    let mut app = workspace();
    load(&mut app, 1, "01");
    let full = app.tabs[1].rows.as_ref().unwrap().index.clone();
    let shown = app.tabs[1].selected.clone();
    let deep = 300. * crate::history_row::HEIGHT;
    app.tabs[1].view.restore_offset = Some(egui::vec2(0., deep));
    crate::history_view::tests::paint(&mut app, &ctx, vec![]);
    let row = |n: usize| format!("Commit {n}");
    let before = crate::history_view::tests::painted(&mut app, &ctx);
    assert!(before.iter().any(|(text, _)| *text == row(305)));

    let history = shovel_core::git::History { snapshot: app.tabs[1].owner_snapshot.clone().unwrap(), stashes: vec![] };
    let read = crate::history_view::Read::Rows(Box::new(history), Box::new(full.first_screen(FIRST_ROWS)), None);
    app.tabs[1].publish_history(read, false);
    let tab = &app.tabs[1];
    assert!(tab.rows.as_ref().unwrap().streaming && rows(&app, 1) == FIRST_ROWS);
    assert_eq!(tab.selected_commit().map(|commit| commit.hash), shown, "the details pane keeps its commit");
    let after = crate::history_view::tests::painted(&mut app, &ctx);
    assert_eq!(app.tabs[1].view.offset.y, deep);
    let place = |texts: &[(String, egui::Pos2)]| texts.iter().find(|(text, _)| *text == row(305)).map(|(_, pos)| *pos);
    assert_eq!(place(&after), place(&before), "the rows in view are drawn, not placeholders");

    // The stream passes the view and the selection: the old listing goes.
    let tab = &mut app.tabs[1];
    tab.rows.as_mut().unwrap().index = full.first_screen(450);
    tab.rows_arrived();
    let rows = tab.rows.as_ref().unwrap();
    assert!(rows.streaming && rows.previous_entries(300..310).is_empty());
    assert_eq!(tab.selected, shown);
    assert_eq!(tab.selected_commit().map(|commit| commit.hash), shown);
}
