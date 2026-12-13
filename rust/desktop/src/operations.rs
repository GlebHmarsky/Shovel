use crate::{
    activity_record::Ending,
    path_text::{self, PathText},
    strings::{self, text},
};
use chrono::{DateTime, Utc};
use eframe::egui::{self, RichText};
use sha2::{Digest, Sha256};
use shovel_core::{
    authentication,
    git::{Git, Snapshot},
    network::{self, Action, PushTarget, Strategy, Target},
    process::Cancellation,
    scheduler::{Lane, Outcome, Scheduler},
    settings::Settings,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};
use zeroize::{Zeroize, Zeroizing};

#[path = "network_forms.rs"]
mod network_forms;
#[path = "activity_view.rs"]
mod activity_view;
#[path = "operation_admission.rs"]
mod operation_admission;
#[path = "operation_submission.rs"]
mod operation_submission;
#[path = "sync_button.rs"]
pub(crate) mod sync_button;
#[path = "force_push.rs"]
mod force_push;
#[path = "fetch_all.rs"]
mod fetch_all;
#[path = "ref_optimistic.rs"]
pub(crate) mod ref_optimistic;
pub use fetch_all::OpenRepository;
use network_forms::Options;
pub(crate) use network_forms::{repository_choice, set_repository_choice};
use sync_button::SyncForms;
use operation_admission::{PendingNetwork, RequestKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fetch,
    Pull,
    Push,
}
impl Kind {
    fn key(self) -> &'static str {
        match self {
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
        }
    }
    pub(crate) fn number(self) -> u64 {
        match self {
            Self::Fetch => 2,
            Self::Pull => 3,
            Self::Push => 4,
        }
    }
    /// The dropdown item that opens the action's options form.
    fn options_key(self) -> &'static str {
        match self {
            Self::Fetch => "FetchOptions",
            Self::Pull => "PullOptions",
            Self::Push => "PushOptions",
        }
    }
}
/// A toolbar network action that cannot start again while it waits or runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkAction {
    Fetch,
    Pull,
    Push,
    Sync,
}
impl NetworkAction {
    /// Activity labels of this action itself: one that waits or runs shows the button's
    /// spinner. Any other transfer in the repository only greys it (see [`NetworkBusy`]).
    fn own(self) -> &'static [&'static str] {
        match self {
            Self::Fetch => &["Fetch"],
            Self::Pull => &["Pull"],
            Self::Push => &["Push", "ForcePushRun"],
            Self::Sync => &["Sync"],
        }
    }
    /// Why a busy button, menu item or dialog button does nothing: a text key.
    pub fn running_key(self) -> &'static str {
        match self {
            Self::Fetch => "NetworkFetchRunning",
            Self::Pull => "NetworkPullRunning",
            Self::Push => "NetworkPushRunning",
            Self::Sync => "NetworkSyncRunning",
        }
    }
    pub fn running_tip(self) -> String {
        text(self.running_key())
    }
}
impl From<Kind> for NetworkAction {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Fetch => Self::Fetch,
            Kind::Pull => Self::Pull,
            Kind::Push => Self::Push,
        }
    }
}

