//! Repository menu commands use the same captured worktree and mutation gate as branch actions.
use crate::{
    authentication,
    branches::Stage,
    git::{Git, Snapshot},
    identity,
    operation::{Completed, Error, Transcript},
    process::{Cancellation, Lifetime, OutputCallback},
    working::MutationGate,
};
use std::{ffi::OsString, path::PathBuf, sync::Arc};

#[derive(Debug)]
pub enum Action {
    HistoricalRestore(Box<crate::historical::Restore>),
    BranchAt {
        name: String,
        target: String,
    },
    Tag {
        name: String,
        target: String,
        message: String,
    },
    Worktree {
        path: PathBuf,
        branch: String,
        target: String,
    },
    /// Deletes `refs/tags/<name>` only while it still points at `target`, the commit
    /// the confirmation showed.
    DeleteTag {
        name: String,
        target: String,
    },
    /// Removes a linked worktree. Without `force` Git refuses one with changes.
    RemoveWorktree {
        path: PathBuf,
        force: bool,
    },
    /// Prunes stale worktree entries while Git would prune exactly `expected`.
    PruneWorktrees {
        expected: Vec<PathBuf>,
    },
    Patch(PathBuf),
    ExportPatch {
        commit: String,
        parent: Option<String>,
        destination: PathBuf,
    },
    BisectStart {
        good: String,
        bad: String,
    },
    Bisect(Bisect),
    FlowInit {
        production: String,
        development: String,
    },
    Feature {
        name: String,
        finish: bool,
    },
    LfsInstall,
    LfsFetch,
    LfsPull,
    /// `git lfs prune`: deletes local Git LFS objects that Git LFS considers safe to delete,
    /// under the user's own `lfs.prune*` settings.
    LfsPrune,
    LfsPattern {
        pattern: String,
        track: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum Bisect {
    Good,
    Bad,
    Skip,
    Reset,
}

impl Action {
    pub fn needs_authentication(&self) -> bool {
        // Prune asks the remote first when `lfs.pruneverifyremotealways` is set.
        matches!(self, Self::LfsFetch | Self::LfsPull | Self::LfsPrune)
    }
}

impl Git {
    pub fn execute_repository_action(
        &self,
        reviewed: &Snapshot,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Arc<dyn Fn(Stage) + Send + Sync>>,
        output: Option<OutputCallback>,
    ) -> Result<Completed, Error> {
        self.execute_repository_action_handed_off(reviewed, action, auth, progress, output)
            .map(|(completed, _)| completed)
    }

    /// [`Self::execute_repository_action`], with the repository as the action read it under the
    /// mutation gate before it ran (`None` for file actions that read none), for the scheduler's
    /// hand-off to queued requests.
    pub fn execute_repository_action_handed_off(
        &self,
        reviewed: &Snapshot,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Arc<dyn Fn(Stage) + Send + Sync>>,
        output: Option<OutputCallback>,
    ) -> Result<(Completed, Option<Snapshot>), Error> {
        let mut before = None;
        let completed = self.repository_action(reviewed, action, auth, progress, output, &mut before)?;
        Ok((completed, before))
    }

    fn repository_action(
        &self,
        reviewed: &Snapshot,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Arc<dyn Fn(Stage) + Send + Sync>>,
        output: Option<OutputCallback>,
        before: &mut Option<Snapshot>,
    ) -> Result<Completed, Error> {
        if let Action::HistoricalRestore(review) = action {
            self.restore_historical(review)?;
            return Ok(Completed {
                commands: vec![], output: review.destination.clone(), output_truncated: false,
                message: None, warning: None, has_conflicts: false, preserves_worktree: false,
                unchanged: false, updated: self.inspect(&review.source.repository.worktree, &Cancellation::default()).map_err(Error::from),
                related: vec![], authentication_failure: None, file_in_use: None,
            });
        }
        let _gate = MutationGate::acquire(&reviewed.common_directory, false)?;
        let cancel = Cancellation::default();
        let root = &reviewed.worktree;
        if let Action::ExportPatch {
            commit,
            parent,
            destination,
        } = action
        {
            let bytes =
                self.export_commit_patch(reviewed, commit, parent.as_deref(), destination)?;
            return Ok(Completed {
                commands: Vec::new(),
                output: format!("{} ({} B)", destination.display(), bytes),
                output_truncated: false,
                message: None,
                warning: None,
                has_conflicts: false,
                preserves_worktree: true,
                unchanged: true,
                updated: self.inspect(root, &cancel).map_err(Error::from),
                related: Vec::new(),
                authentication_failure: None,
                file_in_use: None,
            });
        }
        let verified = if matches!(action, Action::Bisect(_)) {
            let actual = self.inspect(root, &cancel)?;
            if actual.identity != reviewed.identity
                || actual.head != reviewed.head
                || actual.branch != reviewed.branch
                || actual.operations != ["bisect"]
            {
                return Err(Error::Code("BranchManageChanged"));
            }
            actual
        } else {
            self.prepare_local(reviewed, false, &cancel)?.repository
        };
        *before = Some(verified.clone());
        let revision = |value: &str| -> Result<String, Error> {
            let value = format!("{value}^{{commit}}");
            let hash = self
                .local_read(
                    root,
                    &["rev-parse", "--verify", "--end-of-options", &value],
                    &cancel,
                )
                .map_err(|_| Error::Code("RepositoryRevisionInvalid"))?;
            Ok(hash.trim().to_owned())
        };
        let name = |value: &str, prefix: &str| -> Result<(), Error> {
            if value.is_empty() || value.starts_with('-') || value.chars().any(char::is_control) {
                return Err(Error::Code("RepositoryRefInvalid"));
            }
            self.local_read(
                root,
                &["check-ref-format", &format!("refs/{prefix}/{value}")],
                &cancel,
            )
            .map_err(|_| Error::Code("RepositoryRefInvalid"))?;
            Ok(())
        };
        let mut transcript = Transcript::default();
        let mut steps: Vec<Vec<OsString>> = Vec::new();
        let args: Vec<OsString> = match action {
            Action::BranchAt {
                name: branch,
                target,
            } => {
                name(branch, "heads")?;
                ["branch", "--no-track", "--", branch, &revision(target)?]
                    .map(OsString::from)
                    .to_vec()
            }
            Action::Tag {
                name: tag,
                target,
                message,
            } => {
                name(tag, "tags")?;
                let mut args: Vec<OsString> = vec!["tag".into()];
                if !message.is_empty() {
                    args.extend(["-a", "-m", message].map(OsString::from));
                }
                args.extend(["--", tag, &revision(target)?].map(OsString::from));
                args
            }
            Action::Worktree {
                path,
                branch,
                target,
            } => {
                name(branch, "heads")?;
                if !path.is_absolute() {
                    return Err(Error::Code("RepositoryAbsolutePath"));
                }
                let commit = revision(target)?;
                // `refs/heads/<branch>` checks that existing branch out; a remote-tracking
                // branch by name becomes the new branch's upstream; anything else is a commit.
                if target.strip_prefix("refs/heads/") == Some(branch.as_str()) {
                    let mut args = ["worktree", "add", "--"].map(OsString::from).to_vec();
                    args.extend([path.as_os_str().to_owned(), branch.into()]);
                    args
                } else if target.starts_with("refs/remotes/") {
                    let mut args = ["worktree", "add", "--track", "-b", branch, "--"]
                        .map(OsString::from)
                        .to_vec();
                    args.extend([path.as_os_str().to_owned(), target.into()]);
                    args
                } else {
                    let mut args = ["worktree", "add", "-b", branch, "--"]
                        .map(OsString::from)
                        .to_vec();
                    args.extend([path.as_os_str().to_owned(), commit.into()]);
                    args
                }
            }
            Action::DeleteTag { name: tag, target } => {
                name(tag, "tags")?;
                let object = self.tag_object(root, tag, target, &cancel)?;
                ["update-ref", "-d", &format!("refs/tags/{tag}"), &object]
                    .map(OsString::from)
                    .to_vec()
            }
            Action::RemoveWorktree { path, force } => {
                if !path.is_absolute() {
                    return Err(Error::Code("RepositoryAbsolutePath"));
                }
                let listed = self.worktrees(root, &cancel)?;
                let entry = listed
                    .iter()
                    .find(|worktree| worktree.same_path(path))
                    .ok_or(Error::Code("WorktreeChanged"))?;
                if entry.main || entry.same_path(root) {
                    return Err(Error::Code("WorktreeRemoveCurrent"));
                }
                let mut args = vec![OsString::from("worktree"), "remove".into()];
                if *force {
                    // One --force discards changes; a locked worktree still needs its lock removed.
                    args.push("--force".into());
                }
                args.extend(["--".into(), path.as_os_str().to_owned()]);
                args
            }
            Action::PruneWorktrees { expected } => {
                let prunable: Vec<_> = self
                    .worktrees(root, &cancel)?
                    .into_iter()
                    .filter(|worktree| worktree.prunable.is_some())
                    .collect();
                if prunable.is_empty()
                    || prunable.len() != expected.len()
                    || !expected
                        .iter()
                        .all(|path| prunable.iter().any(|worktree| worktree.same_path(path)))
                {
                    return Err(Error::Code("WorktreePruneChanged"));
                }
                ["worktree", "prune", "--verbose"].map(OsString::from).to_vec()
            }
            Action::ExportPatch { .. } | Action::HistoricalRestore(_) => unreachable!("file actions handled before Git mutations"),
            Action::Patch(path) => {
                if !path.is_absolute() || !path.is_file() {
                    return Err(Error::Code("RepositoryPatchMissing"));
                }
                vec!["apply".into(), "--".into(), path.as_os_str().to_owned()]
            }
            Action::BisectStart { good, bad } => {
                let good = revision(good)?;
                let bad = revision(bad)?;
                if good == bad {
                    return Err(Error::Code("RepositoryBisectSameRevision"));
                }
                ["bisect", "start", &bad, &good]
                    .map(OsString::from)
                    .to_vec()
            }
            Action::Bisect(step) => [
                "bisect",
                match step {
                    Bisect::Good => "good",
                    Bisect::Bad => "bad",
                    Bisect::Skip => "skip",
                    Bisect::Reset => "reset",
                },
            ]
            .map(OsString::from)
            .to_vec(),
            Action::FlowInit {
                production,
                development,
            } => {
                name(production, "heads")?;
                name(development, "heads")?;
                if production == development {
                    return Err(Error::Code("RepositoryFlowBranches"));
                }
                let production_ref = format!("refs/heads/{production}");
                let development_ref = format!("refs/heads/{development}");
                let target = revision(&production_ref)?;
                if !reviewed
                    .references
                    .iter()
                    .any(|reference| reference.name == development_ref)
                {
                    steps.push(
                        ["branch", "--", development, &target]
                            .map(OsString::from)
                            .to_vec(),
                    );
                }
                for (key, value) in [
                    ("gitflow.branch.master", production.as_str()),
                    ("gitflow.branch.develop", development),
                ] {
                    steps.push(
                        ["config", "--local", key, value]
                            .map(OsString::from)
                            .to_vec(),
                    );
                }
                ["config", "--local", "gitflow.prefix.feature", "feature/"]
                    .map(OsString::from)
                    .to_vec()
            }
            Action::Feature {
                name: feature,
                finish,
            } => {
                name(feature, "heads")?;
                if self.has_local_changes(root, Some(&reviewed.identity.fingerprint), &cancel)? {
                    return Err(Error::Code("RepositoryFlowDirty"));
                }
                let config = |key: &str| {
                    self.local_read(root, &["config", "--local", "--get", key], &cancel)
                        .map(|value| value.trim_end_matches(['\r', '\n']).to_owned())
                        .map_err(|_| Error::Code("RepositoryFlowUnconfigured"))
                };
                let development = config("gitflow.branch.develop")?;
                let branch = format!("{}{feature}", config("gitflow.prefix.feature")?);
                name(&development, "heads")?;
                name(&branch, "heads")?;
                let develop = format!("refs/heads/{development}");
                if *finish {
                    let tip = revision(&format!("refs/heads/{branch}"))?;
                    revision(&develop)?;
                    steps.push(["switch", "--", &development].map(OsString::from).to_vec());
                    ["merge", "--no-ff", "--no-edit", "--", &tip]
                        .map(OsString::from)
                        .to_vec()
                } else {
                    ["switch", "-c", &branch, "--", &revision(&develop)?]
                        .map(OsString::from)
                        .to_vec()
                }
            }
            Action::LfsInstall => ["lfs", "install", "--local"].map(OsString::from).to_vec(),
            Action::LfsFetch => ["lfs", "fetch"].map(OsString::from).to_vec(),
            Action::LfsPull => ["lfs", "pull"].map(OsString::from).to_vec(),
            Action::LfsPrune => ["lfs", "prune"].map(OsString::from).to_vec(),
            Action::LfsPattern { pattern, track } => {
                if pattern.is_empty()
                    || pattern.starts_with('-')
                    || pattern.chars().any(char::is_control)
                {
                    return Err(Error::Code("RepositoryPatternInvalid"));
                }
                [
                    "lfs",
                    if *track { "track" } else { "untrack" },
                    "--",
                    pattern,
                ]
                .map(OsString::from)
                .to_vec()
            }
        };
        if identity::read(root)? != reviewed.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        if let Some(progress) = progress {
            progress(Stage::RepositoryCommand);
        }
        for step in steps {
            match transcript.write(self, root, step) {
                Ok(true) => {}
                result => return transcript.finish(self, root, Some(&verified), result.map(|_| None)),
            }
        }
        let result = if action.needs_authentication() {
            let mut request = self.request(root, args, Lifetime::AcceptedCommand, 1024 * 1024);
            request
                .environment
                .extend(self.network_environment(root, auth, &cancel)?);
            if output.is_some() {
                // Git LFS reports progress only to a terminal unless asked.
                request.environment.insert("GIT_LFS_FORCE_PROGRESS".into(), Some("1".into()));
            }
            transcript.run_observed(&request, output)
        } else {
            transcript.write(self, root, args)
        };
        let mut completed = transcript.finish(self, root, Some(&verified), result.map(|_| None))?;
        completed.authentication_failure = auth.and_then(authentication::Session::failure);
        if completed.succeeded()
            && let Action::Worktree { path, .. } = action
        {
            completed.related.push(path.clone());
        }
        Ok(completed)
    }

    /// The object `refs/tags/<tag>` names while it still peels to `commit`. Deleting
    /// with this as the old value keeps a tag moved since the review.
    pub(crate) fn tag_object(
        &self,
        root: &std::path::Path,
        tag: &str,
        commit: &str,
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        let reference = format!("refs/tags/{tag}");
        let read = |value: &str| {
            self.local_read(root, &["rev-parse", "--verify", "--end-of-options", value], cancel)
                .map(|hash| hash.trim().to_owned())
                .map_err(|_| Error::Code("TagChanged"))
        };
        let object = read(&reference)?;
        if read(&format!("{reference}^{{commit}}"))? != commit {
            return Err(Error::Code("TagChanged"));
        }
        Ok(object)
    }
}
