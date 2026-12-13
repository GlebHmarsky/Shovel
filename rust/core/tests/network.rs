#![cfg(windows)]
use shovel_core::{
    git::Git,
    network::{Action, Error, PushTarget, Stage, Strategy, Target},
    process::{self, Cancellation, Lifetime},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let result = process::run(
        &git.request(
            root,
            args.iter().copied(),
            Lifetime::AcceptedCommand,
            1024 * 1024,
        ),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn isolated_git(directory: &Path) -> Git {
    let config = directory.join("isolated.gitconfig");
    fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n[init]\ndefaultBranch = main\n[core]\nautocrlf = false\n").unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    git
}

/// Writes one commit adding `name` to `repository`'s `main` with one
/// `git fast-import`, on top of its tip when `parent`, and returns its hash.
fn import_commit(git: &Git, repository: &Path, parent: bool, message: &str, name: &str, contents: &str) -> String {
    let mut stream = format!(
        "commit refs/heads/main\nmark :1\ncommitter Fixture <fixture@example.invalid> now\ndata {}\n{message}\n",
        message.len() + 1
    );
    if parent {
        stream += "from refs/heads/main^0\n";
    }
    stream += &format!(
        "M 100644 inline {name}\ndata {}\n{contents}\nget-mark :1\ndone\n",
        contents.len()
    );
    let mut request = git.request(
        repository,
        ["fast-import", "--quiet", "--done", "--date-format=now"],
        Lifetime::AcceptedCommand,
        1024 * 1024,
    );
    request.input = stream.into_bytes();
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap().trim_end().to_owned()
}

/// `local` tracks `origin/main` of the bare `remote.git`, which holds one `base`
/// commit. The remote history is written with fast-import and `local` is a plain
/// clone without `origin/HEAD`, like a repository that pushed with `-u`.
struct Fixture {
    _temp: tempfile::TempDir,
    git: Git,
    root: PathBuf,
    remote: PathBuf,
    /// The remote's first main commit.
    base: String,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("local");
        let remote = temp.path().join("remote.git");
        let git = isolated_git(temp.path());
        command(
            &git,
            temp.path(),
            &["init", "--bare", remote.to_str().unwrap()],
        );
        let base = import_commit(&git, &remote, false, "base", "a", "base\n");
        command(
            &git,
            temp.path(),
            &["clone", remote.to_str().unwrap(), root.to_str().unwrap()],
        );
        fs::remove_file(root.join(".git/refs/remotes/origin/HEAD")).unwrap();
        Self {
            _temp: temp,
            git,
            root,
            remote,
            base,
        }
    }
    /// Another clone's pushed commit adding `name`, written straight into the remote.
    fn incoming(&self, name: &str, contents: &str) -> String {
        import_commit(&self.git, &self.remote, true, "incoming", name, contents)
    }
    fn run(&self, action: Action) -> shovel_core::network::Completed {
        let review = self
            .git
            .prepare_network(&self.root, &Cancellation::default())
            .unwrap();
        self.git
            .execute_network(&review, &action, None, None)
            .unwrap()
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn configured_fetch_and_pull_update_the_tracked_branch() {
    let f = Fixture::new();
    let tip = f.incoming("incoming", "remote\n");
    let fetched = f.run(Action::Fetch {
        remote: None,
        all: false,
    });
    assert!(
        fetched.succeeded(),
        "{} {:?}",
        fetched.output,
        fetched.message
    );
    assert_eq!(
        command(&f.git, &f.root, &["rev-parse", "HEAD", "origin/main"]),
        format!("{}\n{tip}", f.base)
    );
    let pulled = f.run(Action::Pull {
        target: None,
        strategy: Strategy::Rebase,
        auto_stash: false,
    });
    assert!(pulled.succeeded(), "{} {:?}", pulled.output, pulled.message);
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), tip);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn configured_push_preserves_native_hooks_and_targets() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let tip = f.base.clone();
    fs::write(f.root.join("local"), "local\n").unwrap();
    command(&f.git, &f.root, &["add", "local"]);
    command(&f.git, &f.root, &["commit", "-m", "local"]);
    let local = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    fs::write(
        f.root.join(".git/hooks/pre-push"),
        "#!/bin/sh\nprintf 'hook-result\\n'\nexit 1\n",
    )
    .unwrap();
    let failed = f.run(Action::Push {
        target: None,
        all_tags: false,
        set_upstream: false,
    });
    assert!(!failed.succeeded());
    assert!(failed.output.contains("hook-result"));
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), tip);
    fs::remove_file(f.root.join(".git/hooks/pre-push")).unwrap();
    let pushed = f.run(Action::Push {
        target: None,
        all_tags: false,
        set_upstream: false,
    });
    assert!(pushed.succeeded(), "{} {:?}", pushed.output, pushed.message);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), local);
    let review = f.git.prepare_network(&f.root, &cancel).unwrap();
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.remote", "changed"],
    );
    assert!(matches!(
        f.git.execute_network(
            &review,
            &Action::Fetch {
                remote: Some("origin".into()),
                all: false
            },
            None,
            None
        ),
        Err(Error::Code("ActionChanged"))
    ));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn reviewed_commit_push_uses_mapped_upstream_and_an_immutable_source() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let destination = f._temp.path().join("team.git");
    command(
        &f.git,
        f._temp.path(),
        &["init", "--bare", destination.to_str().unwrap()],
    );
    command(
        &f.git,
        &f.root,
        &[
            "remote",
            "add",
            "team/publish",
            destination.to_str().unwrap(),
        ],
    );
    command(
        &f.git,
        &f.root,
        &[
            "config",
            "remote.team/publish.fetch",
            "+refs/heads/*:refs/remotes/cache/*",
        ],
    );
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.remote", "team/publish"],
    );
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.merge", "refs/heads/review/main"],
    );
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.pushRemote", "origin"],
    );
    let target = Target {
        remote: "team/publish".into(),
        branch: "review/main".into(),
    };
    let original = f.git.working_copy(&f.root, &cancel).unwrap();
    assert_eq!(original.repository.upstream_target.as_ref(), Some(&target));
    let before = original.repository.head.clone().unwrap();
    command(
        &f.git,
        &f.root,
        &["commit", "--allow-empty", "-m", "reviewed work"],
    );
    let created = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    let result = f
        .git
        .push_created_commit(&original, &created, &target, None)
        .unwrap();
    assert!(result.succeeded(), "{}", result.output);
    assert_eq!(
        command(
            &f.git,
            &destination,
            &["rev-parse", "refs/heads/review/main"]
        ),
        created
    );
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), before);

    let review = f.git.prepare_network(&f.root, &cancel).unwrap();
    let git = f.git.clone();
    let root = f.root.clone();
    let progress = Arc::new(move |stage| {
        if stage == Stage::Pushing {
            command(
                &git,
                &root,
                &["commit", "--allow-empty", "-m", "later external work"],
            );
        }
    });
    let action = Action::Push {
        target: Some(PushTarget {
            source: "main".into(),
            commit: Some(created.clone()),
            destination: target.clone(),
        }),
        all_tags: false,
        set_upstream: false,
    };
    assert!(
        f.git
            .execute_network(&review, &action, None, Some(progress))
            .unwrap()
            .succeeded()
    );
    assert_ne!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), created);
    assert_eq!(
        command(&f.git, &destination, &["rev-parse", "review/main"]),
        created
    );
    assert!(matches!(
        f.git
            .push_created_commit(&original, &created, &target, None),
        Err(Error::Code("CommitStale"))
    ));
    let later = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.merge", "refs/heads/other"],
    );
    assert!(matches!(
        f.git.push_created_commit(&original, &later, &target, None),
        Err(Error::Code("CommitStale"))
    ));
    assert_eq!(
        command(&f.git, &destination, &["rev-parse", "review/main"]),
        created
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn push_defaults_refuse_ambiguous_scope_and_follow_push_remote_priority() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    command(
        &f.git,
        &f.root,
        &["remote", "add", "publish", f.remote.to_str().unwrap()],
    );
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.pushRemote", "publish"],
    );
    let review = f.git.prepare_network(&f.root, &cancel).unwrap();
    assert_eq!(
        f.git.default_push(&review, &cancel).unwrap(),
        PushTarget {
            source: "main".into(),
            commit: None,
            destination: Target {
                remote: "publish".into(),
                branch: "main".into()
            }
        }
    );
    command(
        &f.git,
        &f.root,
        &[
            "config",
            "remote.publish.push",
            "+refs/heads/*:refs/heads/*",
        ],
    );
    let review = f.git.prepare_network(&f.root, &cancel).unwrap();
    assert!(matches!(
        f.git.default_push(&review, &cancel),
        Err(Error::Code("DefaultPushNeedsTarget"))
    ));
    command(
        &f.git,
        &f.root,
        &["config", "remote.publish.mirror", "true"],
    );
    command(&f.git, &f.root, &["branch", "unpublished"]);
    let result = f.run(Action::Push {
        target: Some(PushTarget {
            source: "main".into(),
            commit: None,
            destination: Target {
                remote: "publish".into(),
                branch: "explicit".into(),
            },
        }),
        all_tags: false,
        set_upstream: false,
    });
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(
        command(&f.git, &f.remote, &["for-each-ref", "--format=%(refname)"]),
        "refs/heads/explicit\nrefs/heads/main"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn pull_preserves_ignored_files_and_detects_changed_head_after_fetch() {
    let f = Fixture::new();
    fs::write(f.root.join(".git/info/exclude"), "generated\n").unwrap();
    fs::write(f.root.join("generated"), "keep ignored\n").unwrap();
    f.incoming("generated", "incoming tracked\n");
    let head = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    let result = f.run(Action::Pull {
        target: None,
        strategy: Strategy::Rebase,
        auto_stash: false,
    });
    assert!(!result.succeeded());
    assert_eq!(result.message.as_deref(), Some("ActionIgnoredCollision"));
    assert_eq!(result.commands.len(), 1);
    assert!(result.commands[0].succeeded());
    assert_eq!(
        fs::read_to_string(f.root.join("generated")).unwrap(),
        "keep ignored\n"
    );
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), head);
    let review = f
        .git
        .prepare_network(&f.root, &Cancellation::default())
        .unwrap();
    let git = f.git.clone();
    let root = f.root.clone();
    let progress = Arc::new(move |stage| {
        if stage == Stage::CheckingFetchedTip {
            command(&git, &root, &["switch", "-c", "external-change"]);
        }
    });
    let result = f
        .git
        .execute_network(
            &review,
            &Action::Pull {
                target: None,
                strategy: Strategy::Merge,
                auto_stash: false,
            },
            None,
            Some(progress),
        )
        .unwrap();
    assert!(!result.succeeded());
    assert_eq!(result.message.as_deref(), Some("ActionChangedAfterFetch"));
    assert_eq!(result.commands.len(), 1);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn merge_choice_overrides_branch_merge_options_and_autostash_conflicts_are_not_success() {
    let mut f = Fixture::new();
    let incoming = f.incoming("a", "incoming\n");
    fs::write(f.root.join("a"), "dirty local\n").unwrap();
    command(
        &f.git,
        &f.root,
        &["config", "branch.main.mergeOptions", "--squash --no-commit"],
    );
    // Git shows progress at once instead of after its usual delay.
    f.git
        .environment
        .insert("GIT_PROGRESS_DELAY".into(), Some("0".into()));
    let review = f
        .git
        .prepare_network(&f.root, &Cancellation::default())
        .unwrap();
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observer = observed.clone();
    let result = f
        .git
        .execute_network_observed(
            &review,
            &Action::Pull {
                target: None,
                strategy: Strategy::Merge,
                auto_stash: true,
            },
            None,
            None,
            Some(Arc::new(move |stderr, bytes| {
                if stderr {
                    observer.lock().unwrap().extend_from_slice(bytes);
                }
            })),
        )
        .unwrap();
    // The merge step reports its file updates to the live observer.
    let observed = String::from_utf8_lossy(&observed.lock().unwrap()).into_owned();
    assert!(observed.contains("Updating files"), "{observed}");
    assert!(!result.succeeded());
    assert!(result.has_conflicts);
    assert!(result.commands.iter().all(|c| c.succeeded()));
    assert!(!command(&f.git, &f.root, &["stash", "list"]).is_empty());
    assert!(command(&f.git, &f.root, &["ls-files", "--unmerged"]).contains("a"));
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), incoming);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn fetch_honors_configured_ssh_and_keeps_local_transport_usable() {
    let mut f = Fixture::new();
    let cancel = Cancellation::default();
    let incoming = f.incoming("fetch.txt", "incoming\n");
    let head = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    let index_path = f.root.join(".git/index");
    let index = fs::read(&index_path).unwrap();
    let tracking = |git: &Git| command(git, &f.root, &["rev-parse", "refs/remotes/origin/main"]);
    let fetch = || Action::Fetch {
        remote: Some("origin".into()),
        all: false,
    };
    command(
        &f.git,
        &f.root,
        &["config", "core.sshCommand", "sh -c 'echo invoked > ssh-marker; exit 9'"],
    );
    let local = f.run(fetch());
    assert!(local.succeeded(), "{}", local.output);
    assert_eq!(tracking(&f.git), incoming);
    assert!(!f.root.join("ssh-marker").exists());

    let shell_path = |path: &Path| {
        format!(
            "'{}'",
            path.to_str().unwrap().replace('\\', "/").replace('\'', "'\\''")
        )
    };
    let shim = f._temp.path().join("configured ssh.sh");
    let marker = f._temp.path().join("ssh-arguments");
    // No SSH server is needed. Verify the exact Git invocation and then speak
    // the ordinary Git transport protocol to the disposable bare repository.
    fs::write(
        &shim,
        format!(
            "printf '%s\\n' \"$@\" > {}\nexec git upload-pack {}\n",
            shell_path(&marker),
            shell_path(&f.remote),
        ),
    )
    .unwrap();
    let ssh = format!("sh {}", shell_path(&shim));
    command(&f.git, &f.root, &["config", "core.sshCommand", &ssh]);
    command(&f.git, &f.root, &["config", "ssh.variant", "simple"]);
    command(
        &f.git,
        &f.root,
        &["remote", "set-url", "origin", "fixture@host.invalid:fixture.git"],
    );
    let config_path = f.root.join(".git/config");
    let config = fs::read(&config_path).unwrap();
    for automatic in [false, true] {
        command(&f.git, &f.root, &["update-ref", "-d", "refs/remotes/origin/main"]);
        let review = f.git.prepare_network(&f.root, &cancel).unwrap();
        let fetched = if automatic {
            f.git.automatic_fetch(&review, None, &cancel, None)
        } else {
            f.git.execute_network(&review, &fetch(), None, None)
        }
        .unwrap();
        assert!(fetched.succeeded(), "{}", fetched.output);
        assert_eq!(tracking(&f.git), incoming);
        assert_eq!(
            fs::read_to_string(&marker).unwrap().lines().collect::<Vec<_>>(),
            ["fixture@host.invalid", "git-upload-pack 'fixture.git'"],
        );
    }
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read(config_path).unwrap(), config);
    assert_eq!(fs::read(&index_path).unwrap(), index);

    command(&f.git, &f.root, &["config", "--unset", "core.sshCommand"]);
    command(&f.git, &f.root, &["config", "ssh.variant", "ssh"]);
    f.git.environment.insert("GIT_SSH_COMMAND".into(), Some(ssh.into()));
    f.git.environment
        .insert("GIT_SSH_VARIANT".into(), Some("simple".into()));
    let environment = f.git.network_environment(&f.root, None, &cancel).unwrap();
    assert!(!environment.contains_key(std::ffi::OsStr::new("GIT_SSH_COMMAND")));
    assert!(!environment.contains_key(std::ffi::OsStr::new("GIT_SSH_VARIANT")));
    command(&f.git, &f.root, &["update-ref", "-d", "refs/remotes/origin/main"]);
    fs::remove_file(&marker).unwrap();
    let fetched = f.run(fetch());
    assert!(fetched.succeeded(), "{}", fetched.output);
    assert_eq!(tracking(&f.git), incoming);
    assert_eq!(
        fs::read_to_string(marker).unwrap().lines().collect::<Vec<_>>(),
        ["fixture@host.invalid", "git-upload-pack 'fixture.git'"],
    );
    assert_eq!(fs::read(&index_path).unwrap(), index);
}

