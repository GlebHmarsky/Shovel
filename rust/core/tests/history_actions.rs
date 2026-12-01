#![cfg(windows)]
use shovel_core::{
    git::{Git, Snapshot},
    history_actions::{Action, CherryPickPreview, Reset},
    operation::{Completed, Error},
    process::{self, Cancellation, Lifetime},
};
use std::{
    fs,
    path::{Path, PathBuf},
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
    String::from_utf8(result.stdout).unwrap().trim_end().into()
}
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    git: Git,
    base: String,
    tip: String,
}
/// One `fast-import` commit `:mark` on `branch`; the first parent is `from`,
/// later ones are merged. Files are `(path, contents)` added on top of it.
fn commit(branch: &str, mark: u32, parents: &[u32], message: &str, files: &[(&str, &str)]) -> String {
    let mut stream = format!(
        "commit refs/heads/{branch}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> now\ndata {}\n{message}\n",
        message.len() + 1
    );
    for (position, parent) in parents.iter().enumerate() {
        stream += &format!("{} :{parent}\n", if position == 0 { "from" } else { "merge" });
    }
    for (path, contents) in files {
        stream += &format!("M 100644 inline {path}\ndata {}\n{contents}\n", contents.len());
    }
    stream
}
impl Fixture {
    /// `main` with `base` and `second` changing `file`, checked out.
    fn new() -> Self {
        Self::build("", "main", 2).0
    }
    /// The `new` history plus `extra` fast-import commits (marks from `:3`),
    /// with `head` checked out. Returns the hashes of marks `:1..=marks`.
    fn build(extra: &str, head: &str, marks: u32) -> (Self, Vec<String>) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("history");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config, "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        command(&git, &root, &["init", "--initial-branch=main"]);
        let mut stream = commit("main", 1, &[], "base", &[("file", "base\n")])
            + &commit("main", 2, &[1], "second", &[("file", "second\n")])
            + extra;
        for mark in 1..=marks {
            stream += &format!("get-mark :{mark}\n");
        }
        stream += "done\n";
        let mut request = git.request(
            &root,
            ["fast-import", "--quiet", "--done", "--date-format=now"],
            Lifetime::AcceptedCommand,
            1024 * 1024,
        );
        request.input = stream.into_bytes();
        let imported = process::run(&request, &Cancellation::default(), None).unwrap();
        assert!(imported.success(), "{imported:?}");
        let hashes: Vec<String> = String::from_utf8(imported.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(hashes.len(), marks as usize);
        fs::write(root.join(".git/HEAD"), format!("ref: refs/heads/{head}\n")).unwrap();
        command(&git, &root, &["read-tree", "-u", "--reset", "HEAD"]);
        let fixture = Self {
            _temp: temp,
            root,
            git,
            base: hashes[0].clone(),
            tip: hashes[1].clone(),
        };
        (fixture, hashes)
    }
    fn snapshot(&self) -> Snapshot {
        self.git
            .inspect(&self.root, &Cancellation::default())
            .unwrap()
    }
    fn run(&self, action: Action) -> Result<Completed, Error> {
        let context = self
            .git
            .prepare_local(&self.snapshot(), true, &Cancellation::default())?;
        self.git.execute_history(&context, &action, None)
    }
    fn cmd(&self, args: &[&str]) -> String {
        command(&self.git, &self.root, args)
    }
}
fn reset(mode: Reset) {
    let f = Fixture::new();
    fs::write(f.root.join("file"), "staged\n").unwrap();
    f.cmd(&["add", "file"]);
    fs::write(f.root.join("file"), "working\n").unwrap();
    fs::write(f.root.join("untracked"), "retained\n").unwrap();
    fs::write(f.root.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(f.root.join("ignored"), "retained\n").unwrap();
    let result = f
        .run(Action::Reset {
            target: f.base.clone(),
            mode,
        })
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(
        f.cmd(&["rev-parse", "HEAD", "ORIG_HEAD"]),
        format!("{}\n{}", f.base, f.tip)
    );
    assert_eq!(
        f.cmd(&["show", ":file"]),
        if mode == Reset::Soft {
            "staged"
        } else {
            "base"
        }
    );
    assert_eq!(
        fs::read_to_string(f.root.join("file")).unwrap(),
        if mode == Reset::Hard {
            "base\n"
        } else {
            "working\n"
        }
    );
    assert_eq!(
        fs::read_to_string(f.root.join("untracked")).unwrap(),
        "retained\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("ignored")).unwrap(),
        "retained\n"
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn soft_reset_keeps_index_and_working_files() {
    reset(Reset::Soft);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn undo_last_prepares_the_captured_first_parent_and_rejects_changed_or_root_tips() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let captured = f.snapshot();
    let parent = f.git.prepare_undo_last_commit(&captured, &cancel).unwrap();
    assert_eq!(parent, f.base);
    let context = f.git.prepare_local(&captured, true, &cancel).unwrap();
    f.cmd(&["commit", "--allow-empty", "-m", "later"]);
    assert!(f.git.prepare_undo_last_commit(&captured, &cancel).is_err());
    let latest = f.cmd(&["rev-parse", "HEAD"]);
    assert!(
        f.git
            .execute_history(
                &context,
                &Action::Reset {
                    target: parent,
                    mode: Reset::Soft
                },
                None
            )
            .is_err()
    );
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), latest);
    f.cmd(&["switch", "-c", "root-only", &f.base]);
    assert_eq!(
        f.git
            .prepare_undo_last_commit(&f.snapshot(), &cancel)
            .unwrap_err()
            .code(),
        "HistoryUndoNoParent"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn mixed_reset_keeps_working_files_and_replaces_index() {
    reset(Reset::Mixed);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn hard_reset_replaces_tracked_files_and_retains_unrelated_files() {
    reset(Reset::Hard);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn cherry_pick_preview_is_read_only_and_native_flags_preserve_intent() {
    let source = commit("source", 3, &[1], "conflicting change", &[("file", "conflicting\n")])
        + &commit("source", 4, &[3], "clean change", &[("new", "clean change\n")]);
    let (f, marks) = Fixture::build(&source, "main", 4);
    let (conflicting, clean) = (marks[2].clone(), marks[3].clone());
    let cancel = Cancellation::default();
    let captured = f.snapshot();
    let history = f.git.history(captured.clone(), &cancel).unwrap();
    let entries = f.git.rows(&history, None, &cancel).unwrap().entries(0..usize::MAX);
    let source = |hash: &str| {
        &entries
            .iter()
            .find(|entry| entry.commit.hash == hash)
            .unwrap()
            .commit
    };
    let index = fs::read(f.root.join(".git/index")).unwrap();
    let objects = f.cmd(&["count-objects", "-v"]);
    assert_eq!(
        f.git
            .preview_cherry_pick(&captured, source(&conflicting), 0, &cancel),
        CherryPickPreview::Conflicts
    );
    assert_eq!(
        f.git
            .preview_cherry_pick(&captured, source(&clean), 0, &cancel),
        CherryPickPreview::Clean
    );
    assert_eq!(f.cmd(&["count-objects", "-v"]), objects);
    assert_eq!(fs::read(f.root.join(".git/index")).unwrap(), index);
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), f.tip);
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "second\n");
    assert!(!f.root.join("new").exists());

    let pick_without_commit = Action::CherryPick {
        target: clean.clone(),
        mainline: 0,
        commit: false,
        append_origin: true,
    };
    let result = f.run(pick_without_commit).unwrap();
    assert!(result.succeeded(), "{}", result.output);
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), f.tip);
    assert_eq!(f.cmd(&["show", ":new"]), "clean change");
    assert_eq!(
        f.git
            .preview_cherry_pick(&captured, source(&conflicting), 0, &cancel),
        CherryPickPreview::Unavailable
    );
    f.cmd(&["restore", "--source=HEAD", "--staged", "--worktree", "new"]);
    let pick_with_origin = Action::CherryPick {
        target: clean.clone(),
        mainline: 0,
        commit: true,
        append_origin: true,
    };
    let result = f.run(pick_with_origin).unwrap();
    assert!(result.succeeded(), "{}", result.output);
    assert!(
        f.cmd(&["log", "-1", "--format=%B"])
            .contains(&format!("(cherry picked from commit {clean})"))
    );
    assert_eq!(
        f.git
            .preview_cherry_pick(&f.snapshot(), source(&clean), 0, &cancel),
        CherryPickPreview::NoChanges
    );
    assert_eq!(
        f.git
            .preview_cherry_pick(&captured, source(&conflicting), 0, &cancel),
        CherryPickPreview::Stale
    );
    assert!(f.git.prepare_local(&captured, true, &cancel).is_err());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn revert_creates_native_commit_and_retains_hook_failure() {
    let f = Fixture::new();
    fs::write(
        f.root.join(".git/hooks/prepare-commit-msg"),
        "#!/bin/sh\necho native-hook >> hook-evidence\n",
    )
    .unwrap();
    let result = f
        .run(Action::Revert {
            target: f.tip.clone(),
            mainline: 0,
        })
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["rev-parse", "HEAD^"]), f.tip);
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "base\n");
    assert_eq!(
        fs::read_to_string(f.root.join("hook-evidence")).unwrap(),
        "native-hook\n"
    );
    let revert = f.cmd(&["rev-parse", "HEAD"]);
    fs::write(
        f.root.join(".git/hooks/prepare-commit-msg"),
        "#!/bin/sh\necho native-refusal >&2\nexit 1\n",
    )
    .unwrap();
    let failed = f
        .run(Action::Revert {
            target: revert.clone(),
            mainline: 0,
        })
        .unwrap();
    assert!(!failed.succeeded());
    assert!(failed.output.contains("native-refusal"));
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), revert);
    assert_eq!(f.cmd(&["show", ":file"]), "second");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn merge_revert_requires_explicit_original_parent_and_preserves_other_parent_changes() {
    // `side` adds side-file to base; main records the --no-ff merge of it.
    let merged = commit("side", 3, &[1], "side", &[("side-file", "side\n")])
        + &commit("main", 4, &[2, 3], "Merge branch 'side'", &[("side-file", "side\n")]);
    let (f, marks) = Fixture::build(&merged, "main", 4);
    let merge = marks[3].clone();
    assert_eq!(
        f.run(Action::Revert {
            target: merge.clone(),
            mainline: 0
        })
        .err()
        .unwrap()
        .code(),
        "HistoryRevertMainlineRequired"
    );
    let result = f
        .run(Action::Revert {
            target: merge.clone(),
            mainline: 1,
        })
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert!(!f.root.join("side-file").exists());
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "second\n");
    assert_eq!(f.cmd(&["rev-parse", "HEAD^"]), merge);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shallow_boundary_merge_reverts_and_cherry_picks_as_a_root_commit() {
    // The clone holds only the merge; its object names two parents it lacks.
    let merged = commit("side", 3, &[1], "side", &[("side-file", "side\n")])
        + &commit("main", 4, &[2, 3], "Merge branch 'side'", &[("side-file", "side\n")]);
    let (source, marks) = Fixture::build(&merged, "main", 4);
    let merge = marks[3].clone();
    let url = format!("file:///{}", source.root.to_string_lossy().replace('\\', "/"));
    let clone = source._temp.path().join("shallow");
    let clone_path = clone.to_string_lossy().into_owned();
    source.cmd(&["clone", "--quiet", "--depth", "1", &url, &clone_path]);
    let f = Fixture {
        root: clone,
        base: merge.clone(),
        tip: merge.clone(),
        git: source.git.clone(),
        _temp: source._temp,
    };
    assert_eq!(f.cmd(&["rev-parse", "--is-shallow-repository"]), "true");
    let revert = |mainline| {
        f.run(Action::Revert {
            target: merge.clone(),
            mainline,
        })
    };
    assert_eq!(revert(1).err().unwrap().code(), "HistoryRevertMainlineRequired");
    let result = revert(0).unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["rev-parse", "HEAD^"]), merge);
    assert!(!f.root.join("file").exists() && !f.root.join("side-file").exists());

    f.cmd(&["switch", "--quiet", "--orphan", "pick"]);
    f.cmd(&["commit", "--quiet", "--allow-empty", "-m", "empty start"]);
    let result = f
        .run(Action::CherryPick {
            target: merge.clone(),
            mainline: 0,
            commit: true,
            append_origin: false,
        })
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["show", "HEAD:side-file"]), "side");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn conflicted_revert_keeps_sequence_index_and_original_head() {
    let (f, marks) = Fixture::build(&later(), "main", 3);
    let head = marks[2].clone();
    let result = f
        .run(Action::Revert {
            target: f.tip.clone(),
            mainline: 0,
        })
        .unwrap();
    assert!(!result.succeeded());
    assert!(result.has_conflicts);
    assert!(
        result
            .updated
            .unwrap()
            .operations
            .contains(&"revert".into())
    );
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), head);
    assert_eq!(f.cmd(&["rev-parse", "REVERT_HEAD"]), f.tip);
    assert!(!f.cmd(&["ls-files", "--unmerged"]).is_empty());
}

