#![cfg(windows)]
use shovel_core::{
    authentication,
    branches::{Action, Changes, Checkout, Manage, Stage},
    git::{Git, Reference, Snapshot},
    operation::Error,
    process::{self, Cancellation, Lifetime},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
fn raw(git: &Git, root: &Path, args: &[&str]) -> process::Result {
    raw_input(git, root, args, b"")
}
fn raw_input(git: &Git, root: &Path, args: &[&str], input: &[u8]) -> process::Result {
    let mut request = git.request(
        root,
        args.iter().copied(),
        Lifetime::AcceptedCommand,
        1024 * 1024,
    );
    request.input = input.to_vec();
    process::run(&request, &Cancellation::default(), None).unwrap()
}
fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let result = raw(git, root, args);
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}
/// One `git fast-import` start instead of a checkout, commit and checkout per fixture commit.
fn import(git: &Git, root: &Path, stream: &str) {
    let result = raw_input(git, root, &["fast-import", "--quiet", "--done"], stream.as_bytes());
    assert!(result.success(), "{result:?}");
}
/// The Git executable probe runs once per test process.
fn discovered() -> Git {
    static GIT: OnceLock<Git> = OnceLock::new();
    GIT.get_or_init(|| Git::discover(None, &Cancellation::default()).unwrap())
        .clone()
}
fn find(snapshot: &Snapshot, name: &str) -> Reference {
    snapshot
        .references
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .clone()
}
fn branch(name: &str) -> impl FnOnce(&Snapshot) -> Checkout + '_ {
    move |snapshot| Checkout::Branch(find(snapshot, name))
}
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    git: Git,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config, "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n[branch]\nautoSetupMerge=always\n").unwrap();
        let mut git = discovered();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        command(&git, &root, &["init", "--initial-branch=main"]);
        fs::write(root.join("file"), "base\n").unwrap();
        command(&git, &root, &["add", "file"]);
        command(&git, &root, &["commit", "-m", "base"]);
        command(&git, &root, &["branch", "target"]);
        Self {
            _temp: temp,
            root,
            git,
        }
    }
    fn snapshot(&self) -> Snapshot {
        self.git
            .inspect(&self.root, &Cancellation::default())
            .unwrap()
    }
    fn reference(&self, name: &str) -> Reference {
        find(&self.snapshot(), name)
    }
    /// The target comes from the reviewed working copy, as the checkout dialog takes it.
    fn checkout(
        &self,
        target: impl FnOnce(&Snapshot) -> Checkout,
        changes: Changes,
    ) -> shovel_core::operation::Completed {
        self.checkout_observed(target, changes, None)
    }
    fn checkout_observed(
        &self,
        target: impl FnOnce(&Snapshot) -> Checkout,
        changes: Changes,
        output: Option<process::OutputCallback>,
    ) -> shovel_core::operation::Completed {
        let review = self
            .git
            .working_copy(&self.root, &Cancellation::default())
            .unwrap();
        let context = self
            .git
            .prepare_checkout(&review.repository, &review)
            .unwrap();
        self.git
            .execute_branch_observed(
                &context,
                &Action::Checkout {
                    target: target(&review.repository),
                    review: Arc::new(review),
                    changes,
                    stash_message: "fixture checkout".into(),
                },
                None,
                output,
            )
            .unwrap()
    }
    /// Manage `branch` as reviewed in `snapshot`, a fresh inspection or the
    /// refreshed snapshot of the previous action.
    fn manage(
        &self,
        snapshot: &Snapshot,
        branch: &str,
        action: Manage,
    ) -> Result<shovel_core::operation::Completed, Error> {
        let context = self
            .git
            .prepare_local(snapshot, true, &Cancellation::default())
            .unwrap();
        let branch = find(snapshot, branch);
        self.git
            .execute_branch(&context, &Action::Manage { branch, action }, None)
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn create_switch_and_detach_run_native_hooks_without_inheriting_upstream() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let snapshot = f.snapshot();
    let start = find(&snapshot, "HEAD");
    let context = f.git.prepare_local(&snapshot, true, &cancel).unwrap();
    let created = f
        .git
        .execute_branch(
            &context,
            &Action::Create {
                name: "feature/שלום".into(),
                start: start.clone(),
            },
            None,
        )
        .unwrap();
    assert!(
        created.succeeded(),
        "{} {:?}",
        created.output,
        created.message
    );
    assert_eq!(
        raw(
            &f.git,
            &f.root,
            &["config", "--get", "branch.feature/שלום.remote"]
        )
        .exit_code,
        1
    );
    assert_eq!(f.snapshot().branch.as_deref(), Some("main"));
    fs::write(
        f.root.join(".git/hooks/post-checkout"),
        "#!/bin/sh\nprintf '%s %s %s\\n' \"$1\" \"$2\" \"$3\" >> .git/checkout-ran\n",
    )
    .unwrap();
    let switched = f.checkout(branch("refs/heads/feature/שלום"), Changes::Keep);
    assert!(
        switched.succeeded(),
        "{} {:?}",
        switched.output,
        switched.message
    );
    assert_eq!(f.snapshot().branch.as_deref(), Some("feature/שלום"));
    let detached = f.checkout(|_| Checkout::Detached(start.hash.clone()), Changes::Keep);
    assert!(
        detached.succeeded(),
        "{} {:?}",
        detached.output,
        detached.message
    );
    let after = f.snapshot();
    assert!(after.branch.is_none());
    assert_eq!(after.head.as_deref(), Some(start.hash.as_str()));
    assert_eq!(
        fs::read_to_string(f.root.join(".git/checkout-ran"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    // A tracked checkout of a remote-tracking branch makes it the new branch's upstream.
    command(&f.git, &f.root, &["remote", "add", "origin", "https://example.invalid/origin.git"]);
    command(&f.git, &f.root, &["update-ref", "refs/remotes/origin/topic", &start.hash]);
    let tracked = f.checkout(
        |snapshot| Checkout::New {
            name: "topic".into(),
            start: find(snapshot, "refs/remotes/origin/topic"),
            track: true,
        },
        Changes::Keep,
    );
    assert!(tracked.succeeded(), "{} {:?}", tracked.output, tracked.message);
    let after = f.snapshot();
    assert_eq!(after.branch.as_deref(), Some("topic"));
    assert_eq!(
        find(&after, "refs/heads/topic").upstream.as_deref(),
        Some("refs/remotes/origin/topic")
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn checkout_stash_restores_exact_index_worktree_untracked_and_drops_only_its_entry() {
    let f = Fixture::new();
    fs::write(f.root.join("file"), "staged\n").unwrap();
    command(&f.git, &f.root, &["add", "file"]);
    fs::write(f.root.join("file"), "unstaged\n").unwrap();
    fs::write(f.root.join("untracked"), "keep\n").unwrap();
    let index = command(&f.git, &f.root, &["show", ":file"]);
    let result = f.checkout(branch("refs/heads/target"), Changes::StashAndReapply);
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(command(&f.git, &f.root, &["show", ":file"]), index);
    assert_eq!(
        fs::read_to_string(f.root.join("file")).unwrap(),
        "unstaged\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("untracked")).unwrap(),
        "keep\n"
    );
    assert!(command(&f.git, &f.root, &["stash", "list"]).is_empty());
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn keep_rejects_collision_and_discard_preserves_untracked_ignored_files() {
    let mut f = Fixture::new();
    // A long checkout (Git LFS downloading files) reports progress after Git's two-second
    // delay; without the delay this short one reports it too.
    f.git.environment.insert("GIT_PROGRESS_DELAY".into(), Some("0".into()));
    // target gains a commit that changes `file`; main stays checked out.
    import(
        &f.git,
        &f.root,
        "commit refs/heads/target\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 7\ntarget\n\nfrom refs/heads/target^0\nM 100644 inline file\ndata 7\ntarget\n\ndone\n",
    );
    fs::write(f.root.join("file"), "local\n").unwrap();
    fs::write(f.root.join("untracked"), "untracked\n").unwrap();
    fs::write(f.root.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(f.root.join("ignored"), "ignored\n").unwrap();
    let kept = f.checkout(branch("refs/heads/target"), Changes::Keep);
    assert!(!kept.succeeded());
    assert_eq!(f.snapshot().branch.as_deref(), Some("main"));
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "local\n");
    let observed = Arc::new(std::sync::Mutex::new(String::new()));
    let sink = observed.clone();
    let output: process::OutputCallback = Arc::new(move |stderr, bytes: &[u8]| {
        if stderr {
            sink.lock().unwrap().push_str(&String::from_utf8_lossy(bytes));
        }
    });
    // One click, one checkout: the hook runs once, for the switch (flag 1).
    fs::write(f.root.join(".git/hooks/post-checkout"), "#!/bin/sh\necho $3 >> .git/checkout-flags\n").unwrap();
    let discarded = f.checkout_observed(branch("refs/heads/target"), Changes::DiscardTracked, Some(output));
    assert!(
        discarded.succeeded(),
        "{} {:?}",
        discarded.output,
        discarded.message
    );
    assert!(observed.lock().unwrap().contains("Updating files: 100%"), "{}", discarded.output);
    assert_eq!(fs::read_to_string(f.root.join(".git/checkout-flags")).unwrap(), "1\n");
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "target\n");
    assert_eq!(
        fs::read_to_string(f.root.join("untracked")).unwrap(),
        "untracked\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("ignored")).unwrap(),
        "ignored\n"
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_checkout_hook_retains_stash_and_actual_changed_head() {
    let f = Fixture::new();
    fs::write(f.root.join("file"), "dirty\n").unwrap();
    fs::write(
        f.root.join(".git/hooks/post-checkout"),
        "#!/bin/sh\nprintf 'fixture hook failed\\n'\nexit 1\n",
    )
    .unwrap();
    let result = f.checkout(branch("refs/heads/target"), Changes::StashAndReapply);
    assert!(!result.succeeded());
    assert_eq!(result.warning.as_deref(), Some("CheckoutStashRetained"));
    assert_eq!(f.snapshot().branch.as_deref(), Some("target"));
    assert!(result.output.contains("fixture hook failed"));
    assert!(command(&f.git, &f.root, &["stash", "list"]).contains("fixture checkout"));
    assert_eq!(
        command(&f.git, &f.root, &["show", "stash@{0}:file"]),
        "dirty"
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn checkout_rejects_new_staged_work_but_accepts_unrelated_fetched_refs() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let review = f.git.working_copy(&f.root, &cancel).unwrap();
    let target = find(&review.repository, "refs/heads/target");
    let context = f.git.prepare_checkout(&review.repository, &review).unwrap();
    fs::write(f.root.join("file"), "new staged\n").unwrap();
    command(&f.git, &f.root, &["add", "file"]);
    let action = Action::Checkout {
        target: Checkout::Branch(target.clone()),
        review: Arc::new(review),
        changes: Changes::DiscardTracked,
        stash_message: String::new(),
    };
    assert!(matches!(
        f.git.execute_branch(&context, &action, None),
        Err(Error::Code("CheckoutChanged"))
    ));
    assert_eq!(command(&f.git, &f.root, &["show", ":file"]), "new staged");
    let review = f.git.working_copy(&f.root, &cancel).unwrap();
    let context = f.git.prepare_checkout(&review.repository, &review).unwrap();
    command(
        &f.git,
        &f.root,
        &["update-ref", "refs/remotes/fetched/unrelated", "HEAD"],
    );
    let action = Action::Checkout {
        target: Checkout::Branch(target),
        review: Arc::new(review),
        changes: Changes::Keep,
        stash_message: String::new(),
    };
    let result = f.git.execute_branch(&context, &action, None).unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(command(&f.git, &f.root, &["show", ":file"]), "new staged");
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn branch_management_sets_and_unsets_upstream_and_refuses_the_current_branch() {
    let f = Fixture::new();
    command(
        &f.git,
        &f.root,
        &["remote", "add", "origin", "https://example.invalid/fixture"],
    );
    command(
        &f.git,
        &f.root,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let snapshot = f.snapshot();
    let upstream = find(&snapshot, "refs/remotes/origin/main");
    let set = f
        .manage(&snapshot, "refs/heads/target", Manage::SetUpstream(upstream))
        .unwrap();
    assert!(set.succeeded(), "{} {:?}", set.output, set.message);
    assert_eq!(
        command(
            &f.git,
            &f.root,
            &["config", "--get", "branch.target.remote"]
        ),
        "origin"
    );
    let unset = f
        .manage(set.updated.as_ref().unwrap(), "refs/heads/target", Manage::UnsetUpstream)
        .unwrap();
    assert!(unset.succeeded(), "{} {:?}", unset.output, unset.message);
    assert_eq!(
        raw(
            &f.git,
            &f.root,
            &["config", "--get", "branch.target.remote"]
        )
        .exit_code,
        1
    );
    assert!(matches!(
        f.manage(unset.updated.as_ref().unwrap(), "refs/heads/main", Manage::Delete),
        Err(Error::Code("BranchManageCurrent"))
    ));
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn branch_deletion_refuses_linked_and_unmerged_branches() {
    let f = Fixture::new();
    let linked = f.root.parent().unwrap().join("linked");
    command(
        &f.git,
        &f.root,
        &["worktree", "add", linked.to_str().unwrap(), "target"],
    );
    assert!(matches!(
        f.manage(&f.snapshot(), "refs/heads/target", Manage::Delete),
        Err(Error::Code("BranchManageOccupied"))
    ));
    command(
        &f.git,
        &f.root,
        &["worktree", "remove", linked.to_str().unwrap()],
    );
    assert!(
        f.manage(&f.snapshot(), "refs/heads/target", Manage::Delete)
            .unwrap()
            .succeeded()
    );
    assert!(
        !f.snapshot()
            .references
            .iter()
            .any(|r| r.name == "refs/heads/target")
    );
    command(&f.git, &f.root, &["switch", "-c", "unmerged"]);
    command(
        &f.git,
        &f.root,
        &["commit", "--allow-empty", "-m", "unmerged"],
    );
    command(&f.git, &f.root, &["switch", "main"]);
    let snapshot = f.snapshot();
    let unmerged = find(&snapshot, "refs/heads/unmerged");
    let refused = f
        .manage(&snapshot, "refs/heads/unmerged", Manage::Delete)
        .unwrap();
    assert!(!refused.succeeded());
    assert_eq!(f.reference("refs/heads/unmerged").hash, unmerged.hash);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn concurrent_stash_creation_never_causes_another_entry_to_be_dropped() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    fs::write(f.root.join("file"), "keep\n").unwrap();
    let review = f.git.working_copy(&f.root, &cancel).unwrap();
    let context = f
        .git
        .prepare_local(&review.repository, false, &cancel)
        .unwrap();
    let target = find(&review.repository, "refs/heads/target");
    let git = f.git.clone();
    let root = f.root.clone();
    let progress = Arc::new(move |stage| {
        if stage == Stage::Reapplying {
            fs::write(root.join("newer"), "other data\n").unwrap();
            command(
                &git,
                &root,
                &[
                    "stash",
                    "push",
                    "--include-untracked",
                    "--message",
                    "concurrent entry",
                ],
            );
        }
    });
    let result = f
        .git
        .execute_branch(
            &context,
            &Action::Checkout {
                target: Checkout::Branch(target),
                review: Arc::new(review),
                changes: Changes::StashAndReapply,
                stash_message: "reviewed checkout".into(),
            },
            Some(progress),
        )
        .unwrap();
    assert_eq!(result.warning.as_deref(), Some("CheckoutStashRetained"));
    let list = command(&f.git, &f.root, &["stash", "list"]);
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert!(list.contains("concurrent entry"));
    assert!(list.contains("reviewed checkout"));
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "keep\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn snapshot_carries_ref_dates_and_each_remote_default_branch() {
    let f = Fixture::new();
    // newer: one commit on main dated 2026-03-01; v1: annotated tag dated 2026-04-01;
    // origin/main: main's tip. main stays checked out.
    import(
        &f.git,
        &f.root,
        "commit refs/heads/newer\ncommitter Fixture <fixture@example.invalid> 1772323200 +0000\ndata 6\nnewer\n\nfrom refs/heads/main^0\nM 100644 inline file\ndata 6\nnewer\n\ntag v1\nfrom refs/heads/newer\ntagger Fixture <fixture@example.invalid> 1775001600 +0000\ndata 8\nrelease\n\nreset refs/remotes/origin/main\nfrom refs/heads/main^0\n\ndone\n",
    );
    command(&f.git, &f.root, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
    let snapshot = f.snapshot();
    let date = |name: &str| snapshot.references.iter().find(|r| r.name == name).unwrap().date;
    assert_eq!(date("refs/heads/newer"), 1_772_323_200, "branch: tip commit date");
    assert_eq!(date("refs/tags/v1"), 1_775_001_600, "annotated tag: tagger date");
    assert!(date("refs/heads/main") > 0);
    assert_eq!(snapshot.remote_defaults, ["refs/remotes/origin/main"]);
}

/// A Git LFS server on 127.0.0.1 whose batch API needs Basic credentials; it serves
/// `content` at its download link. `authorized` counts batch requests it accepted.
struct LfsServer {
    address: std::net::SocketAddr,
    stop: Arc<std::sync::atomic::AtomicBool>,
    authorized: Arc<std::sync::atomic::AtomicUsize>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl LfsServer {
    fn new(oid: String, content: Vec<u8>) -> Self {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let authorized = Arc::new(AtomicUsize::new(0));
        let (stopped, count) = (stop.clone(), authorized.clone());
        let worker = std::thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => return,
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut request = Vec::new();
                let mut bytes = [0; 4096];
                let end = loop {
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(end + 4);
                    }
                    match stream.read(&mut bytes) {
                        Ok(0) | Err(_) => break None,
                        Ok(n) => request.extend_from_slice(&bytes[..n]),
                    }
                };
                let Some(end) = end else { continue };
                let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                let length = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                while request.len() < end + length {
                    match stream.read(&mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&bytes[..n]),
                    }
                }
                let (status, kind, body) = if head.starts_with("post /repo.git/info/lfs/objects/batch ") {
                    if head.contains("\r\nauthorization: basic zml4dhvyzs11c2vyomzpehr1cmutcgfzc3dvcmq=\r\n") {
                        count.fetch_add(1, Ordering::AcqRel);
                        let body = format!(
                            r#"{{"transfer":"basic","objects":[{{"oid":"{oid}","size":{},"authenticated":true,"actions":{{"download":{{"href":"http://{address}/objects/{oid}"}}}}}}]}}"#,
                            content.len()
                        );
                        ("200 OK", "application/vnd.git-lfs+json", body.into_bytes())
                    } else {
                        ("401 Unauthorized", "application/vnd.git-lfs+json", br#"{"message":"credentials needed"}"#.to_vec())
                    }
                } else if head.starts_with(&format!("get /objects/{oid} ")) {
                    ("200 OK", "application/octet-stream", content.clone())
                } else {
                    ("404 Not Found", "text/plain", Vec::new())
                };
                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                if status.starts_with("401") {
                    response.push_str("WWW-Authenticate: Basic realm=\"fixture\"\r\nLFS-Authenticate: Basic realm=\"fixture\"\r\n");
                }
                response.push_str("\r\n");
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        Self { address, stop, authorized, worker: Some(worker) }
    }
}
impl Drop for LfsServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn lfs_checkout_signs_in_through_the_askpass_broker() {
    // ShovelAskPass.exe sits beside the test binaries' `deps` folder.
    let helper = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("ShovelAskPass.exe");
    assert!(helper.is_file(), "build shovel-askpass before this test");
    let f = Fixture::new();
    let config = f.root.parent().unwrap().join("isolated.config");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str("[filter \"lfs\"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge -- %f\nprocess = git-lfs filter-process\nrequired = true\n");
    fs::write(&config, text).unwrap();
    command(&f.git, &f.root, &["switch", "--quiet", "--create", "lfs"]);
    fs::write(f.root.join(".gitattributes"), "*.bin filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    let content = (0..20_000u32).map(|n| (n * 7 % 251) as u8).collect::<Vec<_>>();
    fs::write(f.root.join("asset.bin"), &content).unwrap();
    command(&f.git, &f.root, &["add", "--all"]);
    command(&f.git, &f.root, &["commit", "--quiet", "-m", "asset"]);
    let pointer = command(&f.git, &f.root, &["cat-file", "blob", "HEAD:asset.bin"]);
    let oid = pointer.lines().find_map(|l| l.strip_prefix("oid sha256:")).unwrap().to_owned();
    command(&f.git, &f.root, &["switch", "--quiet", "main"]);
    // The object exists only on the server, so the checkout downloads it.
    fs::remove_dir_all(f.root.join(".git/lfs/objects")).unwrap();
    let server = LfsServer::new(oid, content.clone());
    let url = format!("http://{}/repo.git/info/lfs", server.address);
    command(&f.git, &f.root, &["config", "lfs.url", &url]);

    let review = f.git.working_copy(&f.root, &Cancellation::default()).unwrap();
    let context = f.git.prepare_checkout(&review.repository, &review).unwrap();
    let action = Action::Checkout {
        target: Checkout::Branch(find(&review.repository, "refs/heads/lfs")),
        review: Arc::new(review),
        changes: Changes::Keep,
        stash_message: String::new(),
    };
    assert!(action.needs_authentication());
    let prompts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = prompts.clone();
    let auth = authentication::Session::start(
        &helper,
        Arc::new(move |prompt: authentication::Prompt| {
            let reply = if prompt.message.starts_with("Username") { "fixture-user" } else { "fixture-password" };
            seen.lock().unwrap().push(prompt.message.clone());
            let _ = prompt.answer.send(Some(authentication::Secret::new(reply.as_bytes().to_vec())));
        }),
    )
    .unwrap();
    let completed = f
        .git
        .execute_branch_authenticated(&context, &action, Some(&auth), None, None)
        .unwrap();
    assert!(completed.succeeded(), "{} {:?}", completed.output, completed.message);
    assert!(completed.authentication_failure.is_none());
    assert_eq!(fs::read(f.root.join("asset.bin")).unwrap(), content);
    assert!(server.authorized.load(std::sync::atomic::Ordering::Acquire) > 0);
    assert!(prompts.lock().unwrap().iter().any(|p| p.starts_with("Username")));
    assert!(prompts.lock().unwrap().iter().any(|p| p.starts_with("Password")));

    // Discard through the same helper downloads the reviewed file's object again.
    prompts.lock().unwrap().clear();
    fs::write(f.root.join("asset.bin"), b"edited").unwrap();
    fs::remove_dir_all(f.root.join(".git/lfs/objects")).unwrap();
    let review = f.git.working_copy(&f.root, &Cancellation::default()).unwrap();
    assert!(review.lfs_filter());
    let git = f.git.authenticated_commands(&f.root, &auth, &Cancellation::default()).unwrap();
    let discarded = git.discard_files(&review, &review.entries).unwrap();
    assert!(discarded.succeeded(), "{}", discarded.output);
    assert_eq!(fs::read(f.root.join("asset.bin")).unwrap(), content);
    assert!(!prompts.lock().unwrap().is_empty());
}
