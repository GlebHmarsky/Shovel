//! Opt-in worktree markers and opt-in ahead/behind counts per repository tab. Only tabs with
//! a marker color are scanned for local changes; tabs with counts on only read Git's last
//! fetch time. The tab strip only consumes published status.
//!
//! Each scan that lists rows (the shown tab's, and a marked tab's whenever its identity is
//! known) keeps them as that tab's last known Local Changes, so switching to it draws its
//! files and count in the first frame while Local Changes reads them again. These rows are
//! display only: every action waits for the editor's own read.
use super::*;
use egui::Color32;
use shovel_core::divergence::State;
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant, SystemTime},
};

const KEY: &str = "RepositoryTabMarkers";
/// Repositories whose tab shows ↓behind ↑ahead, by path key; absent means off.
const COUNTS_KEY: &str = "RepositoryTabCounts";
/// How often a tab with a chosen marker color is checked for local changes while Windows does
/// not watch its repository, and how soon a failed check is tried again.
const INTERVAL: Duration = Duration::from_secs(15);
/// How often a tab with counts on and no marker rereads Git's last fetch time without a watch.
const FETCH_INTERVAL: Duration = Duration::from_secs(60);
/// A watched repository is checked again when its watch reports a change (`invalidate`); this
/// slow fallback only covers notifications Windows may drop, so an idle window starts no Git.
const WATCHED_INTERVAL: Duration = Duration::from_secs(300);
/// Estimated bytes one tab's last known rows may hold; a larger list is not kept, and
/// Local Changes then shows that tab's files only after its own read.
pub(crate) const PREVIEW_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Color {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl Color {
    pub(super) const ALL: [Self; 6] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
    ];

    pub(super) fn properties(self) -> (&'static str, &'static str, Color32) {
        match self {
            Self::Red => ("red", "TabMarkerRed", Color32::from_rgb(245, 68, 62)),
            Self::Orange => ("orange", "TabMarkerOrange", Color32::from_rgb(255, 150, 30)),
            Self::Yellow => ("yellow", "TabMarkerYellow", Color32::from_rgb(255, 202, 36)),
            Self::Green => ("green", "TabMarkerGreen", Color32::from_rgb(110, 207, 56)),
            Self::Blue => ("blue", "TabMarkerBlue", Color32::from_rgb(31, 174, 236)),
            Self::Purple => (
                "purple",
                "TabMarkerPurple",
                Color32::from_rgb(191, 115, 222),
            ),
        }
    }
}

pub(super) fn color(settings: &Settings, path: &Path) -> Option<Color> {
    let key = shovel_core::case::path_key(path);
    let saved = settings.get(KEY)?.get(key)?.as_str()?;
    Color::ALL
        .into_iter()
        .find(|color| color.properties().0 == saved)
}

/// Whether the tab for `path` shows its pull/push counts.
pub(super) fn counts_shown(settings: &Settings, path: &Path) -> bool {
    let key = shovel_core::case::path_key(path);
    settings
        .get(COUNTS_KEY)
        .and_then(|values| values.get(key))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Checking,
    Clean,
    Changed,
    Unavailable,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checking => "TabMarkerChecking",
            Self::Clean => "TabMarkerClean",
            Self::Changed => "TabMarkerChanged",
            Self::Unavailable => "TabMarkerUnavailable",
        }
    }
}

pub(super) fn paint_marker(painter: &egui::Painter, center: egui::Pos2, color: Color, status: Status) {
    let (_, _, color) = color.properties();
        if status == Status::Changed {
            painter.circle_filled(center, 4., color);
        } else {
            painter.circle_stroke(center, 3.5, egui::Stroke::new(1.3, color));
            if matches!(status, Status::Checking | Status::Unavailable) {
                painter.hline(
                    center.x - 1.5..=center.x + 1.5,
                    center.y,
                    egui::Stroke::new(1., color),
                );
            }
        }
}

pub(super) fn picker(ui: &mut egui::Ui, current: Option<Color>) -> Option<Option<Color>> {
    crate::context_menu::separator(ui);
    let mut choice = None;
    // The same swatches as the Appearance accent: the current choice, or "no marker", is ringed.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        for color in Color::ALL.map(Some).into_iter().chain([None]) {
            let (label, fill) = match color {
                Some(color) => (color.properties().1, Some(color.properties().2)),
                None => ("TabMarkerClear", None),
            };
            let label = strings::text(label);
            if workspace_style::swatch(ui, fill, current == color, &label).clicked() {
                choice = Some(color);
            }
        }
    });
    choice
}

