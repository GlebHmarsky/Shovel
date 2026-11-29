//! Repository-owned Local Changes state shared by the workspace and native window.
use crate::strings::{self, text};
use eframe::egui;
pub(crate) use queue::{FailedCommit, OwnedActivity};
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
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

enum Event {
    Loaded(u64, Box<Result<Context, working::Error>>, Option<String>),
    Diff(u64, Result<shovel_core::diff::FileDiff, working::Error>),
    DraftLoaded {
        retry: bool,
        result: Result<(Identity, Result<drafts::Snapshot, drafts::Error>), drafts::Error>,
    },
    DraftSaved(u64, Result<drafts::Snapshot, String>),
    DraftCopied(u64, std::io::Result<Option<PathBuf>>),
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
struct CommitReview {
    context: Arc<Context>,
    draft: drafts::Text,
    push: Option<Target>,
}
enum Leave {
    Close,
    Exit,
    Menu(Box<file_menu::Menu>),
    Select {
        entry: Box<Change>,
        selection: BTreeSet<(Group, String)>,
        move_anchor: bool,
        stage: bool,
    },
}
pub struct Editor {
    pub(super) read_workers: crate::read_workers::Workers,
    pub path: PathBuf,
    pub open: bool,
    pub inline: bool,
    pub context: Option<Arc<Context>>,
    preview_rows: Option<Arc<[Change]>>,
    pub failed_commit: bool,
    pub failed_operation: Option<&'static str>,
    pub status: Option<String>,
    pub output: String,
    pub busy: bool,
    queue: queue::Queue,
    pub size: egui::Vec2,
    geometry: crate::window_geometry::Geometry,
    files_width: f32,
    /// Height of the commit message panel in the last frame.
    pub(super) message_height: f32,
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
    snapshot_error: Option<String>,
    refresh_pending: bool,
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
    confirm_amend: Option<CommitReview>,
    pub(crate) authentication: Option<crate::operations::ExternalAuthentication>,
    refresh_history: bool,
    conflict: Option<crate::conflict::Pane>,
    reveal_conflict: bool,
    continue_request: Option<Arc<Context>>,
    operation_output: String,
    leave: Option<Leave>,
    exit_cancelled: bool,
    file_menu: Option<file_menu::Menu>,
    file_confirmation: Option<file_menu::Confirmation>,
    diff_deferred: bool,
    files_focus: Option<egui::Id>,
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
            .get("ExternalMergeTool")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if let Some(pane) = &mut self.conflict {
            pane.update_saved_tool(self.external_merge_tool.clone());
        }
    }