/// The finish reads conflicts from the index file (here a version 4 index) and keeps the
/// verified remote names: a conflicting cherry-pick still reports its unmerged state.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn conflicted_cherry_pick_reports_unmerged_paths_and_its_sequence() {
    let (f, marks) = Fixture::build(&later(), "main", 3);
    f.cmd(&["config", "index.version", "4"]);
    f.cmd(&["remote", "add", "origin", "https://example.invalid/history.git"]);
    let result = f
        .run(Action::CherryPick {
            target: f.tip.clone(),
            mainline: 0,
            commit: true,
            append_origin: false,
        })
        .unwrap();
    assert!(!result.succeeded());
    assert!(result.has_conflicts, "{} {:?}", result.output, result.message);
    assert_eq!(result.message, None);
    let updated = result.updated.unwrap();
    assert_eq!(updated.operations, ["cherry-pick"]);
    assert!(updated.recovery.is_some());
    assert_eq!(updated.remotes, ["origin"]);
    assert_eq!(updated.head.as_deref(), Some(marks[2].as_str()));
    assert_eq!(f.cmd(&["ls-files", "--unmerged", "--format=%(path)"]).lines().collect::<Vec<_>>(), ["file"; 3]);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn changed_head_refs_configuration_and_invalid_targets_do_not_mutate() {
    let f = Fixture::new();
    let context = f
        .git
        .prepare_local(&f.snapshot(), true, &Cancellation::default())
        .unwrap();
    f.cmd(&["config", "branch.main.description", "external"]);
    assert!(
        f.git
            .execute_history(
                &context,
                &Action::Reset {
                    target: f.base.clone(),
                    mode: Reset::Hard
                },
                None
            )
            .is_err()
    );
    let context = f
        .git
        .prepare_local(&f.snapshot(), true, &Cancellation::default())
        .unwrap();
    f.cmd(&["branch", "external"]);
    assert!(
        f.git
            .execute_history(
                &context,
                &Action::Reset {
                    target: f.base.clone(),
                    mode: Reset::Soft
                },
                None
            )
            .is_err()
    );
    assert_eq!(
        f.run(Action::Revert {
            target: "HEAD~1".into(),
            mainline: 0
        })
        .err()
        .unwrap()
        .code(),
        "HistoryTargetUnavailable"
    );
    let context = f
        .git
        .prepare_local(&f.snapshot(), true, &Cancellation::default())
        .unwrap();
    f.cmd(&["commit", "--allow-empty", "-m", "external"]);
    assert!(
        f.git
            .execute_history(
                &context,
                &Action::Reset {
                    target: f.base.clone(),
                    mode: Reset::Mixed
                },
                None
            )
            .is_err()
    );
    let current = f.cmd(&["rev-parse", "HEAD"]);
    f.cmd(&["switch", "--detach"]);
    assert_eq!(
        f.run(Action::Reset {
            target: f.base.clone(),
            mode: Reset::Hard
        })
        .err()
        .unwrap()
        .code(),
        "HistoryResetNeedsBranch"
    );
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), current);
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "second\n");
}

