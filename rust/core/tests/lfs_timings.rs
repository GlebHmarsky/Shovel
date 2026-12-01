#![cfg(windows)]
//! Large Git LFS discard and checkout, timed with Git alone and through Shovel's calls, on a
//! disposable fixture whose LFS objects live in a local bare remote (Git LFS's standalone file
//! transfer, no server). Run with:
//! `cargo test --release -p shovel-core --test lfs_timings -- --ignored --nocapture`
//! Size: SHOVEL_LFS_FILES (default 200) files per branch, SHOVEL_LFS_MB (default 1024) MiB per
//! branch, SHOVEL_LFS_SAMPLES (default 3) runs per measurement; it prints medians.
use shovel_core::{
    branches::{Action, Changes, Checkout},
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::Group,
};
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
fn run(git: &Git, root: &Path, args: &[&str], skip_smudge: bool) -> (process::Result, Duration) {
    run_input(git, root, args, skip_smudge, b"")
}
fn run_input(git: &Git, root: &Path, args: &[&str], skip_smudge: bool, input: &[u8]) -> (process::Result, Duration) {
    let mut request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1024 * 1024);
    request.input = input.to_vec();
    if skip_smudge {
        request.environment.insert("GIT_LFS_SKIP_SMUDGE".into(), Some("1".into()));
    }
    let started = Instant::now();
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    let elapsed = started.elapsed();
    assert!(result.success(), "{args:?} {}", String::from_utf8_lossy(&result.stderr));
    (result, elapsed)
}
fn median(mut values: Vec<Duration>) -> Duration {
    values.sort();
    values[values.len() / 2]
}
/// Random bytes, fast: a xorshift stream per file, so every object is distinct.
fn write_assets(root: &Path, files: usize, size: usize, seed: u64) {
    let mut buffer = vec![0u8; size];
    for n in 0..files {
        let mut state = seed ^ (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for chunk in buffer.chunks_mut(8) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
        }
        fs::write(root.join(format!("assets/a{n:04}.bin")), &buffer).unwrap();
    }
}
/// Change one byte of each file in place, as an editor saving a large asset would.
fn touch_assets(root: &Path, count: usize) {
    for n in 0..count {
        let mut file = fs::OpenOptions::new().write(true).open(root.join(format!("assets/a{n:04}.bin"))).unwrap();
        file.seek(SeekFrom::Start(100)).unwrap();
        file.write_all(&[n as u8 ^ 0x5A, 0xA5]).unwrap();
    }
}
fn remove_objects(root: &Path) {
    let objects = root.join(".git/lfs/objects");
    if objects.exists() {
        fs::remove_dir_all(objects).unwrap();
    }
}

