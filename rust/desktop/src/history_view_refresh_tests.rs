//! History loading and refresh: prewarming, validation, identity changes, native rows and idle repaints.
use super::*;
use super::tests::{Fixture, paint, painted, position, run_git, wait};
use crate::workspace_interaction_tests::{frame, workspace};
use shovel_core::process::{self, Lifetime};
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn restored_tab_warms_to_its_first_screen_and_an_idle_tab_reloads_where_it_was() {
    use crate::tab_memory::{RECENT_FOR, Tier};
    use shovel_core::history_index::FIRST_ROWS;
    let first = Fixture::new();
    let second = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = first.app(&ctx);
    let active = app.tabs[app.selected].id;
    let index = app.ensure_tab(second.root.clone()).unwrap();
    app.tabs[index].view.prewarm = true;
    let (started, release) = crate::history_cache::tests::hold_read(second.root.clone());
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        app.receive(&ctx);
        if started.try_recv().is_ok() { break; }
        assert!(Instant::now() < deadline, "restored history read did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.tabs[app.selected].id, active);
    assert!(app.tabs[app.selected].history.is_some());
    assert!(app.tabs[index].loading && app.tabs[index].rows.is_none());
    release.send(()).unwrap();
    loop {
        app.receive(&ctx);
        if !app.tabs[index].loading && app.tabs[index].rows.is_some() { break; }
        assert!(Instant::now() < deadline, "restored tab did not warm");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Warm-up stops at the first screen: no stream, no comparison.
    let tab = &app.tabs[index];
    assert_eq!(tab.view.tier, Tier::Idle);
    assert_eq!(tab.rows.as_ref().unwrap().len(), FIRST_ROWS);
    assert!(!tab.rows.as_ref().unwrap().streaming && tab.comparison.is_none());

    // Shown, it paints its first screen at once and reads the rest behind it.
    let switched = Instant::now();
    app.select_tab(index, &ctx);
    assert!(app.tabs[index].loading);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[index].rows.as_ref().unwrap().len(), FIRST_ROWS);
    println!("warm restored-tab first layout after selection: {:?}", switched.elapsed());
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[index].rows.as_ref().unwrap().len(), 610);

    // Scrolled past its first screen, left until Idle and shown again, it
    // returns to the same commit and scroll position once the rows arrive.
    let tab = &mut app.tabs[index];
    let selected = tab.rows.as_ref().unwrap().hash(400);
    tab.selected = selected.clone();
    tab.view.offset.y = 300. * crate::history_row::HEIGHT;
    let other = app.tabs.iter().position(|tab| tab.id == active).unwrap();
    app.select_tab(other, &ctx);
    wait(&mut app, &ctx);
    app.update_tab_memory(Instant::now() + RECENT_FOR, &ctx);
    assert_eq!(app.tabs[index].view.tier, Tier::Idle);
    assert_eq!(app.tabs[index].rows.as_ref().unwrap().len(), FIRST_ROWS);
    app.select_tab(index, &ctx);
    paint(&mut app, &ctx, vec![]);
    wait(&mut app, &ctx);
    let tab = &app.tabs[index];
    assert_eq!(tab.rows.as_ref().unwrap().len(), 610);
    assert_eq!(tab.selected, selected);
    assert_eq!(tab.view.offset.y, 300. * crate::history_row::HEIGHT);
}

