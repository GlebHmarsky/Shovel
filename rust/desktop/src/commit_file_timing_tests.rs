//! Measurement, not a speed check: how long stage, unstage and discard in Local Changes take
//! from the click to the frame that shows the moved row, and how long an external change takes
//! to appear, on a generated normal repository and a generated Git LFS repository. The
//! repository watcher runs as the workspace runs it. Run alone (it counts Shovel's Git starts):
//! `cargo test --release -p shovel-desktop --bin Shovel commit::queue_tests::file_timing_tests -- --ignored --nocapture`
//! or `scripts/Measure-FileOperations.ps1`. SHOVEL_FILEOPS_* size the fixtures as in
//! `rust/core/tests/file_operation_timings.rs`.
use super::*;
use crate::repository_watch::Watch;
use std::{
    collections::BTreeMap,
    io::{Seek, SeekFrom, Write},
};

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
fn random(size: usize, seed: u64) -> Vec<u8> {
    let mut buffer = vec![0u8; size];
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for chunk in buffer.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
    }
    buffer
}
fn edit_in_place(file: &Path, salt: u8) {
    let mut handle = fs::OpenOptions::new().write(true).open(file).unwrap();
    handle.seek(SeekFrom::Start(100)).unwrap();
    handle.write_all(&[salt, salt ^ 0xA5]).unwrap();
}
fn text_files(root: &Path, count: usize) {
    for n in 0..count {
        let directory = root.join(format!("src/d{:02}", n % 50));
        fs::create_dir_all(&directory).unwrap();
        let line = format!("file {n} line of ordinary source text for the fixture\n");
        fs::write(directory.join(format!("f{n:05}.txt")), line.repeat(40)).unwrap();
    }
}
/// A repository at `temp/repo` and the file the samples act on. Git LFS is configured in both
/// kinds, as Git for Windows configures it system-wide.
fn fixture(temp: &Path, lfs: bool) -> (Git, PathBuf, &'static str) {
    let config = temp.join("isolated.config");
    fs::write(
        &config,
        "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n\
         [filter \"lfs\"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge -- %f\nprocess = git-lfs filter-process\nrequired = true\n\
         [lfs]\nstandalonetransferagent = lfs-standalone-file\n",
    )
    .unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let root = temp.join("repo");
    let files = env("SHOVEL_FILEOPS_FILES", 5000);
    if !lfs {
        fs::create_dir(&root).unwrap();
        command(&git, &root, &["init", "--initial-branch=main"]);
        text_files(&root, files);
        fs::write(root.join("target.txt"), "base\n".repeat(200)).unwrap();
        command(&git, &root, &["add", "--all"]);
        command(&git, &root, &["commit", "--quiet", "-m", "base"]);
        for n in 0..10 {
            fs::write(root.join(format!("src/d{:02}/f{n:05}.txt", n % 50)), format!("edited {n}\n")).unwrap();
        }
        return (git, root, "target.txt");
    }
    let source = temp.join("source");
    let remote = temp.join("remote.git");
    fs::create_dir_all(source.join("assets")).unwrap();
    command(&git, &source, &["init", "--initial-branch=main"]);
    command(&git, temp, &["init", "--bare", "--initial-branch=main", remote.to_str().unwrap()]);
    fs::write(source.join(".gitattributes"), "*.bin filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    text_files(&source, files / 5);
    let count = env("SHOVEL_FILEOPS_LFS_FILES", 100);
    let size = env("SHOVEL_FILEOPS_LFS_MB", 400) * 1024 * 1024 / count;
    for n in 0..count {
        fs::write(source.join(format!("assets/a{n:04}.bin")), random(size, n as u64 + 1)).unwrap();
    }
    let big = env("SHOVEL_FILEOPS_TARGET_MB", 32) * 1024 * 1024;
    fs::write(source.join("big.bin"), random(big, 7777)).unwrap();
    command(&git, &source, &["add", "--all"]);
    command(&git, &source, &["commit", "--quiet", "-m", "assets"]);
    let url = format!("file:///{}", remote.to_str().unwrap().replace('\\', "/"));
    command(&git, &source, &["push", "--quiet", &url, "main"]);
    command(&git, temp, &["clone", "--quiet", &url, root.to_str().unwrap()]);
    fs::remove_dir_all(&source).unwrap();
    for n in 0..env("SHOVEL_FILEOPS_DIRTY_LFS", 5) {
        edit_in_place(&root.join(format!("assets/a{n:04}.bin")), 0x11);
    }
    (git, root, "big.bin")
}

struct Timing {
    h: Harness,
    watch: Watch,
    /// Debounced watcher notifications and full scans started since the last action began.
    notifications: usize,
    scans: usize,
}
struct Sample {
    to_row: Duration,
    processes_to_row: usize,
    to_settled: Duration,
    processes_to_settled: usize,
    notifications: usize,
    scans: usize,
}
impl Timing {
    fn new(temp: tempfile::TempDir, git: Git, root: PathBuf) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(true);
        let directory = temp.path().join("drafts");
        let editor = Editor::new(root.clone(), Arc::new(git), Scheduler::default(), drafts::Store { directory });
        let mut h = Harness {
            _temp: temp,
            ctx,
            editor,
            activity: Default::default(),
            show_activity: false,
            modifiers: egui::Modifiers::NONE,
        };
        let (watch, ready) = Watch::start(root, &h.ctx).expect("repository watcher");
        ready.recv_timeout(Duration::from_secs(20)).expect("watcher ready");
        h.editor.initialize(&h.ctx);
        h.until(|e| e.draft_loaded && e.context.is_some() && !e.loading);
        let mut timing = Self { h, watch, notifications: 0, scans: 0 };
        timing.settle();
        timing
    }
    /// One frame as the workspace runs it: debounced watcher changes mark Local Changes stale.
    /// Returns the accessible labels painted.
    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<String> {
        let changes = self.watch.poll(&self.h.ctx);
        self.h.editor.set_watched(self.watch.available());
        if changes.worktree() {
            self.notifications += 1;
            self.h.editor.external_paths(self.watch.take_touched());
        }
        let loading = self.h.editor.loading;
        let out = released(self.h.render(events));
        self.scans += usize::from(!loading && self.h.editor.loading);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        nodes.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
    }
    fn idle(&self) -> bool {
        let e = &self.h.editor;
        !e.busy && !e.loading && !e.refresh_pending && e.refresh_paths.is_none() && !e.has_working_queue()
    }
    /// Frames until Local Changes has been idle for 400 ms (past the 80 ms watcher debounce);
    /// returns when that idle stretch began.
    fn settle(&mut self) -> Instant {
        let started = Instant::now();
        let mut since: Option<(Instant, usize)> = None;
        loop {
            self.frame(vec![]);
            if self.idle() {
                let (at, _) = *since.get_or_insert((Instant::now(), process::started()));
                if at.elapsed() >= Duration::from_millis(400) {
                    return at;
                }
            } else {
                since = None;
            }
            assert!(started.elapsed() < Duration::from_secs(60), "{:?}", self.h.editor.status);
            thread::sleep(Duration::from_millis(2));
        }
    }
    fn until_row(&mut self, label: &str, present: bool) {
        let started = Instant::now();
        while self.frame(vec![]).iter().any(|l| l == label) != present {
            assert!(started.elapsed() < Duration::from_secs(60), "{label}: {:?}", self.h.editor.status);
            thread::sleep(Duration::from_millis(1));
        }
    }
    fn point(&mut self, label: &str) -> egui::Pos2 {
        self.h.point(label)
    }
    fn press(&mut self, at: egui::Pos2, button: egui::PointerButton) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE }]);
        }
    }
    fn click(&mut self, label: &str) {
        let at = self.point(label);
        self.press(at, egui::PointerButton::Primary);
    }
    /// Presses `button`, then times the frames until `row` is painted (or gone) and until
    /// Local Changes settles.
    fn act(&mut self, button: &str, row: &str, present: bool) -> Sample {
        let at = self.point(button);
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.notifications = 0;
        self.scans = 0;
        let (started, before) = (Instant::now(), process::started());
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.until_row(row, present);
        let (to_row, processes_to_row) = (started.elapsed(), process::started() - before);
        let settled = self.settle();
        Sample {
            to_row,
            processes_to_row,
            to_settled: settled - started,
            processes_to_settled: process::started() - before,
            notifications: self.notifications,
            scans: self.scans,
        }
    }
    /// Time from an external change (already made) until `row` is painted.
    fn external(&mut self, row: &str) -> Sample {
        self.notifications = 0;
        self.scans = 0;
        let (started, before) = (Instant::now(), process::started());
        self.until_row(row, true);
        let (to_row, processes_to_row) = (started.elapsed(), process::started() - before);
        let settled = self.settle();
        Sample {
            to_row,
            processes_to_row,
            to_settled: settled.saturating_duration_since(started),
            processes_to_settled: process::started() - before,
            notifications: self.notifications,
            scans: self.scans,
        }
    }
}