/// The user's waiting and running transfers (Fetch, Pull, Push, Sync, Commit and Push, tag
/// and remote branch pushes), from cached Activity entries. While any of them waits or runs
/// in a repository, its toolbar Fetch, Pull, Push and Sync, their menus and dialogs are
/// greyed, whatever started it; [`Controller::reserve_run`] refuses them from any other path.
/// Automatic fetch is not a user action and never counts: a user action queues behind it.
#[derive(Clone, Debug, Default)]
pub struct NetworkBusy {
    /// Each transfer's worktree, Activity label and, for a Fetch of one known remote, that remote.
    runs: Vec<(PathBuf, &'static str, Option<String>)>,
    /// Fetch all open repositories keeps Fetch busy everywhere until every repository is done.
    fetch_all: bool,
}
impl NetworkBusy {
    fn id() -> egui::Id {
        egui::Id::unique("shovel-network-busy")
    }
    /// Greyed: a transfer waits or runs in `path`.
    pub fn busy(&self, action: NetworkAction, path: &Path) -> bool {
        (action == NetworkAction::Fetch && self.fetch_all)
            || self.runs.iter().any(|(run, _, _)| crate::Workspace::same_path(run, path))
    }
    /// The action itself waits or runs in `path` (its button shows a spinner).
    pub fn running(&self, action: NetworkAction, path: &Path) -> bool {
        (action == NetworkAction::Fetch && self.fetch_all)
            || self.runs.iter().any(|(run, label, _)| {
                action.own().contains(label) && crate::Workspace::same_path(run, path)
            })
    }
    /// A sidebar Fetch of `remote`: busy only while a Fetch of that remote, of all
    /// remotes, or of a remote not yet known waits or runs here. A Fetch of another
    /// remote does not make it busy; the new one queues behind it.
    pub fn fetch_remote_busy(&self, remote: &str, path: &Path) -> bool {
        self.fetch_all
            || self.runs.iter().any(|(run, label, fetched)| {
                *label == "Fetch"
                    && crate::Workspace::same_path(run, path)
                    && fetched.as_deref().is_none_or(|fetched| fetched == remote)
            })
    }
    /// What the controller last published, for views that do not hold it (History menus).
    pub fn read(ctx: &egui::Context) -> Self {
        ctx.data(|data| data.get_temp(Self::id())).unwrap_or_default()
    }
}

/// The Activity label of an interactive rebase plan.
pub(crate) const REBASE_PLAN: &str = "ActionTitleRebaseInteractive";

enum Event {
    Stage(u64, network::Stage),
    BranchStage(u64, shovel_core::branches::Stage),
    Prompt(u64, authentication::Prompt),
    ExternalPrompt(u64, PathBuf, &'static str, authentication::Prompt),
    /// The outcome, with the one-line result Activity lists for it.
    Completed(u64, Box<Result<network::Completed, String>>, String),
    StashConflict(PathBuf, Option<Arc<shovel_core::stashes::ConflictOrigin>>),
    Removed(u64, Outcome, Option<&'static str>),
    /// The worker resolved the target Git will use (default Push).
    Target(u64, String),
    /// A sync finished; whether its push was rejected, for the button color.
    SyncRejected(PathBuf, bool),
    /// Git removed this linked worktree; the workspace closes its tab.
    WorktreeRemoved(PathBuf),
    /// A push the remote refused for having new commits: its failure offers the force review.
    ForceOffer(Box<force_push::Offer>),
    /// The same for a run Local Changes owns, known by its scheduler request.
    OwnedForceOffer(u64, Box<force_push::Offer>),
    /// The force push review read after a fresh fetch, ready to confirm.
    ForcePreview(Box<force_push::Review>),
    OptionsReady(u64, Box<ReadyOptions>),
    OptionsClosed(u64),
    /// Ended without running Git, for the reason this text key gives.
    Skipped(u64, &'static str),
}
impl Event {
    /// Built on the worker: the record and result line come from Git's output and `news`.
    fn completed(sequence: u64, result: Result<network::Completed, String>, news: Option<String>) -> Self {
        let (result, line) = match result {
            Ok(mut result) => {
                let line = crate::activity_record::prepare_git(&mut result, news);
                (Ok(result), line)
            }
            Err(error) => {
                let line = crate::activity_record::failed_line(&error);
                (Err(error), line)
            }
        };
        Self::Completed(sequence, Box::new(result), line)
    }
}

/// A user command that ended, for the badge on its repository's tab when that tab is not shown.
#[derive(Clone, Debug)]
pub struct Finished {
    pub path: PathBuf,
    pub failed: bool,
    /// What the tab's tooltip says: "Push origin/main: Pushed 3 commits", "Pull failed".
    pub text: String,
}

/// A user command that waits or runs in a repository, for its tab's spinner.
#[derive(Clone, Debug)]
pub struct TabWork {
    /// The tab's tooltip line: the action and Git's progress ("Push: Writing objects: 60% (9/15)").
    pub text: String,
    /// When it was requested: the spinner appears only once it has gone on a moment.
    pub started: DateTime<Utc>,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum ActivityFilter {
    #[default]
    All,
    User,
    Background,
}

struct Run {
    background: bool,
    sequence: u64,
    request: u64,
    path: PathBuf,
    label: &'static str,
    /// It talks to a remote (Fetch, Pull, Push, Sync, Commit and Push, a tag push): while it
    /// waits or runs, the repository's network buttons are greyed ([`NetworkBusy`]).
    network: bool,
    /// The remote, branch or commit the run acts on, named in the header and Activity.
    target: Option<String>,
    status: String,
    output: String,
    done: bool,
    dialog_open: bool,
    reopen_commit: Option<Arc<crate::commit::FailedCommit>>,
    show_failure: bool,
    /// The one-line result under the title once it ended ("3 new commits", "Failed: …");
    /// without one, Activity shows the status.
    result: Option<String>,
    ending: Option<Ending>,
    started: DateTime<Utc>,
    ended: Option<DateTime<Utc>>,
}
impl Run {
    fn new(sequence: u64, request: u64, path: PathBuf, label: &'static str, background: bool) -> Self {
        Self {
            background,
            sequence,
            request,
            path,
            label,
            // Labels that only ever name a transfer; requests reserved here set it by kind.
            network: matches!(label, "Fetch" | "Pull" | "Push" | "Sync" | "ForcePushRun" | "CommitAndPush"),
            target: None,
            status: String::new(),
            output: String::new(),
            done: false,
            dialog_open: false,
            reopen_commit: None,
            show_failure: false,
            result: None,
            ending: None,
            started: Utc::now(),
            ended: None,
        }
    }
    /// Activity's title for the entry: the action and its target, a name quoted
    /// ("Fetch 'origin'") and a phrase as it is ("Push tag v1 to origin").
    fn entry_title(&self) -> String {
        let label = text(self.label);
        let label = label.trim_end_matches('…').trim_end();
        match &self.target {
            Some(target) if !target.contains(char::is_whitespace) => {
                strings::format("ActivityEntryTitle", &[label, target])
            }
            Some(target) => strings::format("ActivityLabelTarget", &[label, target]),
            None => label.to_owned(),
        }
    }
    /// The label with its target, as Activity and the header name it ("Pull origin/master").
    fn title(&self) -> String {
        let label = text(self.label);
        match &self.target {
            Some(target) => strings::format("ActivityLabelTarget", &[label.trim_end_matches('…'), target]),
            None => label,
        }
    }
}
struct Question {
    run: u64,
    prompt: authentication::Prompt,
    response: Zeroizing<String>,
    focus: bool,
}
pub struct DialogLease {
    request: u64,
    _release: Sender<()>,
}
impl DialogLease {
    pub fn continue_with(&self, scheduler: &Scheduler, command: Option<u64>) {
        if let Some(command) = command {
            scheduler.inherit_dialog_order(self.request, command);
        }
    }
}
struct ReadyOptions {
    options: Option<Options>,
    sync: Option<SyncForms>,
    snapshot: Snapshot,
    lease: DialogLease,
}
pub struct Controller {
    pub filter: ActivityFilter,
    pub divergence: crate::divergence::Display,
    pending: Vec<PendingNetwork>,
    refresh_paths: Vec<PathBuf>,
    stash_conflicts: VecDeque<Arc<shovel_core::stashes::ConflictOrigin>>,
    options: Option<(Options, Snapshot)>,
    sync_options: Option<(SyncForms, Snapshot)>,
    /// Repositories whose last sync's push was rejected.
    push_rejected: Vec<PathBuf>,
    /// Worktrees removed since the workspace last asked.
    removed_worktrees: Vec<PathBuf>,
    /// Interactive rebases that ended since the workspace last asked, by scheduler request:
    /// the reason when the plan was refused before Git rewrote anything.
    rebase_outcomes: Vec<(u64, Option<String>)>,
    /// Where a Pull, Push or Sync ended since the workspace last asked.
    network_ended: Vec<PathBuf>,
    /// User commands that ended since the workspace last asked, for tab badges.
    finished: Vec<Finished>,
    /// Where a Git LFS prune ended since the workspace last asked: its store's status is stale.
    lfs_pruned: Vec<PathBuf>,
    /// Refused pushes whose failure window offers Force push (with lease)….
    force_offers: Vec<force_push::Offer>,
    /// Offers for Local Changes runs not recorded yet, by scheduler request.
    owned_offers: Vec<(u64, force_push::Offer)>,
    /// The offer chosen in a failure window; the workspace starts its review.
    force_request: Option<force_push::Offer>,
    /// A force push review that arrived, waiting until no other dialog is open.
    force_ready: Option<force_push::Review>,
    /// The open force push confirmation.
    force_review: Option<force_push::Review>,
    ready_options: VecDeque<ReadyOptions>,
    options_hold: Option<DialogLease>,
    /// Fetch all open repositories was chosen; the workspace starts it with its tabs.
    fetch_all_requested: bool,
    /// The running Fetch all open repositories.
    fetch_all: Option<fetch_all::Batch>,
    next: u64,
    runs: Vec<Run>,
    active_failure: Option<u64>,
    /// The user chose Set Git identity… in a failure window; the workspace opens Settings.
    identity_requested: bool,
    prompts: VecDeque<Question>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    helper: Option<PathBuf>,
    /// Open In launches and the started tools Shovel waits on.
    pub tools: crate::repository_tools::Sessions,
    /// Git's progress for the header, written by the workers of running operations.
    pub progress: crate::header_status::Board,
    /// Branch, tag and stash changes drawn while their requests wait or run.
    pub refs: ref_optimistic::Store,
}
impl Default for Controller {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            filter: ActivityFilter::default(),
            divergence: Default::default(),
            pending: vec![],
            refresh_paths: vec![],
            stash_conflicts: VecDeque::new(),
            options: None,
            sync_options: None,
            push_rejected: vec![],
            removed_worktrees: vec![],
            rebase_outcomes: vec![],
            network_ended: vec![],
            finished: vec![],
            lfs_pruned: vec![],
            force_offers: vec![],
            owned_offers: vec![],
            force_request: None,
            force_ready: None,
            force_review: None,
            ready_options: VecDeque::new(),
            options_hold: None,
            fetch_all_requested: false,
            fetch_all: None,
            next: 1,
            runs: vec![],
            active_failure: None,
            identity_requested: false,
            prompts: VecDeque::new(),
            sender,
            receiver,
            helper: None,
            tools: Default::default(),
            progress: Default::default(),
            refs: Default::default(),
        }
    }
}
#[derive(Clone)]
pub(crate) struct ExternalAuthentication {
    sender: Sender<Event>,
    helper: Option<PathBuf>,
}
impl ExternalAuthentication {
    pub(crate) fn start(
        self,
        request: u64,
        path: PathBuf,
        label: &'static str,
        ctx: &egui::Context,
    ) -> Result<authentication::Session, shovel_core::operation::Error> {
        let ctx = ctx.clone();
        let handler = Arc::new(move |prompt| {
            let _ = self
                .sender
                .send(Event::ExternalPrompt(request, path.clone(), label, prompt));
            ctx.request_repaint();
        });
        let helper = match self.helper {
            Some(path) => path,
            None => std::env::current_exe()
                .map_err(|_| shovel_core::operation::Error::Code("ActionAskPassMissing"))?
                .with_file_name("ShovelAskPass.exe"),
        };
        authentication::Session::start(&helper, handler)
            .map_err(|_| shovel_core::operation::Error::Code("ActionAskPassMissing"))
    }
    /// Worker, after Commit and Push (`request`) whose push the remote refused for having new
    /// commits: its failure window offers Force push (with lease)…, as a refused Push does.
    pub(crate) fn offer_force_push(&self, request: u64, snapshot: Snapshot, source: String, destination: Target) {
        let target = PushTarget { source, commit: None, destination };
        let offer = force_push::Offer { sequence: 0, snapshot, target };
        let _ = self.sender.send(Event::OwnedForceOffer(request, Box::new(offer)));
    }
}
impl Controller {
    pub(crate) fn external_authentication(&self) -> ExternalAuthentication {
        ExternalAuthentication {
            sender: self.sender.clone(),
            helper: self.helper.clone(),
        }
    }
    #[cfg(test)]
    pub(crate) fn set_authentication_helper(&mut self, helper: PathBuf) {
        self.helper = Some(helper);
    }
    pub fn active_modal_open(&self) -> bool {
        self.authentication_open()
            || self.options.is_some()
            || self.sync_options.is_some()
            || self.force_review.is_some()
    }
    /// The user's network actions that wait or run now.
    pub fn network_busy(&self) -> NetworkBusy {
        // A Fetch names its one remote as its target; "all remotes" or no target yet
        // (a request waiting for its repository) could be any remote.
        let all = text("HeaderAllRemotes");
        NetworkBusy {
            runs: self
                .runs
                .iter()
                .filter(|run| !run.done && !run.background && run.network)
                .map(|run| {
                    let remote = (run.label == "Fetch")
                        .then(|| run.target.clone())
                        .flatten()
                        .filter(|target| *target != all);
                    (run.path.clone(), run.label, remote)
                })
                .collect(),
            fetch_all: self.fetch_all.is_some(),
        }
    }
    pub fn busy(&self, action: NetworkAction, path: &Path) -> bool {
        self.network_busy().busy(action, path)
    }
    pub fn running(&self, action: NetworkAction, path: &Path) -> bool {
        self.network_busy().running(action, path)
    }
    /// Publishes [`Self::network_busy`] for views drawn later in the frame.
    fn publish_busy(&self, ctx: &egui::Context) {
        let busy = self.network_busy();
        ctx.data_mut(|data| data.insert_temp(NetworkBusy::id(), busy));
    }
    pub fn authentication_open(&self) -> bool {
        !self.prompts.is_empty()
    }
    pub fn modal_open(&self) -> bool {
        self.active_modal_open() || !self.ready_options.is_empty() || self.force_ready.is_some()
    }
    pub fn open_ready_branch(&mut self, branches: &mut crate::branches::Dialogs) {
        if !self.active_modal_open()
            && !branches.is_open()
            && self
                .ready_options
                .front()
                .is_some_and(|ready| ready.options.is_none() && ready.sync.is_none())
        {
            let ready = self.ready_options.pop_front().unwrap();
            branches.create_queued(&ready.snapshot, ready.lease);
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<PathBuf> {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::StashConflict(path, origin) => {
                    self.forget_stash_conflict(&path);
                    if let Some(origin) = origin {
                        self.stash_conflicts.push_back(origin);
                        if self.stash_conflicts.len() > 16 {
                            self.stash_conflicts.pop_front();
                        }
                    }
                }
                Event::BranchStage(id, stage) => {
                    use shovel_core::branches::Stage;
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.status = text(match stage {
                            Stage::Validating => "ActionStageValidating",
                            // Named, not the action's title again: the header shows the stage
                            // while a long stash hashes its files and reports nothing else.
                            Stage::Stashing => "ActionStageStashing",
                            Stage::Discarding => "CheckoutDiscard",
                            Stage::Switching => "ActionTitleSwitchBranch",
                            Stage::Reapplying => "ActionStageReapplying",
                            Stage::DroppingStash => "ActionTitleStashDrop",
                            Stage::UpdatingBranch => "ActionStageUpdatingBranch",
                            Stage::UpdatingRemote => "RemoteManageTitle",
                            Stage::UpdatingSubmodule | Stage::RepositoryCommand => run.label,
                            Stage::Resetting => "ActionStageResetting",
                            Stage::Reverting => "ActionStageReverting",
                            Stage::Recovering => "ActionStageRecovering",
                            Stage::Reconciling => "ActionReinspecting",
                        });
                    }
                }
                Event::ExternalPrompt(request, path, label, prompt) => {
                    if prompt.closed.is_cancelled() {
                        continue;
                    }
                    // The worker can reach Git authentication before the editor
                    // has published its first Activity entry to this controller.
                    if !self.runs.iter().any(|run| run.request == request) {
                        self.record_owned(
                            path,
                            crate::commit::OwnedActivity {
                                request,
                                label,
                                status: text("ActionWaitingShort"),
                                output: String::new(),
                                done: false,
                                failed: false,
                                reopen_commit: None,
                                inline: false,
                            },
                        );
                    }
                    if let Some(run) = self.runs.iter_mut().find(|r| r.request == request) {
                        if run.done {
                            let _ = prompt.answer.send(None);
                            continue;
                        }
                        run.status = text("ActionWaitingShort");
                        self.prompts.push_back(Question {
                            run: run.sequence,
                            prompt,
                            response: Zeroizing::new(String::new()),
                            focus: true,
                        });
                    }
                }
                Event::Prompt(id, prompt) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.status = text("ActionWaitingShort");
                    }
                    self.prompts.push_back(Question {
                        run: id,
                        prompt,
                        response: Zeroizing::new(String::new()),
                        focus: true,
                    });
                }
                Event::Stage(id, stage) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.status = text(match stage {
                            network::Stage::Validating => "ActionStageValidating",
                            network::Stage::Fetching => "ActionStageFetching",
                            network::Stage::CheckingFetchedTip => "ActionStageCheckingFetchedTip",
                            network::Stage::Rebasing => "ActionStageRebasing",
                            network::Stage::Merging => "ActionStageMerging",
                            network::Stage::Pushing => "ActionStagePushing",
                            network::Stage::Reconciling => "ActionReinspecting",
                            // The step's own stages follow at once; the header reads the step.
                            network::Stage::Syncing(_) => continue,
                        });
                    }
                }
                Event::Completed(id, result, line) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.done = true;
                        // A refused plan goes back to its editor, which shows why: no failure window.
                        let rebase_plan = run.label == REBASE_PLAN;
                        let refusal = match result.as_ref() {
                            Ok(result) => (!result.commands.iter().all(network::Command::succeeded)
                                && !result.has_conflicts
                                && !result.updated.as_ref().is_ok_and(|s| !s.operations.is_empty()))
                            .then(|| line.clone()),
                            Err(error) => Some(error.lines().next().unwrap_or_default().trim().to_owned()),
                        };
                        run.result = Some(line);
                        self.refresh_paths.push(run.path.clone());
                        match *result {
                            Ok(result) => {
                                self.refresh_paths.extend(result.related.iter().cloned());
                                let pending = result
                                    .updated
                                    .as_ref()
                                    .is_ok_and(|s| !s.operations.is_empty());
                                let commands_succeeded =
                                    result.commands.iter().all(network::Command::succeeded);
                                let awaiting_recovery = pending
                                    && !result.has_conflicts
                                    && result.message.is_none()
                                    && commands_succeeded;
                                let succeeded = result.succeeded();
                                self.refs.finish(id, succeeded);
                                run.show_failure = !succeeded && !awaiting_recovery;
                                run.ending = Some(match (succeeded, awaiting_recovery) {
                                    (true, _) => Ending::Succeeded,
                                    (false, true) => Ending::Other,
                                    (false, false) => Ending::Failed,
                                });
                                run.status = text(if succeeded && result.warning.is_some() {
                                    "RustActionWarning"
                                } else if succeeded {
                                    "ActionCompletedShort"
                                } else if result.has_conflicts {
                                    "ActionConflictShort"
                                } else if awaiting_recovery {
                                    "RecoveryPending"
                                } else if result.updated.is_err()
                                    && result.message.is_none()
                                    && commands_succeeded
                                {
                                    "ActionRefreshFailedShort"
                                } else {
                                    "ActionFailedShort"
                                });
                                run.output = result.output;
                            }
                            Err(error) => {
                                self.refs.finish(id, false);
                                run.show_failure = true;
                                run.ending = Some(Ending::Failed);
                                run.status = text("ActionFailedShort");
                                run.output = error;
                            }
                        }
                        if rebase_plan {
                            run.show_failure &= refusal.is_none();
                            self.rebase_outcomes.push((run.request, refusal));
                        }
                    }
                }
                Event::OptionsReady(id, ready) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.dialog_open = true;
                        run.status = text("RustOptionsOpen");
                    }
                    self.ready_options.push_back(*ready);
                }
                Event::OptionsClosed(id) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.done = true;
                        run.ending = Some(Ending::Other);
                        run.status = text("RustOptionsClosed");
                    }
                }
                Event::Skipped(id, reason) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.done = true;
                        run.ending = Some(Ending::Other);
                        run.status = text(reason);
                        run.result = Some(text(reason));
                    }
                }
                Event::SyncRejected(path, rejected) => self.record_push_rejected(path, rejected),
                Event::WorktreeRemoved(path) => self.removed_worktrees.push(path),
                Event::ForceOffer(offer) => self.record_force_offer(*offer),
                Event::OwnedForceOffer(request, offer) => self.record_owned_force_offer(request, *offer),
                Event::ForcePreview(review) => self.force_ready = Some(*review),
                Event::Target(id, target) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.target = Some(target);
                    }
                }
                Event::Removed(id, outcome, reason) => {
                    self.pending.retain(|p| p.sequence != id);
                    // Ended without running (or its worker failed): what it drew goes away.
                    self.refs.finish(id, false);
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id && !r.done) {
                        run.done = true;
                        run.show_failure = matches!(outcome, Outcome::Failed | Outcome::WorkerFailed);
                        if outcome == Outcome::WorkerFailed {
                            self.refresh_paths.push(run.path.clone());
                        }
                        if let Some(reason) = reason {
                            run.output = text(reason);
                        }
                        run.ending = Some(match outcome {
                            Outcome::Removed => Ending::Cancelled,
                            Outcome::Failed | Outcome::WorkerFailed => Ending::Failed,
                            _ => Ending::Other,
                        });
                        if outcome == Outcome::Removed {
                            run.result = Some(text("ActivityCancelled"));
                        }
                        // Stopped behind a failure without running: its editor comes back.
                        if run.label == REBASE_PLAN {
                            let failed = matches!(outcome, Outcome::Failed | Outcome::WorkerFailed);
                            let reason = failed.then(|| text(reason.unwrap_or("ActionStoppedShort")));
                            run.show_failure &= reason.is_none();
                            self.rebase_outcomes.push((run.request, reason));
                        }
                        run.status = text(match outcome {
                            Outcome::Removed => "QueuedRequestCancelled",
                            Outcome::Coalesced => "RustRequestCoalesced",
                            Outcome::Failed => "ActionFailedShort",
                            Outcome::WorkerFailed => "ActionWorkerFailed",
                            _ => "ActionStoppedShort",
                        });
                    }
                }
            }
        }
        self.prompts.retain(|q| !q.prompt.closed.is_cancelled());
        self.advance_fetch_all(ctx);
        self.trim_finished();
        self.publish_busy(ctx);
        if !self.prompts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        std::mem::take(&mut self.refresh_paths)
    }

    /// Interactive rebases that ended since the last call, by scheduler request, with the
    /// reason when the plan was refused and its editor should come back.
    pub(crate) fn take_rebase_outcomes(&mut self) -> Vec<(u64, Option<String>)> {
        std::mem::take(&mut self.rebase_outcomes)
    }

    /// Linked worktrees Git removed since the last call, for their tabs to close.
    pub fn take_removed_worktrees(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.removed_worktrees)
    }

    /// Repositories where a Pull, Push, Sync or Commit and Push ended since the last call: their counts
    /// are out of date until the next comparison.
    pub fn take_network_ended(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.network_ended)
    }

    /// User commands that ended since the last call, for the badges on tabs not shown.
    pub fn take_finished(&mut self) -> Vec<Finished> {
        std::mem::take(&mut self.finished)
    }

    /// Repositories where a Git LFS prune ended since the last call.
    pub fn take_lfs_pruned(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.lfs_pruned)
    }

    /// The newest Activity entry's label and result line.
    #[cfg(test)]
    pub(crate) fn last_result(&self) -> Option<(&'static str, Option<&str>)> {
        self.runs.last().map(|run| (run.label, run.result.as_deref()))
    }

    /// A Git LFS prune waits or runs in `path`.
    pub fn lfs_pruning(&self, path: &Path) -> bool {
        self.runs.iter().any(|run| !run.done && run.label == "RepositoryLfsPrune" && crate::Workspace::same_path(&run.path, path))
    }

    /// Stamps entries that just ended with their time and ending, then keeps the newest 128.
    fn trim_finished(&mut self) {
        let now = Utc::now();
        for run in self.runs.iter_mut().filter(|run| run.done && run.ended.is_none()) {
            if !run.background && matches!(run.label, "Pull" | "Push" | "Sync" | "ForcePushRun" | "CommitAndPush") {
                self.network_ended.push(run.path.clone());
            }
            if run.label == "RepositoryLfsPrune" {
                self.lfs_pruned.push(run.path.clone());
            }
            run.ended = Some(now);
            let ending = *run.ending.get_or_insert(if run.show_failure { Ending::Failed } else { Ending::Succeeded });
            // Commands the scheduler ran for the user; not tools, records or quick index edits,
            // and not one that only closed its options or was cancelled.
            if !run.background
                && run.request != 0
                && run.label != "ActionTitleClone"
                && !crate::header_status::QUIET_LABELS.contains(&run.label)
                && matches!(ending, Ending::Succeeded | Ending::Failed)
            {
                let failed = ending == Ending::Failed;
                let title = run.title();
                let text = match &run.result {
                    Some(result) => strings::format("TabActivity", &[&title, result]),
                    None => strings::format(if failed { "TabFailed" } else { "TabSucceeded" }, &[&title]),
                };
                self.finished.push(Finished { path: run.path.clone(), failed, text });
            }
        }
        // Only a controller nobody asks (a test's) collects more than a frame's worth.
        if self.finished.len() > 64 {
            self.finished.drain(..self.finished.len() - 64);
        }
        while self.runs.len() > 128 {
            if let Some(index) = self.runs.iter().position(|run| run.done) {
                self.runs.remove(index);
            } else {
                break;
            }
        }
    }

    pub fn stash_conflict(
        &self,
        worktree: &std::path::Path,
    ) -> Option<Arc<shovel_core::stashes::ConflictOrigin>> {
        self.stash_conflicts
            .iter()
            .find(|origin| crate::Workspace::same_path(&origin.worktree, worktree))
            .cloned()
    }

    pub fn forget_stash_conflict(&mut self, worktree: &Path) {
        self.stash_conflicts
            .retain(|origin| !crate::Workspace::same_path(&origin.worktree, worktree));
    }

    pub fn record_owned(&mut self, path: PathBuf, activity: crate::commit::OwnedActivity) {
        // A failure explained inline ends as failed without the failure window.
        let window = activity.failed && !activity.inline;
        let ending = (activity.done && activity.failed && activity.inline).then_some(Ending::Failed);
        if let Some(run) = self.runs.iter_mut().find(|r| r.request == activity.request) {
            run.show_failure |= !run.done && activity.done && window;
            if !run.done {
                run.ending = run.ending.or(ending);
            }
            run.status = activity.status;
            run.output = crate::activity_output::bounded(activity.output);
            run.done = activity.done;
            run.reopen_commit = activity.reopen_commit;
        } else {
            let sequence = self.next;
            self.next += 1;
            self.runs.push(Run {
                status: activity.status,
                output: crate::activity_output::bounded(activity.output),
                done: activity.done,
                reopen_commit: activity.reopen_commit,
                show_failure: activity.done && window,
                ending,
                ..Run::new(sequence, activity.request, path, activity.label, false)
            });
            if let Some(index) = self.owned_offers.iter().position(|(request, _)| *request == activity.request) {
                let (request, offer) = self.owned_offers.remove(index);
                self.record_owned_force_offer(request, offer);
            }
        }
        self.trim_finished();
    }
    pub fn record_local(
        &mut self,
        path: PathBuf,
        status: String,
        output: String,
        failure: Option<&'static str>,
    ) {
        let sequence = self.next;
        self.next += 1;
        self.runs.push(Run {
            status,
            output: crate::activity_output::bounded(network::redact(&output)),
            done: true,
            show_failure: failure.is_some(),
            ..Run::new(sequence, 0, path, failure.unwrap_or("Commit"), false)
        });
        self.trim_finished();
    }
    /// An application started by Open In or Console. A tracked console stays a
    /// running entry until it closes; other tools are handed off at once.
    pub fn record_tool(
        &mut self,
        path: PathBuf,
        label: &'static str,
        command: String,
        watched: bool,
        tracked: bool,
    ) -> u64 {
        let sequence = self.next;
        self.next += 1;
        self.runs.push(Run {
            status: text(if tracked { "ToolSessionOpen" } else { "ToolSessionHandedOff" }),
            output: crate::activity_output::bounded(format!(
                "{command}\n{}",
                text(match (tracked, watched) {
                    (true, _) => "ToolSessionTracked",
                    (false, true) => "ToolSessionWatched",
                    (false, false) => "WorkspaceToolOpened",
                })
            )),
            done: !tracked,
            ..Run::new(sequence, 0, path, label, false)
        });
        self.trim_finished();
        sequence
    }
    /// The tool's process ended: its exit code goes to its entry and the repository is
    /// refreshed for what the tool changed. A failing editor opens the failure window;
    /// a console's exit code is only its last command's status.
    pub fn finish_tool(&mut self, session: crate::repository_tools::Session, code: Option<i32>) {
        self.refresh_paths.push(session.path);
        let Some(run) = self.runs.iter_mut().find(|run| run.sequence == session.sequence) else {
            return;
        };
        run.done = true;
        match code {
            Some(0) if session.tracked => run.status = text("ToolSessionClosed"),
            Some(0) => {}
            Some(code) => {
                run.status = strings::format("ToolSessionExited", &[&code.to_string()]);
                run.show_failure = session.kind != "Bash";
            }
            None => {
                run.status = text("ToolSessionEnded");
                run.show_failure = session.kind != "Bash";
            }
        }
        self.trim_finished();
    }
    /// One background entry at start-up naming the renderer, with the default renderer's error after a fallback.
    pub fn record_graphics(&mut self, status: String, output: String) {
        self.record_startup("ActivityGraphics", status, output);
    }
    /// A background entry at start-up when this build embeds an update key that verification ignores.
    pub fn record_update_keys(&mut self, status: String, output: String) {
        self.record_startup("ActivityUpdateKeys", status, output);
    }
    fn record_startup(&mut self, label: &'static str, status: String, output: String) {
        let sequence = self.next;
        self.next += 1;
        self.runs.push(Run {
            status,
            output: crate::activity_output::bounded(output),
            done: true,
            ..Run::new(sequence, 0, PathBuf::new(), label, true)
        });
        self.trim_finished();
    }
    /// The one Tab memory background entry, rewritten whenever a tab changes tier.
    pub fn record_memory(&mut self, status: String, output: String) {
        if let Some(run) = self.runs.iter_mut().find(|run| run.label == "ActivityTabMemory") {
            run.status = status;
            run.output = crate::activity_output::bounded(output);
            return;
        }
        let sequence = self.next;
        self.next += 1;
        self.runs.push(Run {
            status,
            output: crate::activity_output::bounded(output),
            done: true,
            ..Run::new(sequence, 0, PathBuf::new(), "ActivityTabMemory", true)
        });
        self.trim_finished();
    }
    pub fn record_background(&mut self, result: crate::auto_fetch::Finished) {
        let sequence = self.next;
        self.next += 1;
        let status = result.status;
        self.runs.push(Run {
            target: result.remote,
            status: text(status),
            output: crate::activity_output::bounded(network::redact(&result.output)),
            done: true,
            result: result.result,
            ending: Some(match (result.succeeded, status) {
                (true, _) => Ending::Succeeded,
                (false, "ActionStoppedShort") => Ending::Other,
                (false, _) => Ending::Failed,
            }),
            ..Run::new(sequence, 0, result.path, "RustAutomaticFetch", true)
        });
        self.trim_finished();
    }

    /// Activity titles, oldest first ("Push tag v1 to origin").
    #[cfg(test)]
    pub(crate) fn titles(&self) -> Vec<String> {
        self.runs.iter().map(Run::title).collect()
    }

    /// Titles of the entries waiting to open the failure window.
    #[cfg(test)]
    pub(crate) fn failures(&self) -> Vec<String> {
        self.runs.iter().filter(|run| run.show_failure).map(Run::title).collect()
    }

    #[cfg(test)]
    pub(crate) fn background_count(&self) -> usize {
        self.runs.iter().filter(|run| run.background).count()
    }

    /// Starts a default Fetch, Pull or Push, as its toolbar button would without options.
    #[cfg(test)]
    pub(crate) fn submit_default(
        &mut self,
        kind: Kind,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        self.submit(Options::load(&Settings::default(), snapshot, kind), snapshot, git, scheduler, ctx)
    }

    /// Screenshots: entries get fixed times, `step` seconds apart from `first`, oldest first.
    #[cfg(test)]
    pub(crate) fn pin_times(&mut self, first: DateTime<Utc>, step: i64) {
        for (index, run) in self.runs.iter_mut().enumerate() {
            let time = first + chrono::Duration::seconds(step * index as i64);
            run.started = time;
            run.ended = run.ended.map(|_| time + chrono::Duration::seconds(2));
        }
    }

    /// Screenshots: a running entry whose Git progress goes to [`Self::progress`] under its
    /// [`crate::header_status::Key::Run`], which this returns.
    #[cfg(test)]
    pub(crate) fn screenshot_running(&mut self, path: PathBuf, label: &'static str, target: &str) -> u64 {
        let sequence = self.next;
        self.next += 1;
        self.runs.push(Run {
            target: Some(target.into()),
            status: text("ActionStagePushing"),
            ..Run::new(sequence, 0, path, label, false)
        });
        sequence
    }

}