// Run with --ignored --nocapture and SHOVEL_NAVIGATION_FIXTURES pointing to a
// disposable parent containing Small and Merge-20k repositories and gitconfig.
#[test]
#[ignore = "requires disposable Windows navigation benchmark repositories"]
fn measure_repository_navigation() {
    let fixtures = PathBuf::from(std::env::var_os("SHOVEL_NAVIGATION_FIXTURES").unwrap());
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert(
        "GIT_CONFIG_GLOBAL".into(),
        Some(fixtures.join("gitconfig").into_os_string()),
    );
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let git = Arc::new(git);
    let ctx = egui::Context::default();
    let mut measurements = Vec::new();
    let samples = std::env::var("SHOVEL_NAVIGATION_SAMPLES").ok().and_then(|n| n.parse().ok()).unwrap_or(7);
    for name in ["Small", "Merge-20k"] {
        for sample in 0..samples {
            let mut app = workspace();
            app.tabs.clear();
            app.git = Some(git.clone());
            app.settings
                .set("AutoFetchEnabled", serde_json::json!(false));
            app.initialized = false;
            // Time and Git processes since `start`.
            let mut record = |event: &str, start: (Instant, usize)| {
                if std::env::var_os("SHOVEL_TRACE_PROCESSES").is_some() {
                    eprintln!("MARK {name} sample {sample} {event} {:?}", start.0.elapsed());
                }
                measurements.push(serde_json::json!({
                    "repository": name,
                    "sample": sample,
                    "event": event,
                    "milliseconds": start.0.elapsed().as_secs_f64() * 1000.,
                    "processes": shovel_core::process::started() - start.1,
                }));
            };
            let now = || (Instant::now(), shovel_core::process::started());
            let root = fixtures.join(name);
            let start = now();
            app.open(root.clone(), &ctx);
            // What the user sees first: rows, possibly before the final validation.
            while app.tabs[0].rows.is_none() {
                app.receive(&ctx);
                assert!(start.0.elapsed() < Duration::from_secs(25), "no first rows");
                thread::sleep(Duration::from_millis(1));
            }
            paint(&mut app, &ctx, vec![]);
            record("first_rows_frame", start);
            wait(&mut app, &ctx);
            assert!(!app.tabs[0].rows.as_ref().unwrap().is_empty());
            paint(&mut app, &ctx, vec![]);
            record("cold_history_frame", start);

            let start = now();
            app.refresh(&ctx);
            wait(&mut app, &ctx);
            assert!(app.tabs[0].error.is_none());
            record("unchanged_history_refresh", start);

            let other = app.ensure_tab(fixtures.join("Repository-C")).unwrap();
            app.select_tab(other, &ctx);
            wait(&mut app, &ctx);
            let start = now();
            app.select_tab(0, &ctx);
            assert!(app.tabs[0].rows.is_some());
            paint(&mut app, &ctx, vec![]);
            record("cached_tab_frame", start);
            wait(&mut app, &ctx);
            record("cached_tab_validated", start);

            let id = app.tabs[0].id;
            app.close_tab(id, &ctx);
            let start = now();
            app.open(root, &ctx);
            assert!(app.tabs[app.selected].rows.is_some());
            paint(&mut app, &ctx, vec![]);
            record("closed_tab_reopen_frame", start);
            wait(&mut app, &ctx);
            record("closed_tab_reopen_validated", start);
        }
    }
    println!("{}", serde_json::to_string(&measurements).unwrap());
}

#[test]
#[ignore = "requires disposable Windows navigation benchmark repositories"]
fn measure_local_changes() {
    let fixtures = PathBuf::from(std::env::var_os("SHOVEL_NAVIGATION_FIXTURES").unwrap());
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert(
        "GIT_CONFIG_GLOBAL".into(),
        Some(fixtures.join("gitconfig").into_os_string()),
    );
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let git = Arc::new(git);
    let ctx = egui::Context::default();
    let mut measurements = Vec::new();
    for name in ["Small", "Merge-20k"] {
        for sample in 0..5 {
            let profile = tempfile::tempdir().unwrap();
            let mut app = workspace();
            app.tabs.clear();
            app.git = Some(git.clone());
            app.initialized = false;
            app.settings
                .set("AutoFetchEnabled", serde_json::json!(false));
            app.settings
                .set("CommitInWorkspace", serde_json::json!(true));
            app.draft_store = Some(shovel_core::drafts::Store {
                directory: profile.path().join("drafts"),
            });
            let root = fixtures.join(name);
            app.open(root.clone(), &ctx);
            wait(&mut app, &ctx);
            let until = |app: &mut Workspace, ready: &dyn Fn(&Workspace) -> bool| {
                let started = Instant::now();
                loop {
                    app.receive(&ctx);
                    if ready(app) {
                        break;
                    }
                    assert!(started.elapsed() < Duration::from_secs(20));
                    thread::sleep(Duration::from_millis(5));
                }
            };
            until(&mut app, &|app| app.read_workers.idle());
            let started = Instant::now();
            app.open_commit();
            paint(&mut app, &ctx, vec![]);
            let layout = started.elapsed();
            until(&mut app, &|app| app.editors[0].current_context().is_some());
            paint(&mut app, &ctx, vec![]);
            let ready = started.elapsed();
            let first = app.editors[0].context.clone().unwrap();

            let started = Instant::now();
            app.refresh(&ctx);
            until(&mut app, &|app| {
                app.editors[0].context.as_ref().is_some_and(|fresh| !Arc::ptr_eq(fresh, &first))
            });
            paint(&mut app, &ctx, vec![]);
            let refreshed = app.editors[0].context.as_ref().unwrap();
            assert_eq!(refreshed.entries, first.entries);
            assert_eq!(refreshed.index_stamp, first.index_stamp);
            assert_eq!(refreshed.config_stamp, first.config_stamp);
            assert_eq!(refreshed.repository.head, first.repository.head);
            measurements.push(serde_json::json!({
                "repository": name,
                "sample": sample,
                "layout_ms": layout.as_secs_f64() * 1000.,
                "first_status_ms": ready.as_secs_f64() * 1000.,
                "refresh_ms": started.elapsed().as_secs_f64() * 1000.,
                "changes": first.entries.len(),
            }));
        }
    }
    println!("{}", serde_json::to_string(&measurements).unwrap());
}

