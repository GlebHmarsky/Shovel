//! Frame-time measurements: whole headless workspace frames over large fixtures, timed as
//! eframe runs them (the update, then tessellation) while a window drag repaints them: no
//! input, only the window position changes. Each prints its numbers (`--nocapture`, in a
//! release build); compare them between releases on one machine.
use super::spread;
use crate::{
    Workspace,
    history_view::tests::{Fixture, run_git},
};
use eframe::egui;
use std::{
    fmt::Write as _,
    time::{Duration, Instant},
};

/// Frames timed per line.
const FRAMES: usize = 200;

/// One headless 1600×1000 pt window at 100 % that draws and times workspace frames.
struct Probe {
    ctx: egui::Context,
    size: egui::Vec2,
}

impl Probe {
    fn new() -> Self {
        Self { ctx: egui::Context::default(), size: egui::vec2(1600., 1000.) }
    }

    /// The input of a focused window `shift` points right of where it started.
    fn input(&self, shift: f32) -> egui::RawInput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            focused: true,
            ..Default::default()
        };
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(1.);
        viewport.inner_rect = Some(egui::Rect::from_min_size(egui::pos2(100. + shift, 100.), self.size));
        viewport.outer_rect =
            Some(egui::Rect::from_min_size(egui::pos2(92. + shift, 69.), self.size + egui::vec2(16., 39.)));
        viewport.focused = Some(true);
        input
    }

    /// One frame as eframe runs it: the update's time, tessellation's time and the shapes painted.
    fn frame(&self, app: &mut Workspace, shift: f32) -> (Duration, Duration, usize) {
        let began = Instant::now();
        let mut output =
            self.ctx.run_ui(self.input(shift), |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
        let ui = began.elapsed();
        let shapes = std::mem::take(&mut output.shapes);
        let painted = shapes.len();
        let began = Instant::now();
        let primitives = self.ctx.tessellate(shapes, output.pixels_per_point);
        let tessellate = began.elapsed();
        output.textures_delta.clear();
        output.drop_without_applying_deltas();
        assert!(!primitives.is_empty());
        (ui, tessellate, painted)
    }

    /// Draws at least 60 frames, and more until `ready`, so reads, avatars and fonts settle.
    fn settle(&self, app: &mut Workspace, ready: impl Fn(&Workspace) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut shift = 0;
        while shift < 60 || !ready(app) {
            assert!(Instant::now() < deadline, "the measured workspace did not settle");
            app.receive(&self.ctx);
            self.frame(app, shift as f32);
            std::thread::sleep(Duration::from_millis(5));
            shift += 1;
        }
    }

    /// Times [`FRAMES`] frames of `what` and returns their line: median, p95 and max of the
    /// update and of tessellation, and the shapes painted.
    fn measure(&self, app: &mut Workspace, what: &str, accesskit: bool) -> String {
        if accesskit {
            self.ctx.enable_accesskit();
        } else {
            self.ctx.disable_accesskit();
        }
        self.frame(app, 0.);
        let (mut ui, mut tessellate, mut shapes) = (vec![], vec![], 0);
        for shift in 0..FRAMES {
            app.receive(&self.ctx);
            let (u, t, s) = self.frame(app, shift as f32 * 4.);
            ui.push(u);
            tessellate.push(t);
            shapes = s;
        }
        assert!(shapes > 300, "a full workspace was painted: {shapes} shapes");
        format!(
            "FRAME-TIME {what}, {}x{} pt, AccessKit {}: ui {}; tessellate {}; {shapes} shapes",
            self.size.x,
            self.size.y,
            if accesskit { "on" } else { "off" },
            spread(&mut ui),
            spread(&mut tessellate),
        )
    }
}

/// A large, merge-heavy history with a commit selected.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn frame_time_over_a_large_history() {
    const COMMITS: usize = 20_000;
    let fixture = Fixture::from("frame-time-history", |git, root| {
        let mut stream = String::new();
        let mut mark = 0;
        let mut previous = "refs/heads/main^0".to_owned();
        for index in 1..=COMMITS {
            let time = 1_700_000_000 + index * 60;
            let person = index % 37;
            let mut commit = |branch: &str, from: &str, merge: Option<&str>, subject: String| {
                mark += 1;
                let message = format!("{subject}\n\nBody line for commit {index}.");
                let content = format!("line {index}\n");
                let _ = write!(
                    stream,
                    "commit refs/heads/{branch}\nmark :{mark}\nauthor Person {person} <p{person}@example.invalid> {time} +0000\ncommitter Fixture <fixture@example.invalid> {time} +0000\ndata {}\n{message}\nfrom {from}\n",
                    message.len()
                );
                if let Some(merge) = merge {
                    let _ = writeln!(stream, "merge {merge}");
                }
                let _ = write!(stream, "M 100644 inline src/file{}.txt\ndata {}\n{content}\n", index % 50, content.len());
                format!(":{mark}")
            };
            previous = if index % 25 == 0 {
                let side = commit("side", &previous, None, format!("Side work before {index}"));
                let side = commit("side", &side, None, format!("More side work before {index}"));
                commit("main", &previous, Some(&side), format!("Merge side work {index}"))
            } else {
                commit("main", &previous, None, format!("Change {index} to the large fixture"))
            };
            if index % 200 == 0 {
                let _ = write!(stream, "reset refs/heads/topic/{index}\nfrom {previous}\n\nreset refs/tags/v{index}\nfrom {previous}\n\n");
            }
        }
        stream.push_str("done\n");
        run_git(git, root, &["fast-import", "--quiet", "--done"], stream.as_bytes());
    });
    let probe = Probe::new();
    let mut app = fixture.app(&probe.ctx);
    let rows = app.tabs[0].rows.as_ref().unwrap();
    let commits = rows.len();
    assert!(commits > COMMITS, "{commits}");
    app.tabs[0].selected = rows.hash(2);
    probe.settle(&mut app, |_| true);
    let what = format!("{commits} commits");
    let report = [false, true].map(|accesskit| probe.measure(&mut app, &what, accesskit));
    println!("{}", report.join("\n"));
}