/// Git refused to commit because `user.name` or `user.email` is missing.
pub(crate) fn missing_identity(output: &str) -> bool {
    [
        "Author identity unknown",
        "Committer identity unknown",
        "Please tell me who you are",
        "empty ident name",
        "unable to auto-detect email address",
    ]
    .iter()
    .any(|message| output.contains(message))
}

pub(crate) fn authentication_error(failure: authentication::Failure) -> &'static str {
    match failure {
        authentication::Failure::Unavailable => "RustAuthUnavailable",
        authentication::Failure::TimedOut => "RustAuthTimedOut",
        authentication::Failure::PromptLimit => "RustAuthPromptLimit",
    }
}
/// The one-line text for `error`: its code's text, with the lock's path when another
/// program held the index lock.
pub(crate) fn error_status(error: &shovel_core::operation::Error) -> String {
    match error {
        shovel_core::operation::Error::Working(shovel_core::working::Error::IndexLocked(lock)) => {
            strings::format("IndexLocked", &[&lock.to_string_lossy()])
        }
        _ => text(&error.code()),
    }
}
pub(crate) fn error_log(error: &shovel_core::operation::Error) -> String {
    use shovel_core::{git, operation::Error};
    let status = error_status(error);
    match error {
        Error::Git(git::Error::Command { output, .. })
        | Error::Working(shovel_core::working::Error::Git(git::Error::Command {
            output, ..
        })) => git_error_message(&status, output),
        _ => status,
    }
}

pub(crate) fn git_error_message(status: &str, output: &str) -> String {
    let output: String = network::redact(output).chars().take(32768).collect();
    if output.is_empty() {
        status.to_owned()
    } else {
        format!("{status}\n{output}")
    }
}

#[cfg(test)]
#[path = "operations_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "activity_layout_tests.rs"]
mod activity_layout_test;

#[cfg(test)]
#[path = "operation_queue_tests.rs"]
mod queue_tests;
