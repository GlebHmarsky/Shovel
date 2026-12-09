//! Captured working-copy requests remain owned by the editor after its view closes.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

pub(super) struct WorkingResult {
    command: Result<working::Completed, working::Error>,
    output: String,
    submitted: Option<(String, drafts::Text)>,
    push: Option<PushReport>,
}
/// What a Commit does once the commit is made: nothing, push it to the branch's upstream
/// (`target`), or hand the repository to the toolbar's Sync ([`Editor::take_sync_request`]).
#[derive(Clone)]
pub(super) enum After {
    Nothing,
    Push(Target),
    Sync,
}
struct PushReport {
    status: String,
    output: String,
    failed: bool,
    /// The remote refused the push for having commits the branch lacks.
    rejected: bool,
}
impl PushReport {
    fn after_commit(
        git: &Git,
        context: &Context,
        completed: &mut working::Completed,
        target: &Target,
        authenticate: impl FnOnce() -> Result<
            shovel_core::authentication::Session,
            shovel_core::operation::Error,
        >,
    ) -> Self {
        let Some(commit) = &completed.commit else {
            return Self {
                status: text("CommitSucceededUnknownTip"),
                output: String::new(),
                failed: true,
                rejected: false,
            };
        };
        if completed.updated.is_err() {
            return Self::failed(commit, &text("ActionRefreshFailedShort"));
        }
        let pushed = authenticate()
            .and_then(|auth| git.push_created_commit(context, commit, target, Some(&auth)));
        // A native pre-push hook can change the index or worktree.
        completed.updated = git.refresh_working_copy(&context.repository, &Cancellation::default());
        Self::from_result(commit, pushed, &target.branch)
    }
    fn failed(commit: &str, reason: &str) -> Self {
        Self {
            status: strings::format("CommitCreatedPushFailed", &[commit, reason]),
            output: String::new(),
            failed: true,
            rejected: false,
        }
    }
    fn from_result(
        commit: &str,
        result: Result<shovel_core::network::Completed, shovel_core::operation::Error>,
        branch: &str,
    ) -> Self {
        // Refused for new remote commits: the failure window explains it, as for Push.
        if let Ok(pushed) = &result
            && shovel_core::force_push::rejected_for_new_commits(&pushed.output, branch)
        {
            return Self {
                status: strings::format("CommitCreatedPushRejected", &[commit]),
                output: pushed.output.clone(),
                failed: true,
                rejected: true,
            };
        }
        let pushed = match result {
            Ok(result) => result,
            Err(error) => {
                let mut report = Self::failed(commit, &text(&error.code()));
                report.output = crate::operations::error_log(&error);
                return report;
            }
        };
        let sent = !pushed.commands.is_empty()
            && pushed
                .commands
                .iter()
                .all(shovel_core::network::Command::succeeded);
        let reason = pushed
            .authentication_failure
            .map(crate::operations::authentication_error)
            .or(pushed.message.as_deref())
            .map(text);
        let mut report = if sent {
            Self {
                status: strings::format("CommitCreatedPushed", &[commit]),
                output: String::new(),
                failed: !pushed.succeeded() || reason.is_some(),
                rejected: false,
            }
        } else {
            Self::failed(
                commit,
                &reason.clone().unwrap_or_else(|| text("ActionFailedShort")),
            )
        };
        if sent && report.failed {
            let detail = reason.unwrap_or_else(|| text("ActionRefreshFailedShort"));
            report.status.push('\n');
            report.status.push_str(&detail);
        }
        report.output = pushed.output;
        if let Err(error) = pushed.updated {
            report.output.push('\n');
            report
                .output
                .push_str(&crate::operations::error_log(&error));
        }
        if pushed.output_truncated {
            report.output.push('\n');
            report.output.push_str(&text("ActivityOutputLimit"));
        }
        report
    }
}
pub(crate) struct FailedCommit {
    pub owner: String,
    pub message: String,
}
#[derive(Clone)]
pub(crate) struct OwnedActivity {
    pub request: u64,
    pub label: &'static str,
    pub status: String,
    pub output: String,
    pub done: bool,
    pub failed: bool,
    pub reopen_commit: Option<Arc<FailedCommit>>,
    /// The failure is explained where the action was taken (another program's index lock):
    /// Activity records it without opening the failure window.
    pub inline: bool,
}
struct Entry {
    activity: OwnedActivity,
    stage: bool,
    dirty: bool,
    /// A Commit drawn at once (not Amend): its message, which comes back if it never runs.
    instant: Option<drafts::Text>,
    /// Commit and Sync: once the commit is made, the repository goes to Sync.
    sync: bool,
}
#[derive(Default)]
pub(super) struct Queue {
    next: u64,
    entries: BTreeMap<u64, Entry>,
    // Published by the worker before the scheduler admits its successor, not
    // by a view poll which may be delayed while every tab/window is closed.
    owned: Arc<Mutex<Option<Arc<Context>>>>,
}
impl Queue {
    fn pending(&self) -> bool {
        self.entries.values().any(|e| !e.activity.done)
    }
    pub(super) fn has_stage(&self) -> bool {
        self.entries.values().any(|e| !e.activity.done && e.stage)
    }
    /// A Commit (or Commit and Push) waits or runs; staging does not count.
    fn has_commit(&self) -> bool {
        self.entries
            .values()
            .any(|e| !e.activity.done && matches!(e.activity.label, "Commit" | "CommitAndPush" | "CommitAndSync"))
    }
}

