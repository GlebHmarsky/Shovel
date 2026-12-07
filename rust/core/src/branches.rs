//! Local branch and reviewed checkout actions. Native Git owns worktree,
//! merged-branch, hook and filter behavior; no force or recovery rollback.
use crate::{
    authentication,
    git::{Git, Reference, Snapshot},
    identity,
    operation::{Completed, Error, Transcript},
    process::{self, Cancellation, Lifetime},
    working::{self, MutationGate},
};
use std::{path::Path, sync::Arc};

const LIMIT: usize = 1024 * 1024;
#[derive(Clone, Debug)]
pub struct Context {
    pub repository: Snapshot,
    pub config_stamp: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changes {
    Keep,
    StashAndReapply,
    DiscardTracked,
}
#[derive(Clone, Debug)]
pub enum Checkout {
    Branch(Reference),
    /// A new branch at `start`. With `track`, `start` is a remote-tracking branch and
    /// becomes its upstream; without, the branch has none, whatever `branch.autoSetupMerge` says.
    New { name: String, start: Reference, track: bool },
    Detached(String),
}
#[derive(Clone, Debug)]
pub enum Manage {
    Delete,
    Rename(String),
    SetUpstream(Reference),
    UnsetUpstream,
}
#[derive(Clone, Debug)]
pub enum Action {
    Create {
        name: String,
        start: Reference,
    },
    Checkout {
        target: Checkout,
        review: Arc<working::Context>,
        changes: Changes,
        stash_message: String,
    },
    Manage {
        branch: Reference,
        action: Manage,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Validating,
    Stashing,
    Discarding,
    Switching,
    Reapplying,
    DroppingStash,
    UpdatingBranch,
    UpdatingRemote,
    UpdatingSubmodule,
    RepositoryCommand,
    Resetting,
    Reverting,
    Recovering,
    Reconciling,
}
pub type Progress = Arc<dyn Fn(Stage) + Send + Sync>;
impl Action {
    /// A checkout through a configured Git LFS filter may download the target's LFS
    /// objects, and the LFS server may ask for credentials: it signs in as network
    /// actions do ([`Git::execute_branch_authenticated`]).
    pub fn needs_authentication(&self) -> bool {
        matches!(self, Self::Checkout { review, .. } if review.lfs_filter())
    }
}
fn text(bytes: &[u8]) -> Result<String, Error> {
    String::from_utf8(bytes.to_vec()).map_err(|_| Error::Code("GitErrorInvalidOutput"))
}
fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn same_ref(a: &Reference, b: &Reference) -> bool {
    a.name == b.name && a.hash == b.hash
}
fn has_ref(snapshot: &Snapshot, target: &Reference) -> bool {
    snapshot.references.iter().any(|r| same_ref(r, target))
}
/// The reviewed branch or start point is still in `snapshot` at the reviewed commit.
fn checkout_target(snapshot: &Snapshot, target: &Checkout) -> Result<(), Error> {
    match target {
        Checkout::Branch(reference) if !has_ref(snapshot, reference) => {
            Err(Error::Code("CheckoutChanged"))
        }
        Checkout::New { start, .. } if !has_ref(snapshot, start) => {
            Err(Error::Code("ActionNoStart"))
        }
        _ => Ok(()),
    }
}
impl Git {
    pub(crate) fn local_read(
        &self,
        root: &Path,
        args: &[&str],
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        text(&self.read(root, args.iter().copied(), cancel, LIMIT)?.stdout)
    }
    pub fn prepare_local(
        &self,
        expected: &Snapshot,
        unchanged_references: bool,
        cancel: &Cancellation,
    ) -> Result<Context, Error> {
        let root = &expected.worktree;
        if identity::read(root)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        // Four Git starts. The configuration is read before `rev-parse` and again after
        // it, so the stamp vouches for the directories it confirmed: validations under the
        // mutation gate reuse them ([`Self::validate_local`]).
        let stamp = self.config_stamp(root, cancel)?;
        let directories = self.inspect_directories(root, cancel)?;
        let (fresh, after, _) = self.refs_and_config(directories, cancel)?;
        if !fresh.operations.is_empty() {
            return Err(Error::Code("ActionSequence"));
        }
        if fresh.identity != expected.identity
            || fresh.branch != expected.branch
            || fresh.head != expected.head
            || unchanged_references && fresh.fingerprint != expected.fingerprint
            || after != stamp
        {
            return Err(Error::Code("BranchManageChanged"));
        }
        Ok(Context {
            repository: fresh,
            config_stamp: stamp,
        })
    }
    /// The refs and the configuration listing of `directories`, read side by side: two
    /// Git starts. The directories stand in for `rev-parse` while the on-disk identity
    /// holds (its fingerprint covers the `.git` pointer and directory IDs); callers
    /// compare the stamp with one taken around a `rev-parse`, so a `core.worktree`
    /// change is refused. Remote names come from the listing, as `git remote` lists them.
    pub(crate) fn refs_and_config(
        &self,
        directories: Snapshot,
        cancel: &Cancellation,
    ) -> Result<(Snapshot, String, Vec<u8>), Error> {
        let root = directories.worktree.clone();
        let identity = directories.identity.clone();
        if identity::read(&root)? != identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let (config, refs) = process::side_by_side(
            || self.stamped_config(&root, cancel),
            || self.inspect_refs(directories, cancel),
        );
        let (stamp, listing) =
            config.map_err(|_| std::io::Error::other("configuration read stopped"))??;
        let mut fresh = refs?;
        fresh.remotes = crate::remotes::names(&listing);
        if identity::read(&root)? != identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        Ok((fresh, stamp, listing))
    }
    /// The context for a reviewed checkout, with no Git start: the checkout reads the
    /// working copy again under the mutation gate and checks it against `review` there.
    pub fn prepare_checkout(
        &self,
        expected: &Snapshot,
        review: &working::Context,
    ) -> Result<Context, Error> {
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        if !review.repository.operations.is_empty() {
            return Err(Error::Code("ActionSequence"));
        }
        if review.repository.identity != expected.identity
            || review.repository.branch != expected.branch
            || review.repository.head != expected.head
        {
            return Err(Error::Code("CheckoutChanged"));
        }
        Ok(Context {
            repository: review.repository.clone(),
            config_stamp: review.config_stamp.clone(),
        })
    }
    /// The checks of [`Self::validate_local`] that need no Git start: the on-disk identity
    /// and no operation in progress. Actions run them before their own reads.
    pub(crate) fn validate_on_disk(&self, context: &Context) -> Result<(), Error> {
        let expected = &context.repository;
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        if !crate::git::operation_markers(&expected.git_directory).is_empty() {
            return Err(Error::Code("ActionSequence"));
        }
        Ok(())
    }
    /// HEAD and the configuration read once more for `context`, whatever other refs did.
    fn recheck_local(&self, context: &Context, cancel: &Cancellation) -> Result<Snapshot, Error> {
        self.validate_local(context, false, cancel)
    }
    /// `context` still holds: identity, HEAD, branch, configuration stamp, no operation in
    /// progress and, with `refs`, every ref. Two Git starts side by side
    /// ([`Self::refs_and_config`]); the context's directories stand in for `rev-parse`.
    pub(crate) fn validate_local(
        &self,
        context: &Context,
        refs: bool,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        let expected = &context.repository;
        let (fresh, stamp, _) = self.refs_and_config(expected.directories(), cancel)?;
        if !fresh.operations.is_empty() {
            return Err(Error::Code("ActionSequence"));
        }
        if fresh.branch != expected.branch
            || fresh.head != expected.head
            || refs && fresh.fingerprint != expected.fingerprint
            || stamp != context.config_stamp
        {
            return Err(Error::Code("BranchManageChanged"));
        }
        Ok(fresh)
    }
    fn branch_name(&self, root: &Path, name: &str, cancel: &Cancellation) -> Result<(), Error> {
        if name.trim().is_empty()
            || name.starts_with('-')
            || name == "HEAD"
            || name.contains('@')
            || name.chars().any(char::is_control)
        {
            return Err(Error::Code("ActionBranchName"));
        }
        self.local_read(
            root,
            &["check-ref-format", &format!("refs/heads/{name}")],
            cancel,
        )
        .map_err(|_| Error::Code("ActionBranchName"))?;
        Ok(())
    }
    fn direct_ref(
        &self,
        root: &Path,
        target: &Reference,
        cancel: &Cancellation,
    ) -> Result<(), Error> {
        let data = self.local_read(
            root,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(symref)%00",
                "--",
                &target.name,
            ],
            cancel,
        )?;
        let mut matching = data
            .lines()
            .map(|line| line.split('\0').collect::<Vec<_>>())
            .filter(|fields| fields.first().copied() == Some(target.name.as_str()));
        let fields = matching.next().ok_or(Error::Code("BranchManageChanged"))?;
        if matching.next().is_some()
            || fields.len() != 4
            || fields[1] != target.hash
            || !fields[3].is_empty()
        {
            return Err(Error::Code("BranchManageChanged"));
        }
        if !fields[2].is_empty() {
            return Err(Error::Code("BranchManageSymbolicRef"));
        }
        Ok(())
    }
    fn branch_occupied(
        &self,
        root: &Path,
        target: &Reference,
        cancel: &Cancellation,
    ) -> Result<(), Error> {
        let data = self.local_read(root, &["worktree", "list", "--porcelain", "-z"], cancel)?;
        if !data.ends_with('\0') {
            return Err(Error::Code("GitErrorInvalidOutput"));
        }
        if data
            .split('\0')
            .any(|line| line == format!("branch {}", target.name))
        {
            return Err(Error::Code("BranchManageOccupied"));
        }
        Ok(())
    }
    fn checkout_command(
        &self,
        fresh: &Snapshot,
        target: &Checkout,
        cancel: &Cancellation,
    ) -> Result<Vec<String>, Error> {
        let root = &fresh.worktree;
        if fresh.git_directory.join("info/sparse-checkout").is_file() {
            return Err(Error::Code("ActionWorktreeUnsupported"));
        }
        // `--progress` reports to a pipe too: while Git LFS downloads the target's files,
        // "Filtering content: 45% (90/200), 400.00 MiB | 50.00 MiB/s" is the only progress.
        let mut args = [
            "-c",
            "submodule.recurse=false",
            "switch",
            "--progress",
            "--no-guess",
            "--no-overwrite-ignore",
            "--no-recurse-submodules",
        ]
        .map(str::to_owned)
        .to_vec();
        match target {
            Checkout::Branch(reference) => {
                let branch = reference
                    .name
                    .strip_prefix("refs/heads/")
                    .ok_or(Error::Code("ActionBranchName"))?;
                self.branch_name(root, branch, cancel)?;
                checkout_target(fresh, target)?;
                args.extend(["--".into(), branch.into()]);
            }
            Checkout::New { name, start, track } => {
                self.branch_name(root, name, cancel)?;
                checkout_target(fresh, target)?;
                if *track {
                    // The reviewed ref by name, so Git records it as the upstream; the check
                    // above confirmed it still points at the reviewed commit.
                    if !start.name.starts_with("refs/remotes/") {
                        return Err(Error::Code("BranchManageNoRemoteRef"));
                    }
                    args.extend(["--track".into(), "--create".into(), name.clone(), start.name.clone()]);
                } else {
                    args.extend([
                        "--no-track".into(),
                        "--create".into(),
                        name.clone(),
                        start.hash.clone(),
                    ]);
                }
            }
            Checkout::Detached(commit) => {
                if !oid(commit) {
                    return Err(Error::Code("HistoryTargetUnavailable"));
                }
                self.local_read(root, &["cat-file", "commit", commit], cancel)?;
                args.extend(["--detach".into(), commit.clone()]);
            }
        }
        Ok(args)
    }
    fn stash_tip(&self, root: &Path, cancel: &Cancellation) -> Result<Option<String>, Error> {
        let result = process::run(
            &self.request(
                root,
                ["rev-parse", "--verify", "--quiet", "refs/stash"],
                Lifetime::Read,
                4096,
            ),
            cancel,
            None,
        )?;
        if result.outcome != process::Outcome::Exited || result.exit_code > 1 {
            return Err(Error::Code("CheckoutStashUnavailable"));
        }
        if result.exit_code == 1 {
            return Ok(None);
        }
        let value = text(&result.stdout)?.trim().to_owned();
        if !oid(&value) {
            return Err(Error::Code("CheckoutStashUnavailable"));
        }
        Ok(Some(value))
    }
    pub fn execute_branch(
        &self,
        context: &Context,
        action: &Action,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        self.execute_branch_observed(context, action, progress, None)
    }
    /// [`Self::execute_branch`], handing the switch's output to `output` as it arrives, so the
    /// header and Activity show a checkout's progress, such as Git LFS downloading its files.
    pub fn execute_branch_observed(
        &self,
        context: &Context,
        action: &Action,
        progress: Option<Progress>,
        output: Option<process::OutputCallback>,
    ) -> Result<Completed, Error> {
        self.execute_branch_authenticated(context, action, None, progress, output)
    }
    /// [`Self::execute_branch_observed`] whose commands sign in through `auth`, as network
    /// actions do, for an action that [`Action::needs_authentication`].
    pub fn execute_branch_authenticated(
        &self,
        context: &Context,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Progress>,
        output: Option<process::OutputCallback>,
    ) -> Result<Completed, Error> {
        let Some(auth) = auth else {
            return self.execute_branch_inner(context, action, progress, output);
        };
        let git = self.authenticated_commands(
            &context.repository.worktree,
            auth,
            &Cancellation::default(),
        )?;
        let mut completed = git.execute_branch_inner(context, action, progress, output)?;
        completed.authentication_failure = auth.failure();
        Ok(completed)
    }
    fn execute_branch_inner(
        &self,
        context: &Context,
        action: &Action,
        progress: Option<Progress>,
        output: Option<process::OutputCallback>,
    ) -> Result<Completed, Error> {
        let cancel = Cancellation::default();
        let stage = |s| {
            if let Some(callback) = &progress {
                callback(s);
            }
        };
        let _gate = MutationGate::acquire(&context.repository.common_directory, false)?;
        stage(Stage::Validating);
        let fresh = if matches!(action, Action::Checkout { .. }) {
            // A checkout's one working-copy read below covers these checks.
            if identity::read(&context.repository.worktree)? != context.repository.identity {
                return Err(Error::Code("ActionIdentityChanged"));
            }
            context.repository.clone()
        } else {
            self.validate_local(context, true, &cancel)?
        };
        let root = &fresh.worktree;
        let mut log = Transcript::default();
        let result = (|| -> Result<Option<&'static str>, Error> {
            match action {
                Action::Create { name, start } => {
                    self.branch_name(root, name, &cancel)?;
                    if !has_ref(&fresh, start) {
                        return Err(Error::Code("ActionNoStart"));
                    }
                    stage(Stage::UpdatingBranch);
                    log.write(
                        self,
                        root,
                        ["branch", "--no-track", "--", name, &start.hash],
                    )?;
                }
                Action::Manage { branch, action } => {
                    let name = branch
                        .name
                        .strip_prefix("refs/heads/")
                        .ok_or(Error::Code("BranchManageChanged"))?;
                    self.branch_name(root, name, &cancel)?;
                    if !has_ref(&context.repository, branch) {
                        return Err(Error::Code("BranchManageChanged"));
                    }
                    self.direct_ref(root, branch, &cancel)?;
                    let args = match action {
                        Manage::Delete => {
                            if fresh.branch.as_deref() == Some(name) {
                                return Err(Error::Code("BranchManageCurrent"));
                            }
                            self.branch_occupied(root, branch, &cancel)?;
                            vec!["branch".into(), "--delete".into(), "--".into(), name.into()]
                        }
                        Manage::Rename(new_name) => {
                            self.branch_name(root, new_name, &cancel)?;
                            ["branch", "--move", "--", name, new_name]
                                .map(str::to_owned)
                                .to_vec()
                        }
                        Manage::SetUpstream(upstream) => {
                            if !upstream.name.starts_with("refs/remotes/")
                                || !has_ref(&context.repository, upstream)
                            {
                                return Err(Error::Code("BranchManageNoRemoteRef"));
                            }
                            self.direct_ref(root, upstream, &cancel)?;
                            vec![
                                "branch".into(),
                                format!("--set-upstream-to={}", upstream.name),
                                "--".into(),
                                name.into(),
                            ]
                        }
                        Manage::UnsetUpstream => vec![
                            "branch".into(),
                            "--unset-upstream".into(),
                            "--".into(),
                            name.into(),
                        ],
                    };
                    self.validate_local(context, true, &cancel)?;
                    self.direct_ref(root, branch, &cancel)?;
                    if let Manage::SetUpstream(upstream) = action {
                        self.direct_ref(root, upstream, &cancel)?;
                    }
                    if matches!(action, Manage::Delete | Manage::Rename(_))
                        && fresh.branch.as_deref() != Some(name)
                    {
                        self.branch_occupied(root, branch, &cancel)?;
                    }
                    stage(Stage::UpdatingBranch);
                    log.write(self, root, args)?;
                }
                Action::Checkout {
                    target,
                    review,
                    changes,
                    stash_message,
                } => {
                    // One working-copy read under the gate confirms what the dialog
                    // reviewed: repository, HEAD, configuration, index and changed files,
                    // with no operation in progress. The review's directories stand in for
                    // `rev-parse` while the on-disk identity holds (a `core.worktree` change
                    // alters the configuration stamp), and its index listing and HEAD
                    // message while those provably did not change.
                    let current = self.working_copy_verified(
                        root,
                        Some(&review.repository),
                        Some(review),
                        &cancel,
                    )?;
                    let fresh = &current.repository;
                    if !fresh.operations.is_empty() {
                        return Err(Error::Code("ActionSequence"));
                    }
                    if fresh.identity != context.repository.identity
                        || fresh.branch != context.repository.branch
                        || fresh.head != context.repository.head
                        || current.config_stamp != context.config_stamp
                    {
                        return Err(Error::Code("BranchManageChanged"));
                    }
                    let command = self.checkout_command(fresh, target, &cancel)?;
                    if current.repository.identity != review.repository.identity
                        || current.repository.head != review.repository.head
                        || current.repository.branch != review.repository.branch
                        || current.index_stamp != review.index_stamp
                        || current.config_stamp != review.config_stamp
                        || current.entries != review.entries
                    {
                        return Err(Error::Code("CheckoutChanged"));
                    }
                    // Unrelated fetched refs do not invalidate this review, but the
                    // exact named target, HEAD and configuration are checked again.
                    checkout_target(&self.recheck_local(context, &cancel)?, target)?;
                    let mut stash = None;
                    if *changes == Changes::StashAndReapply && !review.entries.is_empty() {
                        let prior = self.stash_tip(root, &cancel)?;
                        stage(Stage::Stashing);
                        let mut args = vec!["stash", "push", "--include-untracked"];
                        if !stash_message.is_empty() {
                            args.extend(["--message", stash_message]);
                        }
                        if !log.write(self, root, args)? {
                            return Ok(None);
                        }
                        stash = self.stash_tip(root, &cancel)?;
                        if stash.is_none() || stash == prior {
                            return Err(Error::Code("CheckoutStashUnavailable"));
                        }
                    } else if *changes == Changes::DiscardTracked {
                        stage(Stage::Discarding);
                        if !log.write(
                            self,
                            root,
                            // `reset` runs no hook; `restore` would run `post-checkout`
                            // once more before the switch runs it.
                            [
                                "-c",
                                "submodule.recurse=false",
                                "reset",
                                "--hard",
                                "--quiet",
                                "--no-recurse-submodules",
                                "HEAD",
                            ],
                        )? {
                            return Ok(None);
                        }
                    }
                    stage(Stage::Switching);
                    let request = Transcript::editor_request(self, root, command, "false");
                    if !log.run_observed(&request, output.clone())? {
                        return Ok(stash.as_ref().map(|_| "CheckoutStashRetained"));
                    }
                    if let Some(stash) = stash {
                        stage(Stage::Reapplying);
                        let applied =
                            log.write(self, root, ["stash", "apply", "--index", &stash])?;
                        let unmerged =
                            self.local_read(root, &["ls-files", "--unmerged", "-z"], &cancel)?;
                        if !applied
                            || !unmerged.is_empty()
                            || self.stash_tip(root, &cancel)?.as_deref() != Some(&stash)
                        {
                            return Ok(Some("CheckoutStashRetained"));
                        }
                        stage(Stage::DroppingStash);
                        if !log.write(self, root, ["stash", "drop", "stash@{0}"])? {
                            return Ok(Some("CheckoutStashRetained"));
                        }
                    }
                }
            }
            Ok(None)
        })();
        stage(Stage::Reconciling);
        log.finish(self, root, Some(&fresh), result)
    }
}