// Run like measure_repository_navigation (`Measure-Performance.ps1 -Load`). First rows while
// other Git work competes for the process-wide read slots: a second repository opened in the
// same frame, an automatic fetch, a Local Changes status read; and how long staging and
// committing take while a History loads. Clones of Repository-C fetch and take the commits.
#[test]
#[ignore = "requires disposable Windows navigation benchmark repositories"]
fn measure_opening_under_load() {
    use shovel_core::working::{Action, Group};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let fixtures = PathBuf::from(std::env::var_os("SHOVEL_NAVIGATION_FIXTURES").unwrap());
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert(
        "GIT_CONFIG_GLOBAL".into(),
        Some(fixtures.join("gitconfig").into_os_string()),
    );
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let work = tempfile::tempdir().unwrap();
    let source = fixtures.join("Repository-C");
    for clone in ["Fetcher", "Stage"] {
        run_git(&git, work.path(), &["clone", "--quiet", source.to_str().unwrap(), clone], &[]);
    }
    let (fetcher, stage) = (work.path().join("Fetcher"), work.path().join("Stage"));
    let git = Arc::new(git);
    let ctx = egui::Context::default();
    let samples = std::env::var("SHOVEL_NAVIGATION_SAMPLES").ok().and_then(|n| n.parse().ok()).unwrap_or(7);
    let mut measurements = Vec::new();
    let mut record = |scenario: &str, repository: &str, sample: usize, event: &str, elapsed: Duration| {
        measurements.push(serde_json::json!({
            "scenario": scenario,
            "repository": repository,
            "sample": sample,
            "event": event,
            "milliseconds": elapsed.as_secs_f64() * 1000.,
        }));
    };
    let fresh = || {
        let mut app = workspace();
        app.tabs.clear();
        app.git = Some(git.clone());
        app.settings.set("AutoFetchEnabled", serde_json::json!(false));
        app.initialized = false;
        app
    };
    // Receives results until every path shows rows and then until all are loaded; the times
    // since `start` that each path first painted rows, and when every tab settled.
    let open = |app: &mut Workspace, paths: &[PathBuf], start: Instant| {
        let mut first = vec![None; paths.len()];
        while first.iter().any(Option::is_none) {
            app.receive(&ctx);
            for (time, path) in first.iter_mut().zip(paths) {
                if time.is_none() && app.tabs.iter().any(|t| t.matches_path(path) && t.rows.is_some()) {
                    paint(app, &ctx, vec![]);
                    *time = Some(start.elapsed());
                }
            }
            assert!(start.elapsed() < Duration::from_secs(25), "no first rows");
            thread::sleep(Duration::from_millis(1));
        }
        wait(app, &ctx);
        assert!(app.tabs.iter().all(|t| t.error.is_none() && t.rows.is_some()));
        (first.into_iter().map(Option::unwrap).collect::<Vec<_>>(), start.elapsed())
    };
    // One untracked file staged, then committed, in Stage; (stage, commit) durations.
    let stage_and_commit = |sample: usize, ready: Option<&std::sync::Barrier>| {
        fs::write(stage.join("staged.txt"), format!("sample {sample} {:?}\n", Instant::now())).unwrap();
        let context = git.working_copy(&stage, &Cancellation::default()).unwrap();
        let entries = context.entries.iter().filter(|e| e.group == Group::Untracked || e.group == Group::Unstaged).cloned().collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        if let Some(ready) = ready {
            ready.wait();
        }
        let started = Instant::now();
        let staged = git.execute_working_for_editor(&context, &Action::Stage(entries), None).unwrap();
        assert!(staged.succeeded());
        let staging = started.elapsed();
        let started = Instant::now();
        let message = Action::Commit { message: format!("Sample {sample}"), amend: false };
        let committed = git.execute_working_for_editor(&staged.updated.unwrap(), &message, None).unwrap();
        assert!(committed.succeeded());
        (staging, started.elapsed())
    };
    for sample in 0..samples {
        let (staging, committing) = stage_and_commit(sample, None);
        record("idle", "Stage", sample, "stage", staging);
        record("idle", "Stage", sample, "commit", committing);
        for name in ["Small", "Merge-20k"] {
            let root = fixtures.join(name);
            let mut app = fresh();
            let start = Instant::now();
            app.open(root.clone(), &ctx);
            let (first, loaded) = open(&mut app, std::slice::from_ref(&root), start);
            record("alone", name, sample, "first_rows_frame", first[0]);
            record("alone", name, sample, "loaded", loaded);

            // Automatic fetch of another tab, already running when the open starts.
            let stop = Arc::new(AtomicBool::new(false));
            let fetches = Arc::new(AtomicUsize::new(0));
            let fetching = {
                let (git, fetcher, stop, fetches) = (git.clone(), fetcher.clone(), stop.clone(), fetches.clone());
                thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let context = git.prepare_network(&fetcher, &Cancellation::default()).unwrap();
                        assert!(git.automatic_fetch(&context, None, &Cancellation::default(), None).unwrap().succeeded());
                        fetches.fetch_add(1, Ordering::Relaxed);
                    }
                })
            };
            thread::sleep(Duration::from_millis(100));
            let mut app = fresh();
            let start = Instant::now();
            app.open(root.clone(), &ctx);
            let (first, loaded) = open(&mut app, std::slice::from_ref(&root), start);
            stop.store(true, Ordering::Relaxed);
            fetching.join().unwrap();
            assert!(fetches.load(Ordering::Relaxed) > 0);
            record("fetch", name, sample, "first_rows_frame", first[0]);
            record("fetch", name, sample, "loaded", loaded);

            // A Local Changes status read of the same repository, started with the open.
            let mut app = fresh();
            let start = Instant::now();
            let status = {
                let (git, root) = (git.clone(), root.clone());
                thread::spawn(move || {
                    let git = git.as_ref().clone().with_foreground_reads(true);
                    git.working_copy(&root, &Cancellation::default()).unwrap();
                    start.elapsed()
                })
            };
            app.open(root.clone(), &ctx);
            let (first, loaded) = open(&mut app, std::slice::from_ref(&root), start);
            record("status", name, sample, "first_rows_frame", first[0]);
            record("status", name, sample, "loaded", loaded);
            record("status", name, sample, "status_ready", status.join().unwrap());

            // Staging and committing in another repository while this History loads.
            let ready = std::sync::Barrier::new(2);
            let mut app = fresh();
            let (first, loaded, staging, committing) = thread::scope(|scope| {
                let worker = scope.spawn(|| stage_and_commit(sample, Some(&ready)));
                ready.wait();
                let start = Instant::now();
                app.open(root.clone(), &ctx);
                let (first, loaded) = open(&mut app, std::slice::from_ref(&root), start);
                let (staging, committing) = worker.join().unwrap();
                (first[0], loaded, staging, committing)
            });
            record("staging", name, sample, "first_rows_frame", first);
            record("staging", name, sample, "loaded", loaded);
            record("staging", name, sample, "stage", staging);
            record("staging", name, sample, "commit", committing);
        }
        // Two repositories opened in the same frame; the second one is selected.
        let paths = ["Merge-20k", "Small"].map(|name| fixtures.join(name));
        let mut app = fresh();
        let start = Instant::now();
        for path in &paths {
            app.open(path.clone(), &ctx);
        }
        let (first, loaded) = open(&mut app, &paths, start);
        record("two", "Merge-20k", sample, "first_rows_frame", first[0]);
        record("two", "Small", sample, "first_rows_frame", first[1]);
        record("two", "both", sample, "loaded", loaded);
    }
    println!("{}", serde_json::to_string(&measurements).unwrap());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn changed_refs_failed_refresh_and_retry_keep_useful_rows_until_validated() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    // Deep in the list, past the first screen the first read published.
    let before = position(&mut app, &ctx, 221, egui::vec2(0., 221. * history_row::HEIGHT));
    let stream = app.tabs[0].rows.as_ref().unwrap().stream;
    // Exercise the error path when filesystem notifications are unavailable.
    app.tabs[0].view.watch = None;
    fixture.command(&["commit", "--allow-empty", "-m", "external change"], &[]);
    let mut unavailable = fixture.git.clone();
    unavailable.executable = fixture.root.join("missing-git.exe");
    app.git = Some(Arc::new(unavailable));
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].error.is_some());
    assert!(app.tabs[0].view.stale);
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().stream, stream);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        before
    );
    app.git = Some(Arc::new(fixture.git.clone()));
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert!(!app.tabs[0].view.stale);
    assert!(app.tabs[0].error.is_none());
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().len(), 611);
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&before.0));
    // The same commit stays at the top, one row further down the list.
    assert_eq!(app.tabs[0].view.offset.y, before.1.y + history_row::HEIGHT);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn replaced_identity_clears_presentation_and_requires_explicit_reopen() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    // Retain the original .git in the fixture; never delete or move user data.
    fs::rename(fixture.root.join(".git"), fixture.root.join("original.git")).unwrap();
    fixture.command(&["init", "--initial-branch=replaced"], &[]);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].rows.is_none() && app.tabs[0].history.is_none());
    assert_eq!(
        app.tabs[0].error.as_deref(),
        Some(strings::text("IdentityChanged").as_str())
    );
    app.refresh(&ctx);
    assert!(!app.tabs[0].loading);
    app.open(fixture.root.clone(), &ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].rows.as_ref().unwrap().is_empty());
    assert_eq!(
        app.tabs[0]
            .history
            .as_ref()
            .unwrap()
            .snapshot
            .branch
            .as_deref(),
        Some("replaced")
    );
}