#[test]
fn automatic_fetch_updates_refs_without_touching_worktree_and_honors_cancellation() {
    let temp = tempfile::tempdir().unwrap();
    let git = isolated_git(temp.path());
    let remote = temp.path().join("source");
    let root = temp.path().join("local");
    fs::create_dir(&remote).unwrap();
    // The source's commits are written with fast-import; only its refs are fetched.
    command(&git, &remote, &["init"]);
    let head = import_commit(&git, &remote, false, "base", "a", "base\n");
    command(
        &git,
        temp.path(),
        &["clone", remote.to_str().unwrap(), root.to_str().unwrap()],
    );
    let incoming = import_commit(&git, &remote, true, "incoming", "auto.txt", "incoming\n");
    fs::write(root.join("a"), "local edit\n").unwrap();
    let review = git
        .prepare_network(&root, &Cancellation::default())
        .unwrap_or_else(|error| {
            let paths = command(&git, &root, &["rev-parse", "--path-format=absolute", "--is-inside-work-tree", "--show-toplevel", "--absolute-git-dir", "--git-common-dir"]);
            panic!("fixture inspection failed: {error:?}; fixture={root:?}; Git paths={paths:?}");
        });
    let token = Cancellation::default();
    token.cancel();
    assert!(git.automatic_fetch(&review, None, &token, None).is_err());
    let tracking = || command(&git, &root, &["rev-parse", "refs/remotes/origin/main"]);
    assert_eq!(tracking(), head);
    let result = git
        .automatic_fetch(&review, None, &Cancellation::default(), None)
        .unwrap();
    assert!(result.succeeded(), "{}", result.output);
    assert_eq!(tracking(), incoming);
    assert_eq!(command(&git, &root, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "local edit\n");
    assert!(!root.join("auto.txt").exists());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn tag_push_never_forces_and_a_failed_remote_deletion_keeps_the_local_tag() {
    let f = Fixture::new();
    command(&f.git, &f.root, &["tag", "v1"]);
    let pushed = f.run(Action::PushTag { remote: "origin".into(), tag: "v1".into() });
    assert!(pushed.succeeded(), "{} {:?}", pushed.output, pushed.message);
    assert_eq!(command(&f.git, &f.remote, &["tag", "--list"]), "v1");
    // A different local v1 is refused, never forced over the remote one.
    fs::write(f.root.join("moved"), "moved\n").unwrap();
    command(&f.git, &f.root, &["add", "moved"]);
    command(&f.git, &f.root, &["commit", "-m", "moved"]);
    command(&f.git, &f.root, &["tag", "-f", "v1"]);
    let refused = f.run(Action::PushTag { remote: "origin".into(), tag: "v1".into() });
    assert!(!refused.succeeded());
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "v1"]), f.base);
    // The remote refuses the deletion, so the local tag stays.
    let hook = f.remote.join("hooks/pre-receive");
    fs::write(&hook, "#!/bin/sh\necho refused-by-remote\nexit 1\n").unwrap();
    let target = command(&f.git, &f.root, &["rev-parse", "v1^{commit}"]);
    let delete = || Action::DeleteTag { remote: "origin".into(), tag: "v1".into(), target: target.clone() };
    let refused = f.run(delete());
    assert!(!refused.succeeded());
    assert!(refused.output.contains("refused-by-remote"), "{}", refused.output);
    assert_eq!(command(&f.git, &f.root, &["tag", "--list"]), "v1");
    fs::remove_file(&hook).unwrap();
    let deleted = f.run(delete());
    assert!(deleted.succeeded(), "{} {:?}", deleted.output, deleted.message);
    assert!(command(&f.git, &f.remote, &["tag", "--list"]).is_empty());
    assert!(command(&f.git, &f.root, &["tag", "--list"]).is_empty());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn force_push_leases_the_reviewed_remote_commit_and_refuses_when_it_moved() {
    use shovel_core::force_push;
    let f = Fixture::new();
    let cancel = Cancellation::default();
    fs::write(f.root.join("local"), "local\n").unwrap();
    command(&f.git, &f.root, &["add", "local"]);
    command(&f.git, &f.root, &["commit", "-m", "local"]);
    let local = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    let theirs = f.incoming("theirs", "remote\n");
    let rejected = f.run(Action::Push { target: None, all_tags: false, set_upstream: false });
    assert!(!rejected.succeeded());
    assert!(force_push::rejected_for_new_commits(&rejected.output, "main"), "{}", rejected.output);
    let target = PushTarget {
        source: "main".into(),
        commit: None,
        destination: Target { remote: "origin".into(), branch: "main".into() },
    };
    let review = || {
        let fetched = f.run(Action::Fetch { remote: Some("origin".into()), all: false });
        assert!(fetched.succeeded(), "{}", fetched.output);
        f.git.force_push_preview(&f.root, &target, &cancel).unwrap()
    };
    let preview = review();
    assert_eq!((preview.expected.as_str(), preview.target.commit.as_deref()), (theirs.as_str(), Some(local.as_str())));
    let overwritten = preview.overwritten.iter().map(|e| (&*e.hash, &*e.subject)).collect::<Vec<_>>();
    assert_eq!(overwritten, [(&*theirs, "incoming")]);
    assert_eq!((preview.overwritten_total, preview.replacing_total), (1, 1));
    assert_eq!(preview.replacing[0].hash, local);

    // The remote moved after the review: the lease refuses and nothing is overwritten.
    let moved = f.incoming("moved", "again\n");
    let lease = |preview: &force_push::Preview| Action::ForcePush {
        target: preview.target.clone(),
        expected: preview.expected.clone(),
    };
    let refused = f.run(lease(&preview));
    assert_eq!(refused.message.as_deref(), Some("ForcePushLeaseFailed"), "{}", refused.output);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), moved);

    // A fresh review leases the new tip and replaces both remote commits.
    let preview = review();
    assert_eq!((preview.expected.as_str(), preview.overwritten_total), (moved.as_str(), 2));
    let pushed = f.run(lease(&preview));
    assert!(pushed.succeeded(), "{} {:?}", pushed.output, pushed.message);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), local);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn remote_branch_deletion_leases_the_shown_commit_and_drops_the_tracking_branch() {
    let f = Fixture::new();
    command(&f.git, &f.root, &["push", "origin", "main:topic"]);
    let delete = |expected: &str| Action::DeleteRemoteBranch {
        remote: "origin".into(),
        branch: "topic".into(),
        expected: expected.into(),
    };
    // Someone pushed to `topic` after Shovel showed it: the lease refuses and keeps it.
    fs::write(f.root.join("moved"), "moved
").unwrap();
    command(&f.git, &f.root, &["add", "moved"]);
    command(&f.git, &f.root, &["commit", "-m", "moved"]);
    let moved = command(&f.git, &f.root, &["rev-parse", "HEAD"]);
    command(&f.git, &f.root, &["push", "--no-verify", "origin", &format!("{moved}:refs/heads/topic")]);
    command(&f.git, &f.root, &["update-ref", "refs/remotes/origin/topic", &f.base]);
    let refused = f.run(delete(&f.base));
    assert_eq!(refused.message.as_deref(), Some("RemoteBranchDeleteChanged"), "{}", refused.output);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "topic"]), moved);
    // The remote refuses it (a protected branch): a real error, the branch stays.
    let hook = f.remote.join("hooks/pre-receive");
    fs::write(&hook, "#!/bin/sh
echo protected-branch
exit 1
").unwrap();
    let protected = f.run(delete(&moved));
    assert!(!protected.succeeded());
    assert!(protected.output.contains("protected-branch"), "{}", protected.output);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "topic"]), moved);
    fs::remove_file(&hook).unwrap();
    let deleted = f.run(delete(&moved));
    assert!(deleted.succeeded(), "{} {:?}", deleted.output, deleted.message);
    assert_eq!(command(&f.git, &f.remote, &["branch", "--list", "topic"]), "");
    assert_eq!(command(&f.git, &f.root, &["branch", "-r", "--list", "origin/topic"]), "");
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), f.base);
}

