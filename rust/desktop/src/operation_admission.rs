//! Admission: reserving an Activity slot for a toolbar or dialog request before the
//! repository has loaded, then binding it to the loaded snapshot and activating it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RequestKind {
    Network(Kind),
    /// One repository of Fetch all open repositories: a Fetch with its saved options that
    /// skips a repository without remotes and starts when the batch has room.
    FetchAll,
    /// A sidebar Fetch of one remote: it queues behind a Fetch of another remote.
    RemoteFetch,
    Options(Kind),
    NewBranch,
    Sync,
    SyncOptions,
    /// A tag push or remote tag deletion, labelled by its Activity text key.
    Tag(&'static str),
    /// The fetch and read behind the force push review, then the reviewed push.
    ForceReview,
    ForcePush,
}
impl RequestKind {
    fn label(self) -> &'static str {
        match self {
            Self::Network(kind) => kind.key(),
            Self::FetchAll | Self::RemoteFetch => Kind::Fetch.key(),
            Self::Options(Kind::Fetch) => "RustFetchOptions",
            Self::Options(Kind::Pull) => "PullOptions",
            Self::Options(Kind::Push) => "PushOptions",
            Self::NewBranch => "ActionTitleNewBranch",
            Self::Sync => "Sync",
            Self::SyncOptions => "SyncOptions",
            Self::Tag(label) => label,
            Self::ForceReview => "ForcePushReview",
            Self::ForcePush => "ForcePushRun",
        }
    }
    /// The toolbar action this request is: one that waits or runs refuses another.
    fn network(self) -> Option<NetworkAction> {
        match self {
            Self::Network(kind) => Some(kind.into()),
            Self::FetchAll => Some(NetworkAction::Fetch),
            Self::Sync => Some(NetworkAction::Sync),
            _ => None,
        }
    }
    /// It talks to a remote; the dialogs that only collect options do not.
    fn transfers(self) -> bool {
        !matches!(self, Self::Options(_) | Self::NewBranch | Self::SyncOptions)
    }
    fn lane(self) -> Lane {
        match self {
            Self::Network(Kind::Fetch)
            | Self::FetchAll
            | Self::RemoteFetch
            | Self::Options(Kind::Fetch) => Lane::Fetch,
            _ => Lane::Exclusive,
        }
    }
}

pub(super) struct PendingNetwork {
    pub(super) sequence: u64,
    pub(super) request: u64,
    path: PathBuf,
    pub(super) action: RequestKind,
    settings: Settings,
    bound: Option<(String, Option<String>)>,
}

impl Controller {
    fn pending_owner(path: &std::path::Path) -> String {
        format!("initializing:{}", shovel_core::case::path_key(path))
    }

    pub(super) fn reserve_run(
        &mut self,
        action: RequestKind,
        path: &Path,
        owner: (&str, &str),
        key: String,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<(u64, u64)> {
        // A busy Fetch, Pull, Push or Sync ignores a second request from any path (the
        // greyed button, a menu, a shortcut, the sidebar or a dialog opened before it began).
        if action.network().is_some_and(|network| self.busy(network, path)) {
            return None;
        }
        let sequence = self.next;
        self.next += 1;
        let sender = self.sender.clone();
        let repaint = ctx.clone();
        let (request, accepted) = scheduler.reserve(
            owner.0.into(),
            owner.1.into(),
            key,
            action.lane(),
            move |outcome| {
                let _ = sender.send(Event::Removed(sequence, outcome, None));
                repaint.request_repaint();
            },
        );
        if !accepted {
            return None;
        }
        self.runs.push(Run {
            status: text("OperationWaiting"),
            network: action.transfers(),
            ..Run::new(sequence, request, path.to_path_buf(), action.label(), false)
        });
        self.trim_finished();
        self.publish_busy(ctx);
        Some((request, sequence))
    }

    /// The sidebar's Fetch of one remote. It is refused only while a Fetch of the same
    /// remote (or of all remotes) waits or runs here, where its menu item is greyed; a
    /// Fetch of another remote does not stop it, so it queues behind that one.
    pub fn fetch_remote(
        &mut self,
        name: &str,
        snapshot: &Snapshot,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        if self.network_busy().fetch_remote_busy(name, &snapshot.worktree) {
            return None;
        }
        // Exactly this remote: it neither inherits AllRemotes nor replaces the user's
        // remembered toolbar preferences.
        let mut options = Options::load(&Settings::default(), snapshot, Kind::Fetch);
        name.clone_into(&mut options.remote);
        options.explicit = true;
        options.all_remotes = false;
        let common = shovel_core::case::path_key(&snapshot.common_directory);
        let ticket = self.reserve_run(
            RequestKind::RemoteFetch,
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            options.queue_key(snapshot),
            scheduler,
            ctx,
        )?;
        self.activate_network(ticket, options, snapshot, git, scheduler, ctx);
        // The run now names its remote, so the next frame greys only this remote's Fetch.
        self.publish_busy(ctx);
        Some(ticket.0)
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

    pub(super) fn defer(
        &mut self,
        action: RequestKind,
        path: &Path,
        settings: &Settings,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let owner = Self::pending_owner(path);
        let key = match action {
            RequestKind::Network(Kind::Fetch) | RequestKind::FetchAll => {
                // One pending Fetch per repository, from the toolbar or Fetch all.
                use sha2::{Digest, Sha256};
                let saved = serde_json::to_vec(&Options::saved(settings, path, Kind::Fetch))
                    .expect("saved network preferences are JSON");
                format!("Network(Fetch):pending:{:x}", Sha256::digest(saved))
            }
            RequestKind::Network(kind) => {
                use sha2::{Digest, Sha256};
                let saved = serde_json::to_vec(&Options::saved(settings, path, kind))
                    .expect("saved network preferences are JSON");
                format!("{action:?}:pending:{:x}", Sha256::digest(saved))
            }
            RequestKind::Sync => {
                format!("{action:?}:pending:{}", SyncForms::saved_key(settings, path))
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
                let key = match p.action {
                    RequestKind::Network(kind) => {
                        Options::load(&p.settings, snapshot, kind).queue_key(snapshot)
                    }
                    RequestKind::FetchAll => {
                        Options::load(&p.settings, snapshot, Kind::Fetch).queue_key(snapshot)
                    }
                    RequestKind::Sync => SyncForms::load(&p.settings, snapshot).queue_key(snapshot),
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
                    let action = request.action;
                    if action == RequestKind::FetchAll {
                        self.admit_fetch_all(
                            (request.request, request.sequence),
                            Options::load(&request.settings, snapshot, Kind::Fetch),
                            snapshot,
                            git,
                            scheduler,
                            ctx,
                        );
                    } else if let RequestKind::Network(kind) = action {
                        self.activate_network(
                            (request.request, request.sequence),
                            Options::load(&request.settings, snapshot, kind),
                            snapshot,
                            git.clone(),
                            scheduler,
                            ctx,
                        );
                    } else if action == RequestKind::Sync {
                        self.activate_sync(
                            (request.request, request.sequence),
                            SyncForms::load(&request.settings, snapshot),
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
                                sync: (action == RequestKind::SyncOptions)
                                    .then(|| SyncForms::load(&request.settings, &snapshot)),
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
}
