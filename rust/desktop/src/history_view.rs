//! History presentation that survives reads: rows, selection, scroll anchor and
//! notices. No repository command is owned here.
use super::*;
pub(super) use shovel_core::git::HistoryRead as Read;
/// The remote configuration read with a history, for the tab's remotes cache.
pub(super) type Remotes = Result<shovel_core::remotes::Configuration, String>;
use shovel_core::history_filter::Filter;
use shovel_core::history_stream::Stream;
use shovel_core::identity::Identity;
use std::time::{Duration, Instant};

/// A listing still streaming after this long asks Git for its row count, so
/// the scrollbar covers the whole history; shorter listings finish first.
const COUNT_AFTER: Duration = Duration::from_millis(300);

pub(super) enum Navigation {
    First,
    Commit(isize),
    Repository(isize),
}

pub(super) fn keyboard_step(
    ctx: &egui::Context,
    list: &egui::Response,
    row_focus: Option<egui::Id>,
    has_entries: bool,
) -> Option<Navigation> {
    let focused = row_focus.or_else(|| list.has_focus().then_some(list.id));
    if let Some(id) = focused {
        ctx.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
    } else if !has_entries || ctx.memory(|memory| memory.focused().is_some()) {
        return None;
    }
    let (key, count) = ctx.input_mut(|input| {
        if !input.modifiers.is_none() {
            return None;
        }
        [
            egui::Key::Home,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
        ]
        .into_iter()
        .filter(|key| *key != egui::Key::Home || focused.is_some() && has_entries)
        .find_map(|key| {
            let count = input.count_and_consume_key(egui::Modifiers::NONE, key);
            (count != 0).then_some((key, count as isize))
        })
    })?;
    if !list.has_focus() {
        list.request_focus();
    }
    // Egui also handles initial arrow events as spatial focus traversal.
    ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
    match key {
        egui::Key::Home => Some(Navigation::First),
        egui::Key::ArrowUp => Some(Navigation::Commit(-count)),
        egui::Key::ArrowDown => Some(Navigation::Commit(count)),
        egui::Key::ArrowLeft => Some(Navigation::Repository(-count)),
        egui::Key::ArrowRight => Some(Navigation::Repository(count)),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct State {
    pub generation: u64,
    /// Cancels the latest read; its rows keep it to stop their stream when replaced.
    pub read_cancel: Cancellation,
    /// When the latest read started, to time its first rows.
    pub read_started: Option<Instant>,
    /// When the read whose result is published now started: branch, tag and stash changes
    /// that succeeded before it are shown by it (see `ref_optimistic`).
    pub published_read: Option<Instant>,
    /// Counts published History reads, each of which replaces the tab's snapshot; what views
    /// derive from the snapshot (sorted sidebar lists, the file actions' copy) is rebuilt
    /// only when this changes.
    pub history_revision: u64,
    pub prewarm: bool,
    pub preview: Option<(shovel_core::git::Snapshot, chrono::DateTime<chrono::Utc>)>,
    pub initial_history: bool,
    /// When the tab was last shown or left; background tiers age from it.
    pub last_use: Option<Instant>,
    /// How much of the tab stays in memory (see `tab_memory`).
    pub tier: tab_memory::Tier,
    pub bytes: usize,
    pub stale: bool,
    pub identity_blocked: bool,
    pub checking_identity: bool,
    pub reopen_commit_owner: Option<String>,
    pub validated: Option<Instant>,
    pub watch: Option<repository_watch::Watch>,
    pub external_history_change: bool,
    pub stash_selection: stashes::SidebarSelection,
    /// The branch, tag, worktree or submodule row the user last picked in the sidebar
    /// (`sidebar_panel::row_key`); `None` until they pick one, whatever History selects.
    pub sidebar_selection: Option<String>,
    pub pending_stash_reveal: Option<String>,
    pub pending_file_reveal: Option<String>,
    pub offset: egui::Vec2,
    pub restore_offset: Option<egui::Vec2>,
    /// The commit that was the top visible row before a refresh, and how far the
    /// view was scrolled into it; the view returns to it once the stream lists it.
    pub anchor: Option<(String, f32)>,
    /// The whole message of the selected commit when its row keeps only the
    /// subject: the hash, and the message once read.
    pub message: Option<(String, Option<String>)>,
    /// Stops the message read of a commit that is no longer selected.
    pub message_cancel: Cancellation,
    pub current_lane_color: Option<usize>,
    pub filter: history_filter::State,
}
impl State {
    pub(super) fn restored() -> Self {
        Self { prewarm: true, ..Self::default() }
    }
    pub fn begin(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.stale = true;
        self.checking_identity = false;
        self.validated = None;
        self.generation
    }
    pub fn published(&mut self) {
        self.stale = false;
        self.validated = Some(Instant::now());
    }
    pub fn clear_views(&mut self) {
        self.stash_selection = Default::default();
        self.pending_stash_reveal = None;
        self.anchor = None;
        self.offset = egui::Vec2::ZERO;
        self.restore_offset = Some(self.offset);
    }
}
#[derive(Debug)]
pub(super) struct Failure {
    pub message: String,
    pub identity: bool,
}
impl Failure {
    pub(super) fn interrupted() -> Self {
        Self {
            message: strings::text("RustHistoryWorkerFailed"),
            identity: false,
        }
    }
}
impl From<shovel_core::git::Error> for Failure {
    fn from(error: shovel_core::git::Error) -> Self {
        Self {
            message: error_text(error),
            identity: false,
        }
    }
}
fn identity_failure(changed: bool) -> Failure {
    Failure {
        message: strings::text(if changed {
            "IdentityChanged"
        } else {
            "IdentityUnavailable"
        }),
        identity: true,
    }
}

/// `previous` is the shown history's identity and, unless this read must
/// publish fresh rows, its refs fingerprint.
pub(super) fn read_expected(
    git: &Git,
    path: &std::path::Path,
    previous: Option<(&Identity, Option<&str>)>,
    expected_identity: Option<&str>,
    initial_history: Option<&dyn Fn(&HistoryIndex)>,
    filter: Option<&Filter>,
    cancel: &Cancellation,
) -> Result<(Read, Remotes), Failure> {
    let identity = shovel_core::identity::read(path).map_err(|_| {
        if shovel_core::identity::bare_repository(path) {
            Failure {
                message: strings::text("IdentityBareRepository"),
                identity: true,
            }
        } else {
            identity_failure(false)
        }
    })?;
    if expected_identity.is_some_and(|expected| !identity.matches_recorded_fingerprint(expected))
        || previous.is_some_and(|(previous, _)| previous != &identity)
    {
        return Err(identity_failure(true));
    }
    let previous_fingerprint = previous.and_then(|(_, fingerprint)| fingerprint);
    let result = git.read_history_and_remotes(
        path,
        &identity,
        previous_fingerprint,
        initial_history,
        filter,
        cancel,
    );
    if shovel_core::identity::read(path).ok().as_ref() != Some(&identity) {
        return Err(identity_failure(true));
    }
    let (read, remotes) = result?;
    Ok((read, remotes.map_err(|error| strings::text(&error.code()))))
}
#[cfg(test)]
fn read(
    git: &Git,
    path: &std::path::Path,
    previous: Option<&History>,
    first: bool,
) -> Result<Read, Failure> {
    read_expected(
        git,
        path,
        previous.map(|h| (&h.snapshot.identity, (!first).then_some(h.snapshot.fingerprint.as_str()))),
        previous.map(|h| h.snapshot.identity.fingerprint.as_str()),
        None,
        None,
        &Cancellation::default(),
    )
    .map(|(read, _)| read)
}
pub(super) enum Filtered {
    /// The first rows of the filter, and the stream of the rest.
    Rows(Box<HistoryIndex>, Option<Stream>),
    /// The refs had moved, so the whole history was read again with the filter.
    Reloaded(Read, Remotes),
}
/// The rows of a changed filter (`None` lists All Commits again).
pub(super) fn read_filter(
    git: &Git,
    history: &History,
    path: &std::path::Path,
    filter: Option<&Filter>,
    cancel: &Cancellation,
) -> Result<Filtered, Failure> {
    let result = git.stream_rows(history, filter, cancel);
    if shovel_core::identity::read(&history.snapshot.worktree).ok().as_ref() != Some(&history.snapshot.identity) {
        return Err(identity_failure(true));
    }
    match result {
        Err(shovel_core::git::Error::Changed) if !cancel.is_cancelled() => {
            let fingerprint = &history.snapshot.identity.fingerprint;
            let (read, remotes) =
                read_expected(git, path, None, Some(fingerprint), None, filter, cancel)?;
            Ok(Filtered::Reloaded(read, remotes))
        }
        result => result.map(|(rows, stream)| Filtered::Rows(Box::new(rows), stream)).map_err(Into::into),
    }
}

/// Run on a read worker once the first rows were sent: send each later
/// segment as `Event::Rows`, and Git's count of all rows (`count`, for All
/// Commits) once the listing takes long enough for the scrollbar to matter.
/// Returns the `RowsDone` that ends the stream.
#[allow(clippy::too_many_arguments)]
pub(super) fn stream_rows(
    mut stream: Stream,
    mut count: Option<(Git, History)>,
    id: u64,
    generation: u64,
    sender: &Sender<Event>,
    ctx: &egui::Context,
    cancel: &Cancellation,
) -> Event {
    let started = Instant::now();
    let mut counter = None;
    let result = loop {
        if started.elapsed() >= COUNT_AFTER
            && let Some((git, history)) = count.take()
        {
            let (sender, ctx, cancel) = (sender.clone(), ctx.clone(), cancel.clone());
            counter = thread::Builder::new()
                .spawn(move || {
                    if let Ok(rows) = git.count_history(&history, &cancel) {
                        let _ = sender.send(Event::RowCount(id, generation, rows));
                        ctx.request_repaint();
                    }
                })
                .ok();
        }
        match stream.next(cancel) {
            Ok(Some(segment)) => {
                let _ = sender.send(Event::Rows(id, generation, Box::new(segment)));
                ctx.request_repaint();
            }
            Ok(None) => break Ok(()),
            Err(error) => break Err(error_text(error)),
        }
    };
    drop(stream);
    if let Some(counter) = counter {
        let _ = counter.join();
    }
    Event::RowsDone(id, generation, result)
}

impl Workspace {
    pub(super) fn warm_restored_tabs(&mut self, ctx: &egui::Context) {
        if self.closing || self.pending_exit || self.confirm_exit_without_save
            || self.git_selection.busy() || self.scheduler.has_accepted_work()
            || self.tabs.iter().any(|tab| tab.loading)
        {
            return;
        }
        let Some(active) = self.tabs.get(self.selected) else { return; };
        let Some(validated) = active.view.validated.filter(|_| active.history.is_some()) else { return; };
        let Some(id) = self.tabs.iter().find(|tab| {
            tab.id != active.id && tab.view.prewarm && tab.rows.is_none()
                && tab.error.is_none() && !tab.view.identity_blocked
        }).map(|tab| tab.id) else { return; };
        let wait = std::time::Duration::from_millis(300).saturating_sub(validated.elapsed());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
        } else if self.read_workers.idle() {
            self.refresh_owner(id, ctx);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    pub(super) fn activate_history(&mut self, index: usize, ctx: &egui::Context) {
        if self.closing || self.pending_exit || self.confirm_exit_without_save {
            return;
        }
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if tab.view.identity_blocked {
            return;
        }
        if tab.loading {
            let _ = tab.start_watching(ctx);
            return;
        }
        if tab.history.is_none()
            || tab.view.reopen_commit_owner.is_some()
            || tab.refresh_again
            || tab.view.stale
            || tab.view.watch.as_ref().is_none_or(|watch| !watch.available())
            || tab
                .view
                .validated
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(30))
        {
            tab.refresh_again = false;
            self.refresh_at(index, ctx);
            return;
        }
        if tab.view.checking_identity {
            return;
        }
        // Cached rows publish immediately. Activation still validates the directory
        // identity off-thread, without running Git for fresh rows.
        tab.view.generation = tab.view.generation.wrapping_add(1);
        tab.view.checking_identity = true;
        let generation = tab.view.generation;
        let id = tab.id;
        let path = tab.path.clone();
        let expected = tab.history.as_ref().unwrap().snapshot.identity.clone();
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let lease = self.read_workers.start(Cancellation::default());
        thread::spawn(move || {
            let _lease = lease;
            let result = shovel_core::identity::read(&path)
                .map_err(|_| identity_failure(false))
                .and_then(|identity| {
                    if identity == expected {
                        Ok(())
                    } else {
                        Err(identity_failure(true))
                    }
                });
            let _ = tx.send(Event::CachedIdentity(id, generation, result));
            ctx.request_repaint();
        });
    }

    /// Read the whole message of the selected commit when its row keeps only
    /// the subject (rows past `FULL_MESSAGES`). One small read per selection;
    /// selecting another commit cancels a read still waiting for Git.
    pub(super) fn read_selected_message(&mut self, ctx: &egui::Context) {
        let Some(git) = self.git.clone() else { return };
        let Some(tab) = self.tabs.get_mut(self.selected) else { return };
        let (Some(rows), Some(hash), Some(history)) = (&tab.rows, &tab.selected, &tab.history) else { return };
        if rows.position(hash).is_none_or(|row| rows.index.has_message(row))
            || tab.view.message.as_ref().is_some_and(|(read, _)| read == hash)
        {
            return;
        }
        tab.view.message = Some((hash.clone(), None));
        tab.view.message_cancel.cancel();
        tab.view.message_cancel = Cancellation::default();
        let cancel = tab.view.message_cancel.clone();
        let (id, hash, snapshot) = (tab.id, hash.clone(), history.snapshot.clone());
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            let message = git.history_commit(&snapshot, &hash, &cancel).map(|commit| commit.message);
            let _ = sender.send(Event::Message(id, hash, message));
            ctx.request_repaint();
        });
    }
}
impl Tab {
    pub(super) fn finish_history_home(&mut self) {
        self.view.offset.y = 0.;
        self.view.anchor = None;
        self.view.restore_offset = Some(self.view.offset);
        self.scroll_selected = false;
        self.selected = self.rows.as_ref().and_then(history_rows::Rows::first_hash);
    }

