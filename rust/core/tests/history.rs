#![cfg(windows)]
use shovel_core::{
    git::{self, Git},
    process::{self, Cancellation, Lifetime},
};
use std::{fs, path::Path, sync::OnceLock};

fn command(git: &Git, root: &Path, args: &[&str], input: &[u8]) -> String {
    let mut request = git.request(
        root,
        args.iter().copied(),
        Lifetime::AcceptedCommand,
        4 * 1024 * 1024,
    );
    request.input = input.to_vec();
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}
/// The Git executable probe runs once per test process.
fn discovered() -> Git {
    static GIT: OnceLock<Git> = OnceLock::new();
    GIT.get_or_init(|| Git::discover(None, &Cancellation::default()).unwrap())
        .clone()
}
fn fixture() -> (tempfile::TempDir, Git) {
    let temp = tempfile::tempdir().unwrap();
    let mut git = discovered();
    let config = temp.path().join("isolated.gitconfig");
    fs::write(
        &config,
        b"[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n",
    )
    .unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, temp.path(), &["init", "--initial-branch=main"], b"");
    (temp, git)
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn top_stash_uses_its_base_lane_until_newer_history_is_above_it() {
    use shovel_core::graph::StashLink;
    let (temp, git) = fixture();
    let root = temp.path();
    let run = |args: &[&str]| command(&git, root, args, b"");
    fs::write(root.join("file"), "base\n").unwrap();
    run(&["add", "file"]);
    run(&["commit", "-m", "base"]);
    fs::write(root.join("file"), "stashed\n").unwrap();
    run(&["stash", "push", "-m", "first saved"]);
    let cancel = Cancellation::default();
    let read = || {
        let history = git
            .history(git.inspect(root, &cancel).unwrap(), &cancel)
            .unwrap();
        git.rows(&history, None, &cancel).unwrap().entries(0..usize::MAX)
    };
    let rows = read();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].graph.is_stash());
    assert_eq!(rows[0].graph.node, rows[1].graph.node);
    assert_eq!(
        rows[1].graph.stash_link,
        Some(StashLink::Base {
            lane: rows[0].graph.node,
            shared: false
        })
    );

    fs::write(root.join("file"), "second saved\n").unwrap();
    run(&["stash", "push", "-m", "second saved"]);
    let rows = read();
    assert_eq!(rows.len(), 3);
    for (index, row) in rows[..2].iter().enumerate() {
        assert!(row.graph.node > rows[2].graph.node);
        assert_eq!(
            row.graph.stash_link,
            Some(StashLink::Leaf {
                first: index == 0,
                shared: true
            })
        );
    }
    assert_eq!(
        rows[2].graph.stash_link,
        Some(StashLink::Base {
            lane: rows[0].graph.node,
            shared: true
        })
    );

    run(&["stash", "drop", "stash@{0}"]);
    run(&["commit", "--allow-empty", "-m", "newer"]);
    let rows = read();
    assert_eq!(rows[0].commit.subject(), "newer");
    assert!(rows[1].graph.is_stash());
    assert!(rows[1].graph.node > rows[2].graph.node);
    assert_eq!(
        rows[2].graph.stash_link,
        Some(StashLink::Base {
            lane: rows[1].graph.node,
            shared: false
        })
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_waits_for_git_to_confirm_the_captured_worktree() {
    let (temp, git) = fixture();
    let root = temp.path();
    command(&git, root, &["commit", "--allow-empty", "-m", "first"], b"");
    let identity = shovel_core::identity::read(root).unwrap();
    let other = root.join("alternate-worktree");
    fs::create_dir(&other).unwrap();
    command(
        &git,
        root,
        &["config", "--local", "core.worktree", other.to_str().unwrap()],
        b"",
    );
    let cancel = Cancellation::default();
    // Git history itself still reads successfully with this configuration.
    assert_eq!(
        command(&git, root, &["log", "-1", "--format=%s"], b"").trim(),
        "first"
    );
    assert!(matches!(
        git.read_history(
            root,
            &identity,
            None,
            Some(&|_| panic!("the worktree must be confirmed before displaying history")),
            &cancel,
        ),
        Err(git::Error::NotWorktree)
    ));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initial_history_does_not_pass_validation_after_refs_change() {
    let (temp, git) = fixture();
    let root = temp.path();
    command(&git, root, &["commit", "--allow-empty", "-m", "first"], b"");
    let identity = shovel_core::identity::read(root).unwrap();
    let publish = |rows: &shovel_core::history_index::HistoryIndex| {
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.commit(0).subject(), "first");
        command(&git, root, &["commit", "--allow-empty", "-m", "second"], b"");
    };
    assert!(matches!(
        git.read_history(root, &identity, None, Some(&publish), &Cancellation::default()),
        Err(git::Error::Changed)
    ));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn unusual_stash_stays_available_without_adding_a_history_root() {
    let (temp, git) = fixture();
    let root = temp.path();
    let tree = command(&git, root, &["mktree"], b"");
    let unusual = command(
        &git,
        root,
        &["commit-tree", tree.trim(), "-m", "Unusual stash entry"],
        b"",
    );
    let unusual = unusual.trim();
    command(
        &git,
        root,
        &[
            "update-ref",
            "--create-reflog",
            "-m",
            "Fixture",
            "refs/stash",
            unusual,
        ],
        b"",
    );

    let cancel = Cancellation::default();
    let identity = shovel_core::identity::read(root).unwrap();
    let git::HistoryRead::Rows(history, page, None) = git
        .read_history(root, &identity, None, None, &cancel)
        .unwrap()
    else {
        panic!("expected an empty history");
    };
    assert!(page.is_empty() && page.complete());
    let list = git.stashes(&history.snapshot, &cancel).unwrap();
    assert_eq!(list.entries[0].hash, unusual);

    command(&git, root, &["tag", "recovered", unusual], b"");
    let git::HistoryRead::Rows(_, recovered, None) = git
        .read_history(root, &identity, None, None, &cancel)
        .unwrap()
    else {
        panic!("expected the recovered history");
    };
    let recovered = recovered.entries(0..usize::MAX);
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].commit.hash, unusual);
    assert_eq!(recovered[0].references.len(), 1);
    assert_eq!(recovered[0].references[0].name, "refs/tags/recovered");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn reachable_stashes_annotate_their_actual_base_across_streamed_segments() {
    let (temp, git) = fixture();
    let root = temp.path();
    let mut stream = String::new();
    for index in 1..=205 {
        let message = format!("Commit {index}\n\ncomplete body שלום\n");
        stream.push_str(&format!("commit refs/heads/main\nmark :{index}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{}",1600000000+index,message.len(),message));
        if index == 1 {
            stream.push_str("M 100644 inline tracked.txt\ndata 5\nbase\n");
        }
        stream.push('\n');
    }
    stream.push_str("done\n");
    command(&git, root, &["fast-import", "--quiet"], stream.as_bytes());
    command(&git, root, &["reset", "--hard", "HEAD"], b"");
    let baseline = command(
        &git,
        root,
        &[
            "log",
            "--topo-order",
            "--format=%H",
            "--branches",
            "--remotes",
            "--tags",
            "HEAD",
            "--",
        ],
        b"",
    )
    .lines()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    assert_eq!(baseline.len(), 205);
    command(
        &git,
        root,
        &["checkout", "--detach", baseline.last().unwrap()],
        b"",
    );
    fs::write(root.join("tracked.txt"), "changed\n").unwrap();
    command(&git, root, &["stash", "push", "-m", "Old base stash"], b"");
    command(&git, root, &["checkout", "--detach", &baseline[199]], b"");
    fs::write(root.join("tracked.txt"), "changed at boundary\n").unwrap();
    command(&git, root, &["stash", "push", "-m", "Boundary stash"], b"");
    command(&git, root, &["checkout", "main"], b"");
    let cancel = Cancellation::default();
    let snapshot = git.inspect(root, &cancel).unwrap();
    assert_eq!(snapshot.branch.as_deref(), Some("main"));
    let git::HistoryRead::Rows(history, mut rows, Some(mut stream)) = git
        .read_history(root, &snapshot.identity, None, None, &cancel)
        .unwrap()
    else {
        panic!("a cold read should return the first screen and a stream");
    };
    assert_eq!(history.snapshot.fingerprint, snapshot.fingerprint);
    // The first screen; the stash beside its 200th commit comes with it.
    assert_eq!(rows.len(), 201);
    while let Some(segment) = stream.next(&cancel).unwrap() {
        rows.append(segment);
    }
    assert!(stream.is_done());
    assert_eq!(rows.len(), 207);
    assert_eq!(history.stashes.len(), 2);
    let entries = rows.entries(0..rows.len());
    let entries = entries.iter().collect::<Vec<_>>();
    assert_eq!(
        entries.iter().filter(|entry| !entry.graph.is_stash()).map(|entry| entry.commit.hash.clone()).collect::<Vec<_>>(),
        baseline
    );
    for stash in &history.stashes {
        let leaf = entries.iter().position(|entry| entry.commit.hash == stash.hash).unwrap();
        assert!(entries[leaf].graph.is_stash());
        assert_eq!(entries[leaf + 1].commit.hash, stash.parents[0]);
        let lane = entries[leaf].graph.node;
        assert!(lane > entries[leaf + 1].graph.node);
        assert_eq!(
            entries[leaf + 1].graph.stash_link,
            Some(shovel_core::graph::StashLink::Base {
                lane,
                shared: false
            }),
        );
        assert!(!entries.iter().any(|entry| entry.commit.hash == stash.parents[1]));
    }
    assert!(entries[0].commit.message.contains("complete body שלום"));
    command(&git, root, &["branch", "new-reference", "HEAD~3"], b"");
    assert!(matches!(git.rows(&history, None, &cancel), Err(git::Error::Changed)));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn detached_autostash_does_not_pull_its_detached_ancestry_into_history() {
    let (temp, mut git) = fixture();
    let root = temp.path();
    fs::write(root.join("tracked.txt"), "base\n").unwrap();
    command(&git, root, &["add", "tracked.txt"], b"");
    command(&git, root, &["commit", "-m", "Common base"], b"");
    command(&git, root, &["checkout", "--detach", "HEAD"], b"");
    git.environment
        .insert("GIT_COMMITTER_DATE".into(), Some("1600000000 +0000".into()));
    command(
        &git,
        root,
        &["commit", "--allow-empty", "-m", "Previous ancestor"],
        b"",
    );
    command(
        &git,
        root,
        &["commit", "--allow-empty", "-m", "Previous tip"],
        b"",
    );
    git.environment
        .remove(std::ffi::OsStr::new("GIT_COMMITTER_DATE"));
    fs::write(root.join("tracked.txt"), "changed\n").unwrap();
    command(&git, root, &["stash", "push", "-m", "Pull autostash"], b"");
    command(&git, root, &["checkout", "main"], b"");
    command(
        &git,
        root,
        &["commit", "--allow-empty", "-m", "Current tip"],
        b"",
    );

    let cancel = Cancellation::default();
    let snapshot = git.inspect(root, &cancel).unwrap();
    let history = git.history(snapshot, &cancel).unwrap();
    let rows = git.rows(&history, None, &cancel).unwrap().entries(0..usize::MAX);
    let [tip, common] = rows.as_slice() else {
        panic!("expected only the two commits reachable from main");
    };
    assert_eq!(tip.commit.subject(), "Current tip");
    assert_eq!(common.commit.subject(), "Common base");
    assert_eq!(tip.commit.parents, std::slice::from_ref(&common.commit.hash));
    assert_eq!(history.stashes.len(), 1);
    assert!(history.stashes[0].subject().contains("Pull autostash"));
    assert_eq!(tip.graph.node, common.graph.node);
    assert_eq!(tip.graph.color, common.graph.color);

}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn unborn_and_detached_metadata_are_distinct() {
    let (temp, git) = fixture();
    let cancel = Cancellation::default();
    let unborn = git.inspect(temp.path(), &cancel).unwrap();
    assert_eq!(unborn.branch.as_deref(), Some("main"));
    assert!(unborn.head.is_none());
    let history = git.history(unborn, &cancel).unwrap();
    assert!(git.rows(&history, None, &cancel).unwrap().is_empty());
    command(
        &git,
        temp.path(),
        &["commit", "--allow-empty", "-m", "root"],
        b"",
    );
    command(&git, temp.path(), &["checkout", "--detach", "HEAD"], b"");
    let detached = git.inspect(temp.path(), &cancel).unwrap();
    assert!(detached.branch.is_none());
    assert!(detached.head.is_some());
}

#[test]
fn read_ahead_lists_the_commits_the_stream_lists_at_the_same_positions() {
    // Branches, merges, tags and a remote ref, all with one commit time so
    // that Git's order depends on the order of the tips.
    let (temp, git) = fixture();
    let root = temp.path();
    let mut stream = String::new();
    let mut mark = 0;
    let mut commit = |stream: &mut String, reference: &str, parents: &[usize]| {
        mark += 1;
        let time = 1_500_000_000;
        stream.push_str(&format!(
            "commit {reference}\nmark :{mark}\ncommitter F <f@example.invalid> {time} +0000\ndata 8\ncommit{:>2}\n",
            mark % 100
        ));
        for (index, parent) in parents.iter().enumerate() {
            stream.push_str(&format!("{} :{parent}\n", if index == 0 { "from" } else { "merge" }));
        }
        stream.push('\n');
        mark
    };
    let mut main = commit(&mut stream, "refs/heads/main", &[]);
    for branch in 0..8 {
        let fork = main;
        for _ in 0..6 {
            main = commit(&mut stream, "refs/heads/main", &[main]);
        }
        let mut tip = fork;
        for _ in 0..5 {
            tip = commit(&mut stream, &format!("refs/heads/topic{branch}"), &[tip]);
        }
        if branch % 2 == 0 {
            main = commit(&mut stream, "refs/heads/main", &[main, tip]);
        }
        stream.push_str(&format!("reset refs/tags/v{branch}\nfrom :{tip}\n\n"));
    }
    stream.push_str(&format!("reset refs/remotes/origin/main\nfrom :{}\n\n", main - 3));
    command(&git, root, &["fast-import", "--quiet"], stream.as_bytes());

    let cancel = Cancellation::default();
    let snapshot = git.inspect(root, &cancel).unwrap();
    let history = git.history(snapshot, &cancel).unwrap();
    let rows = git.rows(&history, None, &cancel).unwrap();
    assert_eq!(rows.len(), mark);
    for skip in [23, mark - 10] {
        let ahead = git.read_ahead(&history, skip, 30, &cancel).unwrap();
        assert_eq!(ahead.len(), 30.min(mark - skip));
        for row in 0..ahead.len() {
            assert_eq!(ahead.hash(row), rows.hash(skip + row), "row {}", skip + row);
        }
    }
}

/// Memory and time of a whole streamed listing, and of reads ahead to its middle
/// and end. Run with --ignored --nocapture;
/// SHOVEL_LARGE_HISTORY_COMMITS sets the size (default 100,000). The history is a
/// first-parent chain with a side commit merged back every 50 commits.
#[test]
#[ignore = "measurement: builds a large disposable repository"]
fn measure_large_history_memory() {
    use shovel_core::{
        history_index::{FIRST_ROWS, HistoryIndex},
        history_stream::AHEAD_ROWS,
    };
    let commits = std::env::var("SHOVEL_LARGE_HISTORY_COMMITS")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(100_000);
    let (temp, git) = fixture();
    let root = temp.path();
    let started = std::time::Instant::now();
    // In parts, each well under a process's 64 MiB input; marks carry over.
    let marks = temp.path().join("marks").to_str().unwrap().to_owned();
    let import = |stream: &str| {
        let args = ["fast-import", "--quiet", &format!("--import-marks-if-exists={marks}"), &format!("--export-marks={marks}")];
        command(&git, root, &args, stream.as_bytes());
    };
    let mut stream = String::with_capacity(200_000 * 200);
    for n in 1..=commits {
        let message = format!("Change number {n} in the large fixture");
        let author = ["Ada <ada@example.invalid>", "Grace <grace@example.invalid>", "Linus <linus@example.invalid>"][n % 3];
        let branch = if n % 50 == 25 { "side" } else { "main" };
        let time = 1_500_000_000 + n;
        stream.push_str(&format!(
            "commit refs/heads/{branch}\nmark :{n}\nauthor {author} {time} +0000\ncommitter {author} {time} +0000\ndata {}\n{message}\n",
            message.len()
        ));
        if n % 50 == 26 {
            stream.push_str(&format!("from :{}\nmerge :{}\n", n - 2, n - 1));
        } else if n > 1 {
            stream.push_str(&format!("from :{}\n", n - 1));
        }
        stream.push('\n');
        if n % 200_000 == 0 || n == commits {
            import(&stream);
            stream.clear();
        }
    }
    println!("built {commits} commits in {:?}", started.elapsed());
    let cancel = Cancellation::default();
    let identity = shovel_core::identity::read(root).unwrap();
    let started = std::time::Instant::now();
    let git::HistoryRead::Rows(history, mut rows, stream) = git.read_history(root, &identity, None, None, &cancel).unwrap()
    else {
        panic!("a cold read lists rows");
    };
    let first = started.elapsed();
    let mut middle = None;
    if let Some(mut stream) = stream {
        while let Some(segment) = stream.next(&cancel).unwrap() {
            rows.append(segment);
            if middle.is_none() && rows.len() > commits / 2 + AHEAD_ROWS {
                middle = Some(started.elapsed());
            }
        }
    }
    rows.set_complete();
    let all = started.elapsed();
    let bytes = rows.bytes();
    let first_screen: HistoryIndex = rows.first_screen(FIRST_ROWS);
    println!(
        "rows {}: first screen after {first:?}, middle after {middle:?}, all after {all:?}; index {:.1} MiB ({:.0} bytes per row); first screen {} KiB",
        rows.len(),
        bytes as f64 / 1_048_576.,
        bytes as f64 / rows.len() as f64,
        first_screen.bytes() / 1024
    );
    assert!(rows.complete() && rows.len() == commits);
    assert_eq!(rows.entries(commits - 10..commits).len(), 10);
    // A read ahead to the middle and the end, without and with a commit-graph
    // file (which lets Git output before it has walked everything).
    for graph in [false, true] {
        if graph {
            command(&git, root, &["commit-graph", "write", "--reachable"], b"");
        }
        for skip in [commits / 2, commits - AHEAD_ROWS] {
            let started = std::time::Instant::now();
            let ahead = git.read_ahead(&history, skip, AHEAD_ROWS, &cancel).unwrap();
            println!("read ahead of {skip} (commit-graph {graph}): {:?}", started.elapsed());
            assert_eq!(ahead.hash(0), rows.hash(skip));
        }
    }
}