struct Observation {
    read: Read,
    due: Option<Instant>,
    /// When it was read.
    at: Instant,
}

enum Read {
    Marker(Status),
    Count(Option<usize>),
    /// Only Git's last fetch time was read: a tab with counts on and no marker.
    Fetch,
}

struct Scan {
    id: u64,
    count: bool,
    cancel: Cancellation,
    result: Receiver<ScanResult>,
}

struct ScanResult {
    read: Read,
    rows: Option<Arc<[shovel_core::working::Change]>>,
    /// `FETCH_HEAD`'s time when the worktree's Git folder was known; `Some(None)`: never fetched.
    fetched: Option<Option<SystemTime>>,
}

/// A tab's last listed rows.
struct Preview {
    rows: Arc<[shovel_core::working::Change]>,
    /// Read while the tab was shown, and not invalidated since.
    verified: bool,
    bytes: usize,
}

/// Estimated inline and heap bytes of `rows`.
fn estimated_bytes(rows: &[shovel_core::working::Change]) -> usize {
    rows.iter()
        .map(|row| {
            std::mem::size_of::<shovel_core::working::Change>()
                + row.path.len()
                + row.original.as_ref().map_or(0, String::len)
                + row.submodule.len()
                + row.head_object.len()
                + row.index_object.len()
                + row.head_mode.len()
                + row.index_mode.len()
                + row.worktree_mode.len()
        })
        .sum()
}

/// Keeps `rows` as tab `id`'s last known rows, or none when they are too large to keep.
fn keep_preview(previews: &mut HashMap<u64, Preview>, id: u64, rows: Arc<[shovel_core::working::Change]>, verified: bool) {
    let bytes = estimated_bytes(&rows);
    if bytes > PREVIEW_BYTES {
        previews.remove(&id);
    } else {
        previews.insert(id, Preview { rows, verified, bytes });
    }
}

#[derive(Default)]
pub(super) struct Controller {
    observations: HashMap<u64, Observation>,
    scan: Option<Scan>,
    /// Each tab's last known Local Changes rows, at most [`PREVIEW_BYTES`] apiece.
    previews: HashMap<u64, Preview>,
    /// Counts from the last automatic fetch, until the tab's own comparison runs again.
    fetch_counts: HashMap<u64, crate::auto_fetch::Counts>,
    /// When Git last fetched in each tab's worktree, by Shovel or any other tool.
    fetched: HashMap<u64, Option<SystemTime>>,
    /// How the last user command in each tab not shown ended, until the tab is opened.
    outcomes: HashMap<u64, Outcome>,
    /// Screenshots and tests: the work a tab shows, in place of the Activity runs'.
    #[cfg(test)]
    pub(crate) pinned_work: HashMap<u64, crate::operations::TabWork>,
}

/// A success badge lapses after this on a tab nobody opens; a failure stays until it is opened.
const SUCCESS_SHOWN: Duration = Duration::from_secs(60);

/// The badge a tab shows after a user command ended there while another tab was shown.
pub(super) struct Outcome {
    pub failed: bool,
    /// The tooltip line: "Push origin/main: Pushed 3 commits".
    pub text: String,
    at: Instant,
}

/// What a tab shows beside its name and in its tooltip.
pub(super) struct Summary {
    pub branch: Option<String>,
    pub state: State,
    /// `None` until read; `Some(None)` when Git has never fetched there.
    pub fetched: Option<Option<SystemTime>>,
}

impl Summary {
    /// `(behind, ahead)`: both zero unless the comparison is exact.
    pub fn counts(&self) -> (u64, u64) {
        match self.state {
            State::Available { ahead, behind } => (behind, ahead),
            _ => (0, 0),
        }
    }
}

