#![cfg(windows)]
//! Where stage, unstage and discard spend their time in the core, on a generated normal
//! repository and a generated Git LFS repository (local bare remote, Git LFS's standalone file
//! transfer, no server). Measurement only; nothing here is a speed check. Run with:
//! `cargo test --release -p shovel-core --test file_operation_timings -- --ignored --nocapture`
//! `scripts/Measure-FileOperations.ps1` runs it with the desktop measurement. Size:
//! SHOVEL_FILEOPS_FILES (default 5000) text files, SHOVEL_FILEOPS_LFS_FILES (100) and
//! SHOVEL_FILEOPS_LFS_MB (400) for the LFS assets, SHOVEL_FILEOPS_TARGET_MB (32) for the LFS
//! file that is staged, SHOVEL_FILEOPS_DIRTY_LFS (5) LFS files left modified in the background,
//! SHOVEL_FILEOPS_SAMPLES (5). Prints medians and one `MEASURE {json}` line per sample.
use shovel_core::{
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::{Action, Context, Group},
};
use std::{
    collections::BTreeMap,
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
fn run(git: &Git, root: &Path, args: &[&str]) -> Duration {
    let request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 16 * 1024 * 1024);
    let started = Instant::now();
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    let elapsed = started.elapsed();
    assert!(result.success(), "{args:?} {}", String::from_utf8_lossy(&result.stderr));
    elapsed
}
/// A xorshift stream per file, so every object is distinct.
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
/// Change two bytes in place: same size, new content, as an editor saving an asset would.
fn edit_in_place(file: &Path, salt: u8) {
    let mut handle = fs::OpenOptions::new().write(true).open(file).unwrap();
    handle.seek(SeekFrom::Start(100)).unwrap();
    handle.write_all(&[salt, salt ^ 0xA5]).unwrap();
}

