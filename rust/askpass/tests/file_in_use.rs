#![cfg(windows)]
//! A Pull whose rebase meets a file another program holds open: Git asks through
//! `GIT_ASK_YESNO`, Yes retries once the file is free, No puts everything back.
use shovel_core::{
    authentication::{Kind, Session},
    git::Git,
    network::{Action, Strategy},
    process::{self, Cancellation, Lifetime},
};
use std::{
    fs::{self, File},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    sync::{Arc, Mutex},
};

fn run(git: &Git, root: &Path, args: &[&str]) -> String {
    let request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
    String::from_utf8(result.stdout).unwrap()
}

/// Holds `path` open the way an editor does: others may read it, not delete or replace it.
fn hold(path: &Path) -> File {
    File::options().read(true).share_mode(1).open(path).unwrap()
}

struct Fixture {
    _temp: tempfile::TempDir,
    git: Git,
    work: std::path::PathBuf,
}
/// `work` has a local commit, a staged and further edited `a.txt` and, when `edit_map`, an
/// edit to `map.umap`; origin moved on with `upstream` (path, contents or `None` to delete).
fn fixture(edit_map: bool, upstream: &[(&str, Option<&str>)]) -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("gitconfig");
    fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[init]\ndefaultBranch = main\n[core]\nautocrlf = false\n").unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let (origin, seed, work) = (temp.path().join("origin.git"), temp.path().join("seed"), temp.path().join("work"));
    let top = temp.path();
    run(&git, top, &["init", "-q", "--bare", origin.to_str().unwrap()]);
    run(&git, top, &["init", "-q", seed.to_str().unwrap()]);
    for (name, text) in [("map.umap", "map v1\n"), ("a.txt", "a v1\n"), ("b.txt", "b v1\n")] {
        fs::write(seed.join(name), text).unwrap();
    }
    run(&git, &seed, &["add", "."]);
    run(&git, &seed, &["commit", "-qm", "base"]);
    run(&git, &seed, &["push", "-q", origin.to_str().unwrap(), "main"]);
    run(&git, top, &["clone", "-q", origin.to_str().unwrap(), work.to_str().unwrap()]);
    for (name, text) in upstream {
        match text {
            Some(text) => fs::write(seed.join(name), text).unwrap(),
            None => fs::remove_file(seed.join(name)).unwrap(),
        }
    }
    run(&git, &seed, &["add", "-A"]);
    run(&git, &seed, &["commit", "-qm", "upstream"]);
    run(&git, &seed, &["push", "-q", origin.to_str().unwrap(), "main"]);
    fs::write(work.join("c.txt"), "c local\n").unwrap();
    run(&git, &work, &["add", "c.txt"]);
    run(&git, &work, &["commit", "-qm", "local"]);
    fs::write(work.join("a.txt"), "a staged\n").unwrap();
    run(&git, &work, &["add", "a.txt"]);
    fs::write(work.join("a.txt"), "a staged and edited\n").unwrap();
    if edit_map {
        fs::write(work.join("map.umap"), "map local edit\n").unwrap();
    }
    Fixture { _temp: temp, git, work }
}