/// A `later` commit on main that changes `file` again, so reverting `second` conflicts.
fn later() -> String {
    commit("main", 3, &[2], "later", &[("file", "later\n")])
}
fn conflict_revert() -> (Fixture, Snapshot) {
    let f = Fixture::build(&later(), "main", 2).0;
    let result = f
        .run(Action::Revert {
            target: f.tip.clone(),
            mainline: 0,
        })
        .unwrap();
    assert!(result.has_conflicts);
    let snapshot = result.updated.unwrap();
    (f, snapshot)
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_revert_continue_accepts_staged_resolution_and_keeps_native_message() {
    use shovel_core::recovery::Action as Recovery;
    let (f, expected) = conflict_revert();
    assert_eq!(
        f.git
            .execute_recovery(&expected, Recovery::Continue, None)
            .err()
            .unwrap()
            .code(),
        "CommitUnresolved"
    );
    fs::write(f.root.join("file"), "resolved\n").unwrap();
    f.cmd(&["add", "file"]);
    let result = f
        .git
        .execute_recovery(&expected, Recovery::Continue, None)
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["rev-parse", "HEAD^"]), expected.head.unwrap());
    assert!(f.cmd(&["log", "-1", "--format=%B"]).contains(&f.tip));
    assert_eq!(
        fs::read_to_string(f.root.join("file")).unwrap(),
        "resolved\n"
    );
}
fn revert_recovery_restores_preoperation_state(action: shovel_core::recovery::Action) {
    let (f, expected) = conflict_revert();
    assert!(expected.recovery.as_ref().unwrap().can_skip());
    fs::write(f.root.join("untracked"), "keep\n").unwrap();
    let result = f.git.execute_recovery(&expected, action, None).unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), expected.head.unwrap());
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "later\n");
    assert_eq!(
        fs::read_to_string(f.root.join("untracked")).unwrap(),
        "keep\n"
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_revert_abort_restores_native_preoperation_state() {
    revert_recovery_restores_preoperation_state(shovel_core::recovery::Action::Abort);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_revert_skip_restores_native_preoperation_state() {
    revert_recovery_restores_preoperation_state(shovel_core::recovery::Action::Skip);
}
/// `side` (checked out) changes `file` on top of base, then `command_name`
/// brings in main's conflicting change.
fn conflict_branch(command_name: &str) -> (Fixture, Snapshot) {
    let side = commit("side", 3, &[1], "side", &[("file", "side\n")]);
    let f = Fixture::build(&side, "side", 2).0;
    let args = match command_name {
        "merge" => vec!["merge", "--no-edit", "main"],
        "rebase" => vec!["rebase", "main"],
        "cherry-pick" => vec!["cherry-pick", "main"],
        _ => panic!(),
    };
    let result = process::run(
        &f.git
            .request(&f.root, args, Lifetime::AcceptedCommand, 65536),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert_ne!(result.exit_code, 0);
    let snapshot = f.snapshot();
    (f, snapshot)
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_merge_continue_preserves_parents_and_rejects_skip() {
    use shovel_core::recovery::{Action as Recovery, Kind};
    let (f, expected) = conflict_branch("merge");
    assert_eq!(expected.recovery.as_ref().unwrap().kind, Kind::Merge);
    assert!(!expected.recovery.as_ref().unwrap().can_skip());
    assert_eq!(
        f.git
            .execute_recovery(&expected, Recovery::Skip, None)
            .err()
            .unwrap()
            .code(),
        "RecoveryUnavailable"
    );
    fs::write(f.root.join("file"), "merged\n").unwrap();
    f.cmd(&["add", "file"]);
    let result = f
        .git
        .execute_recovery(&expected, Recovery::Continue, None)
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(
        f.cmd(&["rev-parse", "HEAD^1", "HEAD^2"]),
        format!("{}\n{}", expected.head.unwrap(), f.tip)
    );
}
fn rebase_recovery(action: shovel_core::recovery::Action) {
    use shovel_core::recovery::{Action as Recovery, Kind};
    let (f, expected) = conflict_branch("rebase");
    let state = expected.recovery.as_ref().unwrap();
    assert_eq!(state.kind, Kind::Rebase);
    assert_eq!(state.branch, "side");
    assert!(state.can_skip());
    if action == Recovery::Continue {
        fs::write(f.root.join("file"), "rebased\n").unwrap();
        f.cmd(&["add", "file"]);
    }
    let result = f.git.execute_recovery(&expected, action, None).unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["branch", "--show-current"]), "side");
    match action {
        Recovery::Abort => {
            assert_eq!(f.cmd(&["rev-parse", "HEAD"]), state.target);
            assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "side\n");
        }
        Recovery::Skip => {
            assert_eq!(f.cmd(&["rev-parse", "HEAD"]), f.tip);
        }
        Recovery::Continue => {
            assert_eq!(f.cmd(&["rev-parse", "HEAD^"]), f.tip);
            assert_eq!(
                fs::read_to_string(f.root.join("file")).unwrap(),
                "rebased\n"
            );
        }
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_rebase_continue_preserves_branch_and_commits_resolution() {
    rebase_recovery(shovel_core::recovery::Action::Continue);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_rebase_skip_discards_current_resolution() {
    rebase_recovery(shovel_core::recovery::Action::Skip);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_rebase_abort_restores_original_tip() {
    rebase_recovery(shovel_core::recovery::Action::Abort);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recovery_rejects_changed_state_before_native_mutation_and_aborts_cherry_pick() {
    use shovel_core::recovery::{Action as Recovery, Kind};
    let (f, expected) = conflict_branch("cherry-pick");
    assert_eq!(expected.recovery.as_ref().unwrap().kind, Kind::CherryPick);
    let message_path = f.root.join(".git/MERGE_MSG");
    let original = fs::read(&message_path).unwrap();
    fs::write(&message_path, "changed outside Shovel").unwrap();
    assert_eq!(
        f.git
            .execute_recovery(&expected, Recovery::Abort, None)
            .err()
            .unwrap()
            .code(),
        "RecoveryChanged"
    );
    assert!(f.root.join(".git/CHERRY_PICK_HEAD").exists());
    fs::write(&message_path, original).unwrap();
    let result = f
        .git
        .execute_recovery(&expected, Recovery::Abort, None)
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), expected.head.unwrap());
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "side\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_menu_merges_the_captured_commit_with_native_git() {
    let (f, incoming) = incoming_fixture("", "main");

    let refused = f
        .run(Action::Merge {
            target: incoming.clone(),
            fast_forward: true,
        })
        .unwrap();
    assert!(!refused.succeeded());
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), f.tip);
    let merged = f
        .run(Action::Merge {
            target: incoming.clone(),
            fast_forward: false,
        })
        .unwrap();
    assert!(merged.succeeded(), "{}", merged.output);
    assert_eq!(
        f.cmd(&["rev-parse", "HEAD^1", "HEAD^2"]),
        format!("{}\n{}", f.tip, incoming)
    );

    f.cmd(&["switch", "--create", "fast", &f.base]);
    let fast = f
        .run(Action::Merge {
            target: incoming.clone(),
            fast_forward: true,
        })
        .unwrap();
    assert!(fast.succeeded(), "{}", fast.output);
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), incoming);
}

