//! History mutations use immutable commit IDs and native Git protections.
use crate::{
    branches::{Context, Progress, Stage},
    git::{Commit, Git, Snapshot, log_options, parse_commits},
    operation::{Completed, Error, Transcript},
    process::{self, Cancellation, Lifetime, Outcome},
    working::MutationGate,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    Soft,
    Mixed,
    Hard,
}
#[derive(Clone, Debug)]
pub enum Action {
    Reset {
        target: String,
        mode: Reset,
    },
    Revert {
        target: String,
        mainline: usize,
    },
    CherryPick {
        target: String,
        mainline: usize,
        commit: bool,
        append_origin: bool,
    },
    Merge {
        target: String,
        fast_forward: bool,
    },
    Rebase {
        target: String,
    },
}
impl Action {
    pub fn target(&self) -> &str {
        match self {
            Self::Reset { target, .. }
            | Self::Revert { target, .. }
            | Self::CherryPick { target, .. }
            | Self::Merge { target, .. }
            | Self::Rebase { target } => target,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CherryPickPreview {
    Clean,
    NoChanges,
    Conflicts,
    Unavailable,
    Stale,
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn same_tip(current: &Snapshot, expected: &Snapshot) -> bool {
    current.identity == expected.identity
        && current.head == expected.head
        && current.branch == expected.branch
        && expected.operations.is_empty()
        && current.operations.is_empty()
}

impl Git {
    pub fn history_commit(
        &self,
        snapshot: &Snapshot,
        hash: &str,
        cancel: &Cancellation,
    ) -> Option<Commit> {
        if !oid(hash) {
            return None;
        }
        let mut args = vec!["log".into(), "-1".into()];
        args.extend(log_options());
        args.extend([hash.into(), "--".into()]);
        let result = self
            .read(&snapshot.worktree, args, cancel, 1024 * 1024)
            .ok()?;
        parse_commits(&result.stdout, 1)
            .ok()?
            .into_iter()
            .find(|commit| commit.hash == hash)
    }

    /// `hashes` as History lists them (a selected commit's parents, for the details pane),
    /// in one read on a worker. Commits Git cannot list are left out.
    pub fn commits(&self, root: &std::path::Path, hashes: &[String], cancel: &Cancellation) -> Vec<Commit> {
        if hashes.is_empty() || !hashes.iter().all(|hash| oid(hash)) {
            return vec![];
        }
        let mut args = vec!["log".into(), "--no-walk=unsorted".into()];
        args.extend(log_options());
        args.extend(hashes.iter().cloned());
        args.push("--".into());
        self.read(root, args, cancel, 1024 * 1024)
            .ok()
            .and_then(|result| parse_commits(&result.stdout, hashes.len()).ok())
            .unwrap_or_default()
    }

    pub fn prepare_undo_last_commit(
        &self,
        expected: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        let Some(head) = expected.head.as_deref().filter(|head| oid(head)) else {
            return Err(Error::Code("HistoryResetNeedsBranch"));
        };
        if expected.branch.is_none() {
            return Err(Error::Code("HistoryResetNeedsBranch"));
        }
        if crate::identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let parent = self
            .local_read(
                &expected.worktree,
                &["rev-parse", "--verify", &format!("{head}^1^{{commit}}")],
                cancel,
            )
            .map_err(|_| Error::Code("HistoryUndoNoParent"))?;
        let parent = parent.trim();
        if !oid(parent) {
            return Err(Error::Code("HistoryUndoNoParent"));
        }
        // After the read: the repository is still the reviewed one, at the same HEAD.
        self.prepare_local(expected, false, cancel)?;
        Ok(parent.to_owned())
    }

    pub fn preview_cherry_pick(
        &self,
        expected: &Snapshot,
        source: &Commit,
        mainline: usize,
        cancel: &Cancellation,
    ) -> CherryPickPreview {
        use CherryPickPreview::*;
        let preview = || {
            let root = &expected.worktree;
            let head = expected.head.as_deref().filter(|head| oid(head))?;
            if !oid(&source.hash) || !source.parents.iter().all(|parent| oid(parent)) {
                return None;
            }
            // The one read of the working copy: the simulation below uses only commits, which
            // never change, so a later change shows when the cherry-pick itself validates.
            let working = self.working_copy(root, cancel).ok()?;
            if !same_tip(&working.repository, expected) {
                return Some(Stale);
            }
            if !working.entries.is_empty() {
                return None;
            }
            // Custom drivers or renormalization can run configured external helpers.
            let config = self.request(
                root,
                [
                    "config",
                    "--name-only",
                    "--get-regexp",
                    "^merge\\.(.*\\.driver|default|renormalize)$",
                ],
                Lifetime::Read,
                65536,
            );
            let config = process::run(&config, cancel, None).ok()?;
            if config.outcome != Outcome::Exited || config.exit_code != 1 {
                return None;
            }
            let objects = self
                .local_read(
                    root,
                    &[
                        "rev-parse",
                        "--path-format=absolute",
                        "--git-path",
                        "objects",
                    ],
                    cancel,
                )
                .ok()?;
            let objects = objects.trim_end_matches(['\r', '\n']);
            if !std::path::Path::new(objects).is_absolute() {
                return None;
            }
            // merge-tree never touches the worktree/index. Any objects it creates
            // belong to the temporary store; the repository is a read-only alternate.
            let scratch = tempfile::tempdir().ok()?;
            let mut isolated = self.clone();
            isolated.environment.insert(
                "GIT_OBJECT_DIRECTORY".into(),
                Some(scratch.path().as_os_str().into()),
            );
            let alternate = format!("\"{}\"", objects.replace('\\', "\\\\").replace('"', "\\\""));
            isolated.environment.insert(
                "GIT_ALTERNATE_OBJECT_DIRECTORIES".into(),
                Some(alternate.into()),
            );
            let base = match (source.parents.as_slice(), mainline) {
                ([], 0) => isolated
                    .local_read(
                        root,
                        &["hash-object", "-w", "-t", "tree", "--stdin"],
                        cancel,
                    )
                    .ok()?
                    .trim()
                    .to_owned(),
                ([parent], 0) => parent.clone(),
                (parents, mainline) if parents.len() > 1 && mainline > 0 => {
                    parents.get(mainline - 1)?.clone()
                }
                _ => return None,
            };
            let request = isolated.request(
                root,
                [
                    "merge-tree",
                    "--write-tree",
                    "--no-messages",
                    "--merge-base",
                    &base,
                    head,
                    &source.hash,
                ],
                Lifetime::Read,
                65536,
            );
            let simulated = process::run(&request, cancel, None).ok()?;
            match (simulated.outcome, simulated.exit_code) {
                (Outcome::Exited, 0) => {
                    let output = std::str::from_utf8(&simulated.stdout).ok()?.trim();
                    if !oid(output) {
                        return None;
                    }
                    let head_tree = self
                        .local_read(
                            root,
                            &["rev-parse", "--verify", &format!("{head}^{{tree}}")],
                            cancel,
                        )
                        .ok()?;
                    Some(if output == head_tree.trim() { NoChanges } else { Clean })
                }
                (Outcome::Exited, 1) => Some(Conflicts),
                _ => None,
            }
        };
        preview().unwrap_or(Unavailable)
    }

    pub fn execute_history(
        &self,
        context: &Context,
        action: &Action,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        let cancel = Cancellation::default();
        let stage = |s| {
            if let Some(callback) = &progress {
                callback(s);
            }
        };
        let _gate = MutationGate::acquire(&context.repository.common_directory, false)?;
        stage(Stage::Validating);
        // The reads below only look; the one validation after them, right before the
        // command, confirms that `context` (and so what they saw) still holds.
        self.validate_on_disk(context)?;
        let expected = &context.repository;
        let root = &expected.worktree;
        let target = action.target();
        if !oid(target) {
            return Err(Error::Code("HistoryTargetUnavailable"));
        }
        // Parents as revert and cherry-pick see them, never graph-projected stash
        // parents or ref expressions. A shallow boundary (or grafted) commit has
        // none here although its object still names parents that are missing.
        let parents = self
            .local_read(
                root,
                &["log", "--no-walk", "--no-show-signature", "--format=%P", target, "--"],
                &cancel,
            )
            .map_err(|_| Error::Code("HistoryTargetUnavailable"))?;
        let parents: Vec<&str> = parents.split_whitespace().collect();
        if !parents.iter().all(|parent| oid(parent)) {
            return Err(Error::Code("HistoryTargetUnavailable"));
        }
        let parents = parents.len();
        let mut args = vec!["-c".to_owned(), "submodule.recurse=false".into()];
        match action {
            Action::Reset { mode, .. } => {
                if expected.head.is_none() {
                    return Err(Error::Code("HistoryResetNeedsBranch"));
                }
                let branch = expected
                    .branch
                    .as_ref()
                    .ok_or(Error::Code("HistoryResetNeedsBranch"))?;
                let worktrees =
                    self.local_read(root, &["worktree", "list", "--porcelain", "-z"], &cancel)?;
                if !worktrees.ends_with('\0') {
                    return Err(Error::Code("GitErrorInvalidOutput"));
                }
                if worktrees
                    .split('\0')
                    .filter(|s| *s == format!("branch refs/heads/{branch}"))
                    .count()
                    > 1
                {
                    return Err(Error::Code("BranchManageOccupied"));
                }
                let mode = match mode {
                    Reset::Soft => "--soft",
                    Reset::Mixed => "--mixed",
                    Reset::Hard => "--hard",
                };
                args.extend(
                    ["reset", mode, "--no-recurse-submodules", target, "--"].map(str::to_owned),
                );
            }
            Action::Revert { mainline, .. } | Action::CherryPick { mainline, .. } => {
                if if parents > 1 {
                    *mainline == 0 || *mainline > parents
                } else {
                    *mainline != 0
                } {
                    return Err(Error::Code(if matches!(action, Action::Revert { .. }) {
                        "HistoryRevertMainlineRequired"
                    } else {
                        "HistoryMainlineRequired"
                    }));
                }
                let verb = if matches!(action, Action::Revert { .. }) {
                    "revert"
                } else {
                    "cherry-pick"
                };
                args.extend([verb.into(), "--no-edit".into()]);
                if *mainline != 0 {
                    args.extend(["--mainline".into(), mainline.to_string()]);
                }
                if let Action::CherryPick {
                    commit,
                    append_origin,
                    ..
                } = action
                {
                    if !commit {
                        args.push("--no-commit".into());
                    } else if *append_origin {
                        args.push("-x".into());
                    }
                }
                args.push(target.into());
            }
            Action::Merge { fast_forward, .. } => {
                if expected.branch.is_none() || expected.head.is_none() {
                    return Err(Error::Code("HistoryIntegrationNeedsBranch"));
                }
                args.extend(["merge", "--no-edit", "--no-autostash"].map(str::to_owned));
                if *fast_forward {
                    args.push("--ff-only".into());
                }
                args.extend(["--".into(), target.into()]);
            }
            Action::Rebase { .. } => {
                if expected.branch.is_none() || expected.head.is_none() {
                    return Err(Error::Code("HistoryIntegrationNeedsBranch"));
                }
                args.extend(
                    [
                        "rebase",
                        "--no-autostash",
                        "--no-update-refs",
                        "--no-rebase-merges",
                        "--",
                        target,
                    ]
                    .map(str::to_owned),
                );
            }
        }
        // Same HEAD and branch as `expected`, so the checks above hold for it too.
        let fresh = self.validate_local(context, true, &cancel)?;
        stage(match action {
            Action::Reset { .. } => Stage::Resetting,
            Action::Revert { .. } => Stage::Reverting,
            Action::CherryPick { .. } | Action::Merge { .. } | Action::Rebase { .. } => {
                Stage::RepositoryCommand
            }
        });
        let root = &fresh.worktree;
        let mut log = Transcript::default();
        let result = log.write(self, root, args).map(|_| None);
        stage(Stage::Reconciling);
        log.finish(self, root, Some(&fresh), result)
    }
}

#[cfg(test)]
mod start_tests {
    use super::*;
    use crate::process::started_on_this_thread;
    use std::{path::{Path, PathBuf}, sync::{Arc, Mutex}};

    fn run(git: &Git, directory: &Path, args: &[&str], input: &str) -> String {
        let mut request = git.request(directory, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
        request.input = input.as_bytes().to_vec();
        let result = process::run(&request, &Cancellation::default(), None).unwrap();
        assert!(result.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap().trim_end().to_owned()
    }

    /// `main` with two commits that each write `file`, and `side`, one commit on the first
    /// that adds `other`.
    fn repository() -> (tempfile::TempDir, PathBuf, Git) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        let config = temp.path().join("isolated.gitconfig");
        std::fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        run(&git, temp.path(), &["init", "--quiet", "--initial-branch=main", root.to_str().unwrap()], "");
        let commit = |branch: &str, mark: u32, parent: Option<u32>, path: &str| {
            let from = parent.map(|parent| format!("from :{parent}\n")).unwrap_or_default();
            format!("commit refs/heads/{branch}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata 1\n.\n{from}M 100644 inline {path}\ndata 2\n{mark}\n", 1_600_000_000 + mark)
        };
        let stream = commit("main", 1, None, "file") + &commit("main", 2, Some(1), "file") + &commit("side", 3, Some(1), "other") + "done\n";
        run(&git, &root, &["fast-import", "--quiet", "--done"], &stream);
        run(&git, &root, &["reset", "--hard", "--quiet"], "");
        (temp, root, git)
    }

    /// A reset starts eight Git processes before `git reset` (it took seventeen):
    /// preparation (`config`, `rev-parse`, then `config` beside `for-each-ref`), the
    /// target's parents, `worktree list`, and one validation under the gate (`config`
    /// beside `for-each-ref`).
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn reset_starts_eight_git_processes_before_resetting() {
        let (_temp, root, git) = repository();
        run(&git, &root, &["remote", "add", "origin", "https://example.invalid/repository.git"], "");
        let base = run(&git, &root, &["rev-parse", "HEAD~1"], "");
        let captured = git.inspect(&root, &Cancellation::default()).unwrap();

        let before = started_on_this_thread();
        let context = git.prepare_local(&captured, true, &Cancellation::default()).unwrap();
        let at_reset = Arc::new(Mutex::new(None));
        let seen = at_reset.clone();
        let progress: Progress = Arc::new(move |stage| {
            if stage == Stage::Resetting {
                *seen.lock().unwrap() = Some(started_on_this_thread());
            }
        });
        let action = Action::Reset { target: base.clone(), mode: Reset::Mixed };
        let reset = git.execute_history(&context, &action, Some(progress)).unwrap();
        assert!(reset.succeeded(), "{}", reset.output);
        assert_eq!(at_reset.lock().unwrap().map(|started| started - before), Some(8));
        assert_eq!(run(&git, &root, &["rev-parse", "HEAD"], ""), base);
        let updated = reset.updated.unwrap();
        assert_eq!((updated.head.as_deref(), updated.remotes), (Some(base.as_str()), vec!["origin".to_owned()]));
    }

    /// A cherry-pick preview reads the working copy once (it read it again at the end): four
    /// starts on this thread, two more on the read's helper thread, which are not counted
    /// here. Then the merge driver settings, the object directory, `merge-tree` and HEAD's tree.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn cherry_pick_preview_reads_the_working_copy_once() {
        let (_temp, root, git) = repository();
        let cancel = Cancellation::default();
        let captured = git.inspect(&root, &cancel).unwrap();
        let side = run(&git, &root, &["rev-parse", "side"], "");
        let source = git.history_commit(&captured, &side, &cancel).unwrap();
        let before = started_on_this_thread();
        assert_eq!(git.preview_cherry_pick(&captured, &source, 0, &cancel), CherryPickPreview::Clean);
        assert_eq!(started_on_this_thread() - before, 8);
    }
}
