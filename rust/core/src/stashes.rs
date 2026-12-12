//! Saved stashes are selected by immutable hash and reviewed reflog position.
//! Pop applies once, then removes only the unchanged reviewed saved entry.
use crate::{
    branches::{Progress, Stage},
    git::{self, Commit, Git, Snapshot},
    identity,
    operation::{Completed, Error, Transcript},
    process::Cancellation,
    working::MutationGate,
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub hash: String,
    pub selector: String,
    pub message: String,
    pub date: DateTime<Utc>,
}
#[derive(Clone, Debug)]
pub struct List {
    pub entries: Vec<Entry>,
    pub stamp: String,
}
#[derive(Clone, Debug)]
pub struct Target {
    pub hash: String,
    pub selector: String,
    pub list_stamp: Option<String>,
}
impl Target {
    pub fn reviewed(list: &List, entry: &Entry) -> Self {
        Self {
            hash: entry.hash.clone(),
            selector: entry.selector.clone(),
            list_stamp: Some(list.stamp.clone()),
        }
    }
}

/// The exact unmerged entries created by an accepted stash Apply or Pop.
#[derive(Debug)]
pub struct ConflictOrigin {
    pub worktree: PathBuf,
    pub target: Target,
    identity: String,
    branch: Option<String>,
    head: Option<String>,
    unmerged: String,
}
impl ConflictOrigin {
    pub(crate) fn matches(&self, snapshot: &Snapshot, path: &str, stages: &[u8]) -> bool {
        if self.identity != snapshot.identity.fingerprint
            || self.branch != snapshot.branch
            || self.head != snapshot.head
            || !snapshot.operations.is_empty()
        {
            return false;
        }
        let expected = self
            .unmerged
            .split_terminator('\0')
            .filter(|line| line.split_once('\t').is_some_and(|(_, name)| name == path))
            .flat_map(|line| [line, "\0"])
            .collect::<String>();
        !expected.is_empty() && expected.as_bytes() == stages
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Create {
        message: String,
        include_untracked: bool,
    },
    Apply {
        target: Target,
        restore_index: bool,
        pop: bool,
    },
    Drop(Target),
    DropMany(Vec<Target>),
}
#[derive(Clone, Debug)]
pub struct Inspection {
    pub worktree: Commit,
    pub index: Commit,
    pub untracked: Option<Commit>,
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn matches(list: &List, target: &Target) -> bool {
    target
        .list_stamp
        .as_ref()
        .is_none_or(|stamp| *stamp == list.stamp)
        && list
            .entries
            .iter()
            .any(|e| e.hash == target.hash && e.selector == target.selector)
}
/// Where `target` is in `list`: where it was reviewed, or, while `refs_hold` (only Shovel's own
/// earlier jobs changed the stash list since the review), the one entry with its commit, whose
/// `stash@{n}` number may have moved.
fn locate(list: &List, target: &Target, refs_hold: bool) -> Option<usize> {
    if matches(list, target) {
        return list
            .entries
            .iter()
            .position(|e| e.hash == target.hash && e.selector == target.selector);
    }
    if !refs_hold {
        return None;
    }
    let mut found = list.entries.iter().enumerate().filter(|(_, e)| e.hash == target.hash);
    let (index, _) = found.next()?;
    found.next().is_none().then_some(index)
}
impl Git {
    pub fn stashes(&self, expected: &Snapshot, cancel: &Cancellation) -> Result<List, Error> {
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let result = self.read(
            &expected.worktree,
            [
                "stash",
                "list",
                "-z",
                "--no-show-signature",
                "--no-notes",
                "--max-count=1001",
                "--format=%H%x00%gd%x00%gs%x00%ct",
            ],
            cancel,
            1024 * 1024,
        )?;
        let text = std::str::from_utf8(&result.stdout)
            .map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
        let mut entries = vec![];
        if !text.is_empty() {
            if !text.ends_with('\0') {
                return Err(Error::Code("GitErrorInvalidOutput"));
            }
            let fields = text.split_terminator('\0').collect::<Vec<_>>();
            if fields.len() % 4 != 0 {
                return Err(Error::Code("GitErrorInvalidOutput"));
            }
            for fields in fields.as_chunks::<4>().0 {
                if entries.len() == 1000 {
                    return Err(Error::Code("StashListLimit"));
                }
                if !oid(fields[0]) || fields[1] != format!("stash@{{{}}}", entries.len()) {
                    return Err(Error::Code("GitErrorInvalidOutput"));
                }
                let date = fields[3]
                    .parse()
                    .ok()
                    .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
                    .ok_or(Error::Code("GitErrorInvalidOutput"))?;
                entries.push(Entry {
                    hash: fields[0].into(),
                    selector: fields[1].into(),
                    message: fields[2].into(),
                    date,
                });
            }
        }
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        Ok(List {
            entries,
            stamp: format!("{:X}", Sha256::digest(&result.stdout)),
        })
    }
    pub fn inspect_stash(
        &self,
        expected: &Snapshot,
        hash: &str,
        cancel: &Cancellation,
    ) -> Result<Inspection, Error> {
        if !oid(hash) {
            return Err(Error::Code("StashInvalid"));
        }
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let commit = |hash: &str| -> Result<Commit, Error> {
            let mut args = vec!["log".into(), "--no-walk=unsorted".into()];
            args.extend(git::log_options());
            args.extend([hash.into(), "--".into()]);
            let raw = self.read(&expected.worktree, args, cancel, 1024 * 1024)?;
            let mut rows = git::parse_commits(&raw.stdout, 1)?;
            if rows.len() != 1 || rows[0].hash != hash {
                return Err(Error::Code("StashInvalid"));
            }
            Ok(rows.remove(0))
        };
        let worktree = commit(hash)?;
        if !(2..=3).contains(&worktree.parents.len()) {
            return Err(Error::Code("StashInvalid"));
        }
        let index = commit(&worktree.parents[1])?;
        let untracked = worktree.parents.get(2).map(|id| commit(id)).transpose()?;
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        Ok(Inspection {
            worktree,
            index,
            untracked,
        })
    }
    pub fn execute_stash(
        &self,
        expected: &Snapshot,
        action: &Action,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        self.execute_stash_with_conflict(expected, action, progress)
            .map(|(completed, _)| completed)
    }

