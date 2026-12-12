//! Selected immutable history comparison. Obsolete reads are cancellable and
//! generation-checked; useful prior files/diffs survive a failed new selection.
use crate::{
    diff_view,
    history_row::text as row_text,
    strings::{self, text},
    workspace_split::Divider,
    workspace_style::Palette,
};
use eframe::egui::{self, RichText};
use shovel_core::{
    diff::{CommitFiles, FileDiff},
    git::{Commit, Git, Snapshot},
    process::Cancellation,
    settings::Settings,
    working,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// Loading text waits this long, so a quick read never shows it.
pub(crate) const LOADING_DELAY: Duration = Duration::from_millis(300);
/// Opacity of content kept on screen while what replaces it is read.
pub(crate) const STALE_OPACITY: f32 = 0.55;

/// Whether a wait that began at `since` has lasted [`LOADING_DELAY`]; until then
/// it asks for a repaint at the moment it will have.
pub(crate) fn waited(ctx: &egui::Context, since: Option<Instant>) -> bool {
    let Some(since) = since else { return false };
    match LOADING_DELAY.checked_sub(since.elapsed()) {
        Some(left) if !left.is_zero() => {
            ctx.request_repaint_after(left);
            false
        }
        _ => true,
    }
}
enum Event {
    Files(u64, Result<CommitFiles, working::Error>),
    Diff(u64, String, String, Result<FileDiff, working::Error>),
    /// A background read for the file list of generation `u64`.
    Prefetched(u64, String, FileDiff),
    /// The parents of the commit named first that History had not listed.
    Parents(String, Vec<Commit>),
}

/// Files whose diffs are read ahead when a commit's file list arrives. Each read costs two or
/// three Git starts (about 150 ms each on Windows), so the first files open at once.
const PREFETCH: usize = 6;
/// Diffs kept for the shown comparison; larger ones are read again when reopened.
const CACHE_LINES: usize = 20_000;
pub struct Pane {
    pub(super) actions: crate::historical_files::Actions,
    pub(super) read_workers: crate::read_workers::Workers,
    path: PathBuf,
    git: Arc<Git>,
    selected: Option<Commit>,
    parent: usize,
    worktree: Option<Arc<Snapshot>>,
    comparison_is_worktree: bool,
    comparison: Option<Arc<CommitFiles>>,
    selected_file: Option<String>,
    diff: Option<FileDiff>,
    displayed_commit: String,
    displayed_file: String,
    generation: u64,
    cancel: Cancellation,
    /// Diffs of the shown comparison by path; cleared whenever a new file list loads.
    cache: std::collections::HashMap<String, FileDiff>,
    /// Generation of the file list the cache and prefetch belong to.
    cache_generation: u64,
    prefetch: Cancellation,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    loading: bool,
    /// When the current wait began; loading text shows only after [`LOADING_DELAY`].
    loading_since: Option<Instant>,
    /// When the owner began reading what this pane shows next (a stash's parts).
    waiting_since: Option<Instant>,
    /// [`Self::release`] gave back diffs while the tab was Idle; [`Self::reload`] reads them.
    released: bool,
    error: Option<String>,
    pub details_index: usize,
    pub view: diff_view::View,
    /// The commit the Commit tab last showed; another one starts its message at the top.
    summary_commit: String,
    /// The commit whose parents [`Self::parent_commits`] describes, for the parent links' cards.
    parents_of: String,
    parent_commits: Vec<Commit>,
    /// A parent link clicked in the Commit tab, for History to select.
    jump: Option<String>,
    /// The History snapshot `actions` last took: the tab's History revision and where its
    /// refs live, so a snapshot set any other way is taken too.
    pub(super) configured: Option<(u64, usize)>,
}
impl Pane {
    pub fn with_read_workers(mut self, workers: crate::read_workers::Workers) -> Self {
        self.read_workers = workers;
        self
    }

    pub fn new(path: PathBuf, git: Arc<Git>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            actions: crate::historical_files::Actions::new(git.clone()),
            read_workers: Default::default(),
            path,
            git,
            selected: None,
            parent: 0,
            worktree: None,
            comparison_is_worktree: false,
            comparison: None,
            selected_file: None,
            diff: None,
            displayed_commit: String::new(),
            displayed_file: String::new(),
            generation: 0,
            cancel: Cancellation::default(),
            cache: Default::default(),
            cache_generation: 0,
            prefetch: Cancellation::default(),
            sender,
            receiver,
            loading: false,
            loading_since: None,
            waiting_since: None,
            released: false,
            error: None,
            details_index: 0,
            view: Default::default(),
            summary_commit: String::new(),
            parents_of: String::new(),
            parent_commits: vec![],
            jump: None,
            configured: None,
        }
    }
    /// The parents of `commit` that History has listed, by `listed`; [`Self::load_files`]
    /// reads the rest with the commit's files. Call before [`Self::select`].
    pub(super) fn known_parents(&mut self, commit: &Commit, listed: impl Fn(&str) -> Option<Commit>) {
        if self.parents_of != commit.hash {
            self.parents_of.clone_from(&commit.hash);
            self.parent_commits = commit.parents.iter().filter_map(|hash| listed(hash)).collect();
        }
    }
    /// The parent whose link was clicked since the last call.
    pub(super) fn take_jump(&mut self) -> Option<String> {
        self.jump.take()
    }
    pub fn select(&mut self, commit: &Commit, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|old| old.hash == commit.hash && old.parents == commit.parents)
        {
            return;
        }
        self.selected = Some(commit.clone());
        self.selected_file = None;
        self.parent = 0;
        self.worktree = None;
        self.load_files(ctx);
    }
    pub(super) fn select_worktree(&mut self, commit: &Commit, snapshot: Snapshot, ctx: &egui::Context) {
        self.selected = Some(commit.clone());
        self.worktree = Some(Arc::new(snapshot));
        self.details_index = 1;
        self.load_files(ctx);
    }
    pub fn select_file(&mut self, commit: &Commit, path: &str, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        let same = self
            .selected
            .as_ref()
            .is_some_and(|old| old.hash == commit.hash && old.parents == commit.parents);
        let changed = self.selected_file.as_deref() != Some(path);
        if same && (changed || self.error.is_some()) {
            self.selected_file = Some(path.to_owned());
            self.load_files(ctx);
        } else {
            self.select(commit, ctx);
            self.selected_file = Some(path.to_owned());
        }
    }
    /// The shown commit's whole message, read after it was selected with only its subject.
    pub(super) fn set_message(&mut self, hash: &str, message: String) {
        if let Some(commit) = self.selected.as_mut().filter(|commit| commit.hash == hash) {
            commit.message = message;
        }
    }
    pub fn cancel(&mut self) {
        self.cancel.cancel();
        self.prefetch.cancel();
        self.generation += 1;
        if self.loading {
            self.error = Some(text("ActionResultCancelled"));
        }
        self.loading = false;
    }
    pub fn is_loading(&self) -> bool {
        self.loading
    }
    /// The owner is reading what this pane shows next; the pane keeps its
    /// content and names the wait in its tab row once it lasts.
    pub(super) fn wait_for_owner(&mut self, waiting: bool) {
        if !waiting {
            self.waiting_since = None;
        } else if self.waiting_since.is_none() {
            self.waiting_since = Some(Instant::now());
        }
    }
    /// A read has lasted long enough to name in the tab row.
    fn waiting(&self, ctx: &egui::Context) -> bool {
        self.loading && waited(ctx, self.loading_since) || waited(ctx, self.waiting_since)
    }
    #[cfg(test)]
    pub(super) fn age_wait(&mut self, by: Duration) {
        for since in [&mut self.loading_since, &mut self.waiting_since].into_iter().flatten() {
            *since -= by;
        }
    }
    /// Gives back the cached and prefetched diffs, image previews and a shown
    /// diff larger than the cache keeps, of a tab gone Idle. The file list and a
    /// smaller shown diff stay drawable, so showing the tab again repaints them
    /// at once while [`Self::reload`] reads what was dropped or interrupted. A
    /// pane whose file actions are running or under review keeps everything.
    pub(super) fn release(&mut self) -> bool {
        if self.actions.busy > 0 || self.actions.modal() || self.released {
            return false;
        }
        self.cancel();
        self.error = None;
        if self.diff.as_ref().is_some_and(|diff| diff.lines.len() > CACHE_LINES) {
            self.diff = None;
            self.displayed_commit.clear();
            self.displayed_file.clear();
        }
        self.cache = Default::default();
        self.view.images.clear();
        self.released = self.selected.is_some();
        true
    }
    #[cfg(test)]
    pub(super) fn released(&self) -> bool {
        self.released
    }
    /// Reads again what [`Self::release`] gave back when its tab is shown; the
    /// kept list and diff stay drawn until the answers arrive.
    pub(super) fn reload(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.released) {
            return;
        }
        let current = self.selected.clone().is_some_and(|commit| self.ready(&commit));
        if !current || self.worktree.is_some() {
            // An interrupted read, or a working tree that may have changed since.
            self.load_files(ctx);
            return;
        }
        self.prefetch_diffs(ctx);
        if let Some(path) = self.selected_file.clone()
            && self.displayed_file != path
        {
            self.load_diff(&path, ctx);
        }
    }
    /// The file list shown belongs to `commit`, its chosen parent and the side compared.
    fn ready(&self, commit: &Commit) -> bool {
        self.comparison.as_ref().is_some_and(|comparison| {
            comparison.commit == commit.hash
                && self.comparison_is_worktree == self.worktree.is_some()
                && (self.comparison_is_worktree || comparison.parent == commit.parents.get(self.parent).cloned())
        })
    }
    /// Estimated bytes of file lists and diffs held, for the background tabs' budget.
    pub(super) fn bytes(&self) -> usize {
        let diff = |diff: &FileDiff| {
            // Each line's text, and the patch that holds it once more.
            diff.lines.iter().map(|line| 2 * line.text.len() + 48).sum::<usize>()
        };
        let files = self.comparison.as_ref().map_or(0, |comparison| {
            comparison.entries.iter().map(|entry| 160 + 2 * entry.path.len()).sum::<usize>()
        });
        files + self.diff.as_ref().map_or(0, diff) + self.cache.values().map(diff).sum::<usize>()
    }
    /// The diff on screen and the files listed, for tests.
    #[cfg(test)]
    pub(super) fn shown(&self) -> (Option<&str>, Vec<&str>) {
        let files = self.comparison.as_ref().map_or(vec![], |c| c.entries.iter().map(|e| e.path.as_str()).collect());
        (self.diff.as_ref().map(|_| self.displayed_file.as_str()), files)
    }
    #[cfg(test)]
    pub(super) fn selected_hash(&self) -> Option<&str> {
        self.selected.as_ref().map(|commit| commit.hash.as_str())
    }
    fn begin(&mut self) -> (u64, Cancellation) {
        self.cancel.cancel();
        self.cancel = Cancellation::default();
        self.generation += 1;
        self.released = false;
        if !self.loading {
            // A read replacing one still running continues the same wait.
            self.loading_since = Some(Instant::now());
        }
        self.loading = true;
        self.error = None;
        (self.generation, self.cancel.clone())
    }
    pub(super) fn load_files(&mut self, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        let Some(commit) = self.selected.clone() else {
            return;
        };
        let parent = commit.parents.get(self.parent).cloned();
        let worktree = self.worktree.clone();
        // Parents History has not listed (a filter, a stream still reading) are read after
        // the files, for the parent links' cards.
        let missing = if worktree.is_none() && self.parents_of == commit.hash {
            let known = |hash: &String| self.parent_commits.iter().any(|known| known.hash == *hash);
            commit.parents.iter().filter(|hash| !known(hash)).cloned().collect()
        } else {
            vec![]
        };
        let (generation, cancel) = self.begin();
        self.prefetch.cancel();
        self.cache.clear();
        let git = self.git.clone();
        let path = self.path.clone();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&path);
            let result = if let Some(snapshot) = worktree {
                git.worktree_files(&snapshot, &commit.hash, &cancel)
            } else {
                git.commit_files(&path, &commit.hash, parent.as_deref(), &cancel)
            };
            let _ = tx.send(Event::Files(generation, result));
            ctx.request_repaint();
            if !missing.is_empty() && !cancel.is_cancelled() {
                let parents = git.commits(&path, &missing, &cancel);
                let _ = tx.send(Event::Parents(commit.hash, parents));
                ctx.request_repaint();
            }
        });
    }
    fn load_diff(&mut self, path: &str, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        let Some(comparison) = self.comparison.clone() else {
            return;
        };
        let Some(entry) = comparison.entries.iter().find(|e| e.path == path).cloned() else {
            return;
        };
        self.selected_file = Some(entry.path.clone());
        if let Some(diff) = self.cache.get(&entry.path).cloned() {
            // Cancel a slower read of another file so it cannot replace this one.
            let _ = self.begin();
            self.loading = false;
            self.diff = Some(diff);
            self.displayed_commit = comparison.commit.clone();
            self.displayed_file = entry.path;
            return;
        }
        let worktree = self.worktree.clone();
        let (generation, cancel) = self.begin();
        let git = self.git.clone();
        let root = self.path.clone();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&root);
            let result = if let Some(snapshot) = worktree {
                git.worktree_file_diff(&snapshot, &comparison, &entry, &cancel)
            } else {
                git.commit_file_diff(&root, &comparison, &entry, &cancel)
            };
            let _ = tx.send(Event::Diff(
                generation,
                comparison.commit.clone(),
                entry.path,
                result,
            ));
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Files(generation, result) if generation == self.generation => {
                    self.loading = false;
                    match result {
                        Ok(comparison) => {
                            let selected = self
                                .selected_file
                                .as_ref()
                                .and_then(|path| {
                                    comparison.entries.iter().find(|e| {
                                        &e.path == path || e.original.as_ref() == Some(path)
                                    })
                                })
                                .map(|e| e.path.clone());
                            self.comparison_is_worktree = self.worktree.is_some();
                            self.comparison = Some(Arc::new(comparison));
                            self.cache_generation = generation;
                            if !self.comparison_is_worktree {
                                self.prefetch_diffs(ctx);
                            }
                            if let Some(path) = selected {
                                self.load_diff(&path, ctx);
                            } else {
                                self.diff = None;
                                self.selected_file = None;
                                self.displayed_file.clear();
                            }
                        }
                        Err(error) => self.error = Some(error_text(error)),
                    }
                }
                Event::Diff(generation, commit, path, result) if generation == self.generation => {
                    self.loading = false;
                    match result {
                        Ok(diff) => {
                            if !self.comparison_is_worktree && diff.lines.len() <= CACHE_LINES {
                                self.cache.insert(path.clone(), diff.clone());
                            }
                            self.diff = Some(diff);
                            self.displayed_commit = commit;
                            self.displayed_file = path;
                        }
                        Err(error) => self.error = Some(error_text(error)),
                    }
                }
                Event::Parents(hash, parents) if hash == self.parents_of => {
                    for parent in parents {
                        if !self.parent_commits.iter().any(|known| known.hash == parent.hash) {
                            self.parent_commits.push(parent);
                        }
                    }
                }
                Event::Prefetched(generation, path, diff) if generation == self.cache_generation => {
                    // The user may already be waiting for this file.
                    let waiting = self.loading
                        && self.selected_file.as_deref() == Some(path.as_str())
                        && self.displayed_file != path;
                    self.cache.insert(path.clone(), diff);
                    if waiting {
                        self.load_diff(&path, ctx);
                    }
                }
                _ => {}
            }
        }
    }
    /// Reads the first files' diffs in order on one read worker, so the read lane stays open for
    /// the user's own clicks. Cancelled by the next file list.
    fn prefetch_diffs(&mut self, ctx: &egui::Context) {
        let Some(comparison) = self.comparison.clone() else {
            return;
        };
        self.prefetch.cancel();
        self.prefetch = Cancellation::default();
        let cancel = self.prefetch.clone();
        let generation = self.cache_generation;
        let (git, root, tx, ctx) = (self.git.clone(), self.path.clone(), self.sender.clone(), ctx.clone());
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            #[cfg(test)]
            crate::history_cache::tests::wait_for_read(&root);
            for entry in comparison.entries.iter().take(PREFETCH) {
                if cancel.is_cancelled() {
                    return;
                }
                if let Ok(diff) = git.commit_file_diff(&root, &comparison, entry, &cancel)
                    && diff.lines.len() <= CACHE_LINES
                {
                    let _ = tx.send(Event::Prefetched(generation, entry.path.clone(), diff));
                    ctx.request_repaint();
                }
            }
        });
    }
    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.show_in(ui, None);
    }

    pub(super) fn show_selected_diff(&mut self, ui: &mut egui::Ui) {
        self.poll(ui.ctx());
        self.view.images.bind(&self.git, &self.read_workers);
        if let Some(error) = &self.error { ui.colored_label(ui.visuals().error_fg_color, error); }
        if let Some(diff) = &self.diff {
            // The file's name line names a lasting read, so nothing is inserted above the diff.
            let waiting = self.waiting(ui.ctx());
            ui.label(RichText::new(if waiting { text("DiffRetainedLoading") } else { self.displayed_file.clone() }).strong());
            if self.loading {
                ui.multiply_opacity(STALE_OPACITY);
            }
            self.view.show(ui, diff);
        } else {
            let waiting = self.waiting(ui.ctx());
            crate::workspace_style::empty_state(ui, &text(if waiting { "CommitFilesLoading" } else { "DiffChooseFile" }));
        }
    }

    pub fn show_history(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        self.show_in(ui, Some(settings))
    }

    fn show_in(&mut self, ui: &mut egui::Ui, settings: Option<&mut Settings>) -> bool {
        let ctx = ui.ctx().clone();
        self.actions.show(&ctx, ui.is_enabled() || self.actions.modal(), &self.read_workers);
        if self.actions.modal() { ui.disable(); }
        self.poll(&ctx);
        self.view.images.bind(&self.git, &self.read_workers);
        ui.horizontal(|ui| {
            for (index, key) in [(0, "Commit"), (1, "ChangedFiles")] {
                if crate::workspace_style::accent_tab(ui, self.details_index == index, &text(key))
                    .clicked()
                {
                    self.details_index = index;
                }
            }
            if settings.is_none()
                && ui
                    .add_enabled(!self.loading, egui::Button::new(text("CommitRefresh")))
                    .clicked()
            {
                self.load_files(&ctx);
            }
            // One fixed slot beside the tabs: file action results, then read errors, then a
            // read that lasted past LOADING_DELAY. Nothing here moves the content below.
            if let Some(status) = &self.actions.status {
                ui.add(egui::Label::new(status).truncate());
            } else if let Some(error) = &self.error {
                ui.add(
                    egui::Label::new(RichText::new(error).color(ui.visuals().error_fg_color))
                        .truncate(),
                );
            } else if self.waiting(&ctx) {
                ui.add(
                    egui::Label::new(text(if self.diff.is_some() || self.comparison.is_some() {
                        "DiffRetainedLoading"
                    } else {
                        "CommitFilesLoading"
                    }))
                    .truncate(),
                );
            }
        });
        let Some(commit) = self.selected.clone() else {
            crate::workspace_style::empty_state(ui, &text("SelectCommit"));
            return false;
        };
        if self.details_index == 0 {
            if settings.is_some() {
                self.show_summary(ui, &commit);
                return false;
            }
            egui::ScrollArea::vertical()
                .id_salt("metadata")
                .max_height(125.)
                .show(ui, |ui| inspector_metadata(ui, &commit, &self.path));
            ui.separator();
        }
        ui.horizontal(|ui| {
            if self.worktree.is_some() {
                ui.label(text("HistoryComparingWorktree"));
                if ui.button(text("HistoryCompareParent")).clicked() {
                    self.worktree = None;
                    self.load_files(&ctx);
                }
                return;
            }
            let compare = ui.label(text("CommitFilesCompare"));
            let old = self.parent;
            egui::ComboBox::from_id_salt("parent").icon(crate::workspace_style::combo_caret)
                .selected_text(
                    commit
                        .parents
                        .get(self.parent)
                        .map(|p| {
                            strings::format(
                                "CommitFilesParent",
                                &[&(self.parent + 1).to_string(), p],
                            )
                        })
                        .unwrap_or_else(|| text("CommitFilesRoot")),
                )
                .show_ui(ui, |ui| {
                    for (index, parent) in commit.parents.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.parent,
                            index,
                            strings::format(
                                "CommitFilesParent",
                                &[&(index + 1).to_string(), parent],
                            ),
                        );
                    }
                })
                .response
                .labelled_by(compare.id);
            if old != self.parent {
                self.load_files(&ctx);
            }
        });
        ui.push_id("history_comparison", |ui| {
            let span = ui.available_width();
            let panel = egui::Panel::left("files");
            let panel = if let Some(settings) = settings.as_deref() {
                panel
                    .frame(crate::workspace_style::pane(
                        Palette::current(ui).canvas,
                        6,
                        2,
                    ))
                    .exact_size(Divider::HistoryFiles.size(ui, settings, span))
                    .resizable(false)
            } else {
                panel
                    .default_size(340.)
                    .max_size((span - 200.).max(160.))
                    .min_size(160.)
                    .resizable(true)
            };
            let ready = self.ready(&commit);
            let files = panel.show(ui, |ui| {
                if let Some(comparison) = self.comparison.clone() {
                    ui.scope(|ui| {
                        // The previous list stays in place, dimmed, until the new one arrives.
                        if !ready {
                            ui.multiply_opacity(STALE_OPACITY);
                        }
                        ui.spacing_mut().item_spacing.y = 0.;
                        egui::ScrollArea::vertical()
                            .id_salt("comparison_files")
                            .auto_shrink([false, false])
                            .show_rows(
                                ui,
                                FILE_ROW_HEIGHT,
                                comparison.entries.len(),
                                |ui, range| {
                                    let mut chosen = None;
                                    for entry in &comparison.entries[range] {
                                        let selected =
                                            self.selected_file.as_deref() == Some(&entry.path);
                                        let kind = RowKind::Diff {
                                            selected,
                                            enabled: ready,
                                        };
                                        let response = file_row(ui, entry, kind, &self.path);
                                        if response.clicked() {
                                            chosen = Some(entry.path.clone());
                                        }
                                        self.actions.menu_response(response, &commit, entry, comparison.parent.as_deref(), false);
                                    }
                                    chosen
                                },
                            )
                            .inner
                    })
                    .inner
                } else {
                    None
                }
            });
            if let Some(path) = files.inner {
                self.load_diff(&path, &ctx);
            }
            let resized = settings.is_some_and(|settings| {
                Divider::HistoryFiles.handle(ui, files.response.rect, span, settings)
            });
            let stale = !ready || self.loading && self.selected_file.as_deref() != Some(self.displayed_file.as_str());
            egui::CentralPanel::default().show(ui, |ui| {
                if let Some(diff) = &self.diff {
                    if stale {
                        ui.multiply_opacity(STALE_OPACITY);
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&self.displayed_file).strong())
                                .truncate(),
                        );
                        ui.monospace(&self.displayed_commit[..self.displayed_commit.len().min(8)]);
                    });
                    self.view.show(ui, diff);
                } else {
                    crate::workspace_style::empty_state(ui, &text("DiffChooseFile"));
                }
            });
            resized
        })
        .inner
    }

    fn show_summary(&mut self, ui: &mut egui::Ui, commit: &Commit) {
        // The header's height never depends on the commit and a new commit starts at the
        // top, so arrowing through History keeps the subject in one place.
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("commit_summary")
            .auto_shrink([false, false]);
        if self.summary_commit != commit.hash {
            self.summary_commit.clone_from(&commit.hash);
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show(ui, |ui| {
            summary_frame().show(ui, |ui| {
                let known = if self.parents_of == commit.hash { &self.parent_commits[..] } else { &[] };
                if let Some(parent) = summary(ui, commit, known, &self.path) {
                    self.jump = Some(parent);
                }
                let Some(comparison) = self.comparison.clone() else {
                    return;
                };
                // While the selected commit's files are read, the previous list stays,
                // dimmed and inert, so the pane does not empty and refill.
                let fresh = comparison.commit == commit.hash;
                if !fresh && !self.loading || comparison.entries.is_empty() {
                    return;
                }
                divider(ui);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    if !fresh {
                        ui.disable();
                        ui.multiply_opacity(STALE_OPACITY);
                    }
                    // A commit can list tens of thousands of files: only the rows on screen are
                    // drawn, and the open file with its diff, whose height the rows after it need.
                    let entries = &comparison.entries;
                    let open = fresh
                        .then_some(self.selected_file.as_deref())
                        .flatten()
                        .and_then(|path| entries.iter().position(|entry| entry.path == path));
                    let split = open.unwrap_or(entries.len());
                    let mut row = |ui: &mut egui::Ui, index: usize| {
                        let entry = &entries[index];
                        let expanded = fresh && self.selected_file.as_deref() == Some(&entry.path);
                        let response = file_row(ui, entry, RowKind::Summary { expanded }, &self.path);
                        if !fresh {
                            return response;
                        }
                        if response.clicked() {
                            if expanded {
                                self.selected_file = None;
                            } else {
                                self.load_diff(&entry.path, ui.ctx());
                            }
                        }
                        self.actions.menu_response(response.clone(), commit, entry, comparison.parent.as_deref(), false);
                        if expanded && self.displayed_commit == commit.hash
                            && self.displayed_file == entry.path
                            && let Some(diff) = &self.diff
                        {
                            // At most a pane's height, scrolling inside, so a long diff draws
                            // only its visible lines too.
                            let height = (ui.clip_rect().height() - SUMMARY_ROW_HEIGHT).max(SUMMARY_DIFF_MIN);
                            ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| self.view.show(ui, diff));
                        }
                        response
                    };
                    crate::workspace_style::visible_rows(ui, SUMMARY_ROW_HEIGHT, 0..split, &mut row);
                    if open.is_some() {
                        ui.push_id(("row", split), |ui| row(ui, split));
                        crate::workspace_style::visible_rows(ui, SUMMARY_ROW_HEIGHT, split + 1..entries.len(), &mut row);
                    }
                });
            });
        });
    }

}