/// The sidebar with its Branches, Remotes and Tags sections open over 3,000 remote branches
/// and 2,000 tags.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn frame_time_over_many_refs() {
    const REMOTE_BRANCHES: usize = 3_000;
    const TAGS: usize = 2_000;
    let fixture = Fixture::from("frame-time-refs", |git, root| {
        let commits = run_git(git, root, &["rev-list", "main"], &[]);
        let commits: Vec<&str> = commits.lines().collect();
        let mut updates = String::new();
        for index in 0..REMOTE_BRANCHES {
            let _ = writeln!(updates, "create refs/remotes/origin/feature/topic-{index:04} {}", commits[index % commits.len()]);
        }
        for index in 0..TAGS {
            let _ = writeln!(updates, "create refs/tags/release-{index:04} {}", commits[index * 7 % commits.len()]);
        }
        run_git(git, root, &["update-ref", "--stdin"], updates.as_bytes());
        run_git(git, root, &["pack-refs", "--all"], &[]);
        run_git(git, root, &["remote", "add", "origin", "no-contact::fixture"], &[]);
    });
    let probe = Probe::new();
    let mut app = fixture.app(&probe.ctx);
    let path = app.tabs[0].path.clone();
    for section in ["Branches", "Remotes", "Remotes/origin", "Tags"] {
        app.settings.set_sidebar_section_open(&path, section, true);
    }
    probe.settle(&mut app, |app| app.tabs[0].sidebar.value.is_some());
    let references = app.tabs[0].history.as_ref().unwrap().snapshot.references.len();
    assert!(references >= REMOTE_BRANCHES + TAGS, "{references}");
    let what = format!("{references} refs, sidebar sections open");
    let report = [false, true].map(|accesskit| probe.measure(&mut app, &what, accesskit));
    println!("{}", report.join("\n"));
}

/// History's Commit tab in the details pane for a commit of 10,000 files, first with every
/// file closed, then with the first one's 3,000-line diff open.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn frame_time_over_a_large_commit() {
    const FILES: usize = 10_000;
    const LONG: &str = "aaa/long.txt";
    let fixture = Fixture::from("frame-time-commit", |git, root| {
        let long: String = (1..=3_000).map(|line| format!("line {line} of the long file\n")).collect();
        let message = "Change ten thousand files";
        let mut stream = format!(
            "blob\nmark :1\ndata 6\nsmall\n\nblob\nmark :2\ndata {}\n{long}\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata {}\n{message}\nfrom refs/heads/main^0\nM 100644 :2 {LONG}\n",
            long.len(),
            message.len(),
        );
        for index in 1..FILES {
            let _ = writeln!(stream, "M 100644 :1 src/module{:02}/file{index:05}.txt", index % 40);
        }
        stream.push_str("\ndone\n");
        run_git(git, root, &["fast-import", "--quiet", "--done"], stream.as_bytes());
    });
    let probe = Probe::new();
    let mut app = fixture.app(&probe.ctx);
    app.settings.set("RustDetailsTab", serde_json::json!(0));
    let shown = |app: &Workspace| {
        let pane = app.tabs[0].comparison.as_ref()?;
        let (diff, files) = pane.shown();
        Some((diff.map(str::to_owned), files.len()))
    };
    probe.settle(&mut app, |app| shown(app).is_some_and(|(_, files)| files == FILES));
    let mut report = vec![];
    let what = format!("Commit tab of a commit of {FILES} files");
    for accesskit in [false, true] {
        report.push(probe.measure(&mut app, &what, accesskit));
    }
    let commit = app.tabs[0].selected_commit().unwrap();
    app.tabs[0].comparison.as_mut().unwrap().select_file(&commit, LONG, &probe.ctx);
    probe.settle(&mut app, |app| shown(app).is_some_and(|(diff, _)| diff.as_deref() == Some(LONG)));
    let what = format!("{what}, its 3000-line first file open");
    for accesskit in [false, true] {
        report.push(probe.measure(&mut app, &what, accesskit));
    }
    println!("{}", report.join("\n"));
}