/// A remote with several push URLs refuses only the actions that use it, before Git
/// starts; the repository's other remote still fetches, automatically too, and syncs.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_remote_with_several_urls_refuses_only_the_actions_that_use_it() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let other = f._temp.path().join("other.git");
    command(&f.git, &f.root, &["remote", "add", "a", f.remote.to_str().unwrap()]);
    for url in [&f.remote, &other] {
        command(&f.git, &f.root, &["config", "--add", "remote.a.pushurl", url.to_str().unwrap()]);
    }
    let incoming = f.incoming("incoming", "remote\n");
    let review = f.git.prepare_network(&f.root, &cancel).unwrap();
    let push = Action::Push {
        target: Some(PushTarget {
            source: "main".into(),
            commit: None,
            destination: Target { remote: "a".into(), branch: "main".into() },
        }),
        all_tags: false,
        set_upstream: false,
    };
    for action in [push, Action::Fetch { remote: Some("a".into()), all: false }, Action::Fetch { remote: None, all: true }] {
        let refused = f.git.execute_network(&review, &action, None, None).map(|completed| completed.output);
        assert_eq!(refused.unwrap_err().code(), "ActionUnsupportedRemote", "{action:?}");
    }
    let fetched = f.git.automatic_fetch(&review, None, &cancel, None).unwrap();
    assert!(fetched.succeeded(), "{} {:?}", fetched.output, fetched.message);
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "refs/remotes/origin/main"]), incoming);
    let plan = shovel_core::sync::Plan {
        fetch: Action::Fetch { remote: None, all: false },
        pull: Action::Pull { target: None, strategy: Strategy::Rebase, auto_stash: false },
        push: Action::Push { target: None, all_tags: false, set_upstream: false },
    };
    let review = f.git.prepare_network(&f.root, &cancel).unwrap();
    let synced = f.git.execute_sync(&review, &plan, None, None, None).unwrap();
    assert!(synced.completed.succeeded(), "{} {:?}", synced.completed.output, synced.completed.message);
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), incoming);
}

