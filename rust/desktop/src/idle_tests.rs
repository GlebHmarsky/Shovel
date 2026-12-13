//! An idle workspace paints nothing and starts no Git: a headless event loop that, as eframe
//! does, runs a frame only when egui asks for one, and records why each frame ran.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, until};
use std::{
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

/// When the next frame is due, from egui's repaint callback on any thread.
#[derive(Default)]
struct Wake {
    at: Mutex<Option<Instant>>,
    changed: Condvar,
}

impl Wake {
    fn request(&self, at: Instant) {
        let mut due = self.at.lock().unwrap();
        if due.is_none_or(|due| at < due) {
            *due = Some(at);
            self.changed.notify_all();
        }
    }
    /// Waits for the next due frame until `end`; `false` when none came by then. `end` wins
    /// over a frame that is due: a window asking for frames back to back must still return
    /// to its caller's hang guard instead of spinning here forever.
    fn until(&self, end: Instant) -> bool {
        let mut due = self.at.lock().unwrap();
        loop {
            let now = Instant::now();
            match *due {
                _ if now >= end => return false,
                Some(at) if at <= now => {
                    *due = None;
                    return true;
                }
                Some(at) => due = self.changed.wait_timeout(due, at.min(end) - now).unwrap().0,
                None => due = self.changed.wait_timeout(due, end - now).unwrap().0,
            }
        }
    }
    fn pending(&self) -> Option<Duration> {
        self.at.lock().unwrap().map(|at| at.saturating_duration_since(Instant::now()))
    }
}

/// A headless main loop for `app`, also for other modules' tests of what wakes a window.
pub(crate) struct Loop {
    wake: Arc<Wake>,
    began: Instant,
    /// Input for the next frame ([`Self::input`]).
    events: Mutex<Vec<egui::Event>>,
}

impl Loop {
    pub(crate) fn new(ctx: &egui::Context) -> Self {
        let wake = Arc::new(Wake::default());
        ctx.set_request_repaint_callback({
            let wake = wake.clone();
            move |info| {
                if info.viewport_id == egui::ViewportId::ROOT {
                    wake.request(Instant::now() + info.delay);
                }
            }
        });
        wake.request(Instant::now());
        Self { wake, began: Instant::now(), events: Mutex::default() }
    }
    /// Windows sends `events`: the next frame runs now and receives them.
    pub(crate) fn input(&self, events: Vec<egui::Event>) {
        self.events.lock().unwrap().extend(events);
        self.wake.request(Instant::now());
    }
    /// Runs every frame egui asks for until `end`. Returns each frame's repaint causes (the
    /// file and line of each request since the frame before).
    pub(crate) fn run(&self, ctx: &egui::Context, app: &mut Workspace, end: Instant) -> Vec<Vec<String>> {
        let mut frames = vec![];
        loop {
            if !self.wake.until(end) {
                return frames;
            }
            let time = self.began.elapsed().as_secs_f64();
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 800.))),
                time: Some(time),
                focused: true,
                events: std::mem::take(&mut *self.events.lock().unwrap()),
                ..Default::default()
            };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(true);
            let mut causes = vec![];
            let mut output = ctx.run_ui(input, |ui| {
                causes = ui.ctx().repaint_causes().iter().map(|cause| format!("{cause:?}")).collect();
                // eframe runs `logic` inside the pass, before `ui`.
                eframe::App::logic(app, ui.ctx(), &mut eframe::Frame::_new_kittest());
                eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
            });
            output.textures_delta.clear();
            if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT)
                && viewport.repaint_delay != Duration::MAX
            {
                self.wake.request(Instant::now() + viewport.repaint_delay);
            }
            output.drop_without_applying_deltas();
            frames.push(causes);
        }
    }
    /// Runs the frames egui asks for until `ready`. Nothing polls here: a result that never
    /// wakes the window trips the hang guard.
    pub(crate) fn until(&self, ctx: &egui::Context, app: &mut Workspace, ready: impl Fn(&Workspace) -> bool) -> Vec<Vec<String>> {
        let started = Instant::now();
        let mut frames = vec![];
        while !ready(app) {
            assert!(started.elapsed() < Duration::from_secs(20), "never woken; frames: {frames:?}");
            frames.extend(self.run(ctx, app, Instant::now() + Duration::from_millis(20)));
        }
        frames
    }
    /// Runs frames until no read runs and no frame is due within `far`. A timer that repeats
    /// sooner never settles: the hang guard then names what kept asking for frames.
    pub(crate) fn settle(&self, ctx: &egui::Context, app: &mut Workspace, far: Duration) {
        let started = Instant::now();
        let mut frames = vec![];
        loop {
            frames.extend(self.run(ctx, app, Instant::now() + Duration::from_millis(50)));
            if app.read_workers.idle()
                && app.scheduler.active_records().is_empty()
                && self.wake.pending().is_none_or(|due| due >= far)
            {
                return;
            }
            let recent = &frames[frames.len().saturating_sub(20)..];
            assert!(started.elapsed() < Duration::from_secs(60), "never settled; the last frames' causes: {recent:?}");
        }
    }
}

