#![cfg(windows)]
//! Shovel's own Git processes never race each other on the index; another program's
//! `index.lock` is waited out, and named when it outlasts the wait.
use shovel_core::{
    git::Git,
    index_lock,
    process::{self, Cancellation, Lifetime},
    scheduler::{Lane, Outcome, Scheduler},
    working::{Action, Error, Group},
};
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let result = process::run(
        &git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1024 * 1024),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap().trim_end().to_owned()
}

fn isolated_git(directory: &Path) -> Git {
    let config = directory.join("isolated.gitconfig");
    fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n[init]\ndefaultBranch = main\n[core]\nautocrlf = false\n").unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    git
}

/// Runs until `stop`, as a thread, and returns how many rounds it made.
fn background(stop: &Arc<AtomicBool>, mut round: impl FnMut(u32) + Send + 'static) -> thread::JoinHandle<u32> {
    let stop = stop.clone();
    thread::spawn(move || {
        let mut count = 0;
        while !stop.load(Ordering::Acquire) {
            count += 1;
            round(count);
        }
        count
    })
}

/// Queues `rounds` of Stage, Unstage, Stage and Commit on the Working copy lane at once, each
/// acting on a fresh read as the queue does, and returns the commits made. Anything but a
/// success or a stale selection is a failure.
fn click_rounds(git: &Git, root: &Path, scheduler: &Scheduler, common: &str, rounds: std::ops::Range<u32>, failures: &Arc<Mutex<Vec<String>>>) -> usize {
    let mut jobs = Vec::new();
    for round in rounds {
        for step in 0..4 {
            let (done, finished) = mpsc::channel();
            let (git, root, failures) = (git.clone(), root.to_path_buf(), failures.clone());
            scheduler.submit(
                "repository".into(),
                common.into(),
                format!("working:{round}:{step}"),
                Lane::WorkingCopy,
                move || {
                    if step == 0 {
                        fs::write(root.join("a.txt"), format!("round {round}\n")).unwrap();
                        fs::write(root.join("b.txt"), format!("other {round}\n")).unwrap();
                    }
                    let context = git.working_copy(&root, &Cancellation::default()).unwrap();
                    let rows = |group| context.entries.iter().filter(|e| e.group == group).cloned().collect::<Vec<_>>();
                    let action = match step {
                        0 | 2 => Action::Stage(rows(Group::Unstaged)),
                        1 => Action::Unstage(rows(Group::Staged)),
                        _ => Action::Commit { message: format!("round {round}"), amend: false },
                    };
                    let committed = match git.execute_working_for_editor(&context, &action, None) {
                        Ok(completed) if completed.succeeded() => step == 3,
                        Err(Error::Stale | Error::SelectionGone) => false,
                        Ok(completed) => {
                            let output = [completed.command.stdout, completed.command.stderr].concat();
                            failures.lock().unwrap().push(format!("{round}:{step}: {}", String::from_utf8_lossy(&output)));
                            false
                        }
                        Err(error) => {
                            failures.lock().unwrap().push(format!("{round}:{step}: {error:?}"));
                            false
                        }
                    };
                    let _ = done.send(committed);
                    Outcome::Succeeded
                },
                |_| {},
            );
            jobs.push(finished);
        }
    }
    jobs.into_iter().map(|finished| usize::from(finished.recv_timeout(Duration::from_secs(120)).unwrap())).sum()
}