/// Pulls with rebase and auto-stash while `map.umap` is held; `answer` gets each retry
/// question with the held file and says whether to try again.
fn pull(f: &Fixture, answer: impl Fn(&mut Option<File>) -> bool + Send + Sync + 'static) -> (shovel_core::network::Completed, Vec<String>) {
    let held = Arc::new(Mutex::new(Some(hold(&f.work.join("map.umap")))));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (lock, questions) = (held.clone(), asked.clone());
    let session = Session::start(
        Path::new(env!("CARGO_BIN_EXE_ShovelAskPass")),
        Arc::new(move |prompt| {
            assert_eq!(prompt.kind, Kind::FileInUse, "{}", prompt.message);
            questions.lock().unwrap().push(prompt.message.clone());
            let yes = answer(&mut lock.lock().unwrap());
            let _ = prompt.answer.send(yes.then(|| Vec::new().into()));
        }),
    )
    .unwrap();
    let cancel = Cancellation::default();
    let context = f.git.prepare_network(&f.work, &cancel).unwrap();
    let action = Action::Pull { target: None, strategy: Strategy::Rebase, auto_stash: true };
    let completed = f.git.execute_network(&context, &action, Some(&session), None).unwrap();
    drop(held.lock().unwrap().take());
    let asked = asked.lock().unwrap().clone();
    (completed, asked)
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn yes_retries_once_the_file_is_free_and_the_pull_completes() {
    let f = fixture(true, &[("b.txt", Some("b upstream\n"))]);
    let (completed, asked) = pull(&f, |held| {
        held.take();
        true
    });
    assert_eq!(asked, ["Unlink of file 'map.umap' failed. Should I try again?"]);
    assert!(completed.succeeded(), "{}", completed.output);
    assert_eq!(fs::read_to_string(f.work.join("b.txt")).unwrap(), "b upstream\n");
    assert_eq!(fs::read_to_string(f.work.join("map.umap")).unwrap(), "map local edit\n");
    assert_eq!(fs::read_to_string(f.work.join("a.txt")).unwrap(), "a staged and edited\n");
    assert!(run(&f.git, &f.work, &["stash", "list"]).is_empty());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn no_puts_the_branch_index_and_local_changes_back_while_the_file_stays_held() {
    // The stash's own reset meets the held file (its local edit), or the checkout of the new
    // tip does (an incoming change), after it already deleted and added other files.
    for (edit_map, upstream) in [
        (true, &[("b.txt", Some("b upstream\n"))][..]),
        (false, &[("map.umap", Some("map upstream\n")), ("b.txt", None), ("a-new.txt", Some("new\n"))][..]),
    ] {
        let f = fixture(edit_map, upstream);
        let head = run(&f.git, &f.work, &["rev-parse", "HEAD"]);
        let status = run(&f.git, &f.work, &["status", "--porcelain"]);
        let files = ["map.umap", "a.txt", "b.txt", "c.txt"].map(|name| fs::read(f.work.join(name)).unwrap());
        let (completed, asked) = pull(&f, |_| false);
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(completed.file_in_use.as_deref(), Some("map.umap"));
        assert_eq!(completed.message.as_deref(), Some("FileInUseRestored"), "{}", completed.output);
        assert!(!completed.updated.as_ref().unwrap().operations.iter().any(|o| o.contains("rebase")));
        assert_eq!(run(&f.git, &f.work, &["rev-parse", "HEAD"]), head);
        assert_eq!(run(&f.git, &f.work, &["symbolic-ref", "HEAD"]).trim(), "refs/heads/main");
        assert_eq!(run(&f.git, &f.work, &["status", "--porcelain"]), status);
        for (name, before) in ["map.umap", "a.txt", "b.txt", "c.txt"].iter().zip(&files) {
            assert_eq!(&fs::read(f.work.join(name)).unwrap(), before, "{name}");
        }
        assert!(!f.work.join("a-new.txt").exists());
        assert!(run(&f.git, &f.work, &["stash", "list"]).is_empty());
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn abort_of_a_rebase_that_never_began_puts_its_autostash_back() {
    // What Pull left before Shovel answered Git's question: the stash's reset met the held
    // file, and `rebase-merge/` holds only the autostash, which Git cannot abort.
    let f = fixture(true, &[("b.txt", Some("b upstream\n"))]);
    let status = run(&f.git, &f.work, &["status", "--porcelain"]);
    let held = hold(&f.work.join("map.umap"));
    run(&f.git, &f.work, &["fetch", "-q", "origin"]);
    let request = f.git.request(&f.work, ["rebase", "--merge", "--autostash", "origin/main"], Lifetime::AcceptedCommand, 1 << 20);
    assert!(!process::run(&request, &Cancellation::default(), None).unwrap().success());
    assert_eq!(fs::read_dir(f.work.join(".git/rebase-merge")).unwrap().count(), 1);
    let snapshot = f.git.inspect(&f.work, &Cancellation::default()).unwrap();
    let state = snapshot.recovery.as_ref().unwrap();
    assert!(state.unstarted && !state.can_continue() && !state.can_skip());
    let completed = f
        .git
        .execute_recovery(&snapshot, shovel_core::recovery::Action::Abort, None)
        .unwrap();
    assert!(completed.succeeded() && completed.warning.is_none(), "{}", completed.output);
    drop(held);
    assert!(!f.work.join(".git/rebase-merge").exists());
    assert_eq!(run(&f.git, &f.work, &["status", "--porcelain"]), status);
    assert_eq!(fs::read_to_string(f.work.join("a.txt")).unwrap(), "a staged and edited\n");
    assert!(run(&f.git, &f.work, &["stash", "list"]).is_empty());
}