    pub fn new(path: PathBuf, git: Arc<Git>, scheduler: Scheduler, store: drafts::Store) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            read_workers: Default::default(),
            path,
            open: true,
            inline: false,
            context: None,
            preview_rows: None,
            failed_commit: false,
            failed_operation: None,
            status: None,
            output: String::new(),
            busy: false,
            queue: queue::Queue::default(),
            size: egui::vec2(1200., 800.),
            geometry: Default::default(),
            files_width: 380.,
            message_height: 0.,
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
            snapshot_error: None,
            refresh_pending: false,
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
            confirm_amend: None,
            authentication: None,
            refresh_history: false,
            conflict: None,
            reveal_conflict: false,
            continue_request: None,
            operation_output: String::new(),
            leave: None,
            exit_cancelled: false,
            file_menu: None,
            file_confirmation: None,
            diff_deferred: false,
            files_focus: None,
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
    pub(super) fn seed_preview(&mut self, rows: Arc<[Change]>) {
        if self.context.is_none() {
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
        self.confirm_amend = None;
        self.file_confirmation = None;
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
        if let Some(pane) = &mut self.conflict {
            pane.pause();
        }
        self.open = false;
        self.flush(ctx);
    }
    pub fn has_prompt(&self) -> bool {
        self.confirm_amend.is_some() || self.leave.is_some() || self.file_confirmation.is_some()
    }
    pub fn external_changed(&mut self) {
        self.refresh_pending = true;
    }
    pub fn blocks_exit(&self) -> bool {
        (self.initialized && !self.draft_loaded)
            || self.draft_dirty
            || self.draft_saving
            || self.action_busy()
            || self.unsaved_conflict()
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
    pub fn unsaved_conflict(&self) -> bool {
        self.conflict
            .as_ref()
            .is_some_and(crate::conflict::Pane::unsaved)
    }
    pub fn confirm_exit(&mut self, ctx: &egui::Context) {
        self.file_menu = None;
        self.file_confirmation = None;
        self.open |= !self.inline;
        self.request_leave(Leave::Exit, ctx);
    }
    pub fn take_exit_cancelled(&mut self) -> bool {
        std::mem::take(&mut self.exit_cancelled)
    }
    pub fn exit_prompt_open(&self) -> bool {
        matches!(self.leave, Some(Leave::Exit))
    }
    fn answer_leave(&mut self, discard: bool, ctx: &egui::Context) {
        if let Some(next) = self.leave.take() {
            if discard {
                self.conflict = None;
                self.finish_leave(next, ctx);
            } else if matches!(next, Leave::Exit) {
                self.exit_cancelled = true;
            }
        }
    }
    fn request_leave(&mut self, next: Leave, ctx: &egui::Context) {
        if let Some(notice) = self.picker_notice() {
            self.status = Some(notice);
            if matches!(next, Leave::Exit) {
                self.exit_cancelled = true;
            }
            return;
        }
        if (matches!(next, Leave::Select { .. }) && self.working_blocked())
            || (matches!(next, Leave::Menu(_)) && self.action_busy())
        {
            return;
        }
        let leaving = match &next {
            Leave::Menu(menu) => self.conflict.as_ref().is_some_and(|p| {
                p.path != menu.entry.path || menu.entry.group != Group::Conflicted
            }),
            Leave::Select { entry, .. } => self
                .conflict
                .as_ref()
                .is_some_and(|p| p.path != entry.path || entry.group != Group::Conflicted),
            _ => true,
        };
        if leaving && self.unsaved_conflict() {
            self.leave = Some(next);
        } else {
            self.finish_leave(next, ctx);
        }
    }
    fn finish_leave(&mut self, next: Leave, ctx: &egui::Context) {
        match next {
            Leave::Menu(menu) => self.begin_file_menu(*menu),
            Leave::Close | Leave::Exit => {
                self.leave = None;
                self.confirm_amend = None;
                self.file_confirmation = None;
                self.refresh_pending = true;
                self.suspend(ctx);
            }
            Leave::Select {
                entry,
                selection,
                move_anchor,
                stage,
            } => {
                if self
                    .conflict
                    .as_ref()
                    .is_some_and(|p| p.path != entry.path || entry.group != Group::Conflicted)
                {
                    self.conflict = None;
                }
                self.selection = selection;
                if move_anchor {
                    self.selection_anchor = Some((entry.group, entry.path.clone()));
                }
                let staged = entry.group == Group::Staged;
                self.show_diff(*entry, ctx);
                if stage {
                    self.stage(staged, false, ctx);
                }
            }
        }
    }
    pub(super) fn observe_stash_conflict(
        &mut self,
        origin: Option<Arc<shovel_core::stashes::ConflictOrigin>>,
    ) {
        match (&self.stash_conflict, &origin) {
            (None, None) => return,
            (Some(previous), Some(origin)) if Arc::ptr_eq(previous, origin) => return,
            _ => {}
        }
        self.stash_conflict = origin.clone();
        if let Some(pane) = &mut self.conflict {
            pane.observe_stash_conflict(origin);
        }
    }

    pub(super) fn reveal_conflict(&mut self) {
        self.reveal_conflict = true;
    }

    pub(super) fn take_continue_request(&mut self) -> Option<Arc<Context>> {
        self.continue_request.take()
    }

    fn recovery_kind(&self) -> Option<shovel_core::recovery::Kind> {
        self.context
            .as_ref()?
            .repository
            .recovery
            .as_ref()
            .map(|state| state.kind)
    }

    fn can_continue(&self) -> bool {
        self.working_ready()
            && !self.loading
            && !self.refresh_pending
            && !self.has_working_queue()
            && !self.has_prompt()
            && self.file_menu.is_none()
            && self.context.as_ref().is_some_and(|context| {
                context.repository.recovery.is_some()
                    && context.group(Group::Conflicted).is_empty()
                    && !crate::recovery_ui::sequence_busy(&context.repository, &self.scheduler)
            })
    }

    fn open_conflict(&mut self) {
        if !self.working_ready() {
            return;
        }
        let Some(context) = self.context.clone() else {
            return;
        };
        let Some(change) = self
            .focused
            .clone()
            .filter(|c| c.group == Group::Conflicted)
        else {
            return;
        };
        if self
            .conflict
            .as_ref()
            .is_some_and(|p| p.path == change.path && !p.resolved)
        {
            return;
        }
        self.diff_cancel.cancel();
        self.diff_generation += 1;
        self.diff_current = false;
        self.diff_error = None;
        self.conflict = Some(
            crate::conflict::Pane::new(
                context,
                change,
                self.git.clone(),
                self.scheduler.clone(),
                self.external_merge_tool.clone(),
            )
            .with_read_workers(self.read_workers.clone())
            .with_stash_conflict(self.stash_conflict.clone()),
        );
    }
    pub fn draft_problem(&self) -> Option<&str> {
        self.draft_error
            .as_deref()
            .filter(|_| self.draft_dirty && !self.draft_copying)
    }
    fn initialize(&mut self, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        self.initialized = true;
        self.refresh(ctx);
        self.load_draft(ctx, false);
    }

    fn load_draft(&mut self, ctx: &egui::Context, retry: bool) {
        self.draft_loaded = false;
        let path = self.path.clone();
        let store = self.store.clone();
        let lease = self.read_workers.start_required();
        self.spawn_draft_task(
            ctx,
            move || {
                let _lease = lease;
                #[cfg(test)]
                crate::history_cache::tests::wait_for_read(&store.directory);
                let cancel = Cancellation::default();
                let result = identity::read(&path)
                    .map_err(drafts::Error::Io)
                    .map(|identity| {
                        let draft = store.load(&identity, &cancel);
                        (identity, draft)
                    });
                Event::DraftLoaded { retry, result }
            },
            move || Event::DraftLoaded {
                retry,
                result: Err(drafts::Error::Io(std::io::ErrorKind::Interrupted.into())),
            },
        );
    }

    fn spawn_draft_task(
        &self,
        ctx: &egui::Context,
        task: impl FnOnce() -> Event + Send + 'static,
        failed: impl FnOnce() -> Event + Clone + Send + 'static,
    ) {
        let tx = self.sender.clone();
        let worker_ctx = ctx.clone();
        let interrupted = failed.clone();
        let worker = thread::Builder::new().spawn(move || {
            let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                .unwrap_or_else(|_| interrupted());
            let _ = tx.send(event);
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let _ = self.sender.send(failed());
            ctx.request_repaint();
        }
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
        if self.loading || self.action_busy() {
            self.refresh_pending = true;
            return;
        }
        self.refresh_pending = false;
        self.loading = true;
        self.scan_cancel.cancel();
        self.scan_cancel = Cancellation::default();
        self.generation += 1;
        let generation = self.generation;
        let git = self.git.clone();
        let path = self.path.clone();
        let displayed = self.displayed_file.as_ref().map(|(_, path)| path.clone());
        let previous = self.context.clone();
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
            let removed = result.as_ref().ok().and_then(|context| {
                displayed.filter(|relative| {
                    !context.entries.iter().any(|entry| entry.path == *relative)
                        && working::path(&context.repository.worktree, relative).is_ok_and(|file| {
                            std::fs::symlink_metadata(file)
                                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                        })
                })
            });
            let _ = tx.send(Event::Loaded(generation, Box::new(result), removed));
            ctx.request_repaint();
        });
    }
    fn set_diff_target(&mut self, entry: Change) {
        self.diff_cancel.cancel();
        self.diff_generation += 1;
        self.focused = Some(entry);
        self.diff_current = false;
        self.diff_error = None;
    }

    fn show_diff(&mut self, entry: Change, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        self.set_diff_target(entry.clone());
        if self.file_menu.is_some()
            || self.file_confirmation.is_some()
            || self.patch_picking
            || self.has_working_queue()
        {
            self.diff_deferred = true;
            return;
        }
        self.diff_deferred = false;
        if entry.group == Group::Conflicted {
            self.open_conflict();
            return;
        }
        let Some(context) = self.context.clone() else {
            self.diff_deferred = true;
            return;
        };
        let generation = self.diff_generation;
        self.diff_cancel = Cancellation::default();
        let cancel = self.diff_cancel.clone();
        let git = self.git.clone();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&context.repository.worktree);
            let git = git.as_ref().clone().with_foreground_reads(true);
            let result = git.file_diff_preview(&context, &entry, &cancel);
            let _ = tx.send(Event::Diff(generation, result));
            ctx.request_repaint();
        });
    }
    fn edited(&mut self) {
        self.draft_sequence += 1;
        self.draft_dirty = true;
        if self.draft_revision_known {
            self.draft_error = None;
        }
        self.draft_saved_at = Instant::now();
    }
    fn begin_draft_copy(
        &mut self,
        ctx: &egui::Context,
        pick: impl FnOnce(rfd::FileDialog) -> Option<PathBuf> + Send + 'static,
    ) {
        if self.draft_problem().is_none() || self.action_busy() || self.draft_saving {
            return;
        }
        self.draft_copying = true;
        let dialog = crate::file_picker::draft_copy();
        let draft = self.draft.clone();
        let owner = self
            .identity
            .clone()
            .or_else(|| self.context.as_ref().map(|c| c.repository.identity.clone()));
        let (sequence, tx, ctx) = (self.draft_sequence, self.sender.clone(), ctx.clone());
        thread::spawn(move || {
            let result = pick(dialog)
                .map(|directory| draft.save_copy(&directory, owner.as_ref()))
                .transpose();
            let _ = tx.send(Event::DraftCopied(sequence, result));
            ctx.request_repaint();
        });
    }
    fn can_flush_draft(&self) -> bool {
        self.draft_dirty
            && !self.draft_saving
            && !self.draft_copying
            && self.draft_loaded
            && self.draft_error.is_none()
            && self.identity.is_some()
    }
    pub fn flush(&mut self, ctx: &egui::Context) {
        if !self.can_flush_draft() {
            return;
        }
        let Some(identity) = self.identity.clone() else {
            return;
        };
        self.draft_saving = true;
        let sequence = self.draft_sequence;
        let draft = self.draft.clone();
        let expected = self.revision.clone();
        let store = self.store.clone();
        let directory = store.directory.clone();
        let copy = self.recovery_id.clone();
        self.spawn_draft_task(
            ctx,
            move || {
                let cancel = Cancellation::default();
                let result = store
                    .save(&identity, expected.as_deref(), &draft, &cancel)
                    .map_err(|error| {
                        let key = if store.recovery(&identity, &copy, &draft, &cancel).is_ok() {
                            "CommitDraftRecovery".to_owned()
                        } else {
                            error.to_string()
                        };
                        strings::format(&key, &[&store.directory.to_string_lossy()])
                    });
                #[cfg(test)]
                crate::history_cache::tests::wait_for_read(&store.directory);
                Event::DraftSaved(sequence, result)
            },
            move || {
                Event::DraftSaved(
                    sequence,
                    Err(strings::format(
                        "CommitDraftUnavailable",
                        &[&directory.to_string_lossy()],
                    )),
                )
            },
        );
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Loaded(generation, result, removed) if generation == self.generation => {
                    self.loading = false;
                    if self.refresh_pending {
                        continue;
                    }
                    match *result {
                        Ok(context) => {
                            self.apply(context, ctx);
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
                            self.diff = Some(diff);
                            self.displayed_file = file;
                            self.diff_current = true;
                        }
                        Err(error) => self.diff_error = Some(error_text(error)),
                    }
                }
                Event::DraftLoaded { retry, result } => {
                    self.draft_loaded = true;
                    match result {
                        Ok((identity, result)) => {
                            if !self.accept_identity(&identity) {
                                self.draft_revision_known = false;
                                self.draft_error = Some(strings::format(
                                    "CommitDraftIdentityChanged",
                                    &[&self.store.directory.to_string_lossy()],
                                ));
                                continue;
                            }
                            self.identity = Some(identity);
                            match result {
                                Ok(snapshot) => {
                                    if retry && self.draft_dirty {
                                        if snapshot.text == self.draft {
                                            self.draft_dirty = false;
                                        } else if snapshot.revision != self.revision
                                            || !self.draft_revision_known
                                                && !snapshot.text.is_empty()
                                        {
                                            self.draft_revision_known = false;
                                            self.draft_error = Some(strings::format(
                                                "CommitDraftChanged",
                                                &[&self.store.directory.to_string_lossy()],
                                            ));
                                            continue;
                                        }
                                    }
                                    self.draft_revision_known = true;
                                    self.revision = snapshot.revision;
                                    if self.draft_sequence == 0 {
                                        self.draft = snapshot.text;
                                    }
                                    self.draft_error = (snapshot.has_recovery
                                        && (!retry || !self.draft_dirty))
                                    .then(|| {
                                        strings::format(
                                            "CommitDraftCopies",
                                            &[&self.store.directory.to_string_lossy()],
                                        )
                                    });
                                }
                                Err(error) => {
                                    self.draft_error = Some(strings::format(
                                        &error.to_string(),
                                        &[&self.store.directory.to_string_lossy()],
                                    ));
                                }
                            }
                        }
                        Err(error) => {
                            self.draft_error = Some(strings::format(
                                &error.to_string(),
                                &[&self.store.directory.to_string_lossy()],
                            ))
                        }
                    }
                }
                Event::DraftSaved(sequence, result) => {
                    self.draft_saving = false;
                    match result {
                        Ok(snapshot) => {
                            self.revision = snapshot.revision;
                            if sequence == self.draft_sequence {
                                self.draft_dirty = false;
                                if snapshot.has_recovery {
                                    self.draft_error = Some(strings::format(
                                        "CommitDraftCopies",
                                        &[&self.store.directory.to_string_lossy()],
                                    ));
                                }
                            }
                        }
                        Err(error) => self.draft_error = Some(error),
                    }
                }
                Event::DraftCopied(sequence, result) => {
                    self.draft_copying = false;
                    self.status = Some(match result {
                        Ok(Some(path)) => {
                            let key = if sequence == self.draft_sequence {
                                self.draft_dirty = false;
                                self.draft_error = None;
                                "CommitDraftCopySaved"
                            } else {
                                "CommitDraftCopyEarlier"
                            };
                            strings::format(key, &[&path.to_string_lossy()])
                        }
                        Ok(None) => text("CommitDraftCopyCancelled"),
                        Err(error) => {
                            strings::format("CommitDraftCopyFailed", &[&error.to_string()])
                        }
                    });
                }
                Event::WorkingStarted(id) => self.working_started(id),
                Event::WorkingPushing(id) => self.working_pushing(id),
                Event::WorkingOutput(id, stream) => self.working_output(id, &stream.take_pending()),
                Event::WorkingCompleted(id, result) => self.working_completed(id, *result, ctx),
                Event::WorkingRemoved(id, outcome) => self.working_removed(id, outcome),
                Event::FileStarted(action) => self.status = Some(text(action.phase())),
                Event::FileCompleted(action, result) => self.file_completed(action, *result, ctx),
                Event::PatchPicked(selected, target) => self.patch_picked(selected, target, ctx),
                Event::PatchStarted => self.status = Some(text("FilePatchWriting")),
                Event::ShellCompleted(result) => self.shell_completed(result),
                Event::PatchCompleted(result) => self.patch_completed(result, ctx),
                Event::Removed => {
                    self.busy = false;
                    self.status = Some(text("ActionStoppedShort"));
                }
                _ => {}
            }
        }
        if let Some(refresh) = self.conflict.as_mut().and_then(|pane| pane.poll(ctx)) {
            self.failed_operation = refresh.failed.then_some("ConflictResolving");
            self.status = Some(refresh.status);
            self.output = refresh.output;
            self.operation_output = self.output.clone();
            self.refresh_history = true;
            if let Some(result) = refresh.context {
                match result {
                    Ok(context) => self.apply(context, ctx),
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
        if self.refresh_pending
            && self.open
            && self.initialized
            && !self.loading
            && !self.action_busy()
        {
            self.refresh(ctx);
        }
        if self.diff_deferred
            && self.open
            && self.file_menu.is_none()
            && self.file_confirmation.is_none()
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
        std::mem::take(&mut self.refresh_history)
    }
    fn failed_reinspection(&mut self, detail: String) {
        self.status = Some(match self.status.take() {
            Some(outcome) => format!("{outcome}\n{detail}"),
            None => detail.clone(),
        });
        self.snapshot_error = Some(detail);
    }
    fn apply(&mut self, context: Context, ctx: &egui::Context) {
        if !self.accept_identity(&context.repository.identity) {
            return;
        }
        self.snapshot_error = None;
        let resolved_path = self
            .conflict
            .as_ref()
            .filter(|p| p.resolved)
            .map(|p| p.path.clone());
        if resolved_path.is_some() {
            self.conflict = None;
        }
        let matching_row = |group, path: &str| {
            context.change(group, path).or_else(|| {
                [
                    Group::Conflicted,
                    Group::Unstaged,
                    Group::Untracked,
                    Group::Staged,
                ]
                .into_iter()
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
        let focus = self
            .focused
            .as_ref()
            .and_then(|old| matching_row(old.group, &old.path))
            .cloned();
        // A resolved conflict must not reveal the previous comparison behind its resolver.
        if self.focused.as_ref().is_some_and(|entry| {
            entry.group == Group::Conflicted && context.change(Group::Conflicted, &entry.path).is_none()
        }) || self.displayed_file.as_ref().is_some_and(|(group, path)| {
            *group == Group::Conflicted && context.change(Group::Conflicted, path).is_none()
        }) {
            self.diff = None;
            self.displayed_file = None;
        }
        self.context = Some(Arc::new(context));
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
            self.show_diff(focus, ctx);
        } else {
            self.focused = None;
            self.diff_cancel.cancel();
            self.diff_generation += 1;
            self.diff_current = false;
            self.diff_deferred = false;
            self.diff_error = None;
        }
    }
    fn stage(&mut self, unstage: bool, all: bool, ctx: &egui::Context) {
        let Some(context) = &self.context else {
            return;
        };
        let entries = if all {
            file_list::FileList::new(Some(context), unstage)
                .stageable(unstage)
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
    fn push_target(&self) -> Option<&Target> {
        let repository = &self.context.as_ref()?.repository;
        repository
            .upstream_target
            .as_ref()
            .filter(|target| repository.remotes.contains(&target.remote))
    }
    fn commit_reason(&self, push: bool) -> Option<&'static str> {
        let Some(context) = &self.context else {
            return Some("CommitWaitForRead");
        };
        if !self.working_ready() {
            Some("CommitWaitForRead")
        } else if push && self.push_target().is_none() {
            Some("CommitNoUpstream")
        } else if self.draft.subject.trim().is_empty() {
            Some("CommitMessageRequired")
        } else if self.draft.message().len() > 65536 {
            Some("CommitMessageLimit")
        } else if !context.group(Group::Conflicted).is_empty() {
            Some("CommitUnresolved")
        } else if !context.repository.operations.is_empty() {
            Some("ActionSequence")
        } else if !self.amend
            && context.repository.operations != ["merge"]
            && context.group(Group::Staged).is_empty()
            && !self.queue.has_stage()
        {
            Some("CommitNothingStaged")
        } else {
            None
        }
    }
    fn request_commit(&mut self, push: bool, ctx: &egui::Context) {
        if self.has_prompt() || self.file_menu.is_some() || self.commit_reason(push).is_some() {
            return;
        }
        let review = CommitReview {
            context: self.context.clone().unwrap(),
            draft: self.draft.clone(),
            push: if push {
                self.push_target().cloned()
            } else {
                None
            },
        };
        if self.amend {
            self.confirm_amend = Some(review);
        } else {
            self.submit_commit(review, false, ctx);
        }
    }
    fn request_primary_action(&mut self, push: bool, ctx: &egui::Context) {
        if self.recovery_kind().is_some() {
            if !push && self.can_continue() {
                self.continue_request = self.context.clone();
            }
        } else {
            self.request_commit(push, ctx);
        }
    }
    fn submit_commit(&mut self, review: CommitReview, amend: bool, ctx: &egui::Context) {
        let action = Action::Commit {
            message: review.draft.message(),
            amend,
        };
        self.submit_captured(action, review.context, Some(review.draft), review.push, ctx);
    }
    pub fn restore_layout(&mut self, settings: &shovel_core::settings::Settings) {
        if let Some(layout) = settings.get("CommitLayout") {
            let value = |key: &str, default: f32, min: f32, max: f32| {
                layout
                    .get(key)
                    .and_then(|v| v.as_f64())
                    .map(|v| (v as f32).clamp(min, max))
                    .unwrap_or(default)
            };
            self.size = egui::vec2(
                value("Width", 1200., 900., 7680.),
                value("Height", 800., 620., 4320.),
            );
            self.files_width = value("FilesWidth", 380., 250., 3000.);
        }
        if let Some(layout) = crate::window_geometry::saved_layout(settings, "CommitWindow") {
            self.size = egui::vec2(
                layout["Width"].as_f64().unwrap().clamp(900., 7680.) as f32,
                layout["Height"].as_f64().unwrap().clamp(620., 4320.) as f32,
            );
        }
    }
    pub fn save_layout(&self, settings: &mut shovel_core::settings::Settings) {
        let mut layout = settings
            .get("CommitLayout")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        for (key, value) in [
            ("Width", self.size.x),
            ("Height", self.size.y),
            ("FilesWidth", self.files_width),
        ] {
            layout.insert(key.into(), serde_json::json!(value));
        }
        settings.set("CommitLayout", serde_json::Value::Object(layout));
        crate::window_geometry::save_layout(settings, "CommitWindow", self.size, false);
    }
    fn observe_geometry(&mut self, ctx: &egui::Context, class: egui::ViewportClass) {
        if class != egui::ViewportClass::EmbeddedWindow {
            self.geometry.observe(ctx);
            if let Some(size) = self.geometry.native_size {
                self.size = size;
            }
        }
    }
    pub fn native_modal_visible(&self, ctx: &egui::Context) -> bool {
        self.open && !self.inline && !crate::native_windows::handle(ctx, self.viewport()).is_null()
    }

    fn viewport(&self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("commit", &self.recovery_id))
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        enabled: bool,
        mut show_failure: impl FnMut(&egui::Context),
    ) {
        let id = self.viewport();
        let inspector_input = enabled && !self.has_prompt();
        if let Some(inspector) = &mut self.inspector {
            let launcher = crate::native_windows::handle(ctx, id);
            inspector.show(ctx, launcher, inspector_input);
        }
        let launcher = crate::native_windows::handle(ctx, id);
        for inspector in &mut self.additional_inspectors {
            inspector.show(ctx, launcher, inspector_input);
        }
        if !self.open || self.inline {
            return;
        }
        let title = format!(
            "{} · {}",
            text("LocalChanges"),
            self.path.file_name().unwrap_or_default().to_string_lossy()
        );
        let mut visible = false;
        crate::native_windows::show(
            ctx, id,
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size(crate::window_geometry::points(ctx, self.size))
                .with_min_inner_size(crate::window_geometry::points(ctx, egui::vec2(900., 620.)))
                .with_minimize_button(false)
                .with_maximize_button(false),
            std::ptr::null_mut(),
            enabled,
            |ui, class| {
                visible = ui.is_visible();
                let ctx = ui.ctx().clone();
                if ctx.input(|i| i.viewport().close_requested()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    if enabled && !self.has_prompt() && !self.native_picker_open() {
                        self.request_leave(Leave::Close, &ctx);
                    }
                }
                self.observe_geometry(&ctx, class);
                self.show_contents(ui, enabled);
                show_failure(&ctx);
            },
        );
        // An embedded viewport's first sizing pass is invisible; only a displayed
        // editor may begin its requested reads.
        if visible && !self.initialized {
            self.initialize(ctx);
        }
    }

    pub fn show_inline(&mut self, ui: &mut egui::Ui, enabled: bool) {
        if ui.is_visible() && !self.initialized {
            self.initialize(ui.ctx());
        }
        let id = egui::Id::unique(("inline_commit", &self.path));
        ui.push_id(id, |ui| self.show_contents(ui, enabled));
    }

    fn show_contents(&mut self, ui: &mut egui::Ui, enabled: bool) {
        let ctx = ui.ctx().clone();
        let protected = self.has_prompt() || self.native_picker_open();
        if !self.inline {
            crate::workspace_style::modal_focus(&ctx, protected);
        }
        if !enabled || protected {
            ui.disable();
        }
        if !self.inline
            && enabled
            && !protected
            && ctx.input(|i| i.key_pressed(egui::Key::F5))
        {
            self.request_refresh(&ctx);
        }
        let commit_shortcut = if enabled && !protected && self.file_menu.is_none() {
            ctx.input_mut(|input| {
                let index = input.events.iter().position(|event| {
                    matches!(event, egui::Event::Key {
                    key: egui::Key::Enter, pressed: true, modifiers, ..
                } if modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd)
                })?;
                match input.events.remove(index) {
                    egui::Event::Key { modifiers, repeat: false, .. } => Some(modifiers.shift),
                    _ => None,
                }
            })
        } else {
            None
        };
        if !self.inline
            && enabled
            && self.confirm_amend.is_none()
            && self.leave.is_none()
            && self.file_menu.is_none()
            && self.file_confirmation.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.request_leave(Leave::Close, &ctx);
        }
        if let Some(error) = &self.snapshot_error {
            egui::Panel::top("commit-status-error").show(ui, |ui| {
                let message = if self.context.is_some() {
                    "CommitPreviousStatus"
                } else {
                    "CommitStatusUnavailable"
                };
                let title = egui::RichText::new(text(message)).color(ui.visuals().error_fg_color);
                egui::CollapsingHeader::new(title).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(100.).show(ui, |ui| {
                        ui.add(egui::Label::new(error).selectable(true).wrap());
                    });
                });
            });
        }
        // Sized to its fields and buttons, so no empty band is left under the Commit button.
        let message = egui::Panel::bottom(if self.inline {
            "inline_commit_message"
        } else {
            "commit_message"
        })
        .resizable(false)
        .show(ui, |ui| {
            if let Some(error) = &self.draft_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
                if self.draft_dirty
                    && ui
                        .add_enabled(
                            !self.action_busy() && !self.draft_saving,
                            egui::Button::new(text("CommitDraftCopy")),
                        )
                        .clicked()
                {
                    self.begin_draft_copy(ui.ctx(), rfd::FileDialog::pick_folder);
                }
            }
            let subject = message_field(ui, &mut self.draft.subject, false);
            let description = message_field(ui, &mut self.draft.description, true);
            if subject.lost_focus()
                && ui.input(|i| {
                    i.events.iter().any(|event| matches!(event, egui::Event::Key {
                        key: egui::Key::Enter, pressed: true, repeat: false, modifiers, ..
                    } if *modifiers == egui::Modifiers::NONE))
                })
            {
                description.request_focus();
            }
            if subject.changed() || description.changed() {
                self.edited();
            }
            if let Some(push) = commit_shortcut {
                self.request_primary_action(push, &ctx);
            }
            ui.horizontal(|ui| {
                if let Some(kind) = self.recovery_kind() {
                    if self.can_continue() {
                        if ui
                            .button(crate::recovery_ui::continue_label(kind))
                            .on_hover_text(text("RecoveryContinueHelp"))
                            .clicked()
                        {
                            self.request_primary_action(false, &ctx);
                        }
                    } else {
                        ui.weak(text(
                            if !self.loading
                                && !self.refresh_pending
                                && self
                                    .current_context()
                                    .is_some_and(|c| !c.group(Group::Conflicted).is_empty())
                            {
                                "CommitUnresolved"
                            } else {
                                "RecoveryStatusChecking"
                            },
                        ));
                    }
                    return;
                }
                let allow_amend = self.context.as_ref().is_some_and(|c| {
                    c.repository.head.is_some() && c.repository.operations.is_empty()
                });
                if ui
                    .add_enabled(
                        allow_amend && self.working_ready(),
                        egui::Checkbox::new(&mut self.amend, text("CommitAmend")),
                    )
                    .changed()
                    && self.amend
                    && self.draft.is_empty()
                    && let Some(context) = &self.context
                {
                    let (subject, body) = context
                        .head_message
                        .split_once('\n')
                        .unwrap_or((&context.head_message, ""));
                    self.draft = drafts::Text {
                        subject: subject.into(),
                        description: body.trim_start_matches(['\r', '\n']).into(),
                    };
                    self.edited();
                }
                let push = ui.input(|input| input.modifiers.shift);
                let label = if push { "CommitAndPush" } else { "Commit" };
                let target = self
                    .push_target()
                    .map(|t| strings::format("CommitPushTarget", &[&t.remote, &t.branch]));
                let reason = self.commit_reason(push);
                if ui
                    .add_enabled(reason.is_none(), egui::Button::new(text(label)))
                    .on_hover_text(if push {
                        target.clone().unwrap_or_else(|| text("CommitNoUpstream"))
                    } else {
                        text("CommitReady")
                    })
                    .on_disabled_hover_text(text(reason.unwrap_or(label)))
                    .clicked()
                {
                    self.request_commit(push, &ctx);
                }
                if push {
                    let target = target.unwrap_or_else(|| text("CommitNoUpstream"));
                    ui.add(egui::Label::new(egui::RichText::new(&target).small()).truncate())
                        .on_hover_text(target);
                }
            });
        });
        self.message_height = message.response.rect.height();
        if !self.operation_output.is_empty() {
            egui::Panel::bottom("commit-output").show(ui, |ui| {
                egui::CollapsingHeader::new(text("ActionOutput")).show(ui, |ui| {
                    egui::ScrollArea::both().max_height(150.).show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&self.operation_output).monospace(),
                            )
                            .selectable(true),
                        );
                    });
                });
            });
        }
        // A scroll area's content can extend its panel's frame beyond the reserved space.
        // Clip both the egui splitter's paint and its input to the area above the editor.
        let clip = ui.clip_rect();
        ui.shrink_clip_rect(ui.available_rect_before_wrap());
        // The status-error panel above only appears on failure and would shift the
        // automatic IDs below it; a fixed scope keeps file rows focused across it.
        let rows_scope = egui::Id::unique(("commit-file-rows", self.inline, &self.path));
        let files = egui::Panel::left(if self.inline {
            "inline_commit_files"
        } else {
            "commit_files"
        })
        .default_size(self.files_width)
        .max_size((ui.available_width() - 200.).max(220.))
        .min_size(220.)
        .resizable(true)
        .show(ui, |ui| ui.scope_builder(egui::UiBuilder::new().scope_id(rows_scope), |ui| {
            let mut chosen = None;
            let snapshot = self.context.clone();
            let preview = self.preview_rows.clone();
            let entries = snapshot
                .as_ref()
                .map(|context| context.entries.as_slice())
                .or(preview.as_deref());
            let mid = ui.max_rect().center().y;
            let palette = crate::workspace_style::Palette::current(ui);
            for staged in [false, true] {
                let rows = file_list::FileList::from_entries(entries.unwrap_or_default(), staged);
                let count = rows.count();
                let header = egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.strong(strings::format(
                                if staged {
                                    "CommitStagedCount"
                                } else {
                                    "CommitUnstagedCount"
                                },
                                &[&count.to_string()],
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let selected = self.selection.iter().any(|(group, _)| {
                                        if staged {
                                            *group == Group::Staged
                                        } else {
                                            group.can_stage()
                                        }
                                    });
                                    let all = ui.input(|i| i.modifiers.shift);
                                    let key = match (staged, all) {
                                        (false, false) => "CommitStage",
                                        (false, true) => "CommitStageAll",
                                        (true, false) => "CommitUnstage",
                                        (true, true) => "CommitUnstageAll",
                                    };
                                    if ui
                                        .add_enabled(
                                            self.working_ready()
                                                && if all {
                                                    rows.stageable(staged).next().is_some()
                                                } else {
                                                    selected
                                                },
                                            egui::Button::new(text(key))
                                                .min_size(egui::vec2(88., 22.)),
                                        )
                                        .on_hover_text(text(if staged {
                                            "CommitUnstageShift"
                                        } else {
                                            "CommitStageShift"
                                        }))
                                        .clicked()
                                    {
                                        self.stage(staged, all, &ctx);
                                    }
                                },
                            );
                        });
                    });
                ui.painter().hline(
                    header.response.rect.x_range(),
                    header.response.rect.bottom(),
                    egui::Stroke::new(1., palette.border),
                );
                let height = if staged {
                    ui.available_height()
                } else {
                    mid - ui.next_widget_position().y
                }
                .max(32.);
                let empty_snapshot = count == 0 && entries.is_some();
                egui::ScrollArea::vertical()
                    .id_salt(("files", staged))
                    .auto_shrink([false, false])
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show_rows(
                        ui,
                        22.,
                        rows.row_count() + usize::from(empty_snapshot),
                        |ui, range| {
                            if empty_snapshot {
                                ui.weak(text(if staged {
                                    "CommitNoStaged"
                                } else {
                                    "CommitNoUnstaged"
                                }));
                                return;
                            }
                            for index in range {
                                let entry = match rows.row(index) {
                                    Some(file_list::Row::Heading(group, count)) => {
                                        file_list::heading(ui, group, count);
                                        continue;
                                    }
                                    Some(file_list::Row::File(entry)) => entry,
                                    None => continue,
                                };
                                let key = (entry.group, entry.path.clone());
                                let selected = self.selection.contains(&key);
                                let response = ui
                                    .push_id((entry.group as u8, &entry.path), |ui| {
                                        if self.working_blocked() {
                                            ui.disable();
                                        }
                                        file_list::file_row(ui, entry, selected)
                                    })
                                    .inner;
                                let modifiers = ui.input(|input| input.modifiers);
                                if response.clicked() {
                                    response.request_focus();
                                    self.files_focus = Some(response.id);
                                    let range = self.selection_anchor.as_ref()
                                        .filter(|_| modifiers.shift)
                                        .and_then(|anchor| rows.inclusive_range(anchor, &key));
                                    let move_anchor = range.is_none();
                                    let mut selection = if modifiers.ctrl {
                                        self.selection.clone()
                                    } else {
                                        BTreeSet::new()
                                    };
                                    if let Some(range) = range {
                                        selection.extend(range.map(|file| (file.group, file.path.clone())));
                                    } else if selected && modifiers.ctrl && !modifiers.shift {
                                        selection.remove(&key);
                                    } else {
                                        selection.insert(key.clone());
                                    }
                                    chosen = Some(Leave::Select {
                                        entry: Box::new(entry.clone()),
                                        selection,
                                        move_anchor,
                                        stage: false,
                                    });
                                }
                                if response.double_clicked() && modifiers.is_none() {
                                    chosen = Some(Leave::Select {
                                        entry: Box::new(entry.clone()),
                                        selection: BTreeSet::from([key]),
                                        move_anchor: true,
                                        stage: staged || entry.group.can_stage(),
                                    });
                                }
                                if response.secondary_clicked() && !self.action_busy() {
                                    response.request_focus();
                                    self.files_focus = Some(response.id);
                                    if let Some(context) = self.context.clone() {
                                        let entries = if selected {
                                            self.selected_entries(&context, staged)
                                        } else {
                                            vec![entry.clone()]
                                        };
                                        chosen = Some(Leave::Menu(Box::new(file_menu::Menu {
                                            selected: file_menu::Selection { context, entries },
                                            entry: entry.clone(),
                                            position: response
                                                .interact_pointer_pos()
                                                .unwrap_or(response.rect.left_bottom()),
                                            layer: ui.layer_id(),
                                        })));
                                    }
                                }
                            }
                        },
                    );
                if !staged {
                    ui.separator();
                }
            }
            if let Some(next) = chosen {
                self.request_leave(next, &ctx);
            }
        }));
        ui.set_clip_rect(clip);
        self.files_width = files.response.rect.width();
        self.open_conflict();
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(pane) = &mut self.conflict {
                let ready = !self.busy && self.snapshot_error.is_none();
                ui.add_enabled_ui(ready, |ui| pane.show(ui));
                return;
            }
            if self.focused.as_ref().is_some_and(|entry| entry.group == Group::Conflicted) {
                ui.heading(text("ConflictHeading"));
                if let Some(error) = &self.snapshot_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                } else {
                    ui.weak(text("ConflictLoading"));
                }
                return;
            }
            let status: Option<egui::WidgetText> = if self.diff_error.is_some() {
                Some(egui::RichText::new(text("CommitDiffUnavailable")).color(ui.visuals().error_fg_color).into())
            } else if self.diff.is_some() && !self.diff_current {
                Some(egui::RichText::new(text(if self.focused.is_none() {
                    "DiffNoLongerChanged"
                } else {
                    "CommitDiffPrevious"
                })).weak().into())
            } else if self.diff.is_none() && self.focused.is_some() {
                Some(egui::RichText::new(text("DiffLoading")).weak().into())
            } else {
                None
            };
            let title = self.displayed_file.as_ref().map(|(_, path)| path.clone())
                .or_else(|| self.focused.as_ref().map(|entry| entry.path.clone()));
            if let Some(title) = title {
                ui.push_id(("local-diff", self.displayed_file.as_ref().map(|(_, path)| path.as_str())), |ui| {
                    let response = ui.scope(|ui| self.diff_view.show_titled(ui, self.diff.as_ref(), &title, status)).response;
                    if let Some(error) = &self.diff_error {
                        response.on_hover_text(error);
                    }
                });
            }
        });
        if let Some(review) = &self.confirm_amend && enabled {
            let ((confirmed, canceled), dismissed) = crate::workspace_style::show_dialog(
                &ctx, egui::Id::unique("confirm_amend"), &text("CommitAmendReview"), 420., true, true, |ui| {
                    crate::workspace_style::dialog_body(ui, |ui| {
                        let branch = review.context.repository.branch.as_deref().unwrap_or("HEAD");
                        let hash = review.context.repository.head.as_deref().unwrap_or("");
                        ui.label(strings::format("CommitConfirmAmend", &[branch, hash.get(..8).unwrap_or(hash)]))
                            .on_hover_text(hash);
                        if let Some(target) = &review.push {
                            ui.label(strings::format("CommitPushTarget", &[&target.remote, &target.branch]));
                        }
                    });
                    crate::workspace_style::dialog_actions(ui, |ui| {
                        let canceled = ui.button(text("ActionCancel")).clicked();
                        let confirmed = ui.button(text("CommitAmendReview")).clicked();
                        (confirmed, canceled)
                    })
                },
            );
            if confirmed && let Some(review) = self.confirm_amend.take() {
                self.submit_commit(review, true, &ctx);
            } else if canceled || dismissed {
                self.confirm_amend = None;
            }
        }
        if enabled {
            self.show_file_menu(&ctx);
            self.show_file_confirmation(&ctx);
            if !self.inline || !self.exit_prompt_open() {
                self.show_leave_prompt(&ctx);
            }
        }
        if enabled && !protected {
            self.file_shortcuts(&ctx);
        }
    }

    pub fn show_leave_prompt(&mut self, ctx: &egui::Context) {
        if self.leave.is_some() {
            let mut answer = None;
            let (_, dismissed) = crate::workspace_style::show_dialog(
                ctx, egui::Id::unique("conflict_leave"), &text("ConflictResolve"),
                420., true, true, |ui| {
                    crate::workspace_style::dialog_body(ui, |ui| {
                        if let Some(pane) = &self.conflict {
                            ui.label(strings::format("ConflictCloseEdits", &[&pane.path]));
                        }
                    });
                    crate::workspace_style::dialog_actions(ui, |ui| {
                        if ui.button(text("ActionCancel")).clicked() {
                            answer = Some(false);
                        }
                        if ui.button(text("RustDiscardConflictText")).clicked() {
                            answer = Some(true);
                        }
                    });
                },
            );
            if dismissed && answer.is_none() {
                answer = Some(false);
            }
            if let Some(discard) = answer {
                self.answer_leave(discard, ctx);
            }
        }
    }
}