/// Three marked tabs, one with its counts shown, settle after their first reads and checks;
/// then nothing asks for a frame for a long while and no Git starts.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn an_idle_workspace_paints_nothing_and_starts_no_git() {
    let fixtures = [RepositoryFixture::new(), RepositoryFixture::new(), RepositoryFixture::new()];
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixtures[0].workspace();
    app.settings.set("CheckUpdatesPeriodically", serde_json::json!(false));
    // The day's LFS check runs among the first reads instead of 20 s later.
    app.lfs.grace = Duration::ZERO;
    for fixture in &fixtures {
        app.open(fixture.root.clone(), &ctx);
        until(&mut app, &ctx, |app| {
            let tab = &app.tabs[app.selected];
            !tab.loading && tab.history.is_some()
        });
    }
    for index in 0..app.tabs.len() {
        let id = app.tabs[index].id;
        app.set_tab_marker(id, Some(crate::tab_markers::Color::Blue), &ctx);
    }
    let id = app.tabs[1].id;
    app.set_tab_counts(id, true, &ctx);
    let main = Loop::new(&ctx);
    // Settled: every timer left is one repaint far off (tab memory, the watched marker
    // fallback, the next LFS look).
    main.settle(&ctx, &mut app, Duration::from_secs(60));
    assert!(app.tabs.iter().all(|tab| app.tab_markers.status(tab) == crate::tab_markers::Status::Clean));
    assert_eq!(app.lfs.checks, 3, "each repository's LFS store was checked, one after another");
    let reads = app.read_workers.started();
    // Every read of an idle window starts from a frame, so none starts until that far frame.
    let idle = main.run(&ctx, &mut app, Instant::now() + Duration::from_millis(1500));
    assert!(idle.is_empty(), "idle frames: {idle:?}");
    assert_eq!(app.read_workers.started(), reads, "no background read (Git) starts while idle");
    assert!(app.scheduler.active_records().is_empty());

    // Alt+Tab back: every repository is watched and was checked moments ago, so nothing is read.
    let focus = |app: &mut Workspace| {
        let (reads, processes) = (app.read_workers.started(), shovel_core::process::started());
        main.input(vec![egui::Event::WindowFocused(true)]);
        main.settle(&ctx, app, Duration::from_secs(60));
        let started = (app.read_workers.started() - reads, shovel_core::process::started() - processes);
        eprintln!("focus with {} watched marked tabs: {} reads, {} processes", app.tabs.len(), started.0, started.1);
        started.0
    };
    assert_eq!(focus(&mut app), 0, "focus rechecks no watched tab checked lately");
    // A tab checked over 30 s ago is checked again, as History is.
    app.tab_markers.checked_ago(app.tabs[2].id, Duration::from_secs(31));
    assert_eq!(focus(&mut app), 1);
}