#[test]
#[ignore = "measurement: builds a large disposable LFS repository"]
fn measure_lfs_discard_and_checkout() {
    let files = env("SHOVEL_LFS_FILES", 200);
    let size = env("SHOVEL_LFS_MB", 1024) * 1024 * 1024 / files;
    let samples = env("SHOVEL_LFS_SAMPLES", 3);
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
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
    let started = Instant::now();
    let source = base.join("source");
    let remote = base.join("remote.git");
    fs::create_dir_all(source.join("assets")).unwrap();
    fs::create_dir(&remote).unwrap();
    run(&git, &source, &["init", "--initial-branch=main"], false);
    run(&git, &remote, &["init", "--bare", "--initial-branch=main"], false);
    fs::write(source.join(".gitattributes"), "*.bin filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    write_assets(&source, files, size, 1);
    run(&git, &source, &["add", "--all"], false);
    run(&git, &source, &["commit", "--quiet", "-m", "main assets"], false);
    run(&git, &source, &["switch", "--quiet", "--create", "other"], false);
    write_assets(&source, files, size, 2);
    run(&git, &source, &["add", "--all"], false);
    run(&git, &source, &["commit", "--quiet", "-m", "other assets"], false);
    let url = format!("file:///{}", remote.to_str().unwrap().replace('\\', "/"));
    run(&git, &source, &["push", "--quiet", &url, "main", "other"], false);
    let clone = base.join("clone");
    run(&git, base, &["clone", "--quiet", &url, clone.to_str().unwrap()], true);
    run(&git, &clone, &["branch", "--quiet", "other", "origin/other"], false);
    fs::remove_dir_all(&source).unwrap();
    println!(
        "fixture: {files} files x {} KiB per branch ({} MiB), built in {:.1?}",
        size / 1024,
        files * size / (1024 * 1024),
        started.elapsed()
    );

    // Checkout: `other`'s objects are only in the remote, so Git LFS downloads every file.
    let reset = || {
        run(&git, &clone, &["switch", "--quiet", "--force", "main"], true);
        remove_objects(&clone);
    };
    let mut git_switch = Vec::new();
    for _ in 0..samples {
        reset();
        git_switch.push(run(&git, &clone, &["switch", "--quiet", "other"], false).1);
    }
    let (mut review, mut shovel, mut switch, mut lines, mut bytes) = (Vec::new(), Vec::new(), Vec::new(), 0, 0);
    let last = Arc::new(std::sync::Mutex::new(String::new()));
    for _ in 0..samples {
        reset();
        let cancel = Cancellation::default();
        let started = Instant::now();
        let reviewed = git.working_copy(&clone, &cancel).unwrap();
        review.push(started.elapsed());
        let target = reviewed.repository.references.iter().find(|r| r.name == "refs/heads/other").unwrap().clone();
        let progress = Arc::new(AtomicUsize::new(0));
        let observed = progress.clone();
        let latest = last.clone();
        let output: process::OutputCallback = Arc::new(move |stderr, chunk: &[u8]| {
            let text = String::from_utf8_lossy(chunk);
            if stderr && let Some(line) = text.split(['\r', '\n']).rfind(|l| l.starts_with("Filtering content:")) {
                observed.fetch_add(text.matches("Filtering content:").count(), Ordering::Relaxed);
                *latest.lock().unwrap() = line.trim().to_owned();
            }
        });
        let started = Instant::now();
        let context = git.prepare_local(&reviewed.repository, false, &cancel).unwrap();
        let action = Action::Checkout {
            target: Checkout::Branch(target),
            review: Arc::new(reviewed),
            changes: Changes::Keep,
            stash_message: String::new(),
        };
        let completed = git.execute_branch_observed(&context, &action, None, Some(output)).unwrap();
        shovel.push(started.elapsed());
        assert!(completed.succeeded(), "{:?} {}", completed.message, completed.output);
        let command = completed.commands.iter().find(|c| c.line.contains(" switch ")).unwrap();
        switch.push(command.elapsed);
        lines = progress.load(Ordering::Relaxed);
        bytes = completed.output.len();
    }
    assert_eq!(fs::metadata(clone.join("assets/a0000.bin")).unwrap().len(), size as u64);
    println!(
        "checkout with LFS download: git switch {:?}; Shovel prepare+execute_branch {:?} (its switch {:?}), review before it {:?}; {lines} progress updates observed, last {:?}, {bytes} bytes of output kept",
        median(git_switch),
        median(shovel),
        median(switch),
        median(review),
        last.lock().unwrap()
    );

    // Discard: `count` modified files, objects local (hydrated) and absent (downloaded again).
    for (count, local) in [(1, true), (files.min(100), true), (files.min(100), false)] {
        let paths = (0..count).map(|n| format!("assets/a{n:04}.bin")).collect::<Vec<_>>();
        let (mut git_restore, mut git_index) = (Vec::new(), Vec::new());
        let input = paths.iter().flat_map(|p| p.bytes().chain([0])).collect::<Vec<_>>();
        for _ in 0..samples {
            touch_assets(&clone, count);
            if !local {
                remove_objects(&clone);
            }
            // The command Shovel's discard runs, without its checks before and after.
            let args = ["checkout-index", "--index", "--force", "--stdin", "-z"];
            git_index.push(run_input(&git, &clone, &args, false, &input).1);
            touch_assets(&clone, count);
            if !local {
                remove_objects(&clone);
            }
            let mut args = vec!["restore", "--"];
            args.extend(paths.iter().map(String::as_str));
            git_restore.push(run(&git, &clone, &args, false).1);
        }
        let (mut status, mut discard) = (Vec::new(), Vec::new());
        for _ in 0..samples {
            touch_assets(&clone, count);
            if !local {
                remove_objects(&clone);
            }
            let started = Instant::now();
            let context = git.working_copy(&clone, &Cancellation::default()).unwrap();
            status.push(started.elapsed());
            let entries = context
                .entries
                .iter()
                .filter(|e| e.group == Group::Unstaged && paths.contains(&e.path))
                .cloned()
                .collect::<Vec<_>>();
            assert_eq!(entries.len(), count);
            let started = Instant::now();
            let completed = git.discard_files(&context, &entries).unwrap();
            discard.push(started.elapsed());
            assert!(completed.succeeded(), "{:?} {}", completed.message, completed.output);
            assert!(completed.updated.unwrap().entries.iter().all(|e| !paths.contains(&e.path)));
        }
        println!(
            "discard {count} file(s), objects {}: git restore {:?}, git checkout-index {:?}; Shovel discard_files {:?}, status read before it {:?}",
            if local { "local" } else { "downloaded" },
            median(git_restore),
            median(git_index),
            median(discard),
            median(status)
        );
    }
}
