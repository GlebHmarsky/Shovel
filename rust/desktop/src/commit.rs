//! Repository-owned Local Changes state shared by the workspace and native window.
use crate::strings::{self, text};
use eframe::egui;
pub(crate) use queue::{FailedCommit, OwnedActivity};
use conflict_routing::Leave;
use shovel_core::{
    drafts,
    git::Git,
    identity::{self, Identity},
    network::Target,
    process::Cancellation,
    scheduler::{Lane, Outcome, Scheduler},
    working::{self, Action, Change, Context, Group},
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

enum Event {
    /// A scan's result, the displayed file it found removed, and for a read of named paths
    /// alone (see [`Editor::refresh_touched`]) those paths.
    Loaded(u64, Box<Result<Context, working::Error>>, Option<String>, Option<BTreeSet<String>>),
    Diff(u64, Result<shovel_core::diff::FileDiff, working::Error>),
    DraftLoaded {
        retry: bool,
        result: Result<(Identity, Result<drafts::Snapshot, drafts::Error>), drafts::Error>,
    },
    DraftSaved(u64, Result<drafts::Snapshot, String>),
    DraftCopied(u64, std::io::Result<Option<PathBuf>>),
    /// Amend's view, read for this HEAD and index stamp (see `commit_amend`).
    AmendLoaded(amend::Key, Result<Arc<working::AmendView>, working::Error>),
    WorkingStarted(u64),
    WorkingPushing(u64),
    WorkingOutput(u64, Arc<crate::activity_output::OutputStream>),
    WorkingCompleted(u64, Box<queue::WorkingResult>),
    WorkingRemoved(u64, Outcome),
    Removed,
    FileStarted(file_menu::FileAction),
    PatchPicked(file_menu::Selection, Option<PathBuf>),
    PatchStarted,
    ShellCompleted(Result<bool, &'static str>),
    PatchCompleted(Result<usize, shovel_core::operation::Error>),
    FileCompleted(
        file_menu::FileAction,
        Box<Result<shovel_core::files::Completed, shovel_core::operation::Error>>,
    ),
}
pub struct Editor {
    pub(super) read_workers: crate::read_workers::Workers,
    pub path: PathBuf,
    pub open: bool,
    pub inline: bool,
    /// The snapshot the file lists draw: the real one, or while Stage, Unstage or Discard
    /// requests are pending, the real one with their rows already moved (`optimistic`).
    pub context: Option<Arc<Context>>,
    /// The real snapshot while `context` shows pending changes; `None` when they are the same.
    verified: Option<Arc<Context>>,
    optimistic: Vec<optimistic::Pending>,
    /// The workspace's last known rows, drawn until the first read (see [`Self::seed_preview`]).
    preview_rows: Option<Arc<[Change]>>,
    /// Since when `preview_rows` have been drawn, to dim them only after a lasting read.
    preview_since: Option<Instant>,
    pub failed_commit: bool,
    pub failed_operation: Option<&'static str>,
    /// Commit and Sync committed here: the workspace runs Sync (`take_sync_request`).
    sync_request: Option<shovel_core::git::Snapshot>,
    pub status: Option<String>,
    pub output: String,
    pub busy: bool,
    queue: queue::Queue,
    pub size: egui::Vec2,
    geometry: crate::window_geometry::Geometry,
    files_width: f32,
    /// The Unstaged list's share of the height both file lists split, set by dragging the
    /// Staged header.
    unstaged_share: f32,
    /// Height of the commit message panel in the last frame.
    pub(super) message_height: f32,
    /// The message block's height, set by dragging its top edge and saved; `None` until
    /// then, for the default height.
    message_area: Option<f32>,
    pub external_merge_tool: shovel_core::conflicts::ToolSettings,
    stash_conflict: Option<Arc<shovel_core::stashes::ConflictOrigin>>,
    git: Arc<Git>,
    scheduler: Scheduler,
    store: drafts::Store,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    initialized: bool,
    loading: bool,
    scan_cancel: Cancellation,
    /// When the current scan started, for [`Self::pause_gate`].
    scan_started: Instant,
    /// Holds back a scan that found a paused sequence while Shovel's own run passes
    /// through it (a clean Sync rebase), as History does.
    pause_gate: crate::recovery_ui::PauseGate,
    snapshot_error: Option<String>,
    /// A full read is due.
    refresh_pending: bool,
    /// Worktree notifications named only these paths (or the index) since the last read.
    refresh_paths: Option<crate::repository_watch::Touched>,
    /// A repository watch covers this worktree, so notifications report every change.
    watched: bool,
    /// A scan was applied while a request was pending: its result may predate that scan.
    scanned_during_work: bool,
    /// The paths a targeted read covered, while its result is applied.
    targeted_scope: Option<BTreeSet<String>>,
    generation: u64,
    diff_generation: u64,
    diff_cancel: Cancellation,
    selection: BTreeSet<(Group, String)>,
    selection_anchor: Option<(Group, String)>,
    focused: Option<Change>,
    diff: Option<shovel_core::diff::FileDiff>,
    displayed_file: Option<(Group, String)>,
    diff_current: bool,
    diff_view: crate::diff_view::View,
    diff_error: Option<String>,
    draft: drafts::Text,
    pub(super) owner_fingerprint: Option<String>,
    /// Directories a history read just confirmed; the next scan reuses them
    /// instead of starting its own `rev-parse` (see `Git::working_copy_verified`).
    pub(super) verified_directories: Option<shovel_core::git::Snapshot>,
    identity: Option<Identity>,
    revision: Option<String>,
    draft_revision_known: bool,
    draft_loaded: bool,
    draft_sequence: u64,
    draft_dirty: bool,
    draft_saving: bool,
    draft_copying: bool,
    draft_error: Option<String>,
    draft_saved_at: Instant,
    recovery_id: String,
    amend: bool,
    /// Amend's view of the last commit, which Staged shows while Amend is ticked.
    amend_view: Option<Arc<working::AmendView>>,
    /// What `amend_view` was last asked for.
    amend_read: Option<amend::Key>,
    /// The user's own draft while Amend shows the last commit's message; saved, and given back on untick.
    amend_draft: Option<drafts::Text>,
    /// Amend's Unstage requests not yet finished, and finished ones whose rows stay moved
    /// until the view of the new index arrives.
    amend_unstaging: BTreeSet<u64>,
    amend_holding: BTreeSet<u64>,
    pub(crate) authentication: Option<crate::operations::ExternalAuthentication>,
    /// The header and Activity's board, which reads a discard's Git LFS download progress.
    pub(crate) progress: Option<crate::header_status::Board>,
    /// A discard's Activity entry, and whether it changed since Activity last took it.
    file_activity: Option<(OwnedActivity, bool)>,
    refresh_history: bool,
    conflict: Option<crate::conflict::Pane>,
    reveal_conflict: bool,
    continue_request: Option<Arc<Context>>,
    /// The footer drew Continue for the paused sequence and has seen no conflict since:
    /// it stays drawn, disabled, while Local Changes is read again.
    continue_shown: bool,
    /// Since when the footer's Continue has been rechecked (see `recovery_ui::checking_waited`).
    continue_checking: Option<Instant>,
    /// Since when the shown diff has not been confirmed current (see `recovery_ui::checking_waited`).
    diff_stale_since: Option<Instant>,
    /// A line action clicked while the diff was briefly being read again; it runs once the
    /// re-read diff matches and the action is allowed (see `line_actions`).
    held_line: Option<crate::diff_view::LineCommand>,
    operation_output: String,
    /// Why the last Commit (or its push) or a stash of these files failed, shown under the
    /// diff above `operation_output`.
    operation_error: Option<String>,
    /// Shovel's own stash push in this worktree (see `stash_hold`).
    stash_hold: Option<stash_hold::Hold>,
    /// The author name and email Git records, as last read for a commit's History row.
    author: Arc<Mutex<Option<(String, String)>>>,
    leave: Option<Leave>,
    exit_cancelled: bool,
    file_menu: Option<file_menu::Menu>,
    file_confirmation: Option<file_menu::Confirmation>,
    line_discard: Option<diff_pane::LineDiscard>,
    diff_deferred: bool,
    files_focus: Option<egui::Id>,
    /// The file panes' view mode, filter, collapsed folders and cached rows.
    file_view: file_filter::State,
    /// The recent-messages list also shows commits made through Shovel in other
    /// repositories (its saved checkbox), and whether the checkbox changed it since the
    /// workspace last took it.
    recent_all_repositories: (bool, bool),
    /// Settings → Local Changes: keep text typed and then cleared as a recent message.
    recent_keep_typed: bool,
    patch_picking: bool,
    shell_launcher: crate::file_shell::Launcher,
    pub(super) inspector: Option<crate::file_history::Inspector>,
    pub(super) additional_inspectors: Vec<crate::file_history::Inspector>,
    patch_picker: Arc<dyn Fn(rfd::FileDialog) -> Option<PathBuf> + Send + Sync>,
}
impl Editor {
    pub fn apply_preferences(&mut self, settings: &shovel_core::settings::Settings) {
        self.diff_view.side_by_side = settings
            .get("DiffSideBySide")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        self.diff_view.font_size = settings
            .get("DiffFontSize")
            .and_then(|v| v.as_f64())
            .unwrap_or(12.) as f32;
        self.external_merge_tool = settings
            // Repository settings may choose this repository's own tool.
            .effective(Some(&self.path), "ExternalMergeTool")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if let Some(pane) = &mut self.conflict {
            pane.update_saved_tool(self.external_merge_tool.clone());
        }
        self.apply_file_view(settings);
        self.recent_all_repositories.0 = settings.commit_recent_all_repositories();
        self.recent_keep_typed = settings.commit_keep_typed();
    }

    pub fn new(path: PathBuf, git: Arc<Git>, scheduler: Scheduler, store: drafts::Store) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            read_workers: Default::default(),
            path,
            open: true,
            inline: false,
            context: None,
            verified: None,
            optimistic: Vec::new(),
            preview_rows: None,
            preview_since: None,
            failed_commit: false,
            failed_operation: None,
            sync_request: None,
            status: None,
            output: String::new(),
            busy: false,
            queue: queue::Queue::default(),
            size: egui::vec2(1200., 800.),
            geometry: Default::default(),
            files_width: 380.,
            unstaged_share: 0.5,
            message_height: 0.,
            message_area: None,
            external_merge_tool: Default::default(),
            stash_conflict: None,
            git,
            scheduler,
            store,
            sender,
            receiver,
            initialized: false,
            loading: false,
            scan_cancel: Cancellation::default(),
            scan_started: Instant::now(),
            pause_gate: Default::default(),
            snapshot_error: None,
            refresh_pending: false,
            refresh_paths: None,
            watched: false,
            scanned_during_work: false,
            targeted_scope: None,
            generation: 0,
            diff_generation: 0,
            diff_cancel: Cancellation::default(),
            selection: BTreeSet::new(),
            selection_anchor: None,
            focused: None,
            diff: None,
            displayed_file: None,
            diff_current: false,
            diff_view: crate::diff_view::View::default(),
            diff_error: None,
            draft: drafts::Text::default(),
            identity: None,
            owner_fingerprint: None,
            verified_directories: None,
            revision: None,
            draft_revision_known: false,
            draft_loaded: false,
            draft_sequence: 0,
            draft_dirty: false,
            draft_saving: false,
            draft_copying: false,
            draft_error: None,
            draft_saved_at: Instant::now(),
            recovery_id: uuid::Uuid::new_v4().simple().to_string(),
            amend: false,
            amend_view: None,
            amend_read: None,
            amend_draft: None,
            amend_unstaging: BTreeSet::new(),
            amend_holding: BTreeSet::new(),
            authentication: None,
            progress: None,
            file_activity: None,
            refresh_history: false,
            conflict: None,
            reveal_conflict: false,
            continue_request: None,
            continue_shown: false,
            continue_checking: None,
            diff_stale_since: None,
            held_line: None,
            operation_output: String::new(),
            operation_error: None,
            stash_hold: None,
            author: Arc::default(),
            leave: None,
            exit_cancelled: false,
            file_menu: None,
            file_confirmation: None,
            line_discard: None,
            diff_deferred: false,
            files_focus: None,
            file_view: Default::default(),
            recent_all_repositories: (false, false),
            recent_keep_typed: false,
            patch_picking: false,
            shell_launcher: Arc::new(crate::file_shell::launch),
            inspector: None,
            additional_inspectors: Vec::new(),
            patch_picker: Arc::new(|dialog| dialog.save_file()),
        }
    }
    pub fn can_retire(&self) -> bool {
        !self.open
            && !self.loading
            && !self.blocks_exit()
            && !self.has_prompt()
            && !self.inspector.as_ref().is_some_and(|v| v.open || v.busy)
            && !self.additional_inspectors.iter().any(|v| v.open || v.busy)
    }
    pub fn current_context(&self) -> Option<&Context> {
        self.context
            .as_deref()
            .filter(|_| self.snapshot_error.is_none())
    }
    /// Draws the workspace's last known rows until this editor's own read arrives; they are
    /// display only (see [`Self::working_ready`]).
    pub(super) fn seed_preview(&mut self, rows: Arc<[Change]>) {
        if self.context.is_none() && self.snapshot_error.is_none() {
            self.preview_rows = Some(rows);
        }
    }

    #[cfg(test)]
    pub(super) fn presented(&self) -> bool {
        self.initialized && self.open
    }
    pub(super) fn matches_owner(&self, expected: Option<&str>) -> bool {
        expected.is_none_or(|expected| {
            self.owner_fingerprint
                .as_deref()
                .is_none_or(|owner| owner == expected)
                || self
                    .identity
                    .as_ref()
                    .is_some_and(|live| live.matches_recorded_fingerprint(expected))
        })
    }
    pub(super) fn accept_identity(&mut self, identity: &Identity) -> bool {
        if self
            .owner_fingerprint
            .as_deref()
            .is_some_and(|owner| !identity.matches_recorded_fingerprint(owner))
        {
            self.block_repository(&text("IdentityChanged"));
            return false;
        }
        self.owner_fingerprint = Some(identity.fingerprint.clone());
        true
    }
    pub(super) fn block_repository(&mut self, reason: &str) {
        self.snapshot_error = Some(reason.to_owned());
        self.generation += 1;
        self.diff_generation += 1;
        self.scan_cancel.cancel();
        self.diff_cancel.cancel();
        self.diff_current = false;
        self.preview_rows = None;
        self.loading = false;
        self.refresh_pending = false;
        self.diff_deferred = false;
        self.file_confirmation = None;
        self.line_discard = None;
        self.file_menu = None;
    }
    pub(super) fn detach_replaced(&mut self) {
        self.inline = false;
        self.open |= self.draft_dirty || self.unsaved_conflict();
    }
    pub fn activate(&mut self) {
        self.open = true;
    }
    pub fn hide(&mut self, ctx: &egui::Context) {
        self.finish_leave(Leave::Close, ctx);
    }
    pub(super) fn suspend(&mut self, ctx: &egui::Context) {
        self.files_focus = None;
        self.file_menu = None;
        self.line_discard = None;
        if let Some(pane) = &mut self.conflict {
            pane.pause();
        }
        self.open = false;
        self.flush(ctx);
    }
    /// Gives back the diff and image previews of a hidden editor whose tab was
    /// left; the focused file reads its diff again when the editor reopens. An
    /// editor with work, a prompt or a conflict resolver keeps everything.
    pub(super) fn release_diff(&mut self) -> bool {
        if !self.can_retire() || self.conflict.is_some() || self.diff.is_none() {
            return false;
        }
        self.diff_cancel.cancel();
        self.diff_generation += 1;
        self.diff = None;
        self.displayed_file = None;
        self.diff_current = false;
        self.diff_view.selection.clear();
        self.diff_view.images.clear();
        self.diff_deferred = self.focused.is_some();
        true
    }
    pub fn has_prompt(&self) -> bool {
        self.leave.is_some()
            || self.file_confirmation.is_some()
            || self.line_discard.is_some()
    }
    /// The workspace saw this worktree change, also when a run's result arrived: scans
    /// started from now on follow that run (see [`crate::recovery_ui::PauseGate`]).
    pub fn external_changed(&mut self) {
        self.refresh_pending = true;
        self.pause_gate.run_ended(Instant::now());
    }
    /// Worktree notifications named `touched`: only those paths are read again when that
    /// provably equals a full read (`Git::refresh_paths`); otherwise this is a full read.
    pub fn external_paths(&mut self, touched: crate::repository_watch::Touched) {
        if touched.unknown {
            self.external_changed();
            return;
        }
        if !touched.index && touched.paths.is_empty() {
            return;
        }
        self.refresh_paths.get_or_insert_default().merge(touched);
        if self.refresh_paths.as_ref().is_some_and(|t| t.unknown) {
            self.refresh_paths = None;
            self.refresh_pending = true;
        }
        self.pause_gate.run_ended(Instant::now());
    }
    pub fn set_watched(&mut self, watched: bool) {
        self.watched = watched;
    }
    pub fn watched(&self) -> bool {
        self.watched
    }
    /// Whether a request's result that re-read only its own paths still needs a full read
    /// for the other rows: without a watch, or when a scan landed while it was pending.
    pub(super) fn needs_full_read(&self, partial: bool) -> bool {
        partial && (!self.watched || self.scanned_during_work)
    }
    pub fn blocks_exit(&self) -> bool {
        (self.initialized && !self.draft_loaded)
            || self.draft_dirty
            || self.draft_saving
            || self.action_busy()
            || self.unsaved_conflict()
    }
    /// Reading the working copy's status: housekeeping, shown beside the header's project name.
    pub fn reading(&self) -> bool {
        self.loading
    }
    pub fn native_picker_open(&self) -> bool {
        self.patch_picking || self.draft_copying
    }
    pub fn picker_notice(&self) -> Option<String> {
        self.native_picker_open().then(|| {
            text(if self.draft_copying {
                "CommitDraftCopyChoosing"
            } else {
                "RustPatchChooserOpen"
            })
        })
    }
    fn action_busy(&self) -> bool {
        self.busy
            || self.native_picker_open()
            || self.conflict.as_ref().is_some_and(|pane| pane.mutating)
    }
    /// Tests read the editor's own progress; the header shows its owned Activity runs instead.
    #[cfg(test)]
    pub fn progress(&self) -> Option<String> {
        if self.busy {
            Some(
                self.status
                    .clone()
                    .unwrap_or_else(|| text("OperationWaiting")),
            )
        } else if let Some(pane) = self.conflict.as_ref().filter(|pane| pane.mutating) {
            Some(pane.status.clone())
        } else if self.loading {
            Some(text("CommitReadingChanges"))
        } else {
            None
        }
    }

    fn initialize(&mut self, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        self.initialized = true;
        self.refresh(ctx);
        self.load_draft(ctx, false);
    }

    pub(super) fn request_refresh(&mut self, ctx: &egui::Context) {
        if self.draft_loaded
            && self.draft_error.is_some()
            && !self.draft_saving
            && !self.action_busy()
            && !self.read_workers.stopping()
        {
            self.load_draft(ctx, true);
        }
        self.refresh(ctx);
    }
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        if self.loading || self.action_busy() || self.stash_running() {
            self.refresh_pending = true;
            return;
        }
        self.refresh_pending = false;
        self.refresh_paths = None;
        self.loading = true;
        self.scan_cancel.cancel();
        self.scan_cancel = Cancellation::default();
        self.generation += 1;
        self.scan_started = Instant::now();
        let generation = self.generation;
        let git = self.git.clone();
        let path = self.path.clone();
        let displayed = self.displayed_file.as_ref().map(|(_, path)| path.clone());
        let previous = self.real_context().cloned();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let cancel = self.scan_cancel.clone();
        let verified = self.verified_directories.take();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&path);
            let git = git.as_ref().clone().with_foreground_reads(true);
            let result =
                git.working_copy_verified(&path, verified.as_ref(), previous.as_deref(), &cancel);
            let removed = removed_file(&result, displayed);
            let _ = tx.send(Event::Loaded(generation, Box::new(result), removed, None));
            ctx.request_repaint();
        });
    }
    /// Reads the rows of the paths notifications named, falling back to a full read.
    fn refresh_touched(&mut self, touched: crate::repository_watch::Touched, ctx: &egui::Context) {
        let Some(previous) = self.real_context().cloned() else {
            self.refresh(ctx);
            return;
        };
        if self.read_workers.stopping() {
            return;
        }
        self.loading = true;
        self.scan_cancel.cancel();
        self.scan_cancel = Cancellation::default();
        self.generation += 1;
        self.scan_started = Instant::now();
        let generation = self.generation;
        let git = self.git.clone();
        let path = self.path.clone();
        let displayed = self.displayed_file.as_ref().map(|(_, path)| path.clone());
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let cancel = self.scan_cancel.clone();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&path);
            let git = git.as_ref().clone().with_foreground_reads(true);
            let (result, scope) = match git.refresh_paths(&previous, &touched.paths, &cancel) {
                Ok(Some(context)) => (Ok(context), Some(touched.paths)),
                _ => (git.working_copy_after(&path, Some(&previous), &cancel), None),
            };
            let removed = removed_file(&result, displayed);
            let _ = tx.send(Event::Loaded(generation, Box::new(result), removed, scope));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if let Some(fingerprint) = self.owner_fingerprint.as_deref() {
            let running =
                crate::recovery_ui::own_run(&self.scheduler.active_records(), fingerprint);
            self.pause_gate.observe(running, Instant::now());
        }
        self.observe_stash();
        while let Ok(event) = self.receiver.try_recv() {
            if matches!(
                event,
                Event::WorkingCompleted(..)
                    | Event::WorkingRemoved(..)
                    | Event::FileCompleted(..)
                    | Event::PatchCompleted(..)
                    | Event::Removed
            ) {
                // This editor's own work ended: its next scan shows the outcome at once.
                self.pause_gate.run_ended(Instant::now());
            }
            match event {
                Event::Loaded(generation, result, removed, scope) if generation == self.generation => {
                    self.loading = false;
                    // A full read that changes arrived during is read again in full, as before;
                    // paths named during a targeted read are read on top of its result.
                    if self.refresh_pending || scope.is_none() && self.refresh_paths.is_some() {
                        self.refresh_pending = true;
                        continue;
                    }
                    match *result {
                        Ok(context) => {
                            if !self.admit_scan(&context) {
                                // Kept as if interrupted; repeated below once it can be believed.
                                continue;
                            }
                            self.scanned_during_work |= self.busy || self.has_working_queue();
                            self.targeted_scope = scope;
                            self.apply(context, ctx);
                            self.targeted_scope = None;
                            if self.displayed_file.as_ref().is_some_and(|(_, path)| {
                                removed.as_ref() == Some(path)
                            })
                                && self.snapshot_error.is_none()
                            {
                                self.diff = None;
                                self.displayed_file = None;
                            }
                        }
                        Err(error) => self.snapshot_error = Some(error_text(error)),
                    }
                }
                Event::Diff(generation, result) if generation == self.diff_generation => {
                    match result {
                        Ok(diff) => {
                            let file = self
                                .focused
                                .as_ref()
                                .map(|entry| (entry.group, entry.path.clone()));
                            // Selected lines survive a refresh only while they still mean the same.
                            if self.displayed_file != file
                                || self.diff.as_ref().is_none_or(|old| old.lines != diff.lines)
                            {
                                self.diff_view.selection.clear();
                            }
                            self.diff = Some(diff);
                            self.displayed_file = file;
                            self.diff_current = true;
                        }
                        Err(error) => self.diff_error = Some(error_text(error)),
                    }
                }
                Event::DraftLoaded { retry, result } => self.loaded_draft(retry, result),
                Event::DraftSaved(sequence, result) => self.saved_draft(sequence, result),
                Event::DraftCopied(sequence, result) => self.copied_draft(sequence, result),
                Event::AmendLoaded(key, result) => self.amend_loaded(key, result, ctx),
                Event::WorkingStarted(id) => self.working_started(id),
                Event::WorkingPushing(id) => self.working_pushing(id),
                Event::WorkingOutput(id, stream) => self.working_output(id, &stream.take_pending()),
                Event::WorkingCompleted(id, result) => self.working_completed(id, *result, ctx),
                Event::WorkingRemoved(id, outcome) => self.working_removed(id, outcome, ctx),
                Event::FileStarted(action) => {
                    self.status = Some(text(action.phase()));
                    self.update_file_activity(|activity| activity.status = text(action.phase()));
                }
                Event::FileCompleted(action, result) => self.file_completed(action, *result, ctx),
                Event::PatchPicked(selected, target) => self.patch_picked(selected, target, ctx),
                Event::PatchStarted => self.status = Some(text("FilePatchWriting")),
                Event::ShellCompleted(result) => self.shell_completed(result),
                Event::PatchCompleted(result) => self.patch_completed(result, ctx),
                Event::Removed => {
                    self.busy = false;
                    self.end_optimistic(optimistic::Owner::File, ctx);
                    self.status = Some(text("ActionStoppedShort"));
                    self.update_file_activity(|activity| {
                        activity.status = text("ActionStoppedShort");
                        activity.done = true;
                    });
                }
                _ => {}
            }
        }
        if let Some(refresh) = self.conflict.as_mut().and_then(|pane| pane.poll(ctx)) {
            // The resolver's own write ended. Its re-read cannot find a new pause: a
            // conflict is only resolved inside one, or after a stash, which has none.
            self.pause_gate.run_ended(Instant::now());
            self.failed_operation = refresh.failed.then_some("ConflictResolving");
            self.status = Some(refresh.status);
            self.output = refresh.output;
            self.operation_output = self.output.clone();
            self.refresh_history = true;
            if let Some(result) = refresh.context {
                match result {
                    Ok(context) => {
                        self.apply(context, ctx);
                    }
                    Err(error) => self.failed_reinspection(error),
                }
            }
        }
        if self.can_flush_draft() {
            let remaining =
                Duration::from_millis(400).saturating_sub(self.draft_saved_at.elapsed());
            if remaining.is_zero() {
                self.flush(ctx);
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        match self.pause_gate.retry(Instant::now()) {
            // Not while a scan runs: a pending refresh would drop that scan's result.
            Some(due) if due.is_zero() => self.refresh_pending |= !self.loading,
            Some(due) => ctx.request_repaint_after(due),
            None => {}
        }
        if (self.refresh_pending || self.refresh_paths.is_some())
            && self.open
            && self.initialized
            && !self.loading
            && !self.action_busy()
            && !self.stash_running()
        {
            match self.refresh_paths.take() {
                Some(touched) if !self.refresh_pending => self.refresh_touched(touched, ctx),
                _ => self.refresh(ctx),
            }
        }
        if self.diff_deferred
            && self.open
            && self.file_menu.is_none()
            && self.file_confirmation.is_none()
            && self.line_discard.is_none()
            && self.leave.is_none()
            && !self.action_busy()
            && self.current_context().is_some()
            && let Some(entry) = self.focused.clone()
        {
            self.show_diff(entry, ctx);
        }
        if self.reveal_conflict
            && self.open
            && self.working_ready()
            && !self.loading
            && !self.refresh_pending
        {
            self.reveal_conflict = false;
            if let Some(context) = &self.context
                && self
                    .focused
                    .as_ref()
                    .is_none_or(|entry| entry.group != Group::Conflicted)
                && let Some(entry) = context.group(Group::Conflicted).first().cloned()
            {
                self.request_leave(
                    Leave::Select {
                        selection: BTreeSet::from([(entry.group, entry.path.clone())]),
                        entry: Box::new(entry.clone()),
                        move_anchor: true,
                        stage: false,
                    },
                    ctx,
                );
            }
        }
        self.sync_amend(ctx);
        std::mem::take(&mut self.refresh_history)
    }
    fn failed_reinspection(&mut self, detail: String) {
        self.status = Some(match self.status.take() {
            Some(outcome) => format!("{outcome}\n{detail}"),
            None => detail.clone(),
        });
        self.snapshot_error = Some(detail);
    }
    /// Whether a scan may replace the shown context: not one that found a paused
    /// sequence the shown one lacked while Shovel's own run passes through it.
    fn admit_scan(&mut self, context: &Context) -> bool {
        let paused = !context.repository.operations.is_empty()
            && self
                .context
                .as_ref()
                .is_some_and(|shown| shown.repository.operations.is_empty());
        let running = crate::recovery_ui::own_run(
            &self.scheduler.active_records(),
            &context.repository.identity.fingerprint,
        );
        self.pause_gate.admit(self.scan_started, paused, running)
    }
    /// Shows a newer real snapshot; false when it belongs to another repository.
    fn apply(&mut self, context: Context, ctx: &egui::Context) -> bool {
        if !self.accept_identity(&context.repository.identity) {
            return false;
        }
        self.snapshot_error = None;
        self.settle_stash(&context);
        let context = Arc::new(context);
        if self.verified.is_some() {
            // Pending changes stay drawn on top of each newer real snapshot.
            self.verified = Some(context);
            self.redisplay(ctx);
        } else {
            self.show_context(context, ctx);
        }
        true
    }
    /// Draws `context`, keeping the selection and focus on rows that are still in their list.
    fn show_context(&mut self, context: Arc<Context>, ctx: &egui::Context) {
        let resolved_path = self
            .conflict
            .as_ref()
            .filter(|p| p.resolved)
            .map(|p| p.path.clone());
        if resolved_path.is_some() {
            self.conflict = None;
        }
        // A row stays while its path is still in the same list. Staging or unstaging a whole
        // file moves it to the other list, which it does not follow; a resolved conflict does.
        let mode = self.file_view.mode;
        let previous_selection = self.selection.clone();
        let matching_row = |group, path: &str| {
            context.change(group, path).or_else(|| {
                [
                    Group::Conflicted,
                    Group::Unstaged,
                    Group::Untracked,
                    Group::Staged,
                ]
                .into_iter()
                .filter(|&other| {
                    list_of(mode, other) == list_of(mode, group)
                        || resolved_path.as_deref() == Some(path)
                })
                .find_map(|other| context.change(other, path))
            })
        };
        self.selection = std::mem::take(&mut self.selection)
            .into_iter()
            .filter_map(|(group, path)| matching_row(group, &path).map(|entry| (entry.group, path)))
            .collect();
        self.selection_anchor = self.selection_anchor.take().and_then(|(group, path)| {
            matching_row(group, &path).map(|entry| (entry.group, path))
        });
        let kept = self
            .focused
            .as_ref()
            .and_then(|old| matching_row(old.group, &old.path))
            .cloned();
        // The focused file left its list: another file takes its place (see `next_focus`).
        let moved = if kept.is_none() && self.focused.is_some() {
            self.next_focus(&context, &previous_selection)
        } else {
            None
        };
        let moved_focus = moved.is_some();
        // The displayed file now has rows in a list it had none in: staged or unstaged,
        // not discarded or committed.
        let moved_side = moved_focus
            && self.displayed_file.as_ref().is_some_and(|(_, path)| {
                self.moving(path)
                    || [Group::Unstaged, Group::Untracked, Group::Staged].into_iter().any(|group| {
                        context.change(group, path).is_some()
                            && self.context.as_ref().is_some_and(|old| old.change(group, path).is_none())
                    })
            });
        let focus = kept.or(moved);
        // A resolved conflict must not reveal the previous comparison behind its resolver.
        if self.focused.as_ref().is_some_and(|entry| {
            entry.group == Group::Conflicted && context.change(Group::Conflicted, &entry.path).is_none()
        }) || self.displayed_file.as_ref().is_some_and(|(group, path)| {
            *group == Group::Conflicted && context.change(Group::Conflicted, path).is_none()
        }) {
            self.diff = None;
            self.displayed_file = None;
        }
        self.context = Some(context);
        self.preview_rows = None;
        // Keep edited text even when an external operation removes this conflict.
        // The captured preview cannot execute against the changed index/state.
        if self.conflict.as_ref().is_some_and(|pane| {
            !pane.unsaved()
                && !pane.mutating
                && focus.as_ref().is_none_or(|entry| entry.group != Group::Conflicted)
        }) {
            self.conflict = None;
        }
        if let Some(pane) = &mut self.conflict {
            pane.observe(self.context.as_ref().unwrap());
            return;
        }
        if let Some(focus) = focus {
            if resolved_path.as_ref() == Some(&focus.path) {
                self.selection.insert((focus.group, focus.path.clone()));
            }
            // A read of other paths with the index unchanged cannot change this file's diff.
            let unchanged = !moved_focus
                && self.diff_current
                && self.focused.as_ref() == Some(&focus)
                && self.displayed_file.as_ref().is_some_and(|(group, path)| *group == focus.group && *path == focus.path)
                && self.targeted_scope.as_ref().is_some_and(|paths| {
                    let path = focus.path.to_lowercase();
                    focus.original.is_none()
                        && !paths.iter().any(|p| {
                            let p = p.to_lowercase();
                            path == p || path.starts_with(&format!("{p}/"))
                        })
                });
            if unchanged {
                return;
            }
            if moved_focus {
                let key = (focus.group, focus.path.clone());
                self.selection = BTreeSet::from([key.clone()]);
                self.selection_anchor = Some(key);
                // A discarded, committed or cleaned file's changes are gone: never show them
                // under the new focus. A staged or unstaged one still exists on the other
                // side, so its diff stays until the next file's diff arrives (it may wait
                // for the stage to finish).
                if !moved_side {
                    self.clear_diff();
                }
            }
            self.show_diff(focus, ctx);
        } else {
            self.focused = None;
            self.diff_cancel.cancel();
            self.diff_generation += 1;
            self.diff_current = false;
            self.diff_deferred = false;
            self.diff_error = None;
            // Nothing is focused: the diff pane shows its empty state at once.
            self.clear_diff();
        }
    }
    fn clear_diff(&mut self) {
        self.diff = None;
        self.displayed_file = None;
        self.diff_view.selection.clear();
    }
    /// Where the focus goes when the focused file leaves its list (Stage, Unstage, Discard,
    /// Commit, an outside change): the file after the last selected one that left, or the one
    /// before when none is below; once that list is empty, the first file that left as it now
    /// appears in the other list (Unstaged <-> Staged), so its diff stays on screen. A
    /// discarded file has no other side to move to: its remaining staged rows come first.
    /// `None` only when neither list offers a row.
    fn next_focus(&self, context: &Context, selected: &BTreeSet<(Group, String)>) -> Option<Change> {
        let focus = self.focused.as_ref()?;
        let mode = self.file_view.mode;
        let (after, left) = self.focus_neighbours(context, selected);
        let same = || after.iter().find_map(|(group, path)| context.change(*group, path));
        let other = || {
            left.iter().find_map(|path| {
                [Group::Unstaged, Group::Untracked, Group::Staged]
                    .into_iter()
                    .filter(|&group| list_of(mode, group) != list_of(mode, focus.group))
                    .find_map(|group| context.change(group, path))
            })
        };
        if self.discarding(&focus.path) {
            other().or_else(same)
        } else {
            same().or_else(other)
        }
        .cloned()
    }
    /// The focused file's list as drawn, split around the selected files that left it: the
    /// rest nearest first (those below the last one that left, then those above it from the
    /// closest up), and the paths that left in drawn order.
    fn focus_neighbours(
        &self,
        context: &Context,
        selected: &BTreeSet<(Group, String)>,
    ) -> (Vec<(Group, String)>, Vec<String>) {
        let Some(focus) = &self.focused else {
            return Default::default();
        };
        let mode = self.file_view.mode;
        let around = |entries: &[Change], panes: &[file_tree::PaneModel]| {
            panes.iter().find_map(|pane| {
                let files = pane.files().map(|entry| &entries[entry]).collect::<Vec<_>>();
                files.iter().position(|entry| entry.group == focus.group && entry.path == focus.path)?;
                // A selected row left when no row of its path stays in this list.
                let left = |entry: &Change| {
                    (selected.contains(&(entry.group, entry.path.clone()))
                        || (entry.group == focus.group && entry.path == focus.path))
                        && !context.entries.iter().any(|row| {
                            row.path == entry.path && list_of(mode, row.group) == list_of(mode, entry.group)
                        })
                };
                let last = files.iter().rposition(|entry| left(entry))?;
                Some((
                    files[last + 1..]
                        .iter()
                        .chain(files[..last].iter().rev())
                        .map(|entry| (entry.group, entry.path.clone()))
                        .collect::<Vec<_>>(),
                    files.iter().filter(|entry| left(entry)).map(|entry| entry.path.clone()).collect(),
                ))
            })
        };
        if let Some(rows) = &self.file_view.rows
            && let Some(found) = around(rows.entries(), &rows.panes)
        {
            return found;
        }
        // Rows not drawn for this snapshot (a hidden editor): lay its lists out once.
        let Some(shown) = &self.context else {
            return Default::default();
        };
        let entries = &shown.entries;
        let panes = file_tree::build(entries, self.file_view.mode, &|entry| {
            self.file_view.shows(&entries[entry].path)
        });
        around(entries, &panes).unwrap_or_default()
    }
    fn stage(&mut self, unstage: bool, all: bool, ctx: &egui::Context) {
        let Some(context) = &self.context else {
            return;
        };
        let entries = if all {
            file_list::FileList::new(Some(context), unstage)
                .stageable(unstage)
                .filter(|entry| self.file_view.shows(&entry.path))
                .cloned()
                .collect()
        } else {
            self.selected_entries(context, unstage)
                .into_iter()
                .filter(|entry| unstage || entry.group.can_stage())
                .collect::<Vec<_>>()
        };
        if !entries.is_empty() {
            self.submit(
                if unstage {
                    Action::Unstage(entries)
                } else {
                    Action::Stage(entries)
                },
                ctx,
            );
        }
    }
}