/// A sidebar, ahead/behind or remotes read of a tab not shown paints nothing while it runs:
/// its worker wakes the window once, with the answer.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_background_read_in_flight_paints_nothing_until_it_answers() {
    let fixtures = [RepositoryFixture::new(), RepositoryFixture::new()];
    let ctx = egui::Context::default();
    let mut app = fixtures[0].workspace();
    app.settings.set("CheckUpdatesPeriodically", serde_json::json!(false));
    app.lfs.grace = Duration::from_secs(3600);
    for fixture in &fixtures {
        app.open(fixture.root.clone(), &ctx);
        until(&mut app, &ctx, |app| {
            let tab = &app.tabs[app.selected];
            !tab.loading && tab.history.is_some()
        });
    }
    assert_eq!(app.selected, 1);
    let main = Loop::new(&ctx);
    main.settle(&ctx, &mut app, Duration::from_secs(10));
    let git = app.git.clone().unwrap();
    let workers = app.read_workers.clone();
    let mut painted = vec![];
    for read in ["sidebar", "divergence", "remotes"] {
        let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
        let (started, release) = crate::history_cache::tests::hold_read(snapshot.worktree.clone());
        let tab = &mut app.tabs[0];
        match read {
            "sidebar" => {
                tab.sidebar.invalidate();
                tab.sidebar.start(git.clone(), &snapshot, &ctx, &workers);
            }
            "divergence" => {
                tab.divergence.invalidate();
                tab.divergence.start(git.clone(), &snapshot, &ctx, &workers);
            }
            _ => {
                tab.remotes.invalidate();
                tab.remotes.start(git.clone(), &snapshot, &ctx, &workers);
            }
        }
        started.recv_timeout(Duration::from_secs(20)).unwrap();
        // Started in a frame, as a watched change starts them.
        main.input(vec![]);
        let running = main.run(&ctx, &mut app, Instant::now() + Duration::from_millis(500));
        eprintln!("{read} read held 500 ms: {} frames: {running:?}", running.len());
        painted.push((read, running.len()));
        release.send(()).unwrap();
        main.until(&ctx, &mut app, |app| app.read_workers.idle() && !app.tabs[0].sidebar.pending());
    }
    // Only the frame that started each read.
    assert_eq!(painted, [("sidebar", 1), ("divergence", 1), ("remotes", 1)]);
    let tab = &app.tabs[0];
    assert!(tab.sidebar.value.is_some() && tab.sidebar.error.is_none());
    assert!(tab.remotes.value.is_some() && tab.remotes.error.is_none());
}

/// Git processes the workspace starts to open a repository, select a commit and fetch from a
/// local remote, each counted until it settles (nothing due within 5 s, so the LFS look 20 s
/// later is left out). Prints `GIT-STARTS` lines; compare them between releases.
#[test]
#[ignore = "measurement: counts every Git process the process starts; run alone with --nocapture"]
fn measure_git_starts_per_action() {
    let fixture = RepositoryFixture::from("git-starts", |fixture, dir| {
        for subject in ["second", "third"] {
            std::fs::write(fixture.root.join("file"), subject).unwrap();
            fixture.command(&["-c", "commit.gpgsign=false", "commit", "-am", subject]);
        }
        let remote = dir.join("remote.git");
        fixture.command(&["clone", "--bare", ".", remote.to_str().unwrap()]);
        fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()]);
        fixture.command(&["fetch", "origin"]);
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.settings.set("CheckUpdatesPeriodically", serde_json::json!(false));
    let main = Loop::new(&ctx);
    let far = Duration::from_secs(5);
    let mut lines = vec![];
    let before = shovel_core::process::started();
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| app.tabs[app.selected].history.is_some());
    main.settle(&ctx, &mut app, far);
    lines.push(format!("GIT-STARTS open repository: {}", shovel_core::process::started() - before));
    let before = shovel_core::process::started();
    let second = app.tabs[0].rows.as_ref().unwrap().hash(1);
    assert!(second.is_some() && app.tabs[0].selected != second);
    app.tabs[0].selected = second;
    main.wake.request(Instant::now());
    main.settle(&ctx, &mut app, far);
    lines.push(format!("GIT-STARTS select commit: {}", shovel_core::process::started() - before));
    let before = shovel_core::process::started();
    let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
    let git = app.git.clone().unwrap();
    assert!(app.operations.fetch_remote("origin", &snapshot, git, &app.scheduler, &ctx).is_some());
    main.wake.request(Instant::now());
    until(&mut app, &ctx, |app| !app.scheduler.has_accepted_work());
    main.settle(&ctx, &mut app, far);
    lines.push(format!("GIT-STARTS fetch: {}", shovel_core::process::started() - before));
    println!("{}", lines.join("\n"));
}
