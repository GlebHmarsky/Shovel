use crate::{
    path_text::{self, PathText},
    strings::{self, text},
};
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
use network_forms::Options;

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
    fn number(self) -> u64 {
        match self {
            Self::Fetch => 2,
            Self::Pull => 3,
            Self::Push => 4,
        }
    }
}
enum LocalAction {
    Branch(shovel_core::branches::Action),
    History(shovel_core::history_actions::Action),
    Recovery(shovel_core::recovery::Action),
    Stash(shovel_core::stashes::Action),
    Remote(shovel_core::remotes::Action),
    Submodule(shovel_core::submodules::Action),
    Repository(shovel_core::repository_actions::Action),
}
impl LocalAction {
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
            Self::Repository(action) => format!("repository:{:x}", Sha256::digest(format!("{action:?}"))),
            Self::Remote(action) => format!(
                "remote:{:x}",
                Sha256::digest(format!("{action:?}").as_bytes())
            ),
        }
    }
}

enum Event {
    Stage(u64, network::Stage),
    BranchStage(u64, shovel_core::branches::Stage),
    Prompt(u64, authentication::Prompt),
    ExternalPrompt(u64, PathBuf, &'static str, authentication::Prompt),
    Completed(u64, Box<Result<network::Completed, String>>),
    StashConflict(PathBuf, Option<Arc<shovel_core::stashes::ConflictOrigin>>),
    Removed(u64, Outcome, Option<&'static str>),
    OptionsReady(u64, Box<ReadyOptions>),
    OptionsClosed(u64),
}
impl Event {
    fn completed(sequence: u64, result: Result<network::Completed, String>) -> Self {
        let result = result.map(|mut result| {
            crate::activity_output::prepare_git(&mut result);
            result
        });
        Self::Completed(sequence, Box::new(result))
    }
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
    status: String,
    output: String,
    done: bool,
    dialog_open: bool,
    reopen_commit: Option<Arc<crate::commit::FailedCommit>>,
    show_failure: bool,
}
struct Question {
    run: u64,
    prompt: authentication::Prompt,
    response: Zeroizing<String>,
    focus: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestKind {
    Toolbar(Kind),
    Network(Kind),
    Options(Kind),
    NewBranch,
}
impl RequestKind {
    fn for_worktree(self, settings: &Settings, worktree: &Path) -> Self {
        match self {
            Self::Toolbar(kind) if Options::confirmed(settings, worktree, kind) => {
                Self::Network(kind)
            }
            Self::Toolbar(kind) => Self::Options(kind),
            action => action,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Toolbar(kind) | Self::Network(kind) => kind.key(),
            Self::Options(Kind::Fetch) => "RustFetchOptions",
            Self::Options(Kind::Pull) => "PullOptions",
            Self::Options(Kind::Push) => "PushOptions",
            Self::NewBranch => "ActionTitleNewBranch",
        }
    }
    fn lane(self) -> Lane {
        match self {
            Self::Toolbar(Kind::Fetch)
            | Self::Network(Kind::Fetch)
            | Self::Options(Kind::Fetch) => Lane::Fetch,
            _ => Lane::Exclusive,
        }
    }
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
    snapshot: Snapshot,
    lease: DialogLease,
}
struct PendingNetwork {
    sequence: u64,
    request: u64,
    path: PathBuf,
    action: RequestKind,
    settings: Settings,
    bound: Option<(String, Option<String>)>,
}
pub struct Controller {
    pub filter: ActivityFilter,
    pub divergence: crate::divergence::Display,
    pending: Vec<PendingNetwork>,
    refresh_paths: Vec<PathBuf>,
    stash_conflicts: VecDeque<Arc<shovel_core::stashes::ConflictOrigin>>,
    options: Option<(Options, Snapshot)>,
    options_opened: bool,
    ready_options: VecDeque<ReadyOptions>,
    options_hold: Option<DialogLease>,
    next: u64,
    runs: Vec<Run>,
    active_failure: Option<u64>,
    /// The user chose Set Git identity… in a failure window; the workspace opens Settings.
    identity_requested: bool,
    prompts: VecDeque<Question>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    helper: Option<PathBuf>,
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
            options_opened: false,
            ready_options: VecDeque::new(),
            options_hold: None,
            next: 1,
            runs: vec![],
            active_failure: None,
            identity_requested: false,
            prompts: VecDeque::new(),
            sender,
            receiver,
            helper: None,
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
        self.authentication_open() || self.options.is_some()
    }
    pub fn authentication_open(&self) -> bool {
        !self.prompts.is_empty()
    }
    pub fn modal_open(&self) -> bool {
        self.active_modal_open() || !self.ready_options.is_empty()
    }
    pub fn open_ready_branch(&mut self, branches: &mut crate::branches::Dialogs) {
        if !self.active_modal_open()
            && !branches.is_open()
            && self
                .ready_options
                .front()
                .is_some_and(|ready| ready.options.is_none())
        {
            let ready = self.ready_options.pop_front().unwrap();
            branches.create_queued(&ready.snapshot, ready.lease);
        }
    }
    fn pending_owner(path: &std::path::Path) -> String {
        format!("initializing:{}", shovel_core::case::path_key(path))
    }

    fn reserve_run(
        &mut self,
        action: RequestKind,
        path: &Path,
        owner: (&str, &str),
        key: String,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<(u64, u64)> {
        let sequence = self.next;
        self.next += 1;
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        let (request, accepted) = scheduler.reserve(
            owner.0.into(),
            owner.1.into(),
            key,
            action.lane(),
            move |outcome| {
                let _ = sender.send(Event::Removed(sequence, outcome, None));
                ctx.request_repaint();
            },
        );
        if !accepted {
            return None;
        }
        self.runs.push(Run {
            background: false,
            sequence,
            request,
            path: path.to_path_buf(),
            label: action.label(),
            status: text("OperationWaiting"),
            output: String::new(),
            done: false,
            dialog_open: false,
            reopen_commit: None,
            show_failure: false,
        });
        self.trim_finished();
        Some((request, sequence))
    }

    #[cfg(test)]
    pub fn defer_network(
        &mut self,
        kind: Kind,
        path: &Path,
        settings: &Settings,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        self.defer(RequestKind::Network(kind), path, settings, scheduler, ctx);
    }

    pub fn defer_new_branch(
        &mut self,
        path: &Path,
        settings: &Settings,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        self.defer(RequestKind::NewBranch, path, settings, scheduler, ctx);
    }

    fn defer(
        &mut self,
        action: RequestKind,
        path: &Path,
        settings: &Settings,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let owner = Self::pending_owner(path);
        let key = match action {
            RequestKind::Toolbar(kind) | RequestKind::Network(kind) => {
                use sha2::{Digest, Sha256};
                let saved = serde_json::to_vec(&Options::saved(settings, path, kind))
                    .expect("saved network preferences are JSON");
                format!("{action:?}:pending:{:x}", Sha256::digest(saved))
            }
            _ => format!("dialog:{action:?}"),
        };
        if let Some((request, sequence)) =
            self.reserve_run(action, path, (&owner, &owner), key, scheduler, ctx)
        {
            self.pending.push(PendingNetwork {
                request,
                sequence,
                path: path.to_path_buf(),
                action,
                settings: settings.clone(),
                bound: None,
            });
        }
    }

    pub fn pending_paths(&self) -> Vec<PathBuf> {
        self.pending.iter().map(|p| p.path.clone()).collect()
    }

    pub fn has_pending(&self, path: &std::path::Path) -> bool {
        self.pending
            .iter()
            .any(|p| crate::Workspace::same_path(&p.path, path))
    }

    pub fn bind_initialization(
        &mut self,
        path: &std::path::Path,
        snapshot: &Snapshot,
        scheduler: &Scheduler,
    ) {
        let bindings: Vec<_> = self
            .pending
            .iter_mut()
            .filter(|p| {
                p.bound.is_none()
                    && (crate::Workspace::same_path(&p.path, path)
                        || crate::Workspace::same_path(&p.path, &snapshot.worktree))
            })
            .map(|p| {
                let key = match p.action.for_worktree(&p.settings, &snapshot.worktree) {
                    RequestKind::Network(kind) => {
                        Options::load(&p.settings, snapshot, kind).queue_key(snapshot)
                    }
                    action => format!("dialog:{action:?}"),
                };
                p.bound = Some((
                    snapshot.identity.fingerprint.clone(),
                    snapshot.branch.clone(),
                ));
                (p.request, key)
            })
            .collect();
        if bindings.is_empty() {
            return;
        }
        scheduler.bind_reserved(
            &bindings,
            &snapshot.identity.fingerprint,
            &shovel_core::case::path_key(&snapshot.common_directory),
        );
    }

    pub fn resolve_initialization(
        &mut self,
        path: &std::path::Path,
        result: Result<&Snapshot, &str>,
        git: &Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        if let Ok(snapshot) = result {
            self.bind_initialization(path, snapshot, scheduler);
        }
        let (pending, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| {
                crate::Workspace::same_path(&p.path, path)
                    || result.is_ok_and(|s| crate::Workspace::same_path(&p.path, &s.worktree))
            });
        self.pending = others;
        if pending.is_empty() {
            return;
        }
        match result {
            Ok(snapshot) => {
                for request in pending {
                    let preparation_error = if request.bound.as_ref().is_some_and(|(owner, branch)| {
                        owner != &snapshot.identity.fingerprint || branch != &snapshot.branch
                    }) {
                        Some("ActionChanged")
                    } else if request.action == RequestKind::NewBranch
                        && !snapshot.operations.is_empty()
                    {
                        Some("ActionSequence")
                    } else {
                        None
                    };
                    if let Some(error) = preparation_error {
                        // Report a rejected action in its reserved slot so it cannot
                        // stop earlier conflicting work that has not yet started.
                        let sender = self.sender.clone();
                        let ctx = ctx.clone();
                        scheduler.activate(request.request, move || {
                            let _ = sender.send(Event::Removed(
                                request.sequence,
                                Outcome::Failed,
                                Some(error),
                            ));
                            ctx.request_repaint();
                            Outcome::Failed
                        });
                        continue;
                    }
                    let action = request
                        .action
                        .for_worktree(&request.settings, &snapshot.worktree);
                    if let RequestKind::Network(kind) = action {
                        self.activate_network(
                            (request.request, request.sequence),
                            Options::load(&request.settings, snapshot, kind),
                            snapshot,
                            git.clone(),
                            scheduler,
                            ctx,
                        );
                    } else {
                        let sender = self.sender.clone();
                        let ctx = ctx.clone();
                        let snapshot = snapshot.clone();
                        scheduler.activate(request.request, move || {
                            let (release, held) = mpsc::channel();
                            let ready = ReadyOptions {
                                options: if let RequestKind::Options(kind) = action {
                                    Some(Options::load(&request.settings, &snapshot, kind))
                                } else {
                                    None
                                },
                                snapshot,
                                lease: DialogLease {
                                    request: request.request,
                                    _release: release,
                                },
                            };
                            let _ =
                                sender.send(Event::OptionsReady(request.sequence, Box::new(ready)));
                            ctx.request_repaint();
                            // No Git or preparation. The dialog owns this queue slot
                            // until dismissal, including while another dialog is shown.
                            let _ = held.recv();
                            let _ = sender.send(Event::OptionsClosed(request.sequence));
                            ctx.request_repaint();
                            Outcome::Succeeded
                        });
                    }
                }
            }
            Err(error) => {
                for request in pending {
                    if let Some(run) = self
                        .runs
                        .iter_mut()
                        .find(|r| r.sequence == request.sequence)
                    {
                        run.output = network::redact(error);
                    }
                    scheduler.fail_reserved(request.request);
                }
            }
        }
    }

    fn submit(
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

    pub fn fetch_remote(
        &mut self,
        name: &str,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        // A sidebar action selects exactly this remote. It neither inherits
        // AllRemotes nor replaces the user's remembered toolbar preferences.
        let mut options = Options::load(&Settings::default(), snapshot, Kind::Fetch);
        options.remote = name.to_owned();
        options.explicit = true;
        options.all_remotes = false;
        self.submit(options, snapshot, git, scheduler, ctx);
    }

    fn activate_network(
        &self,
        (request, sequence): (u64, u64),
        options: Options,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let action = options.action();
        let captured = snapshot.clone();
        let helper = self.helper.clone();
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        scheduler.activate(request, move || {
            let progress_sender = sender.clone();
            let progress_ctx = ctx.clone();
            let progress = Arc::new(move |stage| {
                let _ = progress_sender.send(Event::Stage(sequence, stage));
                progress_ctx.request_repaint();
            });
            let prompt_sender = sender.clone();
            let prompt_ctx = ctx.clone();
            let handler = Arc::new(move |prompt| {
                let _ = prompt_sender.send(Event::Prompt(sequence, prompt));
                prompt_ctx.request_repaint();
            });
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
                git.execute_network(&review, &action, Some(&auth), Some(progress))
                    .map_err(|e| error_log(&e))
            })();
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
            let _ = sender.send(Event::completed(sequence, result));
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
        let label = match action.operation {
            shovel_core::submodules::Operation::Update => "ActionTitleSubmoduleUpdate",
            shovel_core::submodules::Operation::Sync => "ActionTitleSubmoduleSync",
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
    pub(super) fn submit_repository_action(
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
        let captured = snapshot.clone();
        let helper = self.helper.clone();
        let sender = self.sender.clone();
        let discarded = sender.clone();
        let ctx = ctx.clone();
        let discarded_ctx = ctx.clone();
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
                let result = (|| {
                    progress(shovel_core::branches::Stage::Validating);
                    let result = if let LocalAction::Recovery(action) = &action {
                        git.execute_recovery(&captured, *action, Some(progress))
                    } else if let LocalAction::Stash(action) = &action {
                        git.execute_stash_with_conflict(&captured, action, Some(progress))
                            .map(|(completed, origin)| {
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
                            .prepare_local(&captured, true, &Cancellation::default())
                            .map_err(|e| error_log(&e))?;
                        let auth = (action.operation == shovel_core::submodules::Operation::Update)
                            .then(start_authentication).transpose()?;
                        git.execute_submodule(&prepared, action, auth.as_ref(), Some(progress))
                    } else if let LocalAction::Repository(action) = &action {
                        let auth = action.needs_authentication().then(start_authentication).transpose()?;
                        git.execute_repository_action(&captured, action, auth.as_ref(), Some(progress))
                    } else {
                        let unchanged_refs = !matches!(
                            action,
                            LocalAction::Branch(shovel_core::branches::Action::Checkout { .. })
                        );
                        let prepared = git
                            .prepare_local(&captured, unchanged_refs, &Cancellation::default())
                            .map_err(|e| error_log(&e))?;
                        match &action {
                            LocalAction::Branch(action) => {
                                git.execute_branch(&prepared, action, Some(progress))
                            }
                            LocalAction::History(action) => {
                                git.execute_history(&prepared, action, Some(progress))
                            }
                            LocalAction::Recovery(_)
                            | LocalAction::Stash(_)
                            | LocalAction::Remote(_)
                            | LocalAction::Submodule(_)
                            | LocalAction::Repository(_) => unreachable!(),
                        }
                    };
                    result
                        .map(|mut result| {
                            if let LocalAction::History(action) = &action {
                                result.output = format!(
                                    "{}\n{}",
                                    strings::format(
                                        "HistoryActionTarget",
                                        &[
                                            action.target(),
                                            captured.head.as_deref().unwrap_or_default()
                                        ]
                                    ),
                                    result.output
                                );
                            }
                            result
                        })
                        .map_err(|e| error_log(&e))
                })();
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
                let _ = sender.send(Event::completed(sequence, result));
                ctx.request_repaint();
                outcome
            },
            move |outcome| {
                let _ = discarded.send(Event::Removed(sequence, outcome, None));
                discarded_ctx.request_repaint();
            },
        );
        if accepted {
            self.runs.push(Run {
                background: false,
                sequence,
                request,
                path: snapshot.worktree.clone(),
                label,
                status: text("OperationWaiting"),
                output: String::new(),
                done: false,
                dialog_open: false,
                reopen_commit: None,
                show_failure: false,
            });
        }
        self.trim_finished();
        accepted.then_some(request)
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
                            Stage::Stashing => "ActionTitleStashCreate",
                            Stage::Discarding => "CheckoutDiscard",
                            Stage::Switching => "ActionTitleSwitchBranch",
                            Stage::Reapplying => "ActionTitleStashApply",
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
                        });
                    }
                }
                Event::Completed(id, result) => {
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id) {
                        run.done = true;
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
                                run.show_failure = !succeeded && !awaiting_recovery;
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
                                run.show_failure = true;
                                run.status = text("ActionFailedShort");
                                run.output = error;
                            }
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
                        run.status = text("RustOptionsClosed");
                    }
                }
                Event::Removed(id, outcome, reason) => {
                    self.pending.retain(|p| p.sequence != id);
                    if let Some(run) = self.runs.iter_mut().find(|r| r.sequence == id && !r.done) {
                        run.done = true;
                        run.show_failure = matches!(outcome, Outcome::Failed | Outcome::WorkerFailed);
                        if outcome == Outcome::WorkerFailed {
                            self.refresh_paths.push(run.path.clone());
                        }
                        if let Some(reason) = reason {
                            run.output = text(reason);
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
        self.trim_finished();
        if !self.prompts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        std::mem::take(&mut self.refresh_paths)
    }

    fn trim_finished(&mut self) {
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
        if let Some(run) = self.runs.iter_mut().find(|r| r.request == activity.request) {
            run.show_failure |= !run.done && activity.done && activity.failed;
            run.status = activity.status;
            run.output = crate::activity_output::bounded(activity.output);
            run.done = activity.done;
            run.reopen_commit = activity.reopen_commit;
        } else {
            let sequence = self.next;
            self.next += 1;
            self.runs.push(Run {
                background: false,
                sequence,
                request: activity.request,
                path,
                label: activity.label,
                status: activity.status,
                output: crate::activity_output::bounded(activity.output),
                done: activity.done,
                dialog_open: false,
                reopen_commit: activity.reopen_commit,
                show_failure: activity.done && activity.failed,
            });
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
            background: false,
            sequence,
            request: 0,
            path,
            label: failure.unwrap_or("Commit"),
            status,
            output: crate::activity_output::bounded(network::redact(&output)),
            done: true,
            dialog_open: false,
            reopen_commit: None,
            show_failure: failure.is_some(),
        });
        self.trim_finished();
    }
    /// One background entry at start-up naming the renderer, with the default renderer's error after a fallback.
    pub fn record_graphics(&mut self, status: String, output: String) {
        let sequence = self.next;
        self.next += 1;
        self.runs.push(Run {
            background: true,
            sequence,
            request: 0,
            path: PathBuf::new(),
            label: "ActivityGraphics",
            status,
            output: crate::activity_output::bounded(output),
            done: true,
            dialog_open: false,
            reopen_commit: None,
            show_failure: false,
        });
        self.trim_finished();
    }
    pub fn record_background(&mut self, result: crate::auto_fetch::Finished) {
        let sequence = self.next;
        self.next += 1;
        let status = result.status;
        self.runs.push(Run {
            background: true,
            sequence,
            request: 0,
            path: result.path,
            label: "RustAutomaticFetch",
            status: text(status),
            output: crate::activity_output::bounded(network::redact(&result.output)),
            done: true,
            dialog_open: false,
            reopen_commit: None,
            show_failure: false,
        });
        self.trim_finished();
    }

    #[cfg(test)]
    pub(crate) fn background_count(&self) -> usize {
        self.runs.iter().filter(|run| run.background).count()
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
pub(crate) fn error_log(error: &shovel_core::operation::Error) -> String {
    use shovel_core::{git, operation::Error};
    let status = text(&error.code());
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