/// The context a request runs against: the newer result of this editor's previous request
/// when it still holds every reviewed row, else the captured one. A `provisional` row (one the
/// optimistic display drew, see `commit_optimistic`) is taken by group and path from the
/// context chosen, so a click on a row that a pending request just moved acts on the row Git
/// produced; a row neither context has stays as drawn and the request is refused as stale.
fn adopt_owned(
    captured: &Arc<Context>,
    owned: Option<&Arc<Context>>,
    action: Action,
    provisional: &BTreeSet<(Group, String)>,
) -> (Arc<Context>, Action) {
    let entries = match &action {
        Action::Stage(entries) | Action::Unstage(entries) => entries.as_slice(),
        // Amend's rows are not status rows; Git checks HEAD and the index for them.
        Action::Commit { .. } | Action::AmendUnstage { .. } => &[],
        Action::Hunks { .. } | Action::Lines { .. } => return (captured.clone(), action),
    };
    let held = |context: &Context, entry: &Change| {
        if provisional.contains(&(entry.group, entry.path.clone())) {
            context.change(entry.group, &entry.path).is_some()
        } else {
            context.change(entry.group, &entry.path) == Some(entry)
        }
    };
    let context = match owned {
        Some(owned)
            if owned.index_stamp != captured.index_stamp
                && owned.repository.identity == captured.repository.identity
                && owned.repository.branch == captured.repository.branch
                && owned.repository.head == captured.repository.head
                && owned.config_stamp == captured.config_stamp
                && entries.iter().all(|entry| held(owned, entry)) =>
        {
            owned.clone()
        }
        _ => captured.clone(),
    };
    if provisional.is_empty() {
        return (context, action);
    }
    let resolve = |entries: Vec<Change>| {
        entries
            .into_iter()
            .map(|entry| match context.change(entry.group, &entry.path) {
                Some(real) if provisional.contains(&(entry.group, entry.path.clone())) => real.clone(),
                _ => entry,
            })
            .collect()
    };
    let action = match action {
        Action::Stage(entries) => Action::Stage(resolve(entries)),
        Action::Unstage(entries) => Action::Unstage(resolve(entries)),
        action => action,
    };
    (context, action)
}