/// A rebase Pull whose incoming commit adds more than 1 MiB of path names streams both
/// listings: it still finds the ignored file the last added path would overwrite, and
/// once that file is gone it succeeds.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn rebase_pull_checks_ignored_files_against_megabytes_of_added_paths() {
    let f = Fixture::new();
    // Paths of about 180 bytes stay within Windows' 260-character limit in a temp folder.
    let name = "n".repeat(160);
    let message = "many additions";
    let mut stream = format!(
        "blob\nmark :1\ndata 5\nfile\ncommit refs/heads/main\nmark :2\ncommitter Fixture <fixture@example.invalid> now\ndata {}\n{message}\nfrom refs/heads/main^0\n",
        message.len() + 1
    );
    let mut bytes = 0;
    for index in 0..6200 {
        let path = format!("incoming/{name}-{index:05}");
        bytes += path.len() + 1;
        stream += &format!("M 100644 :1 {path}\n");
    }
    assert!(bytes > 1024 * 1024);
    stream += "M 100644 :1 zz/last\nget-mark :2\ndone\n";
    let mut request = f.git.request(
        &f.remote,
        ["fast-import", "--quiet", "--done", "--date-format=now"],
        Lifetime::AcceptedCommand,
        1024 * 1024,
    );
    request.input = stream.into_bytes();
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{result:?}");
    let tip = String::from_utf8(result.stdout).unwrap().trim_end().to_owned();

    // `zz/` holds only the ignored file, so Git lists the directory, which only the
    // last added path, past every earlier piece of the stream, lies under.
    fs::write(f.root.join(".git/info/exclude"), "/zz/\n").unwrap();
    fs::create_dir(f.root.join("zz")).unwrap();
    fs::write(f.root.join("zz/last"), "keep ignored\n").unwrap();
    let pull = || Action::Pull { target: None, strategy: Strategy::Rebase, auto_stash: false };
    let refused = f.run(pull());
    assert_eq!(refused.message.as_deref(), Some("ActionIgnoredCollision"), "{}", refused.output);
    assert_eq!(fs::read_to_string(f.root.join("zz/last")).unwrap(), "keep ignored\n");
    fs::remove_dir_all(f.root.join("zz")).unwrap();
    let pulled = f.run(pull());
    assert!(pulled.succeeded(), "{} {:?}", pulled.output, pulled.message);
    assert_eq!(command(&f.git, &f.root, &["rev-parse", "HEAD"]), tip);
    assert!(f.root.join(format!("incoming/{name}-06199")).is_file());
}