impl Controller {
    pub fn record_fetch(&mut self, id: u64, counts: Option<crate::auto_fetch::Counts>, fetched: Option<SystemTime>) {
        if let Some(counts) = counts {
            self.fetch_counts.insert(id, counts);
        }
        if fetched.is_some() {
            self.fetched.insert(id, fetched);
        }
    }
    /// Publishes `status` for tab `id` without a scan for an hour.
    #[cfg(test)]
    pub(crate) fn observe(&mut self, id: u64, status: Status) {
        let due = Some(Instant::now() + Duration::from_secs(3600));
        self.observations.insert(id, Observation { read: Read::Marker(status), due, at: Instant::now() });
    }
    /// Tab `id`'s last check, made `ago` earlier.
    #[cfg(test)]
    pub(crate) fn checked_ago(&mut self, id: u64, ago: Duration) {
        if let Some(observation) = self.observations.get_mut(&id) {
            observation.at -= ago;
        }
    }
    /// The tab's own comparison is newer than the automatic fetch's.
    pub fn compared(&mut self, id: u64) {
        self.fetch_counts.remove(&id);
    }
    /// A user command ended in tab `id` while it was not shown. A later success never hides
    /// a failure the user has not seen.
    pub fn finished(&mut self, id: u64, failed: bool, text: String) {
        if failed || !self.outcomes.get(&id).is_some_and(|old| old.failed) {
            self.outcomes.insert(id, Outcome { failed, text, at: Instant::now() });
        }
    }
    /// Tab `id`'s badge, with how long a success badge has left.
    pub fn outcome(&self, id: u64) -> Option<(&Outcome, Option<Duration>)> {
        let outcome = self.outcomes.get(&id)?;
        if outcome.failed {
            return Some((outcome, None));
        }
        let left = SUCCESS_SHOWN.checked_sub(outcome.at.elapsed()).filter(|left| !left.is_zero())?;
        Some((outcome, Some(left)))
    }
    /// The tab is shown: its badge has been seen.
    pub fn seen(&mut self, id: u64) {
        self.outcomes.remove(&id);
    }
    pub fn summary(&self, tab: &Tab) -> Summary {
        let fetched = self.fetched.get(&tab.id).copied();
        match self.fetch_counts.get(&tab.id) {
            Some(counts) => Summary { branch: counts.branch.clone(), state: counts.state, fetched },
            None => Summary {
                branch: tab.observed_snapshot().and_then(|s| s.branch.clone()),
                state: tab.divergence.state(),
                fetched,
            },
        }
    }
    pub fn preview_rows(&self, tab: &Tab) -> Option<Arc<[shovel_core::working::Change]>> {
        self.previews
            .get(&tab.id)
            .filter(|_| !tab.view.identity_blocked)
            .map(|preview| preview.rows.clone())
    }
    pub fn verified_conflicts(&self, tab: &Tab) -> Option<bool> {
        if tab.view.identity_blocked {
            return None;
        }
        self.previews
            .get(&tab.id)
            .filter(|preview| preview.verified)
            .map(|preview| {
                preview.rows.iter()
                    .any(|row| row.group == shovel_core::working::Group::Conflicted)
            })
    }
    /// Tab `tab`'s last known rows have an unresolved file, verified or not: the conflict
    /// marks stay drawn while Local Changes is read again, so they never flash.
    pub fn has_conflicts(&self, tab: &Tab) -> bool {
        !tab.view.identity_blocked
            && self.previews.get(&tab.id).is_some_and(|preview| {
                preview.rows.iter().any(|row| row.group == shovel_core::working::Group::Conflicted)
            })
    }
    /// Estimated bytes tab `id`'s last known rows hold, counted in the tab memory budget.
    pub fn preview_bytes(&self, id: u64) -> usize {
        self.previews.get(&id).map_or(0, |preview| preview.bytes)
    }
    pub fn status(&self, tab: &Tab) -> Status {
        if tab.view.identity_blocked {
            return Status::Unavailable;
        }
        self.observations
            .get(&tab.id)
            .map_or(Status::Checking, |observation| match observation.read {
                Read::Marker(status) => status,
                Read::Count(Some(0)) => Status::Clean,
                Read::Count(Some(_)) => Status::Changed,
                Read::Count(None) => Status::Unavailable,
                Read::Fetch => Status::Checking,
            })
    }