/// The details pane while History shows rows not yet checked against the
/// repository (the startup preview, the first rows of an opened repository):
/// the same tabs and layout as [`Pane::show_history`], with the commit's
/// message but no files, which are read only once the rows are checked. The
/// pane then fills in place. `parents` are those History lists; a clicked parent link
/// goes to `jump`. Returns whether a divider was moved.
pub(super) fn show_unverified(
    ui: &mut egui::Ui,
    commit: &Commit,
    parents: &[Commit],
    worktree: &std::path::Path,
    details_index: &mut usize,
    settings: &mut Settings,
    jump: &mut Option<String>,
) -> bool {
    ui.horizontal(|ui| {
        for (index, key) in [(0, "Commit"), (1, "ChangedFiles")] {
            if crate::workspace_style::accent_tab(ui, *details_index == index, &text(key)).clicked() {
                *details_index = index;
            }
        }
    });
    if *details_index == 0 {
        egui::ScrollArea::vertical()
            .id_salt("commit_summary")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                summary_frame().show(ui, |ui| {
                    if let Some(parent) = summary(ui, commit, parents, worktree) {
                        *jump = Some(parent);
                    }
                });
            });
        return false;
    }
    ui.horizontal(|ui| {
        let compare = ui.label(text("CommitFilesCompare"));
        let parent = commit.parents.first().map_or_else(
            || text("CommitFilesRoot"),
            |parent| strings::format("CommitFilesParent", &["1", parent]),
        );
        ui.add_enabled_ui(false, |ui| {
            egui::ComboBox::from_id_salt("parent")
                .icon(crate::workspace_style::combo_caret)
                .selected_text(parent)
                .show_ui(ui, |_| {})
                .response
                .labelled_by(compare.id);
        });
    });
    ui.push_id("history_comparison", |ui| {
        let span = ui.available_width();
        let files = egui::Panel::left("files")
            .frame(crate::workspace_style::pane(Palette::current(ui).canvas, 6, 2))
            .exact_size(Divider::HistoryFiles.size(ui, settings, span))
            .resizable(false)
            .show(ui, |ui| ui.allocate_space(ui.available_size()));
        let resized = Divider::HistoryFiles.handle(ui, files.response.rect, span, settings);
        egui::CentralPanel::default()
            .show(ui, |ui| crate::workspace_style::empty_state(ui, &text("DiffChooseFile")));
        resized
    })
    .inner
}