/// `incoming` adds a file on top of base; `extra` is more stream after it.
fn incoming_fixture(extra: &str, head: &str) -> (Fixture, String) {
    let stream = commit("incoming", 3, &[1], "incoming", &[("incoming", "their change\n")]) + extra;
    let (f, marks) = Fixture::build(&stream, head, 3);
    (f, marks[2].clone())
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_menu_rebases_and_cherry_picks_the_captured_commit_with_native_git() {
    // `moving` (checked out) and `keep` both start at the tip.
    let (f, incoming) = incoming_fixture("reset refs/heads/moving\nfrom :2\n\nreset refs/heads/keep\nfrom :2\n\n", "moving");
    f.cmd(&["config", "rebase.updateRefs", "true"]);
    let rebased = f
        .run(Action::Rebase {
            target: incoming.clone(),
        })
        .unwrap();
    assert!(rebased.succeeded(), "{}", rebased.output);
    assert_eq!(f.cmd(&["branch", "--show-current"]), "moving");
    assert_eq!(
        f.cmd(&["rev-parse", "HEAD^", "keep"]),
        format!("{}\n{}", incoming, f.tip)
    );
    assert_eq!(f.cmd(&["show", "HEAD:file"]), "second");

    f.cmd(&["switch", "--create", "pick", &f.base]);
    let picked = f
        .run(Action::CherryPick {
            target: incoming.clone(),
            mainline: 0,
            commit: true,
            append_origin: false,
        })
        .unwrap();
    assert!(picked.succeeded(), "{}", picked.output);
    assert_eq!(f.cmd(&["show", "HEAD:incoming"]), "their change");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_menu_creates_and_renames_refs_at_the_captured_commit() {
    use shovel_core::branches::{Action as BranchAction, Manage};
    use shovel_core::repository_actions::Action as RepositoryAction;

    let f = Fixture::new();
    let execute = |action| execute_repository_action(&f, action);
    execute(RepositoryAction::BranchAt {
        name: "review".into(),
        target: f.base.clone(),
    });
    execute(RepositoryAction::Tag {
        name: "review-tag".into(),
        target: f.base.clone(),
        message: "reviewed".into(),
    });
    assert_eq!(
        f.cmd(&["rev-parse", "review", "review-tag^{commit}"]),
        format!("{}\n{}", f.base, f.base)
    );
    let snapshot = f.snapshot();
    let reference = snapshot
        .references
        .iter()
        .find(|r| r.name == "refs/heads/review")
        .unwrap()
        .clone();
    let cancel = Cancellation::default();
    let context = f.git.prepare_local(&snapshot, true, &cancel).unwrap();
    let renamed = f
        .git
        .execute_branch(
            &context,
            &BranchAction::Manage {
                branch: reference,
                action: Manage::Rename("renamed-review".into()),
            },
            None,
        )
        .unwrap();
    assert!(renamed.succeeded(), "{}", renamed.output);
    assert_eq!(f.cmd(&["rev-parse", "renamed-review"]), f.base);
}

fn execute_repository_action(f: &Fixture, action: shovel_core::repository_actions::Action) {
    let result = f
        .git
        .execute_repository_action(&f.snapshot(), &action, None, None, None)
        .unwrap();
    assert!(result.succeeded(), "{}", result.output);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_menu_exports_and_compares_without_touching_the_index() {
    use shovel_core::repository_actions::Action as RepositoryAction;

    let f = Fixture::new();
    let cancel = Cancellation::default();
    fs::write(f.root.join("file"), "staged\n").unwrap();
    f.cmd(&["add", "file"]);
    fs::write(f.root.join("file"), "working\n").unwrap();
    fs::write(f.root.join("untracked"), "untouched\n").unwrap();
    let index = fs::read(f.root.join(".git/index")).unwrap();
    let snapshot = f.snapshot();
    let files = f.git.worktree_files(&snapshot, &f.base, &cancel).unwrap();
    assert_eq!(files.entries.len(), 1);
    let diff = f
        .git
        .worktree_file_diff(&snapshot, &files, &files.entries[0], &cancel)
        .unwrap();
    assert!(
        diff.lines
            .iter()
            .any(|line| line.kind == shovel_core::diff::LineKind::Removed && line.text == "base")
    );
    assert!(
        diff.lines
            .iter()
            .any(|line| line.kind == shovel_core::diff::LineKind::Added && line.text == "working")
    );

    let destination = f._temp.path().join("commit.patch");
    execute_repository_action(
        &f,
        RepositoryAction::ExportPatch {
            commit: f.tip.clone(),
            parent: Some(f.base.clone()),
            destination: destination.clone(),
        },
    );
    let patch = fs::read_to_string(destination).unwrap();
    assert!(patch.contains("-base\n") && patch.contains("+second\n"));
    assert!(!patch.contains("working"));
    assert_eq!(fs::read(f.root.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(f.root.join("file")).unwrap(),
        "working\n"
    );
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), f.tip);
}