#[test]
fn initial_history_preserves_selection_on_validation_and_clears_on_failure() {
    let fixture = Fixture::new();
    let Read::Rows(history, page, _stream) = read(&fixture.git, &fixture.root, None, false).unwrap() else {
        panic!("expected the first history rows");
    };
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = app.ensure_tab(fixture.root.clone()).unwrap();
    let tab = &mut app.tabs[0];
    tab.loading = true;
    let id = tab.id;
    let generation = tab.view.begin();
    app.sender
        .send(Event::InitialHistory(id, generation - 1, page.clone()))
        .unwrap();
    app.receive(&ctx);
    assert!(app.tabs[0].rows.is_none());
    app.sender
        .send(Event::InitialHistory(id, generation, page.clone()))
        .unwrap();
    app.receive(&ctx);
    let tab = &app.tabs[0];
    assert!(tab.view.initial_history && tab.loading && tab.view.stale);
    assert!(tab.history.is_none() && tab.observed_snapshot().is_none());
    assert!(!tab.rows.as_ref().unwrap().streaming);
    app.sender
        .send(Event::Failed(id, generation, Failure::interrupted()))
        .unwrap();
    app.receive(&ctx);
    let tab = &mut app.tabs[0];
    assert!(tab.rows.is_none() && tab.selected.is_none() && !tab.view.initial_history);
    tab.error = None;
    tab.loading = true;
    let generation = tab.view.begin();
    app.sender
        .send(Event::InitialHistory(id, generation, page.clone()))
        .unwrap();
    app.receive(&ctx);
    let selected = page.hash(50);
    app.locate(selected.clone(), &ctx);
    let offset = egui::vec2(0., history_row::HEIGHT * 48.);
    app.tabs[0].view.offset = offset;
    app.tabs[0].view.restore_offset = Some(offset);
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    app.settings.set("CheckUpdatesPeriodically", serde_json::json!(false));
    app.git = Some(std::sync::Arc::new(fixture.git.clone()));
    // M7: the note over unchecked rows moves nothing, and the details pane has
    // the layout it keeps once they are checked.
    let unchecked = painted(&mut app, &ctx);
    let notice = strings::text("HistoryCheckingRefs");
    assert_eq!(unchecked.iter().filter(|(text, _)| *text == notice).count(), 1, "{unchecked:?}");
    app.sender
        .send(Event::Loaded(id, generation, Read::Rows(history, page, None), false))
        .unwrap();
    app.receive(&ctx);
    let tab = &app.tabs[0];
    assert_eq!(tab.selected.as_deref(), Some(selected.as_str()));
    assert_eq!(tab.view.offset, offset);
    assert!(!tab.loading && !tab.view.initial_history && !tab.view.stale);
    assert!(tab.observed_snapshot().is_some() && tab.rows.as_ref().unwrap().streaming);
    let checked = painted(&mut app, &ctx);
    let place = |texts: &[(String, egui::Pos2)], label: &str| {
        texts.iter().filter(|(text, _)| text == label).map(|(_, pos)| *pos).collect::<Vec<_>>()
    };
    assert!(place(&checked, &notice).is_empty());
    for label in ["Commit 560".to_owned(), "Commit 555".to_owned(), strings::text("Commit"), strings::text("ChangedFiles")] {
        let at = place(&unchecked, &label);
        assert!(!at.is_empty(), "{label} drawn");
        assert_eq!(at, place(&checked, &label), "{label} stays in place");
    }
}