const FILE_ROW_HEIGHT: f32 = 22.;
/// The Commit tab's file rows: its larger text and more room around it.
const SUMMARY_ROW_HEIGHT: f32 = 26.;
/// The least height of an open file's diff on the Commit tab, in a very short pane.
const SUMMARY_DIFF_MIN: f32 = 120.;

#[derive(Clone, Copy)]
enum RowKind {
    Diff { selected: bool, enabled: bool },
    Summary { expanded: bool },
}

fn file_row(ui: &mut egui::Ui, entry: &working::Change, kind: RowKind, _root: &std::path::Path) -> egui::Response {
    let palette = Palette::current(ui);
    let (selected, enabled) = match kind {
        RowKind::Diff { selected, enabled } => (selected, enabled && ui.is_enabled()),
        RowKind::Summary { expanded } => (expanded, ui.is_enabled()),
    };
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (height, size) = match kind {
        RowKind::Diff { .. } => (FILE_ROW_HEIGHT, crate::workspace_style::type_scale::BODY),
        RowKind::Summary { .. } => (SUMMARY_ROW_HEIGHT, crate::workspace_style::type_scale::DETAILS),
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), sense);
    let path = crate::path_text::PathText::new(ui.ctx(), &entry.path);
    let original = entry
        .original
        .as_ref()
        .map(|p| crate::path_text::PathText::new(ui.ctx(), p));
    // The change in words, not its one-letter code: "Added · src/main.rs".
    let label = strings::format("ChangedFileRow", &[&text(&format!("ChangeCode{}", entry.code)), path.spoken()]);
    response.widget_info(|| match kind {
        RowKind::Diff { .. } | RowKind::Summary { .. } => {
            egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, &label)
        }
    });
    let tooltip = original.map_or_else(
        || path.visual().to_owned(),
        |old| strings::format("FileActionPath", &[path.visual(), old.visual()]),
    );
    let highlighted = selected || enabled && response.hovered();
    let mut outline = (rect, egui::CornerRadius::ZERO);
    let color = if selected {
        outline = crate::workspace_style::paint_row_selection(ui, rect, (false, false), palette.selected);
        palette.selection_text
    } else if highlighted {
        ui.painter().rect_filled(rect, 0., palette.row_hover);
        palette.row_hover_text(palette.text)
    } else {
        palette.text
    };
    if response.has_focus() {
        ui.painter().rect_stroke(
            outline.0,
            outline.1,
            egui::Stroke::new(1., palette.focus),
            egui::StrokeKind::Inside,
        );
    }
    let font = egui::FontId::proportional(size);
    // Clear of the selection block's rounded edge.
    let mut x = rect.left() + crate::workspace_style::SELECTION_INSET + 4.;
    if let RowKind::Summary { expanded } = kind {
        let caret = if expanded { crate::workspace_style::icon::CARET_DOWN } else { crate::workspace_style::icon::CARET_RIGHT };
        // The row's own text color while highlighted, so the caret stays visible on the selection.
        let ink = if highlighted { color } else { palette.muted };
        crate::workspace_style::paint_icon(ui, egui::pos2(x + 5., rect.center().y), caret, 12., ink);
        x += 18.;
    }
    let mut path_rect = rect;
    {
        let center = egui::pos2(x + crate::workspace_style::BADGE_SIZE / 2., rect.center().y);
        crate::workspace_style::status_badge(ui, center, entry.code, entry.code == 'U', ui.visuals().dark_mode);
        path_rect.min.x = x + crate::workspace_style::BADGE_SIZE + 4.;
    }
    if let RowKind::Summary { .. } = kind {
        let ink = if highlighted { color } else { palette.muted };
        crate::workspace_style::paint_icon(ui, egui::pos2(path_rect.min.x + 8., rect.center().y), crate::workspace_style::icon::FILE, 16., ink);
        path_rect.min.x += 22.;
    }
    path_rect.max.x = (path_rect.max.x - 6.).max(path_rect.min.x);
    row_text(ui, path_rect, path.visual(), font, color);
    response.on_hover_text(tooltip)
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.prefetch.cancel();
    }
}
fn error_text(error: working::Error) -> String {
    crate::operations::error_log(&error.into())
}