/// Rapid Stage, Unstage and Commit through the scheduler while status reads (full and
/// path-limited, some cancelled midway) and automatic fetches run without pause. Shovel alone
/// never finds the index locked. Then an editor-like program refreshes the index with plain
/// `git status` and holds `index.lock` now and then: every click still succeeds. A brief
/// lock is waited out; a lock that outlasts the wait is named, and nothing changes.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn rapid_staging_beside_status_reads_and_automatic_fetch_never_meets_an_index_lock() {
    let temp = tempfile::tempdir().unwrap();
    let git = isolated_git(temp.path());
    let remote = temp.path().join("remote.git");
    let root = temp.path().join("local");
    command(&git, temp.path(), &["init", "--bare", remote.to_str().unwrap()]);
    command(&git, temp.path(), &["clone", remote.to_str().unwrap(), root.to_str().unwrap()]);
    for name in ["a.txt", "b.txt"] {
        fs::write(root.join(name), "base\n").unwrap();
    }
    command(&git, &root, &["add", "."]);
    command(&git, &root, &["commit", "-m", "base"]);
    command(&git, &root, &["push", "-u", "origin", "main"]);
    let pusher = temp.path().join("pusher");
    command(&git, temp.path(), &["clone", remote.to_str().unwrap(), pusher.to_str().unwrap()]);

    let scheduler = Scheduler::default();
    let stop = Arc::new(AtomicBool::new(false));
    let failures = Arc::new(Mutex::new(Vec::<String>::new()));
    let repository = git.working_copy(&root, &Cancellation::default()).unwrap().repository;
    let common = shovel_core::case::path_key(&repository.common_directory);
    let lock = repository.git_directory.join("index.lock");

    // Status refresh: full reads and path reads, every third one cancelled while it runs.
    let reads = background(&stop, {
        let (git, root) = (git.clone(), root.clone());
        move |count| {
            let cancel = Cancellation::default();
            if count % 3 == 0 {
                let cancel = cancel.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(15));
                    cancel.cancel();
                });
            }
            if let Ok(context) = git.working_copy(&root, &cancel) {
                let paths = BTreeSet::from(["a.txt".to_owned(), "b.txt".to_owned()]);
                let _ = git.refresh_paths(&context, &paths, &cancel);
            }
        }
    });
    // Automatic fetch on its own lane, each after a new remote commit.
    let fetches = background(&stop, {
        let (git, root, failures, scheduler, common) = (git.clone(), root.clone(), failures.clone(), scheduler.clone(), common.clone());
        move |count| {
            fs::write(pusher.join("remote.txt"), format!("{count}\n")).unwrap();
            command(&git, &pusher, &["commit", "-q", "--all", "--allow-empty", "-m", "remote"]);
            command(&git, &pusher, &["push", "-q", "origin", "HEAD:refs/heads/incoming"]);
            let (done, finished) = mpsc::channel();
            let (git, root, failures) = (git.clone(), root.clone(), failures.clone());
            scheduler.submit("repository".into(), common.clone(), format!("automatic-fetch:{count}"), Lane::Fetch, move || {
                let review = git.prepare_network(&root, &Cancellation::default());
                // A commit between the review and the fetch refuses it ("ActionChanged");
                // only a lock is this test's failure.
                let result = format!("{:?}", review.map(|review| git.automatic_fetch(&review, None, &Cancellation::default(), None).map(|c| c.output)));
                if result.contains("index.lock") {
                    failures.lock().unwrap().push(format!("fetch: {result}"));
                }
                let _ = done.send(());
                Outcome::Succeeded
            }, |_| {});
            let _ = finished.recv_timeout(Duration::from_secs(120));
        }
    });

    let refusals = index_lock::refusals();
    assert_eq!(click_rounds(&git, &root, &scheduler, &common, 0..3, &failures), 3);
    assert_eq!(index_lock::refusals(), refusals, "Shovel's own work held the index lock");
    assert!(failures.lock().unwrap().is_empty(), "{:#?}", failures.lock().unwrap());

    // Another program: plain `git status` takes the lock to refresh the index, and now and then
    // it holds the lock for a moment.
    let other = Arc::new(AtomicBool::new(false));
    let editor = background(&other, {
        let (git, root, lock) = (git.clone(), root.clone(), lock.clone());
        move |count| {
            let request = git.request(&root, ["status", "--porcelain"], Lifetime::AcceptedCommand, 1 << 20);
            let _ = process::run(&request, &Cancellation::default(), None);
            if count % 2 == 0 && fs::File::create_new(&lock).is_ok() {
                thread::sleep(Duration::from_millis(150));
                fs::remove_file(&lock).unwrap();
            }
            thread::sleep(Duration::from_millis(30));
        }
    });
    assert_eq!(click_rounds(&git, &root, &scheduler, &common, 3..5, &failures), 2);
    other.store(true, Ordering::Release);
    assert!(editor.join().unwrap() > 2);
    stop.store(true, Ordering::Release);
    let (reads, fetches) = (reads.join().unwrap(), fetches.join().unwrap());
    assert!(failures.lock().unwrap().is_empty(), "{:#?}", failures.lock().unwrap());
    assert!(reads > 5 && fetches > 1, "reads {reads}, fetches {fetches}");

    // A lock that `git add` meets and that goes 200 ms later: Stage waits and succeeds.
    fs::write(root.join("a.txt"), "held\n").unwrap();
    let context = git.working_copy(&root, &Cancellation::default()).unwrap();
    let stage = Action::Stage(context.entries.iter().filter(|e| e.group == Group::Unstaged).cloned().collect());
    fs::write(&lock, "").unwrap();
    let refusals = index_lock::refusals();
    let release = thread::spawn({
        let lock = lock.clone();
        move || {
            let deadline = Instant::now() + Duration::from_secs(60);
            while index_lock::refusals() == refusals && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(Duration::from_millis(200));
            fs::remove_file(lock).unwrap();
        }
    });
    assert!(git.execute_working_for_editor(&context, &stage, None).unwrap().succeeded());
    release.join().unwrap();
    assert_eq!(index_lock::refusals(), refusals + 1);

    // A lock that outlasts the wait: Unstage names it and leaves the index as it was.
    let context = git.working_copy(&root, &Cancellation::default()).unwrap();
    let unstage = Action::Unstage(vec![context.change(Group::Staged, "a.txt").unwrap().clone()]);
    fs::write(&lock, "").unwrap();
    let started = Instant::now();
    let result = git.execute_working_for_editor(&context, &unstage, None);
    assert!(matches!(&result, Err(Error::IndexLocked(path)) if path == &lock), "{:?}", result.err());
    assert!(started.elapsed() >= index_lock::PATIENCE);
    fs::remove_file(&lock).unwrap();
    let after = git.working_copy(&root, &Cancellation::default()).unwrap();
    assert!(after.change(Group::Staged, "a.txt").is_some());
}