    pub fn execute_stash_with_conflict(
        &self,
        expected: &Snapshot,
        action: &Action,
        progress: Option<Progress>,
    ) -> Result<(Completed, Option<ConflictOrigin>), Error> {
        self.execute_stash_handed_off(expected, false, action, progress)
            .map(|(completed, conflict, _)| (completed, conflict))
    }

    /// [`Self::execute_stash_with_conflict`] for a queued request, returning the repository as
    /// the action read it under the mutation gate before it ran, for the scheduler's hand-off to
    /// the next one. `handed_off`: `expected` is the state Shovel's own earlier jobs left since
    /// the user reviewed the action ([`crate::scheduler::Handoffs::reviewed`]); a reviewed stash
    /// is then found by its commit while the refs are still exactly that state.
    pub fn execute_stash_handed_off(
        &self,
        expected: &Snapshot,
        handed_off: bool,
        action: &Action,
        progress: Option<Progress>,
    ) -> Result<(Completed, Option<ConflictOrigin>, Snapshot), Error> {
        let cancel = Cancellation::default();
        let stage = |s| {
            if let Some(callback) = &progress {
                callback(s);
            }
        };
        let _gate = MutationGate::acquire(&expected.common_directory, false)?;
        stage(Stage::Validating);
        let current = self.stashes(expected, &cancel)?;
        let fresh = self.inspect(&expected.worktree, &cancel)?;
        if fresh.identity != expected.identity
            || fresh.head != expected.head
            || fresh.branch != expected.branch
        {
            return Err(Error::Code("ActionChanged"));
        }
        let root = &fresh.worktree;
        let refs_hold = handed_off && fresh.fingerprint == expected.fingerprint;
        if let Action::DropMany(targets) = action {
            return self
                .drop_reviewed_stashes((expected, &fresh), current, (targets, refs_hold), &cancel, stage)
                .map(|completed| (completed, None, fresh.clone()));
        }
        let selector = match action {
            Action::Apply { target, .. } | Action::Drop(target) => Some(
                locate(&current, target, refs_hold)
                    .map(|index| current.entries[index].selector.clone())
                    .ok_or(Error::Code("StashChanged"))?,
            ),
            Action::Create { .. } | Action::DropMany(_) => None,
        };
        if !matches!(action, Action::Drop(_)) {
            if !fresh.operations.is_empty() {
                return Err(Error::Code("ActionSequence"));
            }
            if matches!(action, Action::Create { .. }) && fresh.head.is_none() {
                return Err(Error::Code("StashNeedsCommit"));
            }
            let index = self.semantic_index(&fresh, &cancel)?;
            if !self
                .local_read(root, &["ls-files", "--unmerged", "-z"], &cancel)?
                .is_empty()
            {
                return Err(Error::Code("CommitUnresolved"));
            }
            if index != self.semantic_index(&fresh, &cancel)? {
                return Err(Error::Code("CommitStale"));
            }
        }
        let mut args = vec![
            "-c".to_owned(),
            "submodule.recurse=false".into(),
            "stash".into(),
        ];
        match action {
            Action::Create {
                message,
                include_untracked,
            } => {
                if message.contains('\0') || message.len() > 4096 {
                    return Err(Error::Code("StashMessageLimit"));
                }
                args.extend(["push".into(), "--no-keep-index".into()]);
                if *include_untracked {
                    args.push("--include-untracked".into());
                }
                args.push(format!("--message={message}"));
            }
            Action::Apply {
                target,
                restore_index,
                ..
            } => {
                args.extend([
                    "apply".into(),
                    if *restore_index {
                        "--index"
                    } else {
                        "--no-index"
                    }
                    .into(),
                    target.hash.clone(),
                ]);
            }
            Action::Drop(_) => {
                args.extend(["drop".into(), selector.clone().unwrap_or_default()]);
            }
            Action::DropMany(_) => unreachable!(),
        }
        stage(match action {
            Action::Create { .. } => Stage::Stashing,
            Action::Apply { .. } => Stage::Reapplying,
            Action::Drop(_) | Action::DropMany(_) => Stage::DroppingStash,
        });
        // The list is checked once more right before the drop.
        if matches!(action, Action::Drop(_))
            && self.stashes(expected, &cancel)?.stamp != current.stamp
        {
            return Err(Error::Code("StashChanged"));
        }
        let mut log = Transcript::default();
        let mut conflict = None;
        let result = (|| -> Result<Option<&'static str>, Error> {
            let succeeded = log.write(self, root, args)?;
            if let (Action::Apply { target, pop, .. }, Some(selector)) = (action, &selector) {
                let unmerged =
                    match self.local_read(root, &["ls-files", "--unmerged", "-z"], &cancel) {
                        Ok(unmerged) => unmerged,
                        Err(_) => return Err(Error::Code("StashInspectFailed")),
                    };
                if !succeeded || !unmerged.is_empty() {
                    if !unmerged.is_empty() && unmerged.ends_with('\0') {
                        conflict = Some(ConflictOrigin {
                            worktree: root.clone(),
                            target: target.clone(),
                            identity: fresh.identity.fingerprint.clone(),
                            branch: fresh.branch.clone(),
                            head: fresh.head.clone(),
                            unmerged,
                        });
                    }
                    return Ok(Some("StashApplyFailed"));
                }
                if *pop {
                    // Once applied, never retry. Any list drift retains all saved data.
                    stage(Stage::DroppingStash);
                    if !self
                        .stashes(expected, &cancel)
                        .is_ok_and(|after| after.stamp == current.stamp)
                    {
                        return Ok(Some("StashAppliedRetained"));
                    }
                    match log.write(
                        self,
                        root,
                        [
                            "-c",
                            "submodule.recurse=false",
                            "stash",
                            "drop",
                            selector,
                        ],
                    ) {
                        Ok(true) => {}
                        Ok(false) | Err(_) => return Ok(Some("StashAppliedRetained")),
                    }
                }
            }
            Ok(None)
        })();
        stage(Stage::Reconciling);
        let mut completed = log.finish(self, root, Some(&fresh), result)?;
        completed.preserves_worktree = matches!(action, Action::Drop(_));
        Ok((completed, conflict, fresh))
    }