fn action_key(action: &Action, id: u64) -> String {
    let mut digest = Sha256::new();
    match action {
        Action::Stage(entries) | Action::Unstage(entries) => {
            digest.update(if matches!(action, Action::Stage(_)) {
                b"stage".as_slice()
            } else {
                b"unstage".as_slice()
            });
            // The display moves a row once it is accepted, so a repeat is a new request: stage,
            // unstage and stage again must all run, not fold into the first waiting one.
            digest.update(id.to_le_bytes());
            for entry in entries {
                digest.update(entry.path.len().to_le_bytes());
                digest.update(entry.path.as_bytes());
            }
        }
        Action::AmendUnstage { entries, .. } => {
            digest.update(b"amend-unstage");
            digest.update(id.to_le_bytes());
            for entry in entries {
                digest.update(entry.path.len().to_le_bytes());
                digest.update(entry.path.as_bytes());
            }
        }
        Action::Commit { message, amend } => {
            digest.update(b"commit");
            digest.update([u8::from(*amend)]);
            digest.update(message.as_bytes());
        }
        Action::Hunks { preview, ids } => {
            digest.update(b"hunks");
            // A retained immutable preview is the hunk action identity.
            digest.update((Arc::as_ptr(preview) as usize).to_le_bytes());
            for id in ids {
                digest.update(id.to_le_bytes());
            }
        }
        Action::Lines { diff, lines, target, .. } => {
            digest.update(b"lines");
            digest.update(format!("{target:?}").as_bytes());
            // The retained displayed diff identifies the file and its reviewed patch.
            digest.update((Arc::as_ptr(diff) as usize).to_le_bytes());
            for line in lines {
                digest.update(line.to_le_bytes());
            }
        }
    }
    format!("working:{:x}", digest.finalize())
}

