//! A stash of many small Git LFS files, as a colleague's 160 dialogue assets: the whole
//! workspace runs headless with Local Changes open and the repository watcher on, and every
//! frame is timed while the stash runs. Prints one `MEASURE` line per action; run alone for
//! honest Git start counts (`scripts/Measure-LfsStash.ps1`). Skipped when git-lfs is absent.
use crate::{Workspace, history_view::tests::wait, workspace_interaction_tests::frame};
use eframe::egui;
use shovel_core::{
    git::Git,
    process::{self, Cancellation, Lifetime},
    stashes::Action,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn command(git: &Git, root: &Path, args: &[&str]) {
    let result = process::run(
        &git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1024 * 1024),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(result.success(), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
}

/// Random bytes from a xorshift stream, distinct per seed.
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

/// Git with an isolated configuration that has Git LFS's filter, as Git for Windows sets it
/// up system-wide; `None` when git-lfs is not installed.
fn lfs_git(directory: &Path) -> Option<Git> {
    let config = directory.join("isolated.config");
    fs::write(
        &config,
        "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n\
         [filter \"lfs\"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge -- %f\nprocess = git-lfs filter-process\nrequired = true\n",
    )
    .unwrap();
    let mut git = crate::history_view::tests::discovered_git();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let probe = process::run(
        &git.request(directory, ["lfs", "version"], Lifetime::AcceptedCommand, 65536),
        &Cancellation::default(),
        None,
    );
    probe.is_ok_and(|result| result.success()).then_some(git)
}

/// `files` committed LFS assets of `size` bytes in `dialogue/`, each changed in the worktree.
fn lfs_fixture(temp: &Path, files: usize, size: usize) -> Option<(Arc<Git>, PathBuf)> {
    let git = lfs_git(temp)?;
    let root = temp.join("repo");
    fs::create_dir_all(root.join("dialogue")).unwrap();
    command(&git, &root, &["init", "--initial-branch=main"]);
    fs::write(root.join(".gitattributes"), "*.bin filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    for n in 0..files {
        fs::write(root.join(format!("dialogue/line{n:04}.bin")), random(size, n as u64 + 1)).unwrap();
    }
    command(&git, &root, &["add", "--all"]);
    command(&git, &root, &["commit", "--quiet", "-m", "dialogue"]);
    for n in 0..files {
        fs::write(root.join(format!("dialogue/line{n:04}.bin")), random(size, n as u64 + 100_000)).unwrap();
    }
    Some((Arc::new(git), root))
}

/// What one action cost while the workspace kept drawing frames.
struct Sample {
    total: Duration,
    git_starts: usize,
    frames: usize,
    worst_frame: Duration,
    /// Frames of 50 ms or more.
    slow_frames: usize,
    /// Header lines the run showed while it ran, in order, without repeats.
    header: Vec<String>,
    /// Closing Shovel and staging a file were tried while the stash ran.
    tried_exit: bool,
}

struct Run {
    ctx: egui::Context,
    app: Workspace,
    root: PathBuf,
    git: Arc<Git>,
}

impl Run {
    /// The workspace with `root` open and Local Changes shown in it, settled.
    fn open(git: Arc<Git>, root: PathBuf, drafts: &Path) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(true);
        let mut app = crate::workspace_interaction_tests::workspace();
        app.tabs.clear();
        app.git = Some(git.clone());
        app.settings.set("AutoFetchEnabled", serde_json::json!(false));
        app.settings.set("CommitInWorkspace", serde_json::json!(true));
        app.draft_store = Some(shovel_core::drafts::Store { directory: drafts.to_path_buf() });
        app.open(root.clone(), &ctx);
        wait(&mut app, &ctx);
        app.open_commit();
        let mut run = Self { ctx, app, root, git };
        run.settle(|app| app.editors.first().is_some_and(|e| e.context.is_some()));
        run
    }

    /// One frame as the window draws it, `logic` (results from workers) then `ui`; returns
    /// how long the UI thread spent on it.
    fn frame(&mut self) -> Duration {
        let started = Instant::now();
        self.app.receive(&self.ctx);
        frame(&self.ctx, &mut self.app, vec![]).drop_without_applying_deltas();
        started.elapsed()
    }

    /// Frames every 16 ms until `ready` holds, no accepted work remains and no Git process
    /// started for 500 ms (past the watcher's debounce and Local Changes' re-read).
    fn settle(&mut self, ready: impl Fn(&Workspace) -> bool) {
        let started = Instant::now();
        let mut quiet = (Instant::now(), process::started());
        loop {
            self.frame();
            let count = process::started();
            if count != quiet.1 || !ready(&self.app) || self.app.scheduler.has_accepted_work() {
                quiet = (Instant::now(), count);
            } else if quiet.0.elapsed() >= Duration::from_millis(500) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "workspace did not settle: editors {:?}",
                self.app.editors.iter().map(|e| e.progress()).collect::<Vec<_>>(),
            );
            thread::sleep(Duration::from_millis(16));
        }
    }

    /// While the stash runs: closing Shovel is refused with a notice that says why (the
    /// accepted stash finishes), and a Stage click, which waits behind the stash, shows as
    /// queued in the header instead of doing nothing visible.
    fn try_exit_and_stage(&mut self) {
        self.app.close(&self.ctx);
        assert_eq!(self.app.notice.as_deref(), Some(crate::strings::text("AppCommandRunningClose").as_str()));
        assert!(!self.app.exit_ready && !self.app.pending_exit && !self.app.closing);
        self.app.notice = None;
        let snapshot = self.app.tabs[0].observed_snapshot().unwrap().clone();
        let (request, _) = self.app.scheduler.submit(
            snapshot.identity.fingerprint.clone(),
            shovel_core::case::path_key(&snapshot.common_directory),
            "test-stage".into(),
            shovel_core::scheduler::Lane::WorkingCopy,
            || shovel_core::scheduler::Outcome::Succeeded,
            |_| {},
        );
        self.app.operations.record_owned(
            self.root.clone(),
            crate::commit::OwnedActivity {
                request,
                label: "CommitPhaseStage",
                status: String::new(),
                output: String::new(),
                done: false,
                failed: false,
                reopen_commit: None,
                inline: false,
            },
        );
        let busy = crate::header_status::current(&self.app.operations, &Default::default(), &self.app.scheduler, Some(&self.root))
            .expect("the stash shows in the header");
        assert!(
            busy.context.contains(&crate::strings::format("HeaderQueued", &["1"])),
            "{:?}",
            busy.context
        );
    }

    /// Submits `action` as the Repository menu and the Stashes window do, then draws frames
    /// every 16 ms until it finished and the workspace settled.
    fn act(&mut self, name: &str, label: &'static str, action: Action, ready: impl Fn(&Workspace) -> bool) -> Sample {
        // For `Measure-LfsStash.ps1`, which counts the traced Git commands between marks.
        let trace = std::env::var_os("SHOVEL_TRACE_PROCESSES").is_some();
        if trace {
            eprintln!("MARK {name} start");
        }
        let snapshot = self.git.inspect(&self.root, &Cancellation::default()).unwrap();
        let (started, before) = (Instant::now(), process::started());
        let git = self.git.clone();
        self.app.operations.submit_stash(label, action, &snapshot, git, &self.app.scheduler, &self.ctx);
        let mut sample = Sample {
            total: Duration::ZERO,
            git_starts: 0,
            frames: 0,
            worst_frame: Duration::ZERO,
            slow_frames: 0,
            header: vec![],
            tried_exit: false,
        };
        let mut quiet = (Instant::now(), process::started());
        loop {
            let took = self.frame();
            sample.frames += 1;
            sample.worst_frame = sample.worst_frame.max(took);
            sample.slow_frames += usize::from(took >= Duration::from_millis(50));
            if let Some(busy) = crate::header_status::current(
                &self.app.operations,
                &Default::default(),
                &self.app.scheduler,
                Some(&self.root),
            ) {
                let line = format!("{} {}", busy.title, busy.context_line());
                if sample.header.last() != Some(&line) {
                    sample.header.push(line);
                }
            }
            if !sample.tried_exit
                && self.app.scheduler.active_records().iter().any(|r| r.running && r.key.starts_with("stash:"))
            {
                sample.tried_exit = true;
                self.try_exit_and_stage();
            }
            let count = process::started();
            if count != quiet.1 || !ready(&self.app) || self.app.scheduler.has_accepted_work() {
                quiet = (Instant::now(), count);
            } else if quiet.0.elapsed() >= Duration::from_millis(500) {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(120), "{label} did not settle");
            thread::sleep(Duration::from_millis(16));
        }
        sample.total = quiet.0 - started;
        sample.git_starts = quiet.1 - before;
        if trace {
            eprintln!("MARK {name} end");
        }
        sample
    }
}