    /// `expected` is the reviewed snapshot; `fresh`, this action's read of it, verifies the finish.
    fn drop_reviewed_stashes(
        &self,
        (expected, fresh): (&Snapshot, &Snapshot),
        current: List,
        (targets, refs_hold): (&[Target], bool),
        cancel: &Cancellation,
        stage: impl Fn(Stage),
    ) -> Result<Completed, Error> {
        let reviewed = expected
            .references
            .iter()
            .filter(|reference| reference.name.starts_with("stash@{"))
            .map(|reference| (&reference.name, &reference.hash))
            .collect::<Vec<_>>();
        // A snapshot shows only the newest stashes; the list must start with them.
        let shown = if reviewed.len() == git::STASHES_SHOWN {
            current.entries.len().min(reviewed.len())
        } else {
            current.entries.len()
        };
        if !reviewed.into_iter().eq(current
            .entries[..shown]
            .iter()
            .map(|entry| (&entry.selector, &entry.hash)))
        {
            return Err(Error::Code("StashChanged"));
        }
        let indices: std::collections::BTreeSet<_> = targets
            .iter()
            .filter_map(|target| locate(&current, target, refs_hold))
            .collect();
        if indices.is_empty() || indices.len() != targets.len() {
            return Err(Error::Code("StashChanged"));
        }
        let root = &expected.worktree;
        let mut remaining = current.entries;
        let mut log = Transcript::default();
        stage(Stage::DroppingStash);
        let result = (|| {
            // Older entries come first so removing one never shifts a pending selector.
            for index in indices.into_iter().rev() {
                if self.stashes(expected, cancel)?.entries != remaining {
                    return Err(Error::Code("StashChanged"));
                }
                let entry = &remaining[index];
                if !log.write(self, root, ["stash", "drop", &entry.selector])? {
                    return Ok(None);
                }
                remaining.remove(index);
                for (position, entry) in remaining.iter_mut().enumerate().skip(index) {
                    entry.selector = format!("stash@{{{position}}}");
                }
            }
            if self.stashes(expected, cancel)?.entries != remaining {
                return Err(Error::Code("StashChanged"));
            }
            Ok(None)
        })();
        stage(Stage::Reconciling);
        let mut completed = log.finish(self, root, Some(fresh), result)?;
        completed.preserves_worktree = true;
        Ok(completed)
    }
}

#[cfg(test)]
mod start_tests {
    use super::*;
    use crate::process::{self, Lifetime, started_on_this_thread};
    use std::sync::{Arc, Mutex};

