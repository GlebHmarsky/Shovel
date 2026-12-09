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
    /// Waits for the next due frame until `end`; `false` when none came by then.
    fn until(&self, end: Instant) -> bool {
        let mut due = self.at.lock().unwrap();
        loop {
            let now = Instant::now();
            match *due {
                Some(at) if at <= now => {
                    *due = None;
                    return true;
                }
                _ if now >= end => return false,
                Some(at) => due = self.changed.wait_timeout(due, at.min(end) - now).unwrap().0,
                None => due = self.changed.wait_timeout(due, end - now).unwrap().0,
            }
        }
    }
    fn pending(&self) -> Option<Duration> {
        self.at.lock().unwrap().map(|at| at.saturating_duration_since(Instant::now()))
    }
}

/// A headless main loop for `app`.
struct Loop {
    wake: Arc<Wake>,
    began: Instant,
}

impl Loop {
    fn new(ctx: &egui::Context) -> Self {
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
        Self { wake, began: Instant::now() }
    }
    /// Runs every frame egui asks for until `end`. Returns each frame's repaint causes (the
    /// file and line of each request since the frame before).
    fn run(&self, ctx: &egui::Context, app: &mut Workspace, end: Instant) -> Vec<Vec<String>> {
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
    /// Runs frames until no read runs and no frame is due within `far`. A timer that repeats
    /// sooner never settles: the hang guard then names what kept asking for frames.
    fn settle(&self, ctx: &egui::Context, app: &mut Workspace, far: Duration) {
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
}