fn mark(label: &str) {
    if std::env::var_os("SHOVEL_TRACE_PROCESSES").is_some() {
        eprintln!("MARK {label}");
    }
}

#[test]
#[ignore = "measurement: builds large disposable repositories; run alone"]
fn measure_file_operation_latency() {
    let samples = env("SHOVEL_FILEOPS_SAMPLES", 5);
    let mut results: BTreeMap<(&str, &str), Vec<Sample>> = BTreeMap::new();
    for (kind, lfs) in [("normal", false), ("lfs", true)] {
        let temp = tempfile::tempdir().unwrap();
        let (git, root, target) = fixture(temp.path(), lfs);
        let mut t = Timing::new(temp, git, root.clone());
        let unstaged = format!("Unstaged · Modified · {target}");
        let staged = format!("Staged · Modified · {target}");
        let mut record = |action: &'static str, sample: Sample| {
            println!(
                "MEASURE {}",
                serde_json::json!({"test": "desktop", "repository": kind, "action": action,
                    "to_row_ms": sample.to_row.as_secs_f64() * 1000., "processes_to_row": sample.processes_to_row,
                    "to_settled_ms": sample.to_settled.as_secs_f64() * 1000., "processes_to_settled": sample.processes_to_settled,
                    "watch_notifications": sample.notifications, "full_scans": sample.scans})
            );
            results.entry((kind, action)).or_default().push(sample);
        };
        for sample in 0..samples {
            mark(&format!("{kind} sample {sample} external edit"));
            edit_in_place(&root.join(target), sample as u8 ^ 0x5A);
            record("external edit (watcher)", t.external(&unstaged));

            t.click(&unstaged);
            t.settle();
            mark(&format!("{kind} sample {sample} stage"));
            record("stage", t.act(&text("CommitStage"), &staged, true));

            t.click(&staged);
            t.settle();
            mark(&format!("{kind} sample {sample} unstage"));
            record("unstage", t.act(&text("CommitUnstage"), &unstaged, true));

            let at = t.point(&unstaged);
            t.press(at, egui::PointerButton::Secondary);
            t.frame(vec![]);
            t.click(&text("FileDiscardMenu"));
            t.frame(vec![]);
            mark(&format!("{kind} sample {sample} discard"));
            record("discard", t.act(&text("FileDiscardButton"), &unstaged, false));
            assert_eq!(t.h.editor.status, Some(text("CommitSucceededDiscard")));

            // Another tool stages and unstages: only the watcher tells Shovel.
            edit_in_place(&root.join(target), sample as u8 ^ 0x3C);
            t.external(&unstaged);
            command(&t.h.editor.git, &root, &["add", "--", target]);
            mark(&format!("{kind} sample {sample} external stage"));
            record("external stage (watcher)", t.external(&staged));
            command(&t.h.editor.git, &root, &["reset", "--quiet", "--", target]);
            command(&t.h.editor.git, &root, &["checkout-index", "--force", "--", target]);
            t.settle();
            let new = format!("ext-{sample}.txt");
            fs::write(root.join(&new), "new\n").unwrap();
            mark(&format!("{kind} sample {sample} external new file"));
            record("external new file (watcher)", t.external(&format!("Untracked · {new}")));
            fs::remove_file(root.join(&new)).unwrap();
            t.settle();
        }
    }
    println!(
        "{:<7} {:<28} {:>9} {:>6} {:>11} {:>6} {:>7} {:>6}",
        "repo", "action (medians)", "row ms", "procs", "settled ms", "procs", "notify", "scans"
    );
    for ((kind, action), samples) in &results {
        let median = |f: &dyn Fn(&Sample) -> f64| {
            let mut values = samples.iter().map(f).collect::<Vec<_>>();
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        };
        println!(
            "{kind:<7} {action:<28} {:>9.0} {:>6} {:>11.0} {:>6} {:>7} {:>6}",
            median(&|s| s.to_row.as_secs_f64() * 1000.),
            median(&|s| s.processes_to_row as f64),
            median(&|s| s.to_settled.as_secs_f64() * 1000.),
            median(&|s| s.processes_to_settled as f64),
            median(&|s| s.notifications as f64),
            median(&|s| s.scans as f64),
        );
    }
}
