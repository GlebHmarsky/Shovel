#![cfg(windows)]
use shovel_core::{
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
            .prepare_local(&review.repository, false, &Cancellation::default())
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
    let discarded = f.checkout_observed(branch("refs/heads/target"), Changes::DiscardTracked, Some(output));
    assert!(
        discarded.succeeded(),
        "{} {:?}",
        discarded.output,
        discarded.message
    );
    assert!(observed.lock().unwrap().contains("Updating files: 100%"), "{}", discarded.output);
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
    let context = f
        .git
        .prepare_local(&review.repository, false, &cancel)
        .unwrap();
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
    let context = f
        .git
        .prepare_local(&review.repository, false, &cancel)
        .unwrap();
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