struct Fixture {
    git: Git,
    root: PathBuf,
    /// The file each sample stages, unstages and discards.
    target: String,
    lfs: bool,
}
/// Isolated configuration with the Git LFS filter, as Git for Windows installs it system-wide.
fn isolated_git(base: &Path) -> Git {
    let config = base.join("isolated.gitconfig");
    fs::write(
        &config,
        "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n[core]\nautocrlf = false\n\
         [filter \"lfs\"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge -- %f\nprocess = git-lfs filter-process\nrequired = true\n\
         [lfs]\nstandalonetransferagent = lfs-standalone-file\n",
    )
    .unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    git
}
fn write_text_files(root: &Path, count: usize) {
    for n in 0..count {
        let directory = root.join(format!("src/d{:02}", n % 50));
        fs::create_dir_all(&directory).unwrap();
        let line = format!("file {n} line of ordinary source text for the fixture\n");
        fs::write(directory.join(format!("f{n:05}.txt")), line.repeat(40)).unwrap();
    }
}
fn normal_fixture(base: &Path) -> Fixture {
    let git = isolated_git(base);
    let root = base.join("normal");
    fs::create_dir_all(&root).unwrap();
    run(&git, &root, &["init", "--quiet", "--initial-branch=main"]);
    write_text_files(&root, env("SHOVEL_FILEOPS_FILES", 5000));
    fs::write(root.join("target.txt"), "base\n".repeat(200)).unwrap();
    run(&git, &root, &["add", "--all"]);
    run(&git, &root, &["commit", "--quiet", "-m", "base"]);
    // Background work in progress the user is not touching.
    for n in 0..10 {
        fs::write(root.join(format!("src/d{:02}/f{n:05}.txt", n % 50)), format!("edited {n}\n")).unwrap();
    }
    Fixture { git, root, target: "target.txt".into(), lfs: false }
}
fn lfs_fixture(base: &Path) -> Fixture {
    let git = isolated_git(base);
    let source = base.join("lfs-source");
    let remote = base.join("lfs-remote.git");
    fs::create_dir_all(source.join("assets")).unwrap();
    fs::create_dir(&remote).unwrap();
    run(&git, &source, &["init", "--quiet", "--initial-branch=main"]);
    run(&git, &remote, &["init", "--quiet", "--bare", "--initial-branch=main"]);
    fs::write(source.join(".gitattributes"), "*.bin filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    write_text_files(&source, env("SHOVEL_FILEOPS_FILES", 5000) / 5);
    let files = env("SHOVEL_FILEOPS_LFS_FILES", 100);
    let size = env("SHOVEL_FILEOPS_LFS_MB", 400) * 1024 * 1024 / files;
    for n in 0..files {
        fs::write(source.join(format!("assets/a{n:04}.bin")), random(size, n as u64 + 1)).unwrap();
    }
    fs::write(source.join("big.bin"), random(env("SHOVEL_FILEOPS_TARGET_MB", 32) * 1024 * 1024, 7777)).unwrap();
    run(&git, &source, &["add", "--all"]);
    run(&git, &source, &["commit", "--quiet", "-m", "assets"]);
    let url = format!("file:///{}", remote.to_str().unwrap().replace('\\', "/"));
    run(&git, &source, &["push", "--quiet", &url, "main"]);
    let root = base.join("lfs");
    run(&git, base, &["clone", "--quiet", &url, root.to_str().unwrap()]);
    fs::remove_dir_all(&source).unwrap();
    for n in 0..env("SHOVEL_FILEOPS_DIRTY_LFS", 5) {
        edit_in_place(&root.join(format!("assets/a{n:04}.bin")), 0x11);
    }
    Fixture { git, root, target: "big.bin".into(), lfs: true }
}

#[derive(Default)]
struct Log {
    samples: BTreeMap<(String, String), Vec<(Duration, usize)>>,
    order: Vec<(String, String)>,
}
impl Log {
    fn add(&mut self, repo: &str, metric: &str, elapsed: Duration, processes: usize) {
        println!(
            "MEASURE {}",
            serde_json::json!({"test": "core", "repository": repo, "metric": metric,
                "milliseconds": elapsed.as_secs_f64() * 1000., "processes": processes})
        );
        let key = (repo.to_owned(), metric.to_owned());
        if !self.samples.contains_key(&key) {
            self.order.push(key.clone());
        }
        self.samples.entry(key).or_default().push((elapsed, processes));
    }
    fn print(&self) {
        println!("{:<8} {:<56} {:>10} {:>6}", "repo", "metric (median of samples)", "ms", "procs");
        for key in &self.order {
            let mut values = self.samples[key].clone();
            values.sort();
            let (time, _) = values[values.len() / 2];
            let mut counts = values.iter().map(|v| v.1).collect::<Vec<_>>();
            counts.sort();
            println!("{:<8} {:<56} {:>10.1} {:>6}", key.0, key.1, time.as_secs_f64() * 1000., counts[counts.len() / 2]);
        }
    }
}
/// Elapsed time and Git processes Shovel started for `work`.
fn measured<T>(work: impl FnOnce() -> T) -> (T, Duration, usize) {
    let (started, before) = (Instant::now(), process::started());
    let value = work();
    (value, started.elapsed(), process::started() - before)
}
fn mark(label: &str) {
    if std::env::var_os("SHOVEL_TRACE_PROCESSES").is_some() {
        eprintln!("MARK {label}");
    }
}
fn scan(git: &Git, root: &Path) -> Context {
    git.working_copy(root, &Cancellation::default()).unwrap()
}
/// Git LFS filter starts GIT_TRACE records while `work` runs: (filter-process, per-file clean).
fn lfs_filter_starts(git: &Git, trace: &Path, work: impl FnOnce(&Git)) -> (usize, usize) {
    let mut traced = git.clone();
    let _ = fs::remove_file(trace);
    traced.environment.insert("GIT_TRACE".into(), Some(trace.as_os_str().to_owned()));
    work(&traced);
    let text = fs::read_to_string(trace).unwrap_or_default();
    let count = |what: &str| text.lines().filter(|l| l.contains("run_command") && l.contains(what)).count();
    (count("git-lfs filter-process"), count("git-lfs clean"))
}

fn measure(fixture: &Fixture, samples: usize, log: &mut Log, trace: &Path) {
    let Fixture { git, root, target, lfs } = fixture;
    let repo = if *lfs { "lfs" } else { "normal" };
    let file = root.join(target);
    let status = ["status", "--porcelain=v2", "-z", "--untracked-files=all", "--ignored=no"];
    // Git alone, one process each, the same work Shovel's commands do.
    for _ in 0..samples {
        let t = run(git, root, &status);
        log.add(repo, "git status (Git alone, filters on)", t, 1);
        edit_in_place(&file, 0x22);
        let t = run(git, root, &["add", "--", target]);
        log.add(repo, "git add <target> (Git alone)", t, 1);
        let t = run(git, root, &["reset", "--quiet", "HEAD", "--", target]);
        log.add(repo, "git reset HEAD <target> (Git alone)", t, 1);
        let t = run(git, root, &["checkout-index", "--force", "--", target]);
        log.add(repo, "git checkout-index <target> (Git alone)", t, 1);
    }
    // Shovel's calls, as the Local Changes queue and file menu make them.
    for sample in 0..samples {
        edit_in_place(&file, sample as u8 ^ 0x33);
        mark(&format!("{repo} sample {sample} cold scan"));
        let (context, t, p) = measured(|| scan(git, root));
        log.add(repo, "full scan, cold (working_copy)", t, p);
        mark(&format!("{repo} sample {sample} warm scan"));
        let (context, t, p) =
            measured(|| git.working_copy_after(root, Some(&context), &Cancellation::default()).unwrap());
        log.add(repo, "full scan, warm (working_copy_after)", t, p);
        let entry = context.change(Group::Unstaged, target).unwrap().clone();

        mark(&format!("{repo} sample {sample} stage"));
        let (done, t, p) =
            measured(|| git.execute_working_for_editor(&context, &Action::Stage(vec![entry]), None).unwrap());
        assert!(done.succeeded() && done.updated.is_ok());
        log.add(repo, "stage: total (execute_working_for_editor)", t, p);
        log.add(repo, "stage: validation before the command", done.validation_elapsed, 0);
        log.add(repo, "stage: git add command", done.command.elapsed, 1);
        log.add(repo, "stage: reconciliation after it", done.reconciliation_elapsed, 0);
        let partial = done.needs_full_scan;
        let staged = done.updated.unwrap();
        assert!(staged.change(Group::Staged, target).is_some());
        mark(&format!("{repo} sample {sample} follow-up scan"));
        let (staged, t, p) =
            measured(|| git.working_copy_after(root, Some(&staged), &Cancellation::default()).unwrap());
        log.add(
            repo,
            if partial { "stage: follow-up full scan (after path-limited result)" } else { "stage: follow-up full scan (after full result)" },
            t,
            p,
        );

        let entry = staged.change(Group::Staged, target).unwrap().clone();
        mark(&format!("{repo} sample {sample} unstage"));
        let (done, t, p) =
            measured(|| git.execute_working_for_editor(&staged, &Action::Unstage(vec![entry]), None).unwrap());
        assert!(done.succeeded() && done.updated.is_ok());
        log.add(repo, "unstage: total", t, p);
        log.add(repo, "unstage: validation before the command", done.validation_elapsed, 0);
        log.add(repo, "unstage: git reset command", done.command.elapsed, 1);
        log.add(repo, "unstage: reconciliation after it", done.reconciliation_elapsed, 0);
        let unstaged = done.updated.unwrap();
        let unstaged = git.working_copy_after(root, Some(&unstaged), &Cancellation::default()).unwrap();

        let entry = unstaged.change(Group::Unstaged, target).unwrap().clone();
        mark(&format!("{repo} sample {sample} discard"));
        let (done, t, p) = measured(|| git.discard_files(&unstaged, &[entry]).unwrap());
        assert!(done.succeeded(), "{:?}", done.message);
        log.add(repo, "discard: total (discard_files)", t, p);
        let command: Duration = done.commands.iter().map(|c| c.elapsed).sum();
        log.add(repo, "discard: git checkout-index command", command, done.commands.len());
        log.add(
            repo,
            "discard: everything but the command",
            t.saturating_sub(command),
            p.saturating_sub(done.commands.len()),
        );
        let partial = done.needs_full_scan;
        let after = done.updated.unwrap();
        assert!(after.change(Group::Unstaged, target).is_none());
        let (_, t, p) = measured(|| git.working_copy_after(root, Some(&after), &Cancellation::default()).unwrap());
        log.add(
            repo,
            if partial { "discard: follow-up full scan (after path-limited result)" } else { "discard: follow-up full scan (after full result)" },
            t,
            p,
        );

        // A new file takes the whole-status path.
        let new = format!("new-{sample}.txt");
        fs::write(root.join(&new), "new\n").unwrap();
        let context = scan(git, root);
        let entry = context.change(Group::Untracked, &new).unwrap().clone();
        mark(&format!("{repo} sample {sample} stage new"));
        let (done, t, p) =
            measured(|| git.execute_working_for_editor(&context, &Action::Stage(vec![entry]), None).unwrap());
        assert!(done.succeeded() && done.updated.is_ok());
        log.add(repo, "stage new file: total", t, p);
        log.add(repo, "stage new file: reconciliation (full scan)", done.reconciliation_elapsed, 0);
        run(git, root, &["rm", "--quiet", "--cached", "--", &new]);
        fs::remove_file(root.join(&new)).unwrap();
    }
    if !*lfs {
        return;
    }
    // Filter use: staging goes through one long-running filter process; Shovel's status reads
    // run with the filters switched off and hash candidate LFS files themselves.
    let assets = (10..20).map(|n| format!("assets/a{n:04}.bin")).collect::<Vec<_>>();
    for path in &assets {
        edit_in_place(&root.join(path), 0x44);
    }
    let context = scan(git, root);
    let entries = assets.iter().map(|p| context.change(Group::Unstaged, p).unwrap().clone()).collect();
    let (filter_process, clean) = lfs_filter_starts(git, trace, |traced| {
        assert!(traced.execute_working_for_editor(&context, &Action::Stage(entries), None).unwrap().succeeded());
    });
    println!(
        "LFS filter starts while staging {} LFS files: {filter_process} filter-process, {clean} per-file clean",
        assets.len()
    );
    let (filter_process, clean) = lfs_filter_starts(git, trace, |traced| {
        scan(traced, root);
    });
    println!("LFS filter starts during a full scan: {filter_process} filter-process, {clean} per-file clean");
    run(git, root, &["reset", "--quiet"]);
    for path in &assets {
        run(git, root, &["checkout-index", "--force", "--", path]);
    }
    // Re-hashing: a full scan with the background LFS edits, with none, and with files whose
    // timestamp alone changed (content equal to the commit, as after a save without edits).
    let dirty = env("SHOVEL_FILEOPS_DIRTY_LFS", 5);
    let asset_size = fs::metadata(root.join("assets/a0000.bin")).unwrap().len() / (1024 * 1024);
    for _ in 0..samples {
        let (_, t, p) = measured(|| scan(git, root));
        log.add(repo, &format!("full scan, {dirty} LFS files edited ({asset_size} MiB each)"), t, p);
    }
    for n in 0..dirty {
        run(git, root, &["checkout-index", "--force", "--", &format!("assets/a{n:04}.bin")]);
    }
    for _ in 0..samples {
        let (_, t, p) = measured(|| scan(git, root));
        log.add(repo, "full scan, no LFS file edited", t, p);
    }
    let touched = 20;
    for _ in 0..samples {
        for n in 30..30 + touched {
            let file = fs::OpenOptions::new().write(true).open(root.join(format!("assets/a{n:04}.bin"))).unwrap();
            file.set_modified(std::time::SystemTime::now()).unwrap();
        }
        let (context, t, p) = measured(|| scan(git, root));
        assert!(context.entries.iter().all(|e| !e.path.starts_with("assets/a003")));
        log.add(repo, &format!("full scan, {touched} LFS files touched, content unchanged"), t, p);
        let (_, t, p) = measured(|| scan(git, root));
        log.add(repo, &format!("full scan again, same {touched} touched files"), t, p);
    }
    for _ in 0..samples {
        let t = run(git, root, &status);
        log.add(repo, "git status (Git alone, filters on), after touches", t, 1);
    }
    let (_, t, p) = measured(|| scan(git, root));
    log.add(repo, "full scan after Git's own status refreshed the index", t, p);
}

#[test]
#[ignore = "measurement: builds large disposable repositories"]
fn measure_file_operations() {
    let samples = env("SHOVEL_FILEOPS_SAMPLES", 5);
    let temp = tempfile::tempdir().unwrap();
    let mut log = Log::default();
    let trace = temp.path().join("git-trace.txt");
    for kind in ["normal", "lfs"] {
        let started = Instant::now();
        let base = temp.path().join(kind);
        fs::create_dir(&base).unwrap();
        let fixture = if kind == "lfs" { lfs_fixture(&base) } else { normal_fixture(&base) };
        println!("{kind} fixture built in {:.1?}", started.elapsed());
        measure(&fixture, samples, &mut log, &trace);
    }
    log.print();
}