fn print(action: &str, number: usize, sample: &Sample) {
    println!(
        "MEASURE {}",
        serde_json::json!({
            "action": action,
            "sample": number,
            "total_ms": sample.total.as_secs_f64() * 1000.,
            "git_starts": sample.git_starts,
            "frames": sample.frames,
            "worst_frame_ms": sample.worst_frame.as_secs_f64() * 1000.,
            "slow_frames": sample.slow_frames,
            "header": sample.header,
        })
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stash_of_many_lfs_files_keeps_frames_short_and_shows_progress() {
    let temp = tempfile::tempdir().unwrap();
    let files = env("SHOVEL_LFS_STASH_FILES", 160);
    let size = env("SHOVEL_LFS_STASH_BYTES", 20_000);
    let Some((git, root)) = lfs_fixture(temp.path(), files, size) else {
        eprintln!("SKIPPED: git-lfs is not installed");
        return;
    };
    let mut run = Run::open(git.clone(), root.clone(), &temp.path().join("drafts"));
    let changes = |app: &Workspace| app.editors[0].context.as_ref().map(|c| c.entries.len());
    assert_eq!(changes(&run.app), Some(files));
    // Several samples on one machine say more than one: SHOVEL_LFS_STASH_SAMPLES.
    for sample in 1..=env("SHOVEL_LFS_STASH_SAMPLES", 1) {
        let push = run.act(
            &format!("stash push #{sample}"),
            "ActionTitleStashCreate",
            Action::Create { message: format!("dialogue {sample}"), include_untracked: false },
            move |app| changes(app) == Some(0),
        );
        print("stash push", sample, &push);
        let list = git.stashes(&git.inspect(&root, &Cancellation::default()).unwrap(), &Cancellation::default()).unwrap();
        assert_eq!(list.entries.len(), sample);
        let target = shovel_core::stashes::Target::reviewed(&list, &list.entries[0]);
        let apply = run.act(
            &format!("stash apply #{sample}"),
            "ActionTitleStashApply",
            Action::Apply { target, restore_index: false, pop: false },
            move |app| changes(app) == Some(files),
        );
        print("stash apply", sample, &apply);
        for sample in [&push, &apply] {
            assert!(sample.tried_exit);
            // A hang guard, not a speed check: no frame waits for the stash's Git work.
            assert!(sample.worst_frame < Duration::from_secs(1), "{:?}", sample.worst_frame);
            let counted = crate::strings::format("StashUpdatingFiles", &[""]);
            assert!(sample.header.iter().any(|line| line.contains(counted.trim())), "{:?}", sample.header);
        }
    }
}