    /// Git starts before reconciling. Both list the stashes when they start and once more
    /// right before `stash drop` (they listed them twice there); in between, Drop reads the
    /// repository (four starts), and Pop also checks the index (three) and applies, then
    /// looks for conflicts.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn drop_and_pop_list_the_stashes_once_before_dropping() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        let config = temp.path().join("isolated.gitconfig");
        std::fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |directory: &std::path::Path, args: &[&str]| {
            let request = git.request(directory, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            let result = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(result.success(), "{result:?}");
        };
        run(temp.path(), &["init", "--quiet", "--initial-branch=main", root.to_str().unwrap()]);
        std::fs::write(root.join("file"), "base\n").unwrap();
        run(&root, &["add", "file"]);
        run(&root, &["commit", "--quiet", "-m", "base"]);
        for text in ["one\n", "two\n"] {
            std::fs::write(root.join("file"), text).unwrap();
            run(&root, &["stash", "push", "--quiet"]);
        }
        // Starts from validation until reconciling, which reads the result, for the newest stash.
        let starts = |action: &dyn Fn(Target) -> Action| {
            let snapshot = git.inspect(&root, &Cancellation::default()).unwrap();
            let list = git.stashes(&snapshot, &Cancellation::default()).unwrap();
            let action = action(Target::reviewed(&list, &list.entries[0]));
            let marks = Arc::new(Mutex::new(Vec::new()));
            let seen = marks.clone();
            let progress: Progress = Arc::new(move |stage| {
                if matches!(stage, Stage::Validating | Stage::Reconciling) {
                    seen.lock().unwrap().push(started_on_this_thread());
                }
            });
            let completed = git.execute_stash(&snapshot, &action, Some(progress)).unwrap();
            assert!(completed.succeeded(), "{}", completed.output);
            let marks = marks.lock().unwrap();
            marks[1] - marks[0]
        };
        let pop = starts(&|target| Action::Apply { target, restore_index: false, pop: true });
        let drop = starts(&Action::Drop);
        assert_eq!((pop, drop), (12, 7));
    }
}