    /// The selected commit with its whole message when that was read.
    pub(super) fn selected_commit(&self) -> Option<shovel_core::git::Commit> {
        let mut commit = self.rows.as_ref()?.commit(self.selected.as_ref()?)?;
        if let Some((hash, Some(message))) = &self.view.message
            && *hash == commit.hash
        {
            commit.message.clone_from(message);
        }
        Some(commit)
    }

    pub(super) fn show_initial_history(&mut self, rows: HistoryIndex) {
        self.selected = (!rows.is_empty()).then(|| rows.hash(0));
        self.rows = Some(history_rows::Rows::fixed(rows));
        self.view.initial_history = true;
        self.estimate_cache();
    }

    pub(super) fn discard_initial_history(&mut self) {
        if std::mem::take(&mut self.view.initial_history) {
            self.rows = None;
            self.selected = None;
            self.scroll_selected = false;
            self.view.clear_views();
            self.estimate_cache();
        }
    }

    pub(super) fn publish_history(&mut self, read: Read, first: bool) {
        self.view.published_read = self.view.read_started.or_else(|| Some(Instant::now()));
        self.view.history_revision = self.view.history_revision.wrapping_add(1);
        self.owner_snapshot = Some(history_cache::metadata(read.snapshot()));
        match read {
            Read::Unchanged(snapshot) => self.history.as_mut().unwrap().snapshot = *snapshot,
            Read::Rows(history, rows, _) => self.replace_history_rows(*history, *rows, first),
        }
        if let Some(history) = &self.history {
            self.view.stash_selection.retain(&history.snapshot.references);
        }
        self.view.preview = None;
        self.view.initial_history = false;
        self.error = None;
        self.estimate_cache();
        self.loading = false;
        self.view.published();
    }