#[cfg(test)]
#[path = "commit_conflict_tests.rs"]
mod conflict_tests;
const SUBJECT_RECOMMENDED: usize = 50;
const MESSAGE_COLUMN: usize = 72;

fn message_field(ui: &mut egui::Ui, value: &mut String, description: bool) -> egui::Response {
    let (label, count_rect) = ui
        .horizontal(|ui| {
            let label = ui.label(text(if description {
                "CommitDescription"
            } else {
                "CommitSubject"
            }));
            let rect = (!description).then(|| {
                ui.allocate_space(egui::vec2(ui.available_width(), label.rect.height()))
                    .1
            });
            (label.id, rect)
        })
        .inner;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let (output, viewport) = if description {
        let height = ui.text_style_height(&egui::TextStyle::Monospace) * 3. + 8.;
        let scroll = egui::ScrollArea::vertical()
            .id_salt("commit_description")
            .auto_shrink([false, true])
            .max_height(height)
            .show(ui, |ui| {
                egui::TextEdit::multiline(value)
                    .desired_rows(3)
                    .font(font.clone())
                    .desired_width(f32::INFINITY)
                    .show(ui)
            });
        (scroll.inner, scroll.inner_rect)
    } else {
        let output = egui::TextEdit::singleline(value)
            .char_limit(MESSAGE_COLUMN)
            .font(font.clone())
            .desired_width(f32::INFINITY)
            .show(ui);
        (output, ui.clip_rect())
    };
    let clip = output.text_clip_rect.intersect(viewport);
    let guide = output.galley_pos.x
        + ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * MESSAGE_COLUMN as f32;
    let palette = crate::workspace_style::Palette::current(ui);
    if clip.x_range().contains(guide) && clip.is_positive() {
        ui.painter().with_clip_rect(clip).vline(
            guide,
            clip.y_range(),
            egui::Stroke::new(1., palette.border),
        );
    }
    if let Some(count_rect) = count_rect {
        let length = value.chars().count();
        let remaining = MESSAGE_COLUMN as i64 - length as i64;
        let color = if length > MESSAGE_COLUMN {
            palette.diff_removed_text
        } else if length > SUBJECT_RECOMMENDED {
            crate::workspace_style::Palette::change_status('M', ui.visuals().dark_mode)
        } else {
            palette.text
        };
        // The count belongs to the label above the edit. Do not move the parent layout cursor.
        ui.place(
            count_rect,
            egui::Label::new(egui::RichText::new(remaining.to_string()).color(color))
                .halign(egui::Align::Max),
        )
        .on_hover_text(text("CommitCharactersRemaining"));
    }
    output.response.response.labelled_by(label)
}