#[path = "commit_amend.rs"]
mod amend;
#[path = "commit_conflict.rs"]
mod conflict_routing;
#[cfg(test)]
#[path = "commit_conflict_tests.rs"]
mod conflict_tests;
#[path = "commit_diff.rs"]
mod diff_pane;
#[path = "commit_draft.rs"]
mod draft;
/// The Local Changes file-view choice, shared with Settings.
pub(crate) use file_filter::mode_item as file_view_item;
pub(crate) use file_tree::ViewMode as FileViewMode;
#[path = "commit_file_filter.rs"]
mod file_filter;
#[path = "commit_file_list.rs"]
mod file_list;
#[path = "commit_file_menu.rs"]
mod file_menu;
#[cfg(test)]
#[path = "commit_file_menu_tests.rs"]
mod file_menu_tests;
#[path = "commit_file_rows.rs"]
mod file_rows;
#[path = "commit_file_tree.rs"]
mod file_tree;
#[path = "commit_message.rs"]
mod message;
#[path = "commit_optimistic.rs"]
mod optimistic;
#[path = "commit_instant.rs"]
mod instant;
#[path = "commit_pending.rs"]
pub(crate) mod pending;
#[path = "commit_stash_hold.rs"]
mod stash_hold;
#[path = "commit_waiting.rs"]
mod waiting;
#[path = "commit_patch.rs"]
mod patch;
#[path = "commit_queue.rs"]
mod queue;
#[cfg(test)]
#[path = "commit_queue_tests.rs"]
mod queue_tests;
#[path = "commit_shell.rs"]
mod shell;
#[cfg(test)]
#[path = "commit_screenshot_hooks.rs"]
pub(crate) mod screenshot_hooks;
#[path = "commit_window.rs"]
mod window;
#[path = "commit_danger_button.rs"]
pub(crate) mod danger_button;
/// The file list a row of `group` is drawn in under `mode`.
fn list_of(mode: file_tree::ViewMode, group: Group) -> file_tree::Pane {
    match (mode, group) {
        (file_tree::ViewMode::Combined, _) => file_tree::Pane::Combined,
        (_, Group::Staged) => file_tree::Pane::Staged,
        _ => file_tree::Pane::Unstaged,
    }
}
/// `displayed` when a scan no longer lists it and its file is gone.
fn removed_file(result: &Result<Context, working::Error>, displayed: Option<String>) -> Option<String> {
    result.as_ref().ok().and_then(|context| {
        displayed.filter(|relative| {
            !context.entries.iter().any(|entry| entry.path == *relative)
                && working::path(&context.repository.worktree, relative).is_ok_and(|file| {
                    std::fs::symlink_metadata(file)
                        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                })
        })
    })
}
fn error_text(error: working::Error) -> String {
    crate::operations::error_log(&error.into())
}

#[cfg(test)]
#[path = "commit_tests.rs"]
mod tests;