    /// New rows for the tab. After an ordinary refresh the selection and the
    /// top visible commit stay where they were once the stream lists them.
    fn replace_history_rows(&mut self, history: History, rows: HistoryIndex, first: bool) {
        // Rows cut to their first screen keep the anchor of the view they had,
        // which may lie past the rows still here.
        let cut = self.rows.as_ref().is_some_and(|rows| !rows.whole());
        let kept = cut.then(|| self.view.anchor.take()).flatten();
        let anchor = (!first).then(|| kept.or_else(|| self.top_anchor())).flatten();
        let previous_total = self.rows.as_ref().map(history_rows::Rows::total);
        let filtered = self.view.filter.filtered();
        let mut rows = history_rows::Rows::new(rows, self.view.generation, self.view.read_cancel.clone());
        rows.first_rows = self.view.read_started.map(|started| started.elapsed());
        if !first && !filtered {
            // Keep the list's size until Git counts the new listing.
            rows.expected = previous_total;
        }
        let previous = self.rows.replace(rows);
        if !first
            && !cut
            && let Some(mut previous) = previous
            && let Some(rows) = &mut self.rows
        {
            // The old rows stay drawn past the new stream until it reaches the view
            // and the selection (see `rows_arrived`); dropping their stream stops it.
            rows.keep_previous(std::mem::take(&mut previous.index));
        }
        self.history = Some(history);
        self.view.anchor = None;
        if first || self.selected.is_none() {
            self.selected = self.rows.as_ref().and_then(history_rows::Rows::first_hash);
            self.view.offset = egui::vec2(self.view.offset.x, 0.);
            self.view.restore_offset = Some(self.view.offset);
        } else if anchor.is_none() {
            self.view.offset.y = 0.;
            self.view.restore_offset = Some(self.view.offset);
        }
        self.view.anchor = anchor;
        self.rows_arrived();
    }