/// A single-branch clone's Fetch downloads only its branch, and Sync still pulls and
/// pushes that branch. A mirror refspec (`+refs/*:refs/*`) gets every branch under
/// `refs/remotes/<name>/` instead, never over a local branch.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn fetch_follows_a_single_branch_refspec_but_never_a_mirror_refspec() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    command(&f.git, &f.remote, &["branch", "topic", "main"]);
    let single = f._temp.path().join("single");
    command(
        &f.git,
        f._temp.path(),
        &["clone", "--single-branch", "--branch", "main", f.remote.to_str().unwrap(), single.to_str().unwrap()],
    );
    let refs = |prefix: &str| {
        let listed = command(&f.git, &single, &["for-each-ref", "--format=%(refname)", prefix]);
        listed.lines().filter(|name| !name.ends_with("/HEAD")).collect::<Vec<_>>().join("\n")
    };
    let run = |action: Action| {
        let review = f.git.prepare_network(&single, &cancel).unwrap();
        let completed = f.git.execute_network(&review, &action, None, None).unwrap();
        assert!(completed.succeeded(), "{} {:?}", completed.output, completed.message);
    };
    let incoming = f.incoming("incoming", "remote\n");
    run(Action::Fetch { remote: None, all: false });
    assert_eq!(refs("refs/remotes/"), "refs/remotes/origin/main");
    assert_eq!(command(&f.git, &single, &["rev-parse", "refs/remotes/origin/main"]), incoming);

    fs::write(single.join("local"), "local\n").unwrap();
    command(&f.git, &single, &["add", "local"]);
    command(&f.git, &single, &["commit", "-m", "local"]);
    let more = f.incoming("more", "remote\n");
    let plan = shovel_core::sync::Plan {
        fetch: Action::Fetch { remote: None, all: false },
        pull: Action::Pull { target: None, strategy: Strategy::Rebase, auto_stash: false },
        push: Action::Push { target: None, all_tags: false, set_upstream: false },
    };
    let review = f.git.prepare_network(&single, &cancel).unwrap();
    let synced = f.git.execute_sync(&review, &plan, None, None, None).unwrap();
    assert!(synced.completed.succeeded(), "{} {:?}", synced.completed.output, synced.completed.message);
    use shovel_core::sync::Step;
    assert_eq!(synced.steps, [Step::Fetch, Step::Pull, Step::Push]);
    assert_eq!(command(&f.git, &single, &["rev-parse", "HEAD^"]), more);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "main"]), command(&f.git, &single, &["rev-parse", "HEAD"]));
    assert_eq!(refs("refs/remotes/"), "refs/remotes/origin/main");

    command(&f.git, &single, &["remote", "add", "mirror", f.remote.to_str().unwrap()]);
    command(&f.git, &single, &["config", "remote.mirror.fetch", "+refs/*:refs/*"]);
    run(Action::Fetch { remote: Some("mirror".into()), all: false });
    assert_eq!(refs("refs/heads/"), "refs/heads/main");
    assert_eq!(refs("refs/remotes/mirror/"), "refs/remotes/mirror/main\nrefs/remotes/mirror/topic");
}

