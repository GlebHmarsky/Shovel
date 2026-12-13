//! Submission: starting accepted network and local actions on the scheduler and
//! reporting their progress, prompts and results back to the Activity queue.
use super::*;

enum LocalAction {
    Branch(shovel_core::branches::Action),
    History(shovel_core::history_actions::Action),
    Recovery(shovel_core::recovery::Action),
    Stash(shovel_core::stashes::Action),
    Remote(shovel_core::remotes::Action),
    Submodule(shovel_core::submodules::Action),
    SubmoduleChange(shovel_core::submodules::Change),
    Repository(shovel_core::repository_actions::Action),
    RebasePlan(Box<shovel_core::rebase_plan::Plan>),
}
impl LocalAction {
    /// The branch or commit a branch action names in the header; other local actions name none.
    fn target(&self) -> Option<String> {
        use shovel_core::branches::{Action, Checkout};
        let branch = |name: &str| {
            let name = name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/remotes/")).unwrap_or(name);
            name.to_owned()
        };
        match self {
            Self::Branch(Action::Create { name, .. })
            | Self::Branch(Action::Checkout { target: Checkout::New { name, .. }, .. }) => Some(name.clone()),
            Self::Branch(Action::Checkout { target: Checkout::Branch(reference), .. })
            | Self::Branch(Action::Manage { branch: reference, .. }) => Some(branch(&reference.name)),
            Self::Branch(Action::Checkout { target: Checkout::Detached(commit), .. }) => {
                Some(commit.chars().take(8).collect())
            }
            Self::Repository(shovel_core::repository_actions::Action::DeleteTag { name, .. })
            | Self::Repository(shovel_core::repository_actions::Action::BranchAt { name, .. }) => {
                Some(name.clone())
            }
            Self::Repository(shovel_core::repository_actions::Action::RemoveWorktree { path, .. }) => {
                Some(path.to_string_lossy().into_owned())
            }
            Self::RebasePlan(plan) => Some(plan.branch.clone()),
            Self::Submodule(action) => Some(action.target.path.clone()),
            Self::SubmoduleChange(shovel_core::submodules::Change::Add { path, .. }) => Some(path.clone()),
            _ => None,
        }
    }
    /// Whether the request depends on HEAD and the current branch as reviewed (a reset, a
    /// checkout): it accepts refs Shovel's own earlier jobs moved only while those two stay.
    /// Creating, renaming or deleting a branch or tag, and stashing, name their own targets.
    fn keeps_head(&self) -> bool {
        use shovel_core::{branches::Action as Branch, repository_actions::Action as Repository, stashes::Action as Stash};
        !matches!(
            self,
            Self::Branch(Branch::Create { .. } | Branch::Manage { .. })
                | Self::Stash(Stash::Create { .. } | Stash::Drop(_) | Stash::DropMany(_))
                | Self::Repository(Repository::Tag { .. } | Repository::DeleteTag { .. } | Repository::BranchAt { .. })
        )
    }
    fn key(&self) -> String {
        use shovel_core::branches::Action;
        match self {
            Self::Branch(Action::Create { name, start }) => format!("create:{name}:{}", start.hash),
            Self::Branch(Action::Checkout {
                target, changes, ..
            }) => format!("checkout:{target:?}:{changes:?}"),
            Self::Branch(Action::Manage { branch, action }) => {
                format!("manage:{}:{action:?}", branch.name)
            }
            Self::History(action) => format!("history:{action:?}"),
            Self::Recovery(action) => format!("recovery:{action:?}"),
            Self::Stash(action) => format!("stash:{action:?}"),
            Self::Submodule(action) => format!("submodule:{action:?}"),
            Self::SubmoduleChange(change) => format!("submodule-change:{:x}", Sha256::digest(format!("{change:?}"))),
            Self::Repository(action) => format!("repository:{:x}", Sha256::digest(format!("{action:?}"))),
            Self::RebasePlan(plan) => format!("rebase-plan:{:x}", Sha256::digest(format!("{plan:?}"))),
            Self::Remote(action) => format!(
                "remote:{:x}",
                Sha256::digest(format!("{action:?}").as_bytes())
            ),
        }
    }
}