    pub(super) fn top_anchor(&self) -> Option<(String, f32)> {
        if self.view.offset.y <= 0.5 {
            return None;
        }
        let top = (self.view.offset.y / history_row::HEIGHT).floor() as usize;
        let hash = self.rows.as_ref()?.hash(top)?;
        Some((hash, self.view.offset.y - top as f32 * history_row::HEIGHT))
    }

    /// Rows were added: resolve what waited for them (the scroll anchor, a
    /// located commit, the current lane color, a selection that is gone).
    pub(super) fn rows_arrived(&mut self) {
        let Some(rows) = &self.rows else { return };
        if let Some((hash, into)) = &self.view.anchor {
            if let Some(row) = rows.position(hash) {
                self.view.offset.y = row as f32 * history_row::HEIGHT + into;
                self.view.restore_offset = Some(self.view.offset);
                self.view.anchor = None;
            } else if !rows.streaming {
                self.view.anchor = None;
            }
        }
        if let Some((hash, _)) = &self.locating
            && rows.position(hash).is_some()
        {
            self.selected = Some(hash.clone());
            self.scroll_selected = true;
            self.view.anchor = None;
            self.locating = None;
        }
        if !rows.streaming && self.selected.as_ref().is_none_or(|hash| rows.position(hash).is_none()) {
            self.selected = rows.first_hash();
        }
        // The new stream has reached the view and the selection: the rows it
        // replaced are no longer drawn.
        if self.view.anchor.is_none() && self.selected.as_ref().is_none_or(|hash| rows.position(hash).is_some())
            && let Some(rows) = &mut self.rows
        {
            rows.drop_previous();
        }
        if self.view.current_lane_color.is_none() {
            self.update_lane_color();
        }
    }