    pub fn count(&self, tab: &Tab) -> Option<usize> {
        if tab.view.identity_blocked {
            return None;
        }
        match self.observations.get(&tab.id)?.read {
            Read::Count(count) => count,
            Read::Marker(Status::Clean) => Some(0),
            Read::Marker(_) | Read::Fetch => None,
        }
    }

    pub fn invalidate(&mut self, id: u64) {
        if let Some(preview) = self.previews.get_mut(&id) {
            preview.verified = false;
        }
        if let Some(read) = self.observations.get_mut(&id) {
            read.due = Some(Instant::now());
        }
        if let Some(scan) = &self.scan
            && scan.id == id
        {
            scan.cancel.cancel();
        }
    }

    /// The window got the focus back. A tab whose repository Windows watches and that was
    /// checked within `recent` needs no read: its watch reports every change. Any other tab
    /// is checked again now, as History is.
    pub fn focused(&mut self, tab: &Tab, recent: Duration) {
        let watched = tab.view.watch.as_ref().is_some_and(repository_watch::Watch::available);
        let old = self.observations.get(&tab.id).is_some_and(|observation| observation.at.elapsed() >= recent);
        if !watched || old {
            self.invalidate(tab.id);
        }
    }

    /// Tab `id`'s refs changed outside Shovel, as a fetch from another tool changes them: a
    /// counts-only tab rereads Git's last fetch time now rather than at its watched fallback.
    pub fn refs_changed(&mut self, id: u64) {
        if let Some(observation) = self.observations.get_mut(&id)
            && matches!(observation.read, Read::Fetch)
        {
            observation.due = Some(Instant::now());
        }
    }

    pub fn reset(&mut self) {
        self.observations.clear();
        self.previews.clear();
        if let Some(scan) = &self.scan {
            scan.cancel.cancel();
        }
    }

    /// Tab `id` has no marker color any more: its checks and last known rows go. Its fetch
    /// time and counts stay for the tab strip.
    pub fn unmark(&mut self, id: u64) {
        self.observations.remove(&id);
        self.previews.remove(&id);
        self.invalidate(id);
    }

    /// Tab `id` closed, or another repository answers at its path: nothing it showed stays.
    pub fn forget(&mut self, id: u64) {
        self.unmark(id);
        self.fetch_counts.remove(&id);
        self.fetched.remove(&id);
    }
}