/// What an accepted network job runs once its repository is validated.
pub(super) enum Work {
    Network { action: Action, resolve_push: bool },
    Sync(Box<shovel_core::sync::Plan>),
    /// Fetch the push target's remote, then read the force push review.
    ForcePreview(PushTarget),
}

impl Controller {
    pub(super) fn submit(
        &mut self,
        options: Options,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        let common = shovel_core::case::path_key(&snapshot.common_directory);
        if let Some(ticket) = self.reserve_run(
            RequestKind::Network(options.kind),
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            options.queue_key(snapshot),
            scheduler,
            ctx,
        ) {
            self.activate_network(ticket, options, snapshot, git, scheduler, ctx);
            Some(ticket.0)
        } else {
            None
        }
    }

    /// Pushes or deletes one tag on a remote through the Push pipeline: an accepted
    /// Activity entry naming the tag and remote, sign-in prompts, and exit rules.
    #[allow(clippy::too_many_arguments)]
    pub fn submit_tag(
        &mut self,
        label: &'static str,
        action: Action,
        target: String,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        let common = shovel_core::case::path_key(&snapshot.common_directory);
        let key = format!("tag:{:x}", Sha256::digest(format!("{action:?}")));
        let drawn = super::ref_optimistic::Change::network(&action);
        let ticket = self.reserve_run(
            RequestKind::Tag(label),
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            key,
            scheduler,
            ctx,
        )?;
        if let Some(change) = drawn {
            self.refs.begin(ticket.1, &snapshot.worktree, change);
        }
        let work = Work::Network { action, resolve_push: false };
        self.activate_work(ticket, Some(target), work, snapshot, git, scheduler, ctx);
        Some(ticket.0)
    }

    pub(super) fn activate_network(
        &mut self,
        (request, sequence): (u64, u64),
        options: Options,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let target = options.header_target(snapshot);
        // A default Push resolves its remote and branch from configuration the snapshot does not
        // cache; the worker names them once Git has read it.
        let resolve_push = options.kind == Kind::Push && !options.explicit;
        let work = Work::Network { action: options.action(), resolve_push };
        self.activate_work((request, sequence), target, work, snapshot, git, scheduler, ctx);
    }

    pub(super) fn submit_sync(
        &mut self,
        forms: SyncForms,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        let common = shovel_core::case::path_key(&snapshot.common_directory);
        let ticket = self.reserve_run(
            RequestKind::Sync,
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            forms.queue_key(snapshot),
            scheduler,
            ctx,
        )?;
        self.activate_sync(ticket, forms, snapshot, git, scheduler, ctx);
        Some(ticket.0)
    }

    pub(super) fn activate_sync(
        &mut self,
        ticket: (u64, u64),
        forms: SyncForms,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let target = forms.pull.header_target(snapshot);
        self.activate_work(ticket, target, Work::Sync(Box::new(forms.plan())), snapshot, git, scheduler, ctx);
    }