    pub(super) fn history_notice(&self, ctx: &egui::Context) -> String {
        if self.view.initial_history {
            return strings::text("HistoryCheckingRefs");
        }
        if let Some((_, saved_at)) = &self.view.preview {
            return strings::format(
                if self.loading {
                    "HistoryStartupCached"
                } else {
                    "RustHistoryStartupRetained"
                },
                &[&crate::dates::local(ctx, saved_at)],
            );
        }
        if self.view.filter.pending(&self.path) {
            return strings::text("HistoryFiltering");
        }
        if self.loading {
            return strings::text(if self.rows.is_some() {
                "HistoryRefreshing"
            } else {
                "HistoryLoading"
            });
        }
        if self.view.stale {
            return strings::text("RustHistoryStale");
        }
        let Some(rows) = &self.rows else {
            return strings::text("HistoryNotLoaded");
        };
        let (count, read) = (rows.len() as u64, rows.len().to_string());
        if let Some(error) = &rows.failed {
            return strings::plural("HistoryStreamFailed", count, &[&read, error]);
        }
        if rows.streaming {
            return match rows.expected.filter(|expected| *expected > rows.len()) {
                Some(expected) => strings::plural("HistoryStreamingOf", expected as u64, &[&read, &expected.to_string()]),
                None => strings::plural("HistoryStreaming", count, &[&read]),
            };
        }
        if rows.is_empty() {
            return strings::text(if self.view.filter.filtered() { "HistoryFilterNoMatch" } else { "HistoryEmptyAll" });
        }
        if self.history.as_ref().is_some_and(|h| h.snapshot.shallow) {
            return strings::plural("HistoryShallowEnd", count, &[&read]);
        }
        strings::plural("HistoryListed", count, &[&read])
    }
}

#[cfg(test)]
#[path = "history_view_tests.rs"]
pub(crate) mod tests;
#[cfg(test)]
#[path = "history_view_navigation_tests.rs"]
mod navigation_tests;
#[cfg(test)]
#[path = "history_view_refresh_tests.rs"]
mod refresh_tests;