impl Workspace {
    pub(super) fn set_tab_marker(&mut self, id: u64, marker: Option<Color>, ctx: &egui::Context) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        let key = shovel_core::case::path_key(&tab.path);
        let mut values = self
            .settings
            .get(KEY)
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(color) = marker {
            values.insert(key, serde_json::json!(color.properties().0));
            // Scan it for local changes now rather than when a counts-only read falls due.
            self.tab_markers.invalidate(id);
        } else {
            values.remove(&key);
            self.tab_markers.unmark(id);
        }
        self.settings.set(KEY, serde_json::Value::Object(values));
        self.preferences_dirty = true;
        ctx.request_repaint();
    }

    pub(super) fn set_tab_counts(&mut self, id: u64, shown: bool, ctx: &egui::Context) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        let key = shovel_core::case::path_key(&tab.path);
        let mut values = self
            .settings
            .get(COUNTS_KEY)
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        if shown {
            values.insert(key, serde_json::json!(true));
            self.tab_markers.invalidate(id);
        } else {
            values.remove(&key);
        }
        self.settings.set(COUNTS_KEY, serde_json::Value::Object(values));
        self.preferences_dirty = true;
        ctx.request_repaint();
    }

    pub(super) fn poll_tab_markers(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let active = self.tabs.get(self.selected).and_then(|tab| {
            (!tab.view.identity_blocked && tab.history.is_some()).then_some(tab.id)
        });
        let marked = |tab: &Tab| color(&self.settings, &tab.path).is_some();
        let counted = |tab: &Tab| counts_shown(&self.settings, &tab.path);
        // Tabs that need nothing are never scanned; the selected tab's count is separate.
        let watched = |tab: &Tab| !tab.view.identity_blocked && (marked(tab) || counted(tab));
        let markers = &mut self.tab_markers;
        if let Some(scan) = &markers.scan {
            match scan.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                result => {
                    if !scan.cancel.is_cancelled()
                        && let Some(tab) = self.tabs.iter().find(|tab| {
                            tab.id == scan.id
                                && !tab.view.identity_blocked
                                && (Some(tab.id) == active || watched(tab))
                        })
                    {
                        let result = result.unwrap_or(ScanResult {
                            read: if scan.count {
                                Read::Count(None)
                            } else {
                                Read::Marker(Status::Unavailable)
                            },
                            rows: None,
                            fetched: None,
                        });
                        if let Some(fetched) = result.fetched {
                            markers.fetched.insert(tab.id, fetched);
                        }
                        if let Some(rows) = result.rows {
                            let shown = Some(tab.id) == active;
                            if shown {
                                for editor in &mut self.editors {
                                    if tab.owns_editor(editor) {
                                        editor.seed_preview(rows.clone());
                                    }
                                }
                            }
                            keep_preview(&mut markers.previews, tab.id, rows, shown);
                        }
                        let retry = matches!(result.read, Read::Count(None) | Read::Marker(Status::Unavailable));
                        let last = markers.observations.get(&scan.id).and_then(|old| match old.read {
                            Read::Count(Some(count)) => Some(count),
                            _ => None,
                        });
                        // The last count stays while a read cannot replace it: it failed, read
                        // only the fetch time, or found changes without listing them.
                        let read = match (result.read, last) {
                            (Read::Count(None) | Read::Marker(Status::Unavailable) | Read::Fetch, Some(count)) => {
                                Read::Count(Some(count))
                            }
                            (Read::Marker(Status::Changed), Some(count)) if count > 0 => Read::Count(Some(count)),
                            (read, _) => read,
                        };
                        let os_watched = tab.view.watch.as_ref().is_some_and(repository_watch::Watch::available);
                        let due = if retry {
                            Some(INTERVAL)
                        } else if os_watched && (marked(tab) || counted(tab)) {
                            Some(WATCHED_INTERVAL)
                        } else if marked(tab) {
                            Some(INTERVAL)
                        } else {
                            counted(tab).then_some(FETCH_INTERVAL)
                        };
                        markers.observations.insert(scan.id, Observation { read, due: due.map(|after| now + after), at: now });
                    }
                    markers.scan = None;
                }
            }
        }
        if self.closing
            || self.pending_exit
            || self.confirm_exit_without_save
            || self.git_selection.busy()
            || self.read_workers.stopping()
        {
            return;
        }
        let Some(git) = &self.git else {
            return;
        };
        let selected = self
            .tabs
            .get(self.selected)
            .filter(|tab| Some(tab.id) == active);
        let count = selected.filter(|tab| {
            markers.observations.get(&tab.id).is_none_or(|observation| {
                observation.due.is_some_and(|due| due <= now)
                    || !matches!(observation.read, Read::Count(_))
            })
        });
        let next = self
            .tabs
            .iter()
            .filter(|tab| watched(tab))
            .map(|tab| {
                (
                    tab,
                    markers.observations.get(&tab.id).and_then(|read| read.due),
                )
            })
            .min_by_key(|(_, due)| *due);
        let next = count.map(|tab| (tab, None)).or(next);
        let Some((tab, due)) = next else {
            return;
        };
        if let Some(delay) = due
            .and_then(|due| due.checked_duration_since(now))
            .filter(|d| !d.is_zero())
        {
            ctx.request_repaint_after(delay);
            return;
        }

        let (tx, result) = mpsc::channel();
        let cancel = Cancellation::default();
        let count = Some(tab.id) == active;
        let marker = marked(tab);
        if count && let Some(preview) = markers.previews.get_mut(&tab.id) {
            preview.verified = false;
        }
        markers.scan = Some(Scan {
            id: tab.id,
            count,
            cancel: cancel.clone(),
            result,
        });
        let expected = tab
            .observed_snapshot()
            .map(|snapshot| snapshot.identity.fingerprint.clone())
            .or_else(|| self.known_identity(&tab.path));
        let path = tab.path.clone();
        let git_directory = tab.observed_snapshot().map(|snapshot| snapshot.git_directory.clone());
        let git = git.clone();
        let ctx = ctx.clone();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            let fetched = git_directory.map(|directory| crate::auto_fetch::last_fetch(&directory));
            // A marked tab lists its rows too, so switching to it shows them at once.
            let mut result = match expected.as_deref().filter(|_| count || marker) {
                None if !marker && !count => ScanResult { read: Read::Fetch, rows: None, fetched: None },
                Some(expected) => {
                    let rows = git.local_change_rows(&path, expected, &cancel).ok();
                    let count = rows.as_ref().map(|rows| {
                        rows.iter()
                            .map(|entry| entry.path.as_str())
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                    });
                    ScanResult {
                        read: Read::Count(count),
                        rows: rows.map(Arc::from),
                        fetched: None,
                    }
                }
                None => ScanResult {
                    read: Read::Marker(
                        match git.has_local_changes(&path, expected.as_deref(), &cancel) {
                            Ok(true) => Status::Changed,
                            Ok(false) => Status::Clean,
                            Err(_) => Status::Unavailable,
                        },
                    ),
                    rows: None,
                    fetched: None,
                },
            };
            result.fetched = fetched;
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history_view::tests::Fixture,
        workspace_interaction_tests::{frame, sidebar_click, sidebar_point},
    };

    #[test]
    fn picker_rings_the_current_marker_or_no_marker() {
        for (current, ringed) in [(Some(Color::Green), "TabMarkerGreen"), (None, "TabMarkerClear")] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(picker(ui, current).is_none());
            });
            output.textures_delta.clear();
            let tree = output.platform_output.accesskit_update.take().unwrap();
            let swatches: Vec<_> = tree
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::RadioButton)
                .map(|(_, node)| (node.label().unwrap().to_owned(), node.toggled()))
                .collect();
            assert_eq!(swatches.len(), Color::ALL.len() + 1);
            for (label, toggled) in swatches {
                let on = label == strings::text(ringed);
                assert_eq!(toggled, Some(on.into()), "{label}");
            }
        }
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn switching_to_a_marked_tab_shows_its_last_known_files_at_once_and_updates_them_in_place() {
        use crate::history_view::tests::{painted, wait};
        let first = Fixture::new();
        let second = Fixture::new();
        let ctx = egui::Context::default();
        let mut app = first.app(&ctx);
        app.settings.set("CommitInWorkspace", serde_json::json!(true));
        app.draft_store = Some(shovel_core::drafts::Store { directory: first._temp.path().join("drafts") });
        let id = app.tabs[0].id;
        app.set_tab_marker(id, Some(Color::Red), &ctx);
        app.open(second.root.clone(), &ctx);
        wait(&mut app, &ctx);
        // A background marker scan lists the rows that light the dot, and keeps them.
        std::fs::write(first.root.join("dirty.txt"), "changed\n").unwrap();
        app.tab_markers.invalidate(id);
        let deadline = Instant::now() + Duration::from_secs(60);
        while app.tab_markers.scan.is_some()
            || app.tab_markers.count(&app.tabs[0]) != Some(1)
            || app.tab_markers.preview_rows(&app.tabs[0]).is_none()
        {
            assert!(Instant::now() < deadline, "the marked tab was not scanned");
            app.receive(&ctx);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.selected, 1);
        // Changed after that scan: the first frame shows the last known rows, the read adds it.
        std::fs::write(first.root.join("added.txt"), "added\n").unwrap();
        app.select_tab(0, &ctx);
        app.open_commit();
        let shows = |texts: &[(String, egui::Pos2)], text: &str| texts.iter().any(|(painted, _)| painted.contains(text));
        let texts = painted(&mut app, &ctx);
        assert!(app.editors[0].context.is_none(), "the first frame must not wait for a read");
        assert!(shows(&texts, "dirty.txt"), "{texts:?}");
        assert!(shows(&texts, "Local Changes (1)"), "{texts:?}");
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let texts = painted(&mut app, &ctx);
            assert!(shows(&texts, "dirty.txt"), "the file list blanked: {texts:?}");
            if shows(&texts, "added.txt") && app.editors[0].current_context().is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "Local Changes did not read the new file");
            app.receive(&ctx);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn context_menu_marks_only_the_chosen_tab_and_tracks_native_changes() {
        let fixture = Fixture::new();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = fixture.app(&ctx);
        app.settings
            .set("CommitInWorkspace", serde_json::json!(true));
        let other_path = fixture._temp.path().join("unmarked");
        app.ensure_tab(other_path.clone());
        let id = app.tabs[0].id;
        let other = app.tabs[1].id;
        let marker_color = Color::Blue.properties().2;
        let painted = |app: &mut Workspace| {
            let output = frame(&ctx, app, vec![]);
            let markers: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Circle(circle)
                        if circle.fill == marker_color || circle.stroke.color == marker_color =>
                    {
                        Some(circle.fill == marker_color)
                    }
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            markers
        };
        let wait_count = |app: &mut Workspace, expected| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                app.receive(&ctx);
                if app.tab_markers.count(&app.tabs[0]) == Some(expected)
                    && app.tab_markers.scan.is_none()
                {
                    return;
                }
                assert!(
                    Instant::now() < deadline,
                    "expected {expected} changed paths"
                );
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_count(&mut app, 0);
        assert!(painted(&mut app).is_empty());
        let partial = fixture.root.join("partial.txt");
        std::fs::write(&partial, "staged").unwrap();
        fixture.command(&["add", "partial.txt"], &[]);
        std::fs::write(&partial, "unstaged").unwrap();
        let untracked_dir = fixture.root.join("untracked");
        std::fs::create_dir(&untracked_dir).unwrap();
        for name in ["one.txt", "two.txt"] {
            std::fs::write(untracked_dir.join(name), name).unwrap();
        }
        wait_count(&mut app, 3);
        assert!(sidebar_point(&ctx, &mut app, "Local Changes (3)").is_some());
        fixture.command(&["reset", "--", "partial.txt"], &[]);
        std::fs::remove_file(partial).unwrap();
        for name in ["one.txt", "two.txt"] {
            std::fs::remove_file(untracked_dir.join(name)).unwrap();
        }
        wait_count(&mut app, 0);
        sidebar_click(&ctx, &mut app, "history", egui::PointerButton::Secondary);
        assert!(sidebar_point(&ctx, &mut app, "Red tab marker").is_some());
        sidebar_click(
            &ctx,
            &mut app,
            "Blue tab marker",
            egui::PointerButton::Primary,
        );
        assert!(color(&app.settings, &fixture.root) == Some(Color::Blue));
        assert!(color(&app.settings, &other_path).is_none());

        let wait_status = |app: &mut Workspace, status| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                app.receive(&ctx);
                if app.tab_markers.status(&app.tabs[0]) == status && app.tab_markers.scan.is_none()
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "last status: {:?}",
                    app.tab_markers.status(&app.tabs[0])
                );
                thread::sleep(Duration::from_millis(5));
            }
            // Only the marked tab is scanned: the other has no marker and no counts.
            assert!(app.tab_markers.observations.contains_key(&id));
            assert!(!app.tab_markers.observations.contains_key(&other));
        };
        let poll_due = |app: &mut Workspace| {
            app.tab_markers.observations.get_mut(&id).unwrap().due = Some(Instant::now());
        };
        wait_status(&mut app, Status::Clean);
        assert_eq!(painted(&mut app), [false]);
        let file = fixture.root.join("local.txt");
        std::fs::write(&file, "new file").unwrap();
        poll_due(&mut app);
        wait_status(&mut app, Status::Changed);
        assert_eq!(painted(&mut app), [true]);

        fixture.command(&["add", "local.txt"], &[]);
        poll_due(&mut app);
        wait_status(&mut app, Status::Changed);
        fixture.command(&["commit", "-m", "save changes"], &[]);
        poll_due(&mut app);
        wait_status(&mut app, Status::Clean);
        assert_eq!(painted(&mut app), [false]);

        let profile = fixture._temp.path().join("profile");
        let mut store = SettingsStore::new(profile.clone());
        store.load().unwrap();
        store.save(&app.settings).unwrap();
        let restored = SettingsStore::new(profile).load().unwrap();
        assert!(color(&restored, &fixture.root) == Some(Color::Blue));

        sidebar_click(&ctx, &mut app, "history", egui::PointerButton::Secondary);
        sidebar_click(
            &ctx,
            &mut app,
            "Clear tab marker",
            egui::PointerButton::Primary,
        );
        app.receive(&ctx);
        assert!(painted(&mut app).is_empty());
        assert!(color(&app.settings, &fixture.root).is_none());
        wait_count(&mut app, 0);
    }
}