    /// One accepted network job: Fetch, Pull or Push, a whole Sync, or a force push review.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn activate_work(
        &mut self,
        (request, sequence): (u64, u64),
        target: Option<String>,
        work: Work,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        if let Some(run) = self.runs.iter_mut().find(|run| run.sequence == sequence) {
            run.target = target;
        }
        let captured = snapshot.clone();
        let helper = self.helper.clone();
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        let board = self.progress.clone();
        let handoffs = scheduler.handoffs();
        scheduler.activate(request, move || {
            let key = crate::header_status::Key::Run(sequence);
            let output = board.observe(key.clone(), &ctx, None);
            let progress_sender = sender.clone();
            let progress_ctx = ctx.clone();
            let progress_board = board.clone();
            let progress_key = key.clone();
            let progress = Arc::new(move |stage| {
                progress_board.stage(&progress_key, stage);
                let _ = progress_sender.send(Event::Stage(sequence, stage));
                progress_ctx.request_repaint();
            });
            let prompt_sender = sender.clone();
            let prompt_ctx = ctx.clone();
            let handler = Arc::new(move |prompt| {
                let _ = prompt_sender.send(Event::Prompt(sequence, prompt));
                prompt_ctx.request_repaint();
            });
            // The repository as this job read it before it ran, for the next queued request.
            let mut before = None;
            let result = (|| {
                progress(network::Stage::Validating);
                let helper = match helper {
                    Some(path) => path,
                    None => std::env::current_exe()
                        .map_err(|_| text("ActionAskPassMissing"))?
                        .with_file_name("ShovelAskPass.exe"),
                };
                let auth = authentication::Session::start(&helper, handler)
                    .map_err(|_| text("ActionAskPassMissing"))?;
                let review = git
                    .prepare_network(&captured.worktree, &Cancellation::default())
                    .map_err(|e| error_log(&e))?;
                if review.repository.identity != captured.identity
                    || review.repository.branch != captured.branch
                {
                    return Err(text("ActionChanged"));
                }
                before = Some(review.repository.clone());
                match &work {
                    Work::Network { action, resolve_push } => {
                        if *resolve_push
                            && let Ok(target) = git.default_push(&review, &Cancellation::default())
                        {
                            let destination = target.destination;
                            let _ = sender.send(Event::Target(
                                sequence,
                                format!("{}/{}", destination.remote, destination.branch),
                            ));
                            ctx.request_repaint();
                        }
                        let completed = git
                            .execute_network_observed(&review, action, Some(&auth), Some(progress), Some(output))
                            .map_err(|e| error_log(&e))?;
                        force_push::after_push(&git, &review, action, &completed, sequence, &sender);
                        let news = crate::activity_record::news(&git, &review.repository, action, &completed);
                        Ok((completed, news))
                    }
                    Work::ForcePreview(target) => {
                        force_push::preview(&git, &review, target, &auth, progress, &sender).map(|completed| (completed, None))
                    }
                    Work::Sync(plan) => {
                        let synced = git
                            .execute_sync(&review, plan, Some(&auth), Some(progress), Some(output))
                            .map_err(|e| error_log(&e))?;
                        let _ = sender.send(Event::SyncRejected(
                            captured.worktree.clone(),
                            synced.push_rejected,
                        ));
                        if synced.push_rejected {
                            force_push::after_push(&git, &review, &plan.push, &synced.completed, sequence, &sender);
                        }
                        let completed = synced.completed;
                        let news = synced
                            .counted
                            .then(|| crate::activity_record::synced(synced.incoming, synced.outgoing));
                        Ok((completed, news))
                    }
                }
            })();
            board.forget(&key);
            hand_off(&handoffs, &captured, before.as_ref(), result.as_ref().map(|(completed, _)| completed));
            let (result, news) = match result {
                Ok((completed, news)) => (Ok(completed), news),
                Err(error) => (Err(error), None),
            };
            let outcome = match &result {
                Ok(result) if result.succeeded() => Outcome::Succeeded,
                Ok(result)
                    if result.has_conflicts
                        || result
                            .updated
                            .as_ref()
                            .is_ok_and(|r| !r.operations.is_empty()) =>
                {
                    Outcome::Conflict
                }
                _ => Outcome::Failed,
            };
            let _ = sender.send(Event::completed(sequence, result, news));
            ctx.request_repaint();
            outcome
        });
    }
    pub fn submit_branch(
        &mut self,
        label: &'static str,
        action: shovel_core::branches::Action,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        self.submit_local(
            label,
            LocalAction::Branch(action),
            snapshot,
            git,
            scheduler,
            ctx,
        )
    }
    pub fn submit_history(
        &mut self,
        label: &'static str,
        action: shovel_core::history_actions::Action,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        self.submit_local(
            label,
            LocalAction::History(action),
            snapshot,
            git,
            scheduler,
            ctx,
        );
    }
    pub fn submit_recovery(
        &mut self,
        label: &'static str,
        action: shovel_core::recovery::Action,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        self.submit_local(
            label,
            LocalAction::Recovery(action),
            snapshot,
            git,
            scheduler,
            ctx,
        );
    }
    pub fn submit_stash(
        &mut self,
        label: &'static str,
        action: shovel_core::stashes::Action,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        self.submit_local(
            label,
            LocalAction::Stash(action),
            snapshot,
            git,
            scheduler,
            ctx,
        )
    }
    pub fn submit_remote(
        &mut self,
        label: &'static str,
        action: shovel_core::remotes::Action,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        self.submit_local(
            label,
            LocalAction::Remote(action),
            snapshot,
            git,
            scheduler,
            ctx,
        );
    }
    pub fn submit_submodule(
        &mut self,
        action: shovel_core::submodules::Action,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        use shovel_core::submodules::Operation;
        let label = match action.operation {
            Operation::Update => "ActionTitleSubmoduleUpdate",
            Operation::UpdateRecursive => "ActionTitleSubmoduleUpdateRecursive",
            Operation::Sync => "ActionTitleSubmoduleSync",
            Operation::Deinit => "ActionTitleSubmoduleDeinit",
            Operation::Remove => "ActionTitleSubmoduleRemove",
        };
        self.submit_local(
            label,
            LocalAction::Submodule(action),
            snapshot,
            git,
            scheduler,
            ctx,
        );
    }
    /// The scheduler request when accepted; [`Self::take_rebase_outcomes`] reports how it ended.
    pub(crate) fn submit_rebase_plan(
        &mut self, plan: shovel_core::rebase_plan::Plan, snapshot: &Snapshot, git: Arc<Git>,
        scheduler: &Scheduler, ctx: &egui::Context,
    ) -> Option<u64> {
        let action = LocalAction::RebasePlan(Box::new(plan));
        self.submit_local(super::REBASE_PLAN, action, snapshot, git, scheduler, ctx)
    }
    /// Adds a submodule or updates all of them recursively, as an accepted command.
    pub fn submit_submodule_change(
        &mut self,
        change: shovel_core::submodules::Change,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let label = match change {
            shovel_core::submodules::Change::Add { .. } => "ActionTitleSubmoduleAdd",
            shovel_core::submodules::Change::UpdateAll => "ActionTitleSubmoduleUpdateAll",
        };
        self.submit_local(label, LocalAction::SubmoduleChange(change), snapshot, git, scheduler, ctx);
    }
    /// Whether accepted or waiting Activity work runs in this repository.
    pub(crate) fn running_in(&self, path: &std::path::Path) -> bool {
        self.runs.iter().any(|run| !run.done && !run.background && crate::Workspace::same_path(&run.path, path))
    }
    pub(crate) fn submit_repository_action(
        &mut self, label: &'static str, action: shovel_core::repository_actions::Action,
        snapshot: &Snapshot, git: Arc<Git>, scheduler: &Scheduler, ctx: &egui::Context,
    ) {
        self.submit_local(label, LocalAction::Repository(action), snapshot, git, scheduler, ctx);
    }
    fn submit_local(
        &mut self,
        label: &'static str,
        action: LocalAction,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        let sequence = self.next;
        self.next += 1;
        let target = action.target();
        // Branches, tags and stashes this request adds or removes show at once.
        let drawn = match &action {
            LocalAction::Branch(action) => super::ref_optimistic::Change::branch(action),
            LocalAction::Stash(action) => super::ref_optimistic::Change::stash(action),
            LocalAction::Repository(action) => super::ref_optimistic::Change::repository(action, snapshot),
            _ => None,
        };
        let captured = snapshot.clone();
        let helper = self.helper.clone();
        let sender = self.sender.clone();
        let discarded = sender.clone();
        let ctx = ctx.clone();
        let discarded_ctx = ctx.clone();
        let board = self.progress.clone();
        let handoffs = scheduler.handoffs();
        // Keys remain in memory and omit working-copy review content.
        let key = if matches!(action, LocalAction::Recovery(_)) {
            format!(
                "{}:{}",
                action.key(),
                captured
                    .recovery
                    .as_ref()
                    .map(|r| r.stamp.as_str())
                    .unwrap_or_default()
            )
        } else {
            action.key()
        };
        let (request, accepted) = scheduler.submit(
            captured.identity.fingerprint.clone(),
            shovel_core::case::path_key(&captured.common_directory),
            key,
            Lane::Exclusive,
            move || {
                let key = crate::header_status::Key::Run(sequence);
                let progress_sender = sender.clone();
                let progress_ctx = ctx.clone();
                let progress = Arc::new(move |stage| {
                    let _ = progress_sender.send(Event::BranchStage(sequence, stage));
                    progress_ctx.request_repaint();
                });
                let start_authentication = || {
                    let helper = match &helper {
                        Some(path) => path.clone(),
                        None => std::env::current_exe()
                            .map_err(|_| text("ActionAskPassMissing"))?
                            .with_file_name("ShovelAskPass.exe"),
                    };
                    let prompt_sender = sender.clone();
                    let prompt_ctx = ctx.clone();
                    authentication::Session::start(
                        &helper,
                        Arc::new(move |prompt| {
                            let _ = prompt_sender.send(Event::Prompt(sequence, prompt));
                            prompt_ctx.request_repaint();
                        }),
                    ).map_err(|_| text("ActionAskPassMissing"))
                };
                // What this request is checked against: the repository as the user saw it, or as
                // Shovel's own earlier jobs left it when only they changed it since the click.
                let handed = match &action {
                    LocalAction::Recovery(_) | LocalAction::Remote(_) => None,
                    _ => handoffs.reviewed(&captured.identity.fingerprint, &captured, action.keeps_head()),
                };
                let handed_off = handed.is_some();
                let reviewed = handed.unwrap_or_else(|| captured.clone());
                // The repository as this job read it before it ran, for the next queued request.
                let mut before = None;
                // Activity's result line, when the action reports more than Git's output.
                let mut news = None;
                let result = (|| {
                    progress(shovel_core::branches::Stage::Validating);
                    let result = if let LocalAction::Recovery(action) = &action {
                        git.execute_recovery(&captured, *action, Some(progress))
                    } else if let LocalAction::Stash(action) = &action {
                        git.execute_stash_handed_off(&reviewed, handed_off, action, Some(progress))
                            .map(|(completed, origin, read)| {
                                before = Some(read);
                                if matches!(action, shovel_core::stashes::Action::Apply { .. }) {
                                    let _ = sender.send(Event::StashConflict(
                                        captured.worktree.clone(),
                                        origin.map(Arc::new),
                                    ));
                                }
                                completed
                            })
                    } else if let LocalAction::Remote(action) = &action {
                        git.execute_remote(&captured, action, Some(progress))
                    } else if let LocalAction::Submodule(action) = &action {
                        let prepared = git
                            .prepare_local(&reviewed, true, &Cancellation::default())
                            .map_err(|e| error_log(&e))?;
                        before = Some(prepared.repository.clone());
                        let auth = action.operation.needs_authentication()
                            .then(start_authentication).transpose()?;
                        git.execute_submodule(&prepared, action, auth.as_ref(), Some(progress))
                    } else if let LocalAction::SubmoduleChange(change) = &action {
                        let prepared = git
                            .prepare_local(&reviewed, true, &Cancellation::default())
                            .map_err(|e| error_log(&e))?;
                        before = Some(prepared.repository.clone());
                        let auth = start_authentication()?;
                        git.execute_submodule_change(&prepared, change, Some(&auth), Some(progress))
                    } else if let LocalAction::Repository(action) = &action {
                        use shovel_core::{lfs_prune, repository_actions::Action};
                        let auth = action.needs_authentication().then(start_authentication).transpose()?;
                        let prune = matches!(action, Action::LfsPrune);
                        // LFS transfers report counts and bytes for the header's bar. Prune writes
                        // its progress to standard output, read the same way.
                        let output = action.needs_authentication().then(|| {
                            let observed = board.observe(key.clone(), &ctx, None);
                            if prune {
                                Arc::new(move |_, bytes: &[u8]| observed(true, bytes)) as shovel_core::process::OutputCallback
                            } else {
                                observed
                            }
                        });
                        // Space freed: the store's size before and after, from its listing alone.
                        let store = lfs_prune::store(&captured.common_directory);
                        let size = || lfs_prune::store_size(&store, &Cancellation::default());
                        let stored = prune.then(size);
                        git.execute_repository_action_handed_off(&reviewed, action, auth.as_ref(), Some(progress), output)
                            .map(|(completed, read)| {
                                before = read;
                                if let Some(stored) = stored.filter(|_| completed.succeeded()) {
                                    news = Some(crate::activity_record::lfs_pruned(stored, size()));
                                }
                                completed
                            })
                    } else {
                        // A checkout checks its review under the mutation gate; nothing to read first.
                        let checkout = match &action {
                            LocalAction::Branch(shovel_core::branches::Action::Checkout { review, .. }) => Some(review),
                            _ => None,
                        };
                        let prepared = match checkout {
                            Some(review) => git.prepare_checkout(&reviewed, review),
                            None => git.prepare_local(&reviewed, true, &Cancellation::default()),
                        }
                        .map_err(|e| error_log(&e))?;
                        // A checkout's context is its review, not a fresh read: no hand-off.
                        if checkout.is_none() {
                            before = Some(prepared.repository.clone());
                        }
                        match &action {
                            LocalAction::Branch(action) => {
                                // A checkout's Git LFS downloads report files and bytes for the header,
                                // and an LFS server's sign-in reaches the same prompt as network actions.
                                let output = matches!(action, shovel_core::branches::Action::Checkout { .. })
                                    .then(|| board.observe(key.clone(), &ctx, None));
                                let auth = action.needs_authentication().then(start_authentication).transpose()?;
                                git.execute_branch_authenticated(&prepared, action, auth.as_ref(), Some(progress), output)
                            }
                            LocalAction::History(action) => {
                                git.execute_history(&prepared, action, Some(progress))
                            }
                            LocalAction::RebasePlan(plan) => {
                                git.execute_rebase_plan(&prepared, plan, Some(progress))
                            }
                            LocalAction::Recovery(_)
                            | LocalAction::Stash(_)
                            | LocalAction::Remote(_)
                            | LocalAction::Submodule(_)
                            | LocalAction::SubmoduleChange(_)
                            | LocalAction::Repository(_) => unreachable!(),
                        }
                    };
                    result
                        .map(|mut result| {
                            if let LocalAction::Repository(
                                shovel_core::repository_actions::Action::RemoveWorktree { path, .. },
                            ) = &action
                                && result.succeeded()
                            {
                                let _ = sender.send(Event::WorktreeRemoved(path.clone()));
                            }
                            if let LocalAction::History(action) = &action {
                                let target = strings::format(
                                    "HistoryActionTarget",
                                    &[action.target(), captured.head.as_deref().unwrap_or_default()],
                                );
                                crate::activity_record::prepend(&mut result, &target);
                            }
                            result
                        })
                        .map_err(|e| error_log(&e))
                })();
                board.forget(&key);
                hand_off(&handoffs, &captured, before.as_ref(), result.as_ref());
                let outcome = match &result {
                    Ok(result) if result.succeeded() => Outcome::Succeeded,
                    Ok(result)
                        if result.has_conflicts
                            || result
                                .updated
                                .as_ref()
                                .is_ok_and(|s| !s.operations.is_empty()) =>
                    {
                        Outcome::Conflict
                    }
                    _ => Outcome::Failed,
                };
                let _ = sender.send(Event::completed(sequence, result, news));
                ctx.request_repaint();
                outcome
            },
            move |outcome| {
                let _ = discarded.send(Event::Removed(sequence, outcome, None));
                discarded_ctx.request_repaint();
            },
        );
        if accepted {
            if let Some(change) = drawn {
                self.refs.begin(sequence, &snapshot.worktree, change);
            }
            self.runs.push(Run {
                target,
                status: text("OperationWaiting"),
                ..Run::new(sequence, request, snapshot.worktree.clone(), label, false)
            });
        }
        self.trim_finished();
        accepted.then_some(request)
    }
}

/// A job of Shovel's ended: when it succeeded from a state it read itself, the next queued
/// request in its repository may be checked against the state it left
/// ([`shovel_core::scheduler::Handoffs`]); otherwise that repository's hand-off ends. A failure
/// also stops the requests queued behind it, so it hands nothing on.
fn hand_off(
    handoffs: &shovel_core::scheduler::Handoffs,
    captured: &Snapshot,
    before: Option<&Snapshot>,
    result: Result<&network::Completed, &String>,
) {
    let repository = &captured.identity.fingerprint;
    match (before, result) {
        (Some(before), Ok(completed)) if completed.succeeded() => match &completed.updated {
            Ok(after) => handoffs.record(repository, before, after),
            Err(_) => handoffs.forget(repository),
        },
        _ => handoffs.forget(repository),
    }
}