#[test]
fn obsolete_results_cannot_publish_or_invalidate_newer_history() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let tab = &app.tabs[0];
    let id = tab.id;
    let old = tab.view.generation;
    let history = tab.history.clone().unwrap();
    let page = tab.rows.as_ref().unwrap().index.first_screen(200);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    let stream = app.tabs[0].rows.as_ref().unwrap().stream;
    app.sender
        .send(Event::Failed(id, old, identity_failure(true)))
        .unwrap();
    app.sender
        .send(Event::Loaded(
            id,
            old,
            Read::Rows(Box::new(history), Box::new(page.clone()), None),
            false,
        ))
        .unwrap();
    // Segments of an older read's stream cannot touch the rows of a newer one.
    app.sender.send(Event::Rows(id, stream.wrapping_sub(1), Box::new(page))).unwrap();
    app.sender.send(Event::RowsDone(id, stream.wrapping_sub(1), Err("obsolete".into()))).unwrap();
    app.receive(&ctx);
    let rows = app.tabs[0].rows.as_ref().unwrap();
    assert!(rows.stream == stream && rows.len() == 610 && rows.failed.is_none());
    assert!(!app.tabs[0].view.stale && !app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].error.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refreshed_history_waits_for_the_context_menu_and_keeps_the_visible_commit_anchored() {
    use crate::workspace_interaction_tests::{sidebar_click, sidebar_point};
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let (selected, offset) = position(&mut app, &ctx, 5, egui::vec2(0., 49.));
    let row = crate::workspace_interaction_tests::visible_label(&ctx, &mut app, |node, label| {
        node.role() == egui::Role::Button && label.contains(&selected)
    })
    .unwrap();
    sidebar_click(&ctx, &mut app, &row, egui::PointerButton::Secondary);
    let copy = strings::text("HistoryCopySha");
    assert!(sidebar_point(&ctx, &mut app, &copy).is_some());
    assert_eq!(app.history_menu.as_ref().unwrap().commit.hash, selected);

    fixture.command(&["commit", "--allow-empty", "-m", "new tip"], &[]);
    app.refresh(&ctx);
    let deadline = Instant::now() + Duration::from_secs(60);
    while app.deferred_history.is_empty() {
        app.receive(&ctx);
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(sidebar_point(&ctx, &mut app, &copy).is_some());
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().index.subject(0), "Commit 610");
    sidebar_click(&ctx, &mut app, &copy, egui::PointerButton::Primary);
    assert!(!egui::Popup::is_any_open(&ctx));
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    let tab = &app.tabs[0];
    assert_eq!(tab.rows.as_ref().unwrap().index.subject(0), "new tip");
    assert_eq!(tab.selected.as_ref(), Some(&selected));
    assert_eq!(tab.view.offset.y, offset.y + history_row::HEIGHT);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn native_rows_match_pinned_baseline_and_preserve_repository_bytes() {
    let fixture = Fixture::new();
    let config_before = fs::read(fixture.root.join(".git/config")).unwrap();
    let head_before = fixture.command(&["rev-parse", "HEAD"], &[]);
    let mut records = vec![];
    let mut record = |name: &str, rows: &HistoryIndex| {
        let config = fs::read(fixture.root.join(".git/config")).unwrap();
        assert_eq!(config, config_before);
        assert!(!fixture.root.join(".git/index").exists());
        records.push(serde_json::json!({
            "case": name, "rows": rows.len(), "complete": rows.complete(),
            "hashes": (0..rows.len()).map(|row| rows.hash(row)).collect::<Vec<_>>().join("\n"),
            "head": fixture.command(&["rev-parse", "HEAD"], &[]),
            "config": config.iter().map(|b| format!("{b:02X}")).collect::<String>(),
            "indexExists": false, "status": fixture.command(&["status", "--porcelain", "-z"], &[]),
        }));
    };
    let Read::Rows(mut history, mut rows, Some(mut stream)) = read(&fixture.git, &fixture.root, None, false).unwrap()
    else {
        panic!("first read must return the first screen and a stream");
    };
    assert_eq!(rows.len(), 200);
    record("first", &rows);
    while let Some(segment) = stream.next(&Cancellation::default()).unwrap() {
        rows.append(segment);
    }
    assert!(rows.complete() && rows.len() == 610);
    record("all", &rows);
    let baseline = fixture.command(&["log", "--topo-order", "--format=%H", "--branches", "--remotes", "--tags", "HEAD", "--"], &[]);
    assert_eq!((0..rows.len()).map(|row| rows.hash(row)).collect::<Vec<_>>().join("\n"), baseline);
    let Read::Unchanged(snapshot) = read(&fixture.git, &fixture.root, Some(&history), false).unwrap()
    else {
        panic!("unchanged refs must retain the current rows");
    };
    history.snapshot = *snapshot;
    record("unchanged-refresh", &rows);
    assert_eq!(fixture.command(&["rev-parse", "HEAD"], &[]), head_before);
    fixture.command(&["update-ref", "refs/heads/main", &rows.hash(1)], &[]);
    assert!(fixture.git.rows(&history, None, &Cancellation::default()).is_err());
    let Read::Rows(_, changed, _) = read(&fixture.git, &fixture.root, Some(&history), false).unwrap()
    else {
        panic!("changed refs must return fresh rows");
    };
    record("changed-refresh", &changed);
    if let Some(output) = std::env::var_os("SHOVEL_HISTORY_PARITY_OUTPUT") {
        fs::write(output, serde_json::to_vec_pretty(&records).unwrap()).unwrap();
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn fresh_activation_only_checks_identity_and_old_activation_refreshes_without_preload() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    app.ensure_tab(fixture.root.join("not-opened"));
    let stream = app.tabs[0].rows.as_ref().unwrap().stream;
    let mut unavailable = fixture.git.clone();
    unavailable.executable = fixture.root.join("missing-git.exe");
    app.git = Some(Arc::new(unavailable));
    app.select_tab(0, &ctx);
    assert!(app.tabs[0].view.checking_identity);
    assert!(!app.tabs[0].loading);
    wait(&mut app, &ctx);
    assert!(
        app.tabs[0].error.is_none(),
        "fresh activation must not run Git"
    );
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().stream, stream);
    assert!(app.tabs[1].history.is_none() && !app.tabs[1].loading);
    app.git = Some(Arc::new(fixture.git.clone()));
    fixture.command(
        &[
            "update-ref",
            "refs/heads/main",
            &app.tabs[0].rows.as_ref().unwrap().hash(1).unwrap(),
        ],
        &[],
    );
    app.tabs[0].view.validated = Some(Instant::now() - Duration::from_secs(31));
    paint(&mut app, &ctx, vec![egui::Event::WindowFocused(true)]);
    assert!(app.tabs[0].loading);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().index.subject(0), "Commit 609");
    assert!(app.tabs[1].history.is_none() && !app.tabs[1].loading);
    fs::rename(fixture.root.join(".git"), fixture.root.join("saved.git")).unwrap();
    fixture.command(&["init", "--initial-branch=new"], &[]);
    app.select_tab(0, &ctx); // Fresh age still must reject directory replacement.
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].rows.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refreshed_history_follows_new_tip_only_from_the_top() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    app.tabs[0].view.watch = None;
    fixture.command(&["commit", "--allow-empty", "-m", "new at top"], &[]);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].view.offset.y, 0.);
    assert_eq!(app.tabs[0].rows.as_ref().unwrap().index.subject(0), "new at top");

    let (selected, offset) = position(&mut app, &ctx, 204, egui::vec2(0., history_row::HEIGHT * 204. + 3.));
    fixture.command(&["commit", "--allow-empty", "-m", "new while reading older"], &[]);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    let tab = &app.tabs[0];
    assert_eq!(tab.selected.as_ref(), Some(&selected));
    assert_eq!(tab.view.offset.y, offset.y + history_row::HEIGHT);
}