/// The Commit tab's inset from the pane's edges.
fn summary_frame() -> egui::Frame {
    let margin = crate::commit_summary::MARGIN;
    egui::Frame::new().inner_margin(egui::Margin { left: margin, right: margin, top: margin / 2, bottom: margin })
}

/// The Commit tab above its files: author, SHA and parents, a divider, then the message.
/// Returns the parent whose link was clicked.
pub(super) fn summary(ui: &mut egui::Ui, commit: &Commit, parents: &[Commit], worktree: &std::path::Path) -> Option<String> {
    let jump = crate::commit_summary::header(ui, commit, parents, worktree);
    divider(ui);
    crate::commit_summary::message(ui, commit);
    jump
}

/// A thin line across the Commit tab with room above and below it.
fn divider(ui: &mut egui::Ui) {
    ui.add_space(crate::commit_summary::ROW_GAP / 2.);
    ui.separator();
    ui.add_space(crate::commit_summary::ROW_GAP / 2.);
}

fn inspector_metadata(ui: &mut egui::Ui, commit: &Commit, worktree: &std::path::Path) {
    let ctx = ui.ctx().clone();
    let p = crate::workspace_style::Palette::current(ui);
    ui.horizontal_top(|ui| {
        let (avatar, avatar_response) =
            ui.allocate_exact_size(egui::vec2(44., 44.), egui::Sense::hover());
        crate::history_row::paint_avatar(ui, avatar, commit, &p, worktree);
        if !commit.email.is_empty() {
            avatar_response.on_hover_text(&commit.email);
        }
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&commit.author);
                ui.label(
                    RichText::new(crate::dates::local(ui.ctx(), &commit.committed)).color(p.muted),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&commit.hash);
                if ui.button(text("HistoryCopySha")).clicked() {
                    ctx.copy_text(commit.hash.clone());
                }
            });
            ui.add(egui::Label::new(RichText::new(&commit.message).strong()).selectable(true));
            crate::workspace_style::collapsing_header(text("CommitMetadata")).show(ui, |ui| {
                ui.label(crate::history_row::author_details(ui.ctx(), commit));
                ui.label(crate::history_row::committer_details(ui.ctx(), commit));
                let parents = if commit.parents.is_empty() {
                    text("RootCommit")
                } else {
                    commit.parents.join(", ")
                };
                ui.label(crate::strings::format(
                    "RustCommitParentDetails",
                    &[&parents],
                ));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use shovel_core::process::{self, Lifetime};
    use std::time::{Duration, Instant};
    #[test]
    fn comparison_and_history_read_errors_bound_and_redact_git_output() {
        let failure = || shovel_core::git::Error::Command {
            outcome: shovel_core::process::Outcome::Exited,
            code: 128,
            output: format!(
                "fatal HTTPS://fixture:password@host/path?private\n{}",
                "ש".repeat(40000)
            ),
        };
        for (message, key) in [
            (error_text(failure().into()), "ActionReadFailed"),
            (crate::error_text(failure()), "HistoryFailed"),
        ] {
            let (status, detail) = message.split_once('\n').unwrap();
            assert_eq!(status, text(key));
            assert!(detail.starts_with("fatal HTTPS://[redacted]@host/path?[redacted]\n"));
            assert_eq!(detail.chars().count(), 32768);
        }
    }
    /// Arrowing through History keeps the eye in one place: the message's first line starts at
    /// the same point whatever the author, date or header content of the commit.
    #[test]
    fn commit_message_starts_at_one_place_for_every_commit() {
        let commit = |author: &str, at: &str, message: &str| Commit {
            hash: "b".repeat(40),
            parents: vec![],
            author: author.into(),
            email: String::new(),
            authored: at.parse().unwrap(),
            committer: author.into(),
            committer_email: String::new(),
            committed: at.parse().unwrap(),
            message: message.into(),
        };
        let subject_at = |commit: &Commit, subject: &str| {
            let output = egui::Context::default().run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.))),
                    ..Default::default()
                },
                |ui| {
                    summary(ui, commit, &[], std::path::Path::new("repo"));
                },
            );
            let pos = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == subject => Some(text.pos),
                _ => None,
            });
            output.drop_without_applying_deltas();
            pos.unwrap_or_else(|| panic!("{subject} not painted"))
        };
        let short = subject_at(&commit("Ada", "2026-11-05T12:00:00+02:00", "Short\n\nbody"), "Short");
        let long = subject_at(
            &commit(
                &"Grace Brewster Murray Hopper of the Harvard Mark I team ".repeat(4),
                "2025-01-30T23:59:59-11:00",
                "Merge branch 'feature/a-much-longer-name'",
            ),
            "Merge branch 'feature/a-much-longer-name'",
        );
        assert_eq!(short, long);
        // A rebased commit's committer block sits beside the author, on the same row.
        let mut rebased = commit("Ada", "2026-11-05T12:00:00+02:00", "Rebased

body");
        rebased.committer = "Grace".into();
        rebased.committed = "2026-11-06T09:30:00+01:00".parse().unwrap();
        assert_eq!(subject_at(&rebased, "Rebased"), short);
    }

    /// Commit details target: an expanded file shows its diff within 150 ms. Git starts cost
    /// about 150 ms each on Windows, so this holds only because the diffs are prefetched.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn prefetched_diffs_open_within_150_ms() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some("NUL".into()));
        let command = |args: &[&str]| {
            let mut all = vec!["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false"];
            all.extend(args);
            let result = process::run(
                &git.request(&root, all, Lifetime::AcceptedCommand, 1024 * 1024),
                &Cancellation::default(),
                None,
            )
            .unwrap();
            assert!(result.success(), "{result:?}");
            String::from_utf8(result.stdout).unwrap().trim().to_owned()
        };
        command(&["init", "--initial-branch=main"]);
        let original: String = (0..40).map(|i| format!("line {i}\n")).collect();
        std::fs::write(root.join("file.txt"), &original).unwrap();
        command(&["add", "--all"]);
        command(&["commit", "-m", "first"]);
        let parent = command(&["rev-parse", "HEAD"]);
        let added: String = (0..2000).map(|i| format!("added line {i}\n")).collect();
        std::fs::write(root.join("new.txt"), added).unwrap();
        std::fs::write(root.join("file.txt"), original.replace("line 20", "changed")).unwrap();
        command(&["add", "--all"]);
        command(&["commit", "-m", "second"]);
        let at = "2026-11-29T12:00:00+02:00".parse().unwrap();
        let commit = Commit {
            hash: command(&["rev-parse", "HEAD"]),
            parents: vec![parent],
            author: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            authored: at,
            committer: "Fixture".into(),
            committer_email: "fixture@example.invalid".into(),
            committed: at,
            message: "second".into(),
        };
        let ctx = egui::Context::default();
        let mut pane = Pane::new(root.clone(), Arc::new(git));
        pane.select(&commit, &ctx);
        let start = Instant::now();
        while pane.loading || pane.cache.len() < 2 {
            pane.poll(&ctx);
            assert!(start.elapsed() < Duration::from_secs(20), "prefetch did not finish");
            thread::sleep(Duration::from_millis(5));
        }
        for (path, lines) in [("new.txt", 2000), ("file.txt", 1)] {
            let opened = Instant::now();
            pane.load_diff(path, &ctx);
            while pane.loading || pane.displayed_file != path {
                pane.poll(&ctx);
                assert!(opened.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(1));
            }
            let elapsed = opened.elapsed();
            let diff = pane.diff.as_ref().unwrap();
            assert_eq!(diff.added as usize, lines, "{path}");
            assert!(elapsed < Duration::from_millis(150), "{path} took {elapsed:?}");
        }
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn comparison_renders_and_retains_exact_old_result_when_new_read_fails() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some("NUL".into()));
        let command = |args: Vec<&str>| {
            let result = process::run(
                &git.request(&root, args, Lifetime::AcceptedCommand, 1024 * 1024),
                &Cancellation::default(),
                None,
            )
            .unwrap();
            assert!(result.success(), "{result:?}");
            String::from_utf8(result.stdout).unwrap()
        };
        command(vec!["init", "--initial-branch=main"]);
        std::fs::write(root.join("file.txt"), "immutable text\n").unwrap();
        let other_file = "z-second-longer-file.txt";
        std::fs::write(root.join(other_file), "second file diff\n").unwrap();
        command(vec!["add", "--", "file.txt", other_file]);
        command(vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "initial",
        ]);
        let hash = command(vec!["rev-parse", "HEAD"]).trim().to_owned();
        let commit = Commit {
            hash: hash.clone(),
            parents: vec![],
            author: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            authored: "2026-11-05T12:00:00+02:00".parse().unwrap(),
            committer: "Fixture".into(),
            committer_email: "fixture@example.invalid".into(),
            committed: "2026-11-05T12:00:00+02:00".parse().unwrap(),
            message: "initial\n\nfull message".into(),
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let snapshot = git.inspect(&root, &Cancellation::default()).unwrap();
        let mut pane = Pane::new(root, Arc::new(git));
        pane.actions.snapshot = Some(snapshot);
        pane.select(&commit, &ctx);
        let settle = |pane: &mut Pane| {
            let start = Instant::now();
            while pane.loading {
                pane.poll(&ctx);
                assert!(start.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(10));
            }
        };
        settle(&mut pane);
        assert!(pane.error.is_none(), "{:?}", pane.error);
        assert!(pane.diff.is_none());
        assert!(pane.selected_file.is_none());
        let settings = std::cell::RefCell::new(Settings::default());
        let frame = |pane: &mut Pane, size: [f32; 2], events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                    events,
                    ..Default::default()
                },
                |ui| {
                    pane.show_history(ui, &mut settings.borrow_mut());
                },
            )
        };
        let click_with = |pane: &mut Pane, label: &str, button| {
            let size = [1200., 500.];
            let output = frame(pane, size, vec![]);
            let bounds = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                });
            output.drop_without_applying_deltas();
            let bounds = bounds.unwrap_or_else(|| panic!("missing clickable {label}"));
            let pos = egui::pos2(
                (bounds.x0 + bounds.x1) as f32 / 2.,
                (bounds.y0 + bounds.y1) as f32 / 2.,
            );
            frame(pane, size, vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
            for pressed in [true, false] {
                frame(
                    pane,
                    size,
                    vec![egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                )
                .drop_without_applying_deltas();
            }
        };
        let click = |pane: &mut Pane, label: &str| click_with(pane, label, egui::PointerButton::Primary);
        let mut output = frame(&mut pane, [1200., 500.], vec![]);
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        let paints = |label| {
            shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == label)
            })
        };
        for label in ["initial", "full message", "file.txt", other_file] {
            assert!(paints(label), "{label}");
        }
        for label in ["immutable text", "Path", "Refresh"] {
            assert!(!paints(label), "{label}");
        }

        click_with(&mut pane, "Added · file.txt", egui::PointerButton::Secondary);
        let mut menu = frame(&mut pane, [1200., 500.], vec![]);
        let tree = menu.platform_output.accesskit_update.take();
        menu.drop_without_applying_deltas();
        let labels = tree.unwrap().nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect::<Vec<_>>();
        for key in ["FileMenuOpen", "FileExternalDiff", "FileMenuExplorer", "HistoricalRestore", "FileBlameMenu", "FileHistoryMenu", "HistoricalTree", "HistoricalSave", "FileMenuCopy", "FileMenuCopyFull"] {
            assert!(labels.contains(&text(key)), "missing {key}: {labels:?}");
        }
        frame(&mut pane, [1200., 500.], vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]).drop_without_applying_deltas();

        click(&mut pane, "Added · file.txt");
        settle(&mut pane);
        assert!(pane.diff.as_ref().unwrap().lines.iter().any(|l| l.text == "immutable text"));
        click(&mut pane, "Added · file.txt");
        assert!(pane.selected_file.is_none());

        click(&mut pane, &text("ChangedFiles"));
        click(&mut pane, "Added · file.txt");
        settle(&mut pane);
        assert_eq!(pane.details_index, 1);
        for size in [[1200., 500.], [760., 320.]] {
            let output = frame(&mut pane, size, vec![]);
            let text_left = |label| {
                output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.x),
                        _ => None,
                    })
                    .reduce(f32::min)
                    .unwrap()
            };
            let path_column = text_left("file.txt");
            assert_eq!(text_left(other_file), path_column);
            let badge_left = output
                .shapes
                .iter()
                .filter_map(|shape| crate::workspace_style::added_badge_rect(&shape.shape))
                .map(|rect| rect.left())
                .reduce(f32::min)
                .unwrap();
            assert!(badge_left < path_column);
            output.drop_without_applying_deltas();
        }
        let size = [1200., 500.];
        let start = egui::pos2(337.5, 200.);
        let end = start + egui::vec2(70., 0.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for event in [
            egui::Event::PointerMoved(start),
            button(start, true),
            egui::Event::PointerMoved(end),
            button(end, false),
        ] {
            frame(&mut pane, size, vec![event]).drop_without_applying_deltas();
        }
        let width = settings
            .borrow()
            .get("HistoryFilesWidth")
            .and_then(serde_json::Value::as_f64);
        assert!(
            width.is_some_and(|width| (405. ..415.).contains(&width)),
            "{width:?}"
        );
        let directory = temp.path().join("profile");
        let mut store = shovel_core::settings::SettingsStore::new(directory.clone());
        store.load().unwrap();
        store.save(&settings.borrow()).unwrap();
        let mut restored = shovel_core::settings::SettingsStore::new(directory)
            .load()
            .unwrap();
        assert_eq!(
            restored
                .get("HistoryFilesWidth")
                .and_then(serde_json::Value::as_f64),
            width
        );
        let reopened = egui::Context::default().run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                ..Default::default()
            },
            |ui| assert!(!pane.show_history(ui, &mut restored)),
        );
        let divider_x = width.unwrap() as f32;
        assert!(reopened.shapes.iter().any(|shape| {
            matches!(
                &shape.shape,
                egui::Shape::Text(text)
                  if text.galley.text() == "file.txt" && text.pos.x >= divider_x
            )
        }));
        reopened.drop_without_applying_deltas();

        click(&mut pane, &format!("Added · {other_file}"));
        settle(&mut pane);
        assert_eq!(pane.displayed_file, other_file);
        let mut missing = commit;
        missing.hash = "a".repeat(40);
        pane.select(&missing, &ctx);
        settle(&mut pane);
        assert!(pane.error.is_some());
        assert_eq!(pane.displayed_commit, hash);
        assert_eq!(pane.displayed_file, other_file);
        assert!(
            pane.diff
                .as_ref()
                .unwrap()
                .lines
                .iter()
                .any(|l| l.text == "second file diff")
        );
    }
}