#[path = "commit_file_list.rs"]
mod file_list;
#[path = "commit_file_menu.rs"]
mod file_menu;
#[cfg(test)]
#[path = "commit_file_menu_tests.rs"]
mod file_menu_tests;
#[path = "commit_patch.rs"]
mod patch;
#[path = "commit_queue.rs"]
mod queue;
#[cfg(test)]
#[path = "commit_queue_tests.rs"]
mod queue_tests;
#[path = "commit_shell.rs"]
mod shell;
fn error_text(error: working::Error) -> String {
    crate::operations::error_log(&error.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use shovel_core::process::{self, Lifetime};
    fn command(git: &Git, path: &std::path::Path, args: &[&str]) {
        let result = process::run(
            &git.request(
                path,
                args.iter().copied(),
                Lifetime::AcceptedCommand,
                1024 * 1024,
            ),
            &Cancellation::default(),
            None,
        )
        .unwrap();
        assert!(result.success(), "{result:?}");
    }
    fn settle(editor: &mut Editor, ctx: &egui::Context, ready: impl Fn(&Editor) -> bool) {
        let start = Instant::now();
        loop {
            editor.poll(ctx);
            if ready(editor) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(28),
                "{}",
                editor.status.as_deref().unwrap_or("timeout")
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
    #[test]
    fn native_window_geometry_preserves_commit_size_and_panes_across_profile_reload() {
        use crate::window_geometry::{fixture_input, points};
        let temp = tempfile::tempdir().unwrap();
        let git = Arc::new(Git::discover(None, &Cancellation::default()).unwrap());
        let new_editor = || {
            Editor::new(
                temp.path().join("unused-repository"),
                git.clone(),
                Scheduler::default(),
                drafts::Store {
                    directory: temp.path().join("drafts"),
                },
            )
        };
        for zoom in [0.7, 1.1, 2.] {
            let ctx = egui::Context::default();
            ctx.set_zoom_factor(zoom);
            let native = egui::vec2(1188., 792.);
            let mut editor = new_editor();
            editor.files_width = 413.;
            for _ in 0..2 {
                ctx.run_ui(fixture_input(native / zoom, 1.5, false), |ui| {
                    editor.observe_geometry(ui.ctx(), egui::ViewportClass::Immediate)
                })
                .drop_without_applying_deltas();
            }
            let mut settings = shovel_core::settings::Settings::default();
            editor.save_layout(&mut settings);
            let mut store = shovel_core::settings::SettingsStore::new(
                temp.path().join(format!("profile-{zoom}")),
            );
            store.load().unwrap();
            store.save(&settings).unwrap();
            let reloaded = store.load().unwrap();
            let mut reopened = new_editor();
            reopened.restore_layout(&reloaded);
            assert!((reopened.size - native).length() < 0.01);
            assert_eq!(reopened.files_width, 413.);
            assert!((points(&ctx, reopened.size) * zoom - native).length() < 0.01);
            // Embedded test layouts must not overwrite the native Commit geometry.
            ctx.run_ui(fixture_input(egui::vec2(400., 300.), 1.5, false), |ui| {
                reopened.observe_geometry(ui.ctx(), egui::ViewportClass::EmbeddedWindow)
            })
            .drop_without_applying_deltas();
            assert!((reopened.size - native).length() < 0.01);
        }
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn inline_changes_keep_rows_diff_and_draft_until_their_worktree_changes() {
        use crate::history_view::tests::{Fixture, paint, wait};

        let first = Fixture::new();
        let second = Fixture::new();
        std::fs::write(first.root.join("visible.txt"), "initial change\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = first.app(&ctx);
        app.settings
            .set("CommitInWorkspace", serde_json::json!(true));
        app.draft_store = Some(drafts::Store {
            directory: first._temp.path().join("drafts"),
        });
        let until = |app: &mut crate::Workspace, ready: &dyn Fn(&Editor) -> bool| {
            let started = Instant::now();
            while !ready(&app.editors[0]) {
                assert!(started.elapsed() < Duration::from_secs(15));
                app.receive(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let started = Instant::now();
        while app.tab_markers.preview_rows(&app.tabs[0]).is_none() {
            assert!(started.elapsed() < Duration::from_secs(15));
            app.receive(&ctx);
            thread::sleep(Duration::from_millis(5));
        }
        let (scanning, release) = crate::history_cache::tests::hold_read(first.root.clone());
        app.open_commit();
        paint(&mut app, &ctx, vec![]);
        scanning.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(app.editors[0].context.is_none());
        assert!(
            app.editors[0]
                .preview_rows
                .as_ref()
                .unwrap()
                .iter()
                .any(|entry| entry.path == "visible.txt")
        );
        release.send(()).unwrap();
        until(&mut app, &|editor| {
            editor.draft_loaded && editor.current_context().is_some()
        });
        let editor = &mut app.editors[0];
        let previous = editor.context.clone().unwrap();
        let entry = previous
            .change(Group::Untracked, "visible.txt")
            .unwrap()
            .clone();
        let selected = (entry.group, entry.path.clone());
        editor.selection.insert(selected.clone());
        editor.show_diff(entry, &ctx);
        editor.draft.subject = "retained repository draft".into();
        editor.edited();
        until(&mut app, &|editor| editor.diff.is_some());
        let previous_diff = app.editors[0].diff_generation;

        app.open(second.root.clone(), &ctx);
        wait(&mut app, &ctx);
        assert!(!app.editors[0].open);
        assert!(!app.editors[0].refresh_pending);
        let started = Instant::now();
        app.select_tab(0, &ctx);
        paint(&mut app, &ctx, vec![]);
        app.receive(&ctx);
        println!("warm Local Changes layout: {:?}", started.elapsed());
        let editor = &app.editors[0];
        assert!(editor.open && !editor.loading);
        assert!(Arc::ptr_eq(editor.context.as_ref().unwrap(), &previous));
        assert!(editor.selection.contains(&selected));
        assert_eq!(editor.diff_generation, previous_diff);
        assert_eq!(editor.draft.subject, "retained repository draft");

        app.select_tab(1, &ctx);
        std::fs::write(first.root.join("external.txt"), "added while inactive\n").unwrap();
        until(&mut app, &|editor| editor.refresh_pending);
        assert!(!app.editors[0].loading);
        let started = Instant::now();
        app.select_tab(0, &ctx);
        assert!(Arc::ptr_eq(
            app.editors[0].context.as_ref().unwrap(),
            &previous
        ));
        until(&mut app, &|editor| {
            editor.current_context().is_some_and(|context| {
                context.change(Group::Untracked, "external.txt").is_some()
            })
        });
        println!("dirty Local Changes return to fresh rows: {:?}", started.elapsed());
        assert!(app.editors[0].selection.contains(&selected));
        assert_eq!(app.editors[0].draft.subject, "retained repository draft");
        until(&mut app, &|editor| editor.diff_current);
        std::fs::remove_file(first.root.join("visible.txt")).unwrap();
        app.editors[0].refresh(&ctx);
        until(&mut app, &|editor| {
            !editor.loading && editor.focused.is_none()
        });
        assert!(app.editors[0].diff.is_none());
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn branch_changes_refresh_attached_and_reopened_views_without_replacing_drafts() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let config = temporary.path().join("isolated.config");
        std::fs::write(
            &config,
            "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n",
        )
        .unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        command(&git, &root, &["init", "--initial-branch=main"]);
        command(&git, &root, &["commit", "--allow-empty", "-m", "base"]);
        command(&git, &root, &["branch", "target"]);
        let mut editor = Editor::new(
            root.clone(),
            Arc::new(git),
            Scheduler::default(),
            drafts::Store {
                directory: temporary.path().join("drafts"),
            },
        );
        let ctx = egui::Context::default();
        editor.initialize(&ctx);
        settle(&mut editor, &ctx, |e| !e.loading && e.draft_loaded);
        editor.draft.subject = "retained text".into();
        editor.draft.description = "retained body".into();
        editor.edited();
        command(&editor.git, &root, &["switch", "target"]);
        editor.external_changed();
        settle(&mut editor, &ctx, |e| {
            !e.loading
                && e.context
                    .as_ref()
                    .is_some_and(|c| c.repository.branch.as_deref() == Some("target"))
        });
        assert_eq!(editor.draft.subject, "retained text");
        assert_eq!(editor.draft.description, "retained body");
        editor.open = false;
        command(&editor.git, &root, &["switch", "main"]);
        editor.external_changed();
        editor.poll(&ctx);
        assert!(!editor.loading);
        assert!(editor.refresh_pending);
        editor.activate();
        settle(&mut editor, &ctx, |e| {
            !e.loading
                && !e.refresh_pending
                && e.context
                    .as_ref()
                    .is_some_and(|c| c.repository.branch.as_deref() == Some("main"))
        });
        assert_eq!(editor.draft.subject, "retained text");
        settle(&mut editor, &ctx, |e| !e.draft_dirty && !e.draft_saving);
    }
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn accepted_commit_closes_window_preserves_new_typing_and_reopens_failed_draft() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        let config = temp.path().join("isolated.config");
        std::fs::write(
            &config,
            "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n",
        )
        .unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        command(&git, &root, &["init", "--initial-branch=main"]);
        std::fs::write(root.join("file"), "one\n").unwrap();
        command(&git, &root, &["add", "--", "file"]);
        let store = drafts::Store {
            directory: temp.path().join("drafts"),
        };
        let scheduler = Scheduler::default();
        let mut editor = Editor::new(
            root.clone(),
            Arc::new(git),
            scheduler.clone(),
            store.clone(),
        );
        let ctx = egui::Context::default();
        editor.initialize(&ctx);
        editor.draft.subject = "submitted subject".into();
        editor.edited();
        settle(&mut editor, &ctx, |e| !e.loading && e.draft_loaded);
        assert_eq!(editor.draft.subject, "submitted subject");
        // Hold the native hook. Closing/reopening the view cannot cancel it.
        std::fs::write(
            root.join(".git/hooks/pre-commit"),
            "#!/bin/sh\ntouch hook-started\nwhile test ! -f hook-release; do sleep .05; done\n",
        )
        .unwrap();
        editor.request_commit(false, &ctx);
        assert!(!editor.open);
        assert!(editor.blocks_exit());
        let start = Instant::now();
        while !root.join("hook-started").exists() {
            editor.poll(&ctx);
            assert!(start.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(scheduler.has_accepted_work());
        editor.activate();
        editor.draft.subject = "next message".into();
        editor.edited();
        editor.open = false;
        std::fs::write(root.join("hook-release"), "").unwrap();
        settle(&mut editor, &ctx, |e| {
            !e.busy && !e.draft_dirty && !e.draft_saving
        });
        assert_eq!(editor.draft.subject, "next message");
        assert!(!editor.failed_commit);
        let identity = identity::read(&root).unwrap();
        assert_eq!(
            store
                .load(&identity, &Cancellation::default())
                .unwrap()
                .text
                .subject,
            "next message"
        );
        std::fs::write(root.join("file"), "two\n").unwrap();
        command(&editor.git, &root, &["add", "--", "file"]);
        std::fs::write(
            root.join(".git/hooks/pre-commit"),
            "#!/bin/sh\necho fixture-failure >&2\nexit 1\n",
        )
        .unwrap();
        editor.refresh(&ctx);
        settle(&mut editor, &ctx, |e| !e.loading);
        let stamp = editor.context.as_ref().unwrap().index_stamp.clone();
        editor.activate();
        editor.request_commit(false, &ctx);
        assert!(!editor.open);
        settle(&mut editor, &ctx, |e| !e.busy);
        assert!(editor.failed_commit);
        assert!(editor.output.contains("fixture-failure"));
        assert_eq!(editor.draft.subject, "next message");
        assert_eq!(editor.context.as_ref().unwrap().index_stamp, stamp);
        editor.activate();
        assert!(editor.open);
    }
}