/// Idle CPU: with a repository open, a dirty working tree, the file watcher, automatic fetch
/// and a selected commit, a settled window asks for no repaint within a second.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_settled_repository_window_requests_no_repaints() {
    let fixture = Fixture::from("history-tracked-file", |git, root| {
        run_git(git, root, &["reset", "--hard"], &[]);
        fs::write(root.join("tracked.txt"), "one
").unwrap();
        run_git(git, root, &["add", "--all"], &[]);
        run_git(git, root, &["commit", "-m", "tracked"], &[]);
    });
    let ctx = egui::Context::default();
    fs::write(fixture.root.join("tracked.txt"), "two
").unwrap();
    fs::write(fixture.root.join("untracked.txt"), "new
").unwrap();
    let head = fixture.command(&["rev-parse", "HEAD"], &[]);
    let mut app = fixture.app(&ctx);
    app.settings.set("AutoFetchEnabled", serde_json::json!(true));
    app.locate(head, &ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.watch.as_ref().is_some_and(|watch| watch.available()));
    // Run the event loop as eframe does: draw again only when egui asks. One-off loads (sidebar,
    // remotes, commit files) finish first; then three seconds must pass without a repaint request.
    let start = Instant::now();
    let mut quiet_since = Instant::now();
    let mut eager = Vec::new();
    while quiet_since.elapsed() < Duration::from_secs(3) {
        app.receive(&ctx);
        let out = frame(&ctx, &mut app, vec![]);
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        out.drop_without_applying_deltas();
        if delay < Duration::from_secs(1) {
            quiet_since = Instant::now();
            eager.push(format!("{delay:?}: {:?}", ctx.repaint_causes()));
            eager.drain(..eager.len().saturating_sub(8));
        }
        assert!(start.elapsed() < Duration::from_secs(30), "idle window keeps repainting:
{}", eager.join("
"));
        thread::sleep(delay.clamp(Duration::from_millis(1), Duration::from_millis(500)));
    }
}

#[test]
fn bare_repository_tab_explains_that_there_is_no_working_tree() {
    let temp = tempfile::tempdir().unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(temp.path().join("none").into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let bare = temp.path().join("remote.git");
    let request = git.request(
        temp.path(),
        ["init", "--bare", "--initial-branch=main", bare.to_str().unwrap()],
        Lifetime::AcceptedCommand,
        65536,
    );
    assert!(process::run(&request, &Cancellation::default(), None).unwrap().success());
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    app.git = Some(Arc::new(git));
    app.open(bare.clone(), &ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.identity_blocked);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("IdentityBareRepository").as_str()));
}

fn at(texts: &[(String, egui::Pos2)], label: &str) -> Vec<egui::Pos2> {
    texts.iter().filter(|(text, _)| text == label).map(|(_, pos)| *pos).collect()
}

/// Two commits on top of the 610: "Add a" adds a.txt, "Change a" changes it and adds b.txt.
fn file_commits(git: &shovel_core::git::Git, root: &std::path::Path) {
    let blob = |path: &str, text: &str| format!("M 100644 inline {path}\ndata {}\n{text}\n", text.len());
    let commit = |time: u32, message: &str, from: &str, files: String| {
        format!("commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {time} +0000\ndata {}\n{message}\n{from}{files}\n", message.len())
    };
    let stream = commit(1600001000, "Add a", "from refs/heads/main^0\n", blob("a.txt", "one\n"))
        + &commit(1600001001, "Change a", "", blob("a.txt", "two\n") + &blob("b.txt", "other\n"))
        + "done\n";
    run_git(git, root, &["fast-import", "--quiet", "--force"], stream.as_bytes());
}

fn settle_comparison(app: &mut Workspace, ctx: &egui::Context, index: usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        paint(app, ctx, vec![]);
        if app.tabs[index].comparison.as_ref().is_some_and(|pane| !pane.is_loading() && !pane.shown().1.is_empty()) {
            return;
        }
        assert!(Instant::now() < deadline, "the comparison did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Going back to a tab left a moment ago repaints its Changed Files and diff
/// at once, and choosing another commit keeps the previous list and diff in
/// place (dimmed) with no inserted loading row; the label appears only after
/// the read has lasted, in the tab row beside Commit and Changed Files.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn returning_to_a_tab_or_choosing_a_commit_keeps_the_files_and_diff_drawn() {
    let fixture = Fixture::from("history-two-files", file_commits);
    let other = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let shown = app.selected;
    let left = app.ensure_tab(other.root.clone()).unwrap();
    wait(&mut app, &ctx);
    settle_comparison(&mut app, &ctx, shown);
    let commit = app.tabs[shown].selected_commit().unwrap();
    assert_eq!(commit.subject(), "Change a");
    let pane = app.tabs[shown].comparison.as_mut().unwrap();
    pane.details_index = 1;
    pane.select_file(&commit, "a.txt", &ctx);
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.tabs[shown].comparison.as_ref().unwrap().shown().0 != Some("a.txt") {
        paint(&mut app, &ctx, vec![]);
        assert!(Instant::now() < deadline, "the diff did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
    let before = painted(&mut app, &ctx);
    let (list, diff) = (at(&before, "b.txt"), at(&before, "a.txt"));
    assert!(!list.is_empty() && diff.len() >= 2, "{before:?}");

    // H1: away and back; nothing is released or read again.
    app.select_tab(left, &ctx);
    paint(&mut app, &ctx, vec![]);
    app.select_tab(shown, &ctx);
    let pane = app.tabs[shown].comparison.as_ref().unwrap();
    assert!(!pane.is_loading() && !pane.released());
    assert_eq!(pane.shown(), (Some("a.txt"), vec!["a.txt", "b.txt"]));
    let back = painted(&mut app, &ctx);
    assert_eq!((at(&back, "b.txt"), at(&back, "a.txt")), (list.clone(), diff.clone()));

    // H2: another commit, its read held. The old list and diff stay where they were.
    let loading = [strings::text("DiffRetainedLoading"), strings::text("CommitFilesLoading")];
    let (started, release) = crate::history_cache::tests::hold_read(fixture.root.clone());
    let tab = &mut app.tabs[shown];
    tab.selected = tab.rows.as_ref().unwrap().hash(1);
    paint(&mut app, &ctx, vec![]);
    started.recv_timeout(Duration::from_secs(20)).expect("the comparison read started");
    let waiting = painted(&mut app, &ctx);
    assert!(app.tabs[shown].comparison.as_ref().unwrap().is_loading());
    assert_eq!((at(&waiting, "b.txt"), at(&waiting, "a.txt")), (list.clone(), diff.clone()));
    assert!(loading.iter().all(|label| at(&waiting, label).is_empty()), "no loading text before 300 ms");
    app.tabs[shown].comparison.as_mut().unwrap().age_wait(Duration::from_millis(400));
    let lasting = painted(&mut app, &ctx);
    assert_eq!(at(&lasting, "b.txt"), list, "the label never pushes the list");
    let label = at(&lasting, &loading[0]);
    let tab_label = at(&lasting, &strings::text("ChangedFiles"));
    assert!(label.len() == 1 && tab_label.len() == 1, "{lasting:?}");
    assert!((label[0].y - tab_label[0].y).abs() < 4., "the label sits in the tab row: {label:?} {tab_label:?}");
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.tabs[shown].comparison.as_ref().unwrap().shown().1 != ["a.txt"] {
        paint(&mut app, &ctx, vec![]);
        assert!(Instant::now() < deadline, "the new list did not arrive");
        std::thread::sleep(Duration::from_millis(5));
    }
    let done = painted(&mut app, &ctx);
    assert!(at(&done, "b.txt").is_empty() && loading.iter().all(|label| at(&done, label).is_empty()));
}