impl Editor {
    pub fn has_working_queue(&self) -> bool {
        self.queue.pending()
    }
    /// Commit greys out while a commit it started waits or runs, so it cannot run twice; it
    /// stays available while files stage, so Commit can follow Stage at once.
    pub(super) fn committing(&self) -> bool {
        self.queue.has_commit()
    }
    /// Nothing can be staged, discarded, edited or committed now; while Shovel's own stash
    /// push runs here too (see `stash_hold`), though only the rows it takes are drawn dimmed.
    pub(super) fn working_blocked(&self) -> bool {
        self.rows_blocked() || self.stash_holding()
    }
    /// [`Self::working_blocked`] for every row alike.
    pub(super) fn rows_blocked(&self) -> bool {
        (self.busy && !self.has_working_queue())
            || self.patch_picking
            || self.conflict.as_ref().is_some_and(|pane| pane.mutating)
    }
    /// What the pending Commit waits for while another request in this repository runs, as
    /// its button's tooltip names it.
    pub(super) fn commit_waiting_for(&self) -> Option<String> {
        let request = self
            .queue
            .entries
            .values()
            .find(|e| !e.activity.done && matches!(e.activity.label, "Commit" | "CommitAndPush" | "CommitAndSync"))?
            .activity
            .request;
        let records = self.scheduler.active_records();
        let own = records.iter().find(|record| record.id == request && !record.running)?;
        let holding = records
            .iter()
            .find(|record| record.running && record.common == own.common && record.lane.conflicts(own.lane))?;
        let label = self
            .queue
            .entries
            .values()
            .map(|entry| &entry.activity)
            .chain(self.file_activity.as_ref().map(|(activity, _)| activity))
            .find(|activity| activity.request == holding.id)
            .map(|activity| activity.label);
        Some(waiting::holder_name(holding, label))
    }
    pub(super) fn working_ready(&self) -> bool {
        self.current_context().is_some() && !self.working_blocked()
    }
    pub fn take_activity(&mut self) -> Vec<OwnedActivity> {
        let mut result: Vec<_> = self
            .queue
            .entries
            .values_mut()
            .filter_map(|e| std::mem::take(&mut e.dirty).then(|| e.activity.clone()))
            .collect();
        self.queue.entries.retain(|_, e| !e.activity.done);
        if let Some((activity, dirty)) = &mut self.file_activity
            && std::mem::take(dirty)
        {
            result.push(activity.clone());
        }
        if self.file_activity.as_ref().is_some_and(|(activity, _)| activity.done) {
            self.file_activity = None;
        }
        result
    }
    /// A discard owns an Activity entry, which records its outcome instead of a local record.
    pub fn owns_file_activity(&self) -> bool {
        self.file_activity.is_some()
    }
    pub(super) fn start_file_activity(&mut self, activity: OwnedActivity) {
        self.file_activity = Some((activity, true));
    }
    pub(super) fn update_file_activity(&mut self, change: impl FnOnce(&mut OwnedActivity)) {
        if let Some((activity, dirty)) = &mut self.file_activity
            && !activity.done
        {
            change(activity);
            *dirty = true;
        }
    }
    pub(super) fn submit(&mut self, action: Action, ctx: &egui::Context) {
        let Some(context) = self.context.clone() else {
            return;
        };
        let submitted = matches!(action, Action::Commit { .. }).then(|| self.draft.clone());
        self.submit_captured(action, context, submitted, After::Nothing, ctx);
    }
    pub(super) fn submit_captured(
        &mut self,
        action: Action,
        context: Arc<Context>,
        submitted: Option<drafts::Text>,
        after: After,
        ctx: &egui::Context,
    ) {
        let (push, sync) = match after {
            After::Nothing => (None, false),
            After::Push(target) => (Some(target), false),
            After::Sync => (None, true),
        };
        if !self.working_ready() {
            self.status = Some(text("CommitWaitForRead"));
            return;
        }
        let action = self.amend_action(action);
        // Requests are validated against the real snapshot, never the optimistic display (nor
        // Amend's rows, drawn the same way).
        let context = match (&self.verified, &self.context) {
            (Some(real), Some(shown)) if Arc::ptr_eq(&context, shown) => real.clone(),
            (Some(real), _)
                if self.amend_shown().is_some()
                    && context.index_stamp == real.index_stamp
                    && context.repository.head == real.repository.head =>
            {
                real.clone()
            }
            _ => context,
        };
        let provisional = match &action {
            Action::Stage(entries) | Action::Unstage(entries) => self.provisional(entries),
            _ => BTreeSet::new(),
        };
        if !self.has_working_queue() {
            // A completed batch no longer owns the current review. In particular,
            // never replace a fresh scan of external staging with an older result.
            self.queue.owned.lock().unwrap().take();
            self.scanned_during_work = false;
        }
        let id = self.queue.next;
        self.queue.next += 1;
        let dropped = self.sender.clone();
        let drop_ctx = ctx.clone();
        // Hash immutable options; scheduler keys never retain commit text or paths.
        let key = action_key(&action, id);
        let (request, accepted) = self.scheduler.reserve(
            context.repository.identity.fingerprint.clone(),
            shovel_core::case::path_key(&context.repository.common_directory),
            key,
            if push.is_some() {
                Lane::Exclusive
            } else {
                Lane::WorkingCopy
            },
            move |outcome| {
                let _ = dropped.send(Event::WorkingRemoved(id, outcome));
                drop_ctx.request_repaint();
            },
        );
        if !accepted {
            return;
        }
        let label = match &action {
            Action::Stage(_) => "CommitPhaseStage",
            Action::Unstage(_) | Action::AmendUnstage { .. } => "CommitPhaseUnstage",
            Action::Commit { .. } if push.is_some() => "CommitAndPush",
            Action::Commit { .. } if sync => "CommitAndSync",
            Action::Commit { .. } => "Commit",
            Action::Hunks { preview, .. } if preview.staged() => "CommitPhaseUnstage",
            Action::Hunks { .. } => "CommitPhaseStage",
            Action::Lines { target, .. } => match target {
                working::LineTarget::Stage => "CommitPhaseStageLines",
                working::LineTarget::Unstage => "CommitPhaseUnstageLines",
                working::LineTarget::Discard => "CommitPhaseDiscardLines",
            },
        };
        let committing = matches!(action, Action::Commit { .. });
        let instant = matches!(action, Action::Commit { amend: false, .. }).then(|| submitted.clone()).flatten();
        self.queue.entries.insert(
            id,
            Entry {
                activity: OwnedActivity {
                    request,
                    label,
                    status: text("OperationWaiting"),
                    output: String::new(),
                    done: false,
                    failed: false,
                    reopen_commit: None,
                    inline: false,
                },
                stage: matches!(action, Action::Stage(_)),
                dirty: true,
                instant: instant.clone(),
                sync: sync && committing,
            },
        );
        match &action {
            Action::Stage(entries) => self.begin_optimistic(optimistic::Owner::Queue(id), optimistic::Kind::Stage, entries.clone(), ctx),
            Action::Unstage(entries) => self.begin_optimistic(optimistic::Owner::Queue(id), optimistic::Kind::Unstage, entries.clone(), ctx),
            Action::AmendUnstage { entries, .. } => {
                self.amend_unstaging.insert(id);
                self.begin_optimistic(optimistic::Owner::Queue(id), optimistic::Kind::Unstage, entries.clone(), ctx);
            }
            Action::Commit { message, .. } if instant.is_some() => self.begin_commit(id, message, &context, ctx),
            _ => {}
        }
        self.busy = true;
        self.status = Some(text("OperationWaiting"));
        if committing {
            self.flush(ctx);
            if !self.inline {
                self.open = false;
            }
        }
        let git = self.git.clone();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let owned = self.queue.owned.clone();
        let authentication = self.authentication.clone();
        let handoffs = self.scheduler.handoffs();
        self.scheduler.activate(request, move || {
            let _ = tx.send(Event::WorkingStarted(id));
            ctx.request_repaint();
            let owned_context = owned.lock().unwrap().clone();
            let (context, action) = adopt_owned(&context, owned_context.as_ref(), action, &provisional);
            // A Commit reads the repository under the mutation gate before it runs, so the jobs
            // queued after it can be checked against the state it leaves (`Handoffs`), and is
            // itself checked against what Shovel's own earlier jobs left since the click.
            let commit = matches!(action, Action::Commit { .. });
            let gate = commit
                .then(|| shovel_core::working::MutationGate::acquire(&context.repository.common_directory, false).ok())
                .flatten();
            let before = gate
                .as_ref()
                .and_then(|_| git.inspect(&context.repository.worktree, &Cancellation::default()).ok());
            let repository = context.repository.identity.fingerprint.clone();
            // Amend rewrites the commit it was reviewed on, so it never follows a moved HEAD.
            let follows = matches!(action, Action::Commit { amend: false, .. });
            let context = match follows.then(|| handoffs.reviewed(&repository, &context.repository, false)).flatten() {
                Some(handed) => {
                    let mut adopted = (*context).clone();
                    adopted.repository = handed;
                    Arc::new(adopted)
                }
                None => context,
            };
            let output_tx = tx.clone();
            let output_ctx = ctx.clone();
            let stream = Arc::new(crate::activity_output::OutputStream::default());
            let callback = stream.callback(move |stream| {
                let _ = output_tx.send(Event::WorkingOutput(id, stream));
                output_ctx.request_repaint();
            });
            let mut result = git.execute_working_for_editor(&context, &action, Some(callback));
            if let (Some(before), Ok(completed)) = (&before, &result)
                && completed.succeeded()
                && let Ok(after) = &completed.updated
            {
                handoffs.record(&repository, before, &after.repository);
            }
            drop(gate);
            let push = if let (Ok(completed), Some(target)) = (&mut result, push)
                && completed.succeeded()
            {
                let _ = tx.send(Event::WorkingPushing(id));
                ctx.request_repaint();
                let offers = authentication.clone();
                let report = PushReport::after_commit(
                    &git,
                    &context,
                    completed,
                    &target,
                    || {
                        authentication
                            .ok_or(shovel_core::operation::Error::Code("ActionAskPassMissing"))?
                            .start(
                                request,
                                context.repository.worktree.clone(),
                                "CommitAndPush",
                                &ctx,
                            )
                    },
                );
                // Its failure window then offers what a refused Push offers.
                if report.rejected
                    && let (Some(offers), Some(branch)) = (offers, context.repository.branch.clone())
                {
                    offers.offer_force_push(request, context.repository.clone(), branch, target);
                }
                Some(report)
            } else {
                None
            };
            let detail = if let Err(working::Error::Git(shovel_core::git::Error::Command {
                output,
                ..
            })) = &result
            {
                output.as_str()
            } else {
                push.as_ref().map_or("", |report| report.output.as_str())
            };
            let output = stream.finish(
                result
                    .as_ref()
                    .is_ok_and(|r| r.command.outcome == shovel_core::process::Outcome::Exited),
                detail,
            );
            let outcome = if matches!(result, Err(working::Error::SelectionGone)) || result
                .as_ref()
                .is_ok_and(|r| r.succeeded() && r.updated.is_ok())
                && push.as_ref().is_none_or(|p| !p.failed)
            {
                if let Ok(completed) = &result {
                    *owned.lock().unwrap() =
                        completed.updated.as_ref().ok().map(|c| Arc::new(c.clone()));
                }
                Outcome::Succeeded
            } else {
                Outcome::Failed
            };
            let _ = tx.send(Event::WorkingCompleted(
                id,
                Box::new(WorkingResult {
                    command: result,
                    output,
                    submitted: submitted
                        .map(|text| (context.repository.identity.fingerprint.clone(), text)),
                    push,
                }),
            ));
            ctx.request_repaint();
            outcome
        });
    }
    pub(super) fn working_started(&mut self, id: u64) {
        if let Some(entry) = self.queue.entries.get_mut(&id) {
            entry.activity.status = text(
                if matches!(entry.activity.label, "Commit" | "CommitAndPush" | "CommitAndSync") {
                    "CommitRunning"
                } else {
                    entry.activity.label
                },
            );
            entry.dirty = true;
            self.status = Some(entry.activity.status.clone());
            self.output.clear();
            // Retain rows and selections, but invalidate obsolete read publication.
            self.generation += 1;
            self.scan_cancel.cancel();
            self.refresh_pending |= self.loading;
            self.diff_generation += 1;
            self.diff_cancel.cancel();
            self.loading = false;
            self.diff_current = false;
            self.diff_deferred = self.focused.is_some();
        }
    }
    pub(super) fn working_pushing(&mut self, id: u64) {
        if let Some(entry) = self.queue.entries.get_mut(&id) {
            entry.activity.status = text("ActionStagePushing");
            self.status = Some(entry.activity.status.clone());
            entry.dirty = true;
        }
    }
    pub(super) fn working_output(&mut self, id: u64, added: &str) {
        if let Some(entry) = self.queue.entries.get_mut(&id) {
            entry.activity.output.push_str(added);
            self.output.clone_from(&entry.activity.output);
            entry.dirty = true;
        }
    }
    pub(super) fn working_completed(
        &mut self,
        id: u64,
        completed: WorkingResult,
        ctx: &egui::Context,
    ) {
        let WorkingResult {
            command: result,
            output,
            submitted,
            push,
        } = completed;
        self.refresh_history = true;
        // Amend's Unstage keeps its rows moved until Amend's view of the new index arrives.
        let holding = self.amend_unstaging.remove(&id)
            && self.amend
            && result.as_ref().is_ok_and(|r| r.succeeded());
        let settled = if holding {
            self.amend_holding.insert(id);
            false
        } else {
            self.settle_optimistic(optimistic::Owner::Queue(id))
        };
        let mut applied = false;
        let instant = self.queue.entries.get(&id).and_then(|entry| entry.instant.clone());
        // The commit Git created, when it did (`Some(None)`: it reported no hash).
        let created = result.as_ref().ok().filter(|r| r.succeeded()).map(|r| r.commit.clone());
        let sync = created.is_some() && self.queue.entries.get(&id).is_some_and(|entry| entry.sync);
        let push_failed = push.as_ref().is_some_and(|report| report.failed);
        if let Some(entry) = self.queue.entries.get_mut(&id) {
            entry.activity.failed = push.as_ref().is_some_and(|p| p.failed)
                || !(matches!(result, Err(working::Error::SelectionGone))
                    || result.as_ref().is_ok_and(|r| r.succeeded() && r.updated.is_ok()));
            // Local Changes names another program's index lock under the files.
            entry.activity.inline = matches!(result, Err(working::Error::IndexLocked(_)));
            if !result.as_ref().is_ok_and(|r| r.succeeded())
                && let Some((owner, draft)) = &submitted
            {
                entry.activity.reopen_commit = Some(Arc::new(FailedCommit {
                    owner: owner.clone(),
                    message: draft.message(),
                }));
            }
        }
        // A failed commit's message stays in the recent messages; a commit made goes to
        // Shovel's own log, for the other repositories' lists.
        if let Some((_, draft)) = &submitted {
            if created.is_some() {
                self.log_commit(draft.clone(), ctx);
            } else {
                self.remember_message(draft.clone(), drafts::Kept::Failed, ctx);
            }
        }
        match result {
            Ok(result) => {
                if result.succeeded() {
                    self.status = Some(if let Some(report) = push {
                        report.status
                    } else {
                        let summary = result.commit.as_ref().map_or_else(
                            || text("ActionCompletedShort"),
                            |commit| strings::format("CommitCreated", &[commit]),
                        );
                        if result.command.outcome == shovel_core::process::Outcome::OutputLimit {
                            strings::format("TwoSentences", &[&summary, &text("ActivityOutputLimit")])
                        } else {
                            summary
                        }
                    });
                    if let Some((_, submitted)) = submitted {
                        self.failed_commit = false;
                        if self.draft == submitted && self.amend {
                            // The amend used the shown message; the user's own draft comes back.
                            self.set_amend(false, ctx);
                        } else if self.draft == submitted {
                            self.draft = drafts::Text::default();
                            self.edited();
                        }
                    }
                } else {
                    self.status = Some(text("ActionFailedShort"));
                    self.failed_commit |= submitted.is_some();
                }
                match result.updated {
                    Ok(context) => {
                        applied = self.apply(context, ctx);
                        self.refresh_pending |= self.needs_full_read(result.needs_full_scan);
                    }
                    Err(error) => self.failed_reinspection(error_text(error)),
                }
            }
            Err(error) => {
                if matches!(error, working::Error::Stale | working::Error::SelectionGone | working::Error::LineStale) {
                    self.refresh_pending = true;
                }
                self.status = Some(error_text(error));
                self.failed_commit |= submitted.is_some();
            }
        }
        if let Some(draft) = instant {
            match &created {
                Some(hash) => self.commit_created(id, hash.as_deref()),
                // Already kept among the recent messages above.
                None => {
                    self.restore_commit(id, draft);
                }
            }
            // Under the diff: why the commit failed, or why its push did (the commit stays).
            if created.is_none() || push_failed {
                self.operation_error = self.status.clone();
                self.operation_output = shovel_core::network::redact(&output);
            }
        }
        // Commit and Sync: the commit is made; the repository as it left it goes to Sync.
        if sync {
            self.sync_request = self.verified.as_ref().or(self.context.as_ref()).map(|c| c.repository.clone());
        }
        self.finish_optimistic(settled, applied, ctx);
        self.finish_working(id, output);
    }
    /// The repository a Commit and Sync just committed in, taken once: the workspace runs
    /// the toolbar's Sync there, with its saved options (`Controller::sync_or_publish`).
    pub fn take_sync_request(&mut self) -> Option<shovel_core::git::Snapshot> {
        self.sync_request.take()
    }
    pub(super) fn working_removed(&mut self, id: u64, outcome: Outcome, ctx: &egui::Context) {
        self.amend_unstaging.remove(&id);
        self.end_optimistic(optimistic::Owner::Queue(id), ctx);
        // A commit that never ran gives its message back, or keeps it among the recent ones.
        if let Some(draft) = self
            .queue
            .entries
            .get_mut(&id)
            .filter(|entry| !entry.activity.done)
            .and_then(|entry| entry.instant.take())
            && !self.restore_commit(id, draft.clone())
        {
            self.remember_message(draft, drafts::Kept::Failed, ctx);
        }
        let Some(entry) = self
            .queue
            .entries
            .get_mut(&id)
            .filter(|entry| !entry.activity.done)
        else {
            return;
        };
        if outcome == Outcome::WorkerFailed {
            let message = text("ActionWorkerFailed");
            self.status = Some(message.clone());
            self.snapshot_error = Some(message);
            self.refresh_pending = true;
            self.refresh_history = true;
            entry.activity.failed = true;
            let output = std::mem::take(&mut entry.activity.output);
            self.finish_working(id, output);
            return;
        }
        self.status = Some(text(if outcome == Outcome::Removed {
            "QueuedRequestCancelled"
        } else {
            "ActionStoppedShort"
        }));
        self.finish_working(id, String::new());
    }
    fn finish_working(&mut self, id: u64, output: String) {
        if let Some(entry) = self.queue.entries.get_mut(&id) {
            entry.activity.output = output;
            self.output.clone_from(&entry.activity.output);
            entry.activity.status = self.status.clone().unwrap_or_default();
            entry.activity.done = true;
            entry.dirty = true;
        }
        self.busy = self.has_working_queue();
        // Test/headless callers may not drain Activity; apply the same completed
        // history budget, exempting every accepted pending request.
        while self
            .queue
            .entries
            .values()
            .filter(|e| e.activity.done)
            .count()
            > 128
        {
            let id = *self
                .queue
                .entries
                .iter()
                .find(|(_, e)| e.activity.done)
                .unwrap()
                .0;
            self.queue.entries.remove(&id);
        }
    }
}