/// In a single-branch clone, another branch whose `branch.<name>.remote` and `.merge` name
/// a remote branch outside the refspec still has that upstream: Fetch gets it by name into
/// `refs/remotes/origin/<name>` (and nothing else), the counts show, Sync and Pull update the
/// branch, Push targets it, and the force push review leases its fresh remote tip.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_branch_outside_a_narrowed_refspec_syncs_with_its_configured_upstream() {
    use shovel_core::divergence::State;
    let f = Fixture::new();
    let cancel = Cancellation::default();
    command(&f.git, &f.remote, &["branch", "topic", "main"]);
    let single = f._temp.path().join("single");
    command(
        &f.git,
        f._temp.path(),
        &["clone", "--single-branch", "--branch", "main", f.remote.to_str().unwrap(), single.to_str().unwrap()],
    );
    command(&f.git, &single, &["switch", "--quiet", "-c", "topic"]);
    command(&f.git, &single, &["config", "branch.topic.remote", "origin"]);
    command(&f.git, &single, &["config", "branch.topic.merge", "refs/heads/topic"]);
    // Git itself derives no upstream from that configuration.
    assert_eq!(command(&f.git, &single, &["for-each-ref", "--format=%(upstream)", "refs/heads/topic"]), "");
    // Moves the remote's topic to a new child commit (written through its main) and returns it.
    let remote_topic = |name: &str| {
        command(&f.git, &f.remote, &["update-ref", "refs/heads/main", "refs/heads/topic"]);
        let commit = f.incoming(name, "remote\n");
        command(&f.git, &f.remote, &["update-ref", "refs/heads/topic", &commit]);
        commit
    };
    let review = || f.git.prepare_network(&single, &cancel).unwrap();
    let run = |action: Action| {
        let completed = f.git.execute_network(&review(), &action, None, None).unwrap();
        assert!(completed.succeeded(), "{} {:?}", completed.output, completed.message);
        completed
    };
    let counts = || f.git.divergence(&review().repository, &cancel).unwrap();

    let snapshot = review().repository;
    assert_eq!(snapshot.upstream.as_deref(), Some("refs/remotes/origin/topic"));
    assert_eq!(snapshot.upstream_target, Some(Target { remote: "origin".into(), branch: "topic".into() }));
    assert!(snapshot.upstream_by_name);
    assert_eq!(counts(), State::MissingUpstream);

    let incoming = remote_topic("incoming");
    run(Action::Fetch { remote: None, all: false });
    let tracking = command(&f.git, &single, &["for-each-ref", "--format=%(refname)", "refs/remotes/"]);
    assert_eq!(tracking, "refs/remotes/origin/main\nrefs/remotes/origin/topic");
    assert_eq!(command(&f.git, &single, &["rev-parse", "refs/remotes/origin/topic"]), incoming);
    assert_eq!(counts(), State::Available { ahead: 0, behind: 1 });

    fs::write(single.join("local"), "local\n").unwrap();
    command(&f.git, &single, &["add", "local"]);
    command(&f.git, &single, &["commit", "-m", "local"]);
    let more = remote_topic("more");
    let plan = shovel_core::sync::Plan {
        fetch: Action::Fetch { remote: None, all: false },
        pull: Action::Pull { target: None, strategy: Strategy::Rebase, auto_stash: false },
        push: Action::Push { target: None, all_tags: false, set_upstream: false },
    };
    let synced = f.git.execute_sync(&review(), &plan, None, None, None).unwrap();
    assert!(synced.completed.succeeded(), "{} {:?}", synced.completed.output, synced.completed.message);
    assert_eq!(synced.steps, [shovel_core::sync::Step::Fetch, shovel_core::sync::Step::Pull, shovel_core::sync::Step::Push]);
    assert_eq!((synced.incoming, synced.outgoing), (2, 1));
    assert_eq!(command(&f.git, &single, &["rev-parse", "HEAD^"]), more);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "topic"]), command(&f.git, &single, &["rev-parse", "HEAD"]));
    assert_eq!(counts(), State::Available { ahead: 0, behind: 0 });

    let pulled = remote_topic("pulled");
    run(Action::Pull { target: None, strategy: Strategy::Merge, auto_stash: false });
    assert_eq!(command(&f.git, &single, &["rev-parse", "HEAD"]), pulled);

    // A rewritten local branch: the review fetches the remote's new tip and leases it.
    command(&f.git, &single, &["commit", "--amend", "-m", "rewritten"]);
    let theirs = remote_topic("theirs");
    run(Action::Fetch { remote: Some("origin".into()), all: false });
    let target = PushTarget {
        source: "topic".into(),
        commit: None,
        destination: Target { remote: "origin".into(), branch: "topic".into() },
    };
    let preview = f.git.force_push_preview(&single, &target, &cancel).unwrap();
    assert_eq!(preview.expected, theirs);
    let lease = Action::ForcePush { target: preview.target.clone(), expected: preview.expected.clone() };
    run(lease);
    let rewritten = command(&f.git, &single, &["rev-parse", "HEAD"]);
    assert_eq!(command(&f.git, &f.remote, &["rev-parse", "topic"]), rewritten);
    assert_eq!(counts(), State::Available { ahead: 0, behind: 0 });
    let tracking = command(&f.git, &single, &["for-each-ref", "--format=%(refname)", "refs/remotes/"]);
    assert_eq!(tracking, "refs/remotes/origin/main\nrefs/remotes/origin/topic");
}
