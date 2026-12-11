//! The header block: the project name over its branch, with a running Git operation rolled in.
//!
//! The block keeps one fixed, clipped size and works on two levels. Housekeeping (history and
//! status reads, staging, locating) never rolls; a small spinner beside the project name shows
//! it. A Git operation (Fetch, Pull, Push, Sync, Checkout, Rebase, Clone, Commit…) rolls the
//! name line only: the name slides up and out while the operation slides in, and the branch line
//! below stays. Back-to-back operations and Sync's steps swap text in place. A thin bar along the
//! block's bottom edge shows Git's progress where Git counts it, and slides where it does not.
//! With Windows client-area animations off the roll is instant and the bar does not slide.
use crate::{
    git_progress::Console,
    strings::{self, text},
    workspace_style::{self, Palette},
};
use eframe::egui::{self, Color32, RichText};
use shovel_core::{network::Stage, process::OutputCallback, scheduler::Scheduler, sync::Step};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Length of one roll in seconds. The owner tunes this.
pub const ROLL_SECONDS: f64 = 1.0;
/// An operation stays fully visible at least this long, so short ones do not flash. Tunable.
pub const MIN_BUSY_SECONDS: f64 = 1.5;
/// Fetch is usually quick: its bar appears only once it has run this long.
pub const FETCH_BAR_DELAY: f64 = 1.0;
/// Housekeeping shorter than this shows no spinner, so quick reads do not flicker.
pub const HOUSEKEEPING_DELAY: f64 = 0.25;
/// Quick index edits from Local Changes are housekeeping; they would roll the header on every click.
pub const QUIET_LABELS: [&str; 3] = ["CommitPhaseStage", "CommitPhaseUnstage", "CommitPhaseDiscard"];
/// Gap between the name row and the branch row, as in the idle layout before the roll existed.
const ROW_GAP: f32 = 1.;
const DETAIL_HEIGHT: f32 = 17.;
const BAR_HEIGHT: f32 = 2.;
/// The bar keeps this far from the frame's sides, clear of its rounded corners.
const BAR_INSET: f32 = 4.;
/// One sweep of the sliding bar.
const SWEEP_SECONDS: f64 = 1.6;
const SPINNER: f32 = 13.;
pub(crate) const SMALL_SPINNER: f32 = 9.;
const GAP: f32 = 6.;

/// What Git reported for one running operation, written by its worker.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reported {
    /// The Sync step running now.
    pub step: Option<Step>,
    /// Git's latest progress line, such as "Receiving objects: 45% (9/20)".
    pub line: Option<String>,
    /// How much of the whole transfer is done, 0 to 1, where Git counts it.
    pub fraction: Option<f32>,
    /// The remote an automatic fetch reads.
    pub remote: Option<String>,
}

pub use crate::git_progress::parse_progress;

/// Which operation a report belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// An operation the Activity controller started, by its run's sequence number.
    Run(u64),
    /// An operation another view started and Activity records (Clone), by its scheduler request.
    Request(u64),
    /// The automatic fetch of this worktree.
    Automatic(PathBuf),
}

#[derive(Default)]
struct Entry {
    reported: Reported,
    /// Git's redacted output so far, progress lines rewritten in place, for Activity.
    console: Console,
}

/// Git's latest progress per running operation. Workers write it from Git's pipes; the header
/// and Activity read it each frame. The lock is held only to copy a few fields.
#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<HashMap<Key, Entry>>>);

impl Board {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Entry>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn with<T>(&self, key: &Key, change: impl FnOnce(&mut Reported) -> T) -> T {
        change(&mut self.entries().entry(key.clone()).or_default().reported)
    }
    pub fn get(&self, key: &Key) -> Option<Reported> {
        self.entries().get(key).map(|entry| entry.reported.clone())
    }
    /// The output so far of the running operation under `key`, for Activity's detail pane.
    pub fn console(&self, key: &Key) -> Option<String> {
        self.entries().get(key).map(|entry| entry.console.text().to_owned())
    }
    fn automatic_entry<T>(&self, path: &Path, read: impl Fn(&Entry) -> T) -> Option<T> {
        self.entries().iter().find_map(|(key, entry)| match key {
            Key::Automatic(fetched) if crate::Workspace::same_path(fetched, path) => Some(read(entry)),
            _ => None,
        })
    }
    /// The automatic fetch report for `path`, compared as Shovel compares worktree paths.
    pub fn automatic(&self, path: &Path) -> Option<Reported> {
        self.automatic_entry(path, |entry| entry.reported.clone())
    }
    /// The automatic fetch output for `path`.
    pub fn automatic_console(&self, path: &Path) -> Option<String> {
        self.automatic_entry(path, |entry| entry.console.text().to_owned())
    }
    /// The operation reached `stage`: a new Git step starts its line and bar afresh.
    pub fn stage(&self, key: &Key, stage: Stage) {
        self.with(key, |reported| {
            match stage {
                Stage::Validating | Stage::Reconciling => return,
                Stage::Syncing(step) => reported.step = Some(step),
                _ => {}
            }
            reported.line = None;
            reported.fraction = None;
        });
    }
    pub fn set_remote(&self, key: &Key, remote: String) {
        self.with(key, |reported| reported.remote = Some(remote));
    }
    /// The operation ended; the header keeps what it last showed for its minimum time.
    pub fn forget(&self, key: &Key) {
        self.entries().remove(key);
    }
    /// Records one parsed line; the bar never moves back within a step.
    fn report(&self, key: &Key, line: String, fraction: Option<f32>) {
        self.with(key, |reported| {
            let fraction = match (reported.fraction, fraction) {
                (Some(old), Some(new)) => Some(old.max(new)),
                (old, new) => new.or(old),
            };
            reported.line = Some(line);
            reported.fraction = fraction;
        });
    }
    /// A pipe callback that reads Git's progress from stderr into this board under `key`, keeps
    /// both pipes' complete lines, redacted, as the operation's console, then hands every chunk on
    /// to `forward`. Git separates progress updates with carriage returns. A partial line waits
    /// for its end, so a credential split across chunks is redacted whole.
    pub fn observe(&self, key: Key, ctx: &egui::Context, forward: Option<OutputCallback>) -> OutputCallback {
        let board = self.clone();
        let ctx = ctx.clone();
        let pending = Mutex::new([Vec::<u8>::new(), Vec::new()]);
        Arc::new(move |stderr, bytes| {
            if let Some(forward) = &forward {
                forward(stderr, bytes);
            }
            let complete = {
                let mut pending = pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let pending = &mut pending[usize::from(stderr)];
                pending.extend_from_slice(bytes);
                match pending.iter().rposition(|b| matches!(b, b'\r' | b'\n')) {
                    Some(end) => pending.drain(..=end).collect::<Vec<_>>(),
                    None => {
                        if pending.len() > 4096 {
                            pending.clear();
                        }
                        return;
                    }
                }
            };
            let text = shovel_core::network::redact(&String::from_utf8_lossy(&complete));
            board.entries().entry(key.clone()).or_default().console.push(&text);
            let latest = if stderr { text.split(['\r', '\n']).filter_map(parse_progress).next_back() } else { None };
            if let Some((line, fraction)) = latest {
                board.report(&key, line, fraction);
            }
            ctx.request_repaint();
        })
    }
}

/// A user operation for the header, from the cached Activity runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub request: u64,
    pub label: &'static str,
    /// The remote, branch or commit it acts on ("origin/master").
    pub target: Option<String>,
    pub status: String,
    pub running: bool,
    /// Further user operations waiting for this repository.
    pub queued: usize,
    pub reported: Reported,
}

/// When an operation shows the progress bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bar {
    #[default]
    Hidden,
    /// Once it has run [`FETCH_BAR_DELAY`]: Fetch is usually done before then.
    Delayed,
    Shown,
}

/// The bar for an Activity label: network transfers and Clone show it, local work does not.
pub fn bar(label: &str) -> Bar {
    match label {
        // A stash reports no fraction; a long one (many Git LFS files) slides after a second.
        "Fetch" | "ForcePushReview" | "ActionTitleStashCreate" | "ActionTitleStashApply" | "ActionTitleStashPop" => {
            Bar::Delayed
        }
        "Pull" | "Push" | "Sync" | "ForcePushRun" | "ActionTitleClone" | "RepositoryLfsFetch"
        | "RepositoryLfsPull" | "RepositoryLfsPrune" => Bar::Shown,
        _ => Bar::Hidden,
    }
}

/// The rolled-in line's leading name: the toolbar button's word where there is one.
fn title(label: &str) -> String {
    match label {
        "ActionTitleClone" => text("HeaderClone"),
        _ => text(label).trim_end_matches('…').trim_end().to_owned(),
    }
}

/// What the rolled-in line shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    /// The operation's identity: a new one restarts the Fetch bar's delay.
    pub id: u64,
    pub title: String,
    /// Muted context after the title, most important first, cut to the width.
    pub context: Vec<String>,
    pub bar: Bar,
    pub fraction: Option<f32>,
    /// While a request here waits behind another, the second line in place of the branch:
    /// "Pull: waiting for Create stash".
    pub waiting: Option<String>,
    /// How long until a request that just started waiting shows [`Self::waiting`], in seconds.
    pub waiting_in: Option<f64>,
}

impl Busy {
    pub fn user(activity: Activity) -> Self {
        let title = title(activity.label);
        let mut context = Vec::new();
        if !activity.running {
            context.push(text("HeaderWaiting"));
        }
        if let Some(step) = activity.reported.step {
            context.push(text(match step {
                Step::Fetch => "HeaderSyncFetching",
                Step::Pull => "HeaderSyncPulling",
                Step::Push => "HeaderSyncPushing",
            }));
        }
        match (activity.reported.line, activity.target) {
            (Some(line), _) => context.push(line),
            (None, Some(target)) => context.push(target),
            (None, None) if activity.running && !activity.status.is_empty() && activity.status != title => {
                context.push(activity.status);
            }
            _ => {}
        }
        if activity.queued > 0 {
            context.push(strings::format("HeaderQueued", &[&activity.queued.to_string()]));
        }
        Self {
            id: activity.request,
            title,
            context,
            bar: if activity.running { bar(activity.label) } else { Bar::Hidden },
            fraction: activity.reported.fraction,
            waiting: None,
            waiting_in: None,
        }
    }

    /// An automatic fetch: Fetch, in the background, from its remote.
    pub fn automatic(id: u64, reported: Reported) -> Self {
        let mut context = vec![text("HeaderBackground")];
        context.extend(reported.remote);
        context.extend(reported.line);
        Self { id, title: text("Fetch"), context, bar: Bar::Delayed, fraction: reported.fraction, ..Self::default() }
    }

    pub fn context_line(&self) -> String {
        self.context.join(", ")
    }
}

/// The header's operation: the selected repository's user work, else its running automatic
/// fetch. A Clone shows in any header, as it belongs to no repository yet.
pub fn current(
    operations: &crate::operations::Controller,
    automatic: &Board,
    scheduler: &Scheduler,
    path: Option<&Path>,
) -> Option<Busy> {
    if let Some(activity) = operations.header_activity(path, scheduler) {
        let mut busy = Busy::user(activity);
        if let Some(path) = path {
            let (waiting, waiting_in) = operations.header_waiting(path, scheduler);
            busy.waiting = waiting;
            busy.waiting_in = waiting_in.map(|after| after.as_secs_f64());
        }
        return Some(busy);
    }
    let path = path?;
    scheduler
        .active_records()
        .iter()
        .find(|record| {
            record.running
                && record.is_automatic_fetch()
                && record
                    .key
                    .strip_prefix("automatic-fetch:")
                    .is_some_and(|fetched| crate::Workspace::same_path(Path::new(fetched), path))
        })
        .map(|record| Busy::automatic(record.id, automatic.automatic(path).unwrap_or_default()))
}

/// How the bar is filled this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    /// Git's count, 0 to 1.
    Fraction(f32),
    /// Git counts nothing here: a segment slides, at this point of its sweep; `None` with
    /// animations off, where the whole bar shows dimmed instead.
    Sliding(Option<f32>),
}

/// The roll's state machine. Times are seconds on the egui clock.
#[derive(Clone, Debug, Default)]
pub struct Roll {
    owner: Option<PathBuf>,
    shown: Option<Busy>,
    busy: bool,
    from: f64,
    started: f64,
    instant: bool,
    visible_since: Option<f64>,
    /// The shown operation and when it first showed, for the Fetch bar's delay and the sweep.
    operation: Option<(u64, f64)>,
    housekeeping_since: Option<f64>,
}

/// One frame of the header.
#[derive(Debug, PartialEq)]
pub struct View {
    /// 0 shows the project name, 1 the operation; eased.
    pub position: f32,
    pub busy: Option<Busy>,
    pub bar: Option<Fill>,
    /// The housekeeping spinner beside the project name.
    pub housekeeping: bool,
    /// When the next frame is needed for the roll, the bar or a delay, in seconds; `None` when settled.
    pub repaint: Option<f64>,
}

fn ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}

fn sooner(a: Option<f64>, b: f64) -> Option<f64> {
    Some(a.map_or(b, |a| a.min(b)))
}

impl Roll {
    fn raw(&self, now: f64) -> f64 {
        let target = if self.busy { 1. } else { 0. };
        if self.instant {
            return target;
        }
        let travelled = (now - self.started).max(0.) / ROLL_SECONDS;
        if self.busy {
            (self.from + travelled).min(1.)
        } else {
            (self.from - travelled).max(0.)
        }
    }

    fn turn(&mut self, busy: bool, now: f64, reduce: &mut dyn FnMut() -> bool) {
        self.from = self.raw(now);
        self.busy = busy;
        self.started = now;
        self.instant = reduce();
        self.visible_since = None;
    }

    /// Advance to `now` with this frame's operation and housekeeping. `reduce` reads the Windows
    /// animation setting; it is asked only when a roll starts or the repository changes.
    pub fn update(
        &mut self,
        now: f64,
        owner: Option<&Path>,
        current: Option<Busy>,
        housekeeping: bool,
        reduce: &mut dyn FnMut() -> bool,
    ) -> View {
        if self.owner.as_deref() != owner {
            // Switching repositories shows the new tab's state at once; nothing rolls.
            *self = Self {
                owner: owner.map(Path::to_path_buf),
                busy: current.is_some(),
                from: if current.is_some() { 1. } else { 0. },
                started: now,
                visible_since: current.is_some().then_some(now - MIN_BUSY_SECONDS),
                shown: current.clone(),
                instant: reduce(),
                operation: None,
                housekeeping_since: None,
            };
        }
        if self.busy && self.visible_since.is_none() && self.raw(now) >= 1. {
            let reached = if self.instant {
                self.started
            } else {
                self.started + (1. - self.from) * ROLL_SECONDS
            };
            self.visible_since = Some(reached.min(now));
        }
        let mut repaint = None;
        let running = current.is_some();
        match current {
            Some(busy) => {
                if !self.busy {
                    self.turn(true, now, reduce);
                }
                self.shown = Some(busy);
            }
            None if self.busy => match self.visible_since {
                Some(since) if now - since >= MIN_BUSY_SECONDS => self.turn(false, now, reduce),
                Some(since) => repaint = Some(since + MIN_BUSY_SECONDS - now),
                // Still rolling in: the next frames continue the roll.
                None => {}
            },
            None => {}
        }
        let raw = self.raw(now);
        if !self.busy && raw <= 0. {
            self.shown = None;
        }
        self.operation = match (&self.shown, self.operation) {
            (Some(busy), Some((id, since))) if busy.id == id => Some((id, since)),
            (Some(busy), _) => Some((busy.id, now)),
            (None, _) => None,
        };
        let rolling = if self.busy { raw < 1. } else { raw > 0. };
        if rolling {
            repaint = Some(0.);
        }
        let bar = self.bar(now, running, &mut repaint);
        let housekeeping = match (housekeeping, self.housekeeping_since) {
            (false, _) => {
                self.housekeeping_since = None;
                false
            }
            (true, None) => {
                self.housekeeping_since = Some(now);
                repaint = sooner(repaint, HOUSEKEEPING_DELAY);
                false
            }
            (true, Some(since)) if now - since < HOUSEKEEPING_DELAY => {
                repaint = sooner(repaint, since + HOUSEKEEPING_DELAY - now);
                false
            }
            (true, Some(_)) => true,
        };
        View { position: ease_in_out(raw) as f32, busy: self.shown.clone(), bar, housekeeping, repaint }
    }

    /// `running`: the shown operation has not ended. A delayed bar never starts, or slides
    /// on, for an operation that already ended while the header holds it.
    fn bar(&self, now: f64, running: bool, repaint: &mut Option<f64>) -> Option<Fill> {
        let busy = self.shown.as_ref()?;
        let (_, since) = self.operation?;
        let delay = match busy.bar {
            Bar::Hidden => return None,
            Bar::Shown => 0.,
            Bar::Delayed if !running => return None,
            Bar::Delayed => FETCH_BAR_DELAY,
        };
        let elapsed = now - since - delay;
        if elapsed < 0. {
            *repaint = sooner(*repaint, -elapsed);
            return None;
        }
        Some(match busy.fraction {
            Some(fraction) => Fill::Fraction(fraction.clamp(0., 1.)),
            None if self.instant => Fill::Sliding(None),
            None => {
                *repaint = Some(0.);
                Fill::Sliding(Some((elapsed / SWEEP_SECONDS).fract() as f32))
            }
        })
    }
}

#[cfg(test)]
thread_local! {
    /// Tests pin the Windows animation setting so results do not depend on the machine.
    pub static REDUCED_MOTION: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Screenshot scenes pin what the header shows and hold its animation still.
    static PINNED: std::cell::RefCell<Option<(Option<Busy>, bool)>> = const { std::cell::RefCell::new(None) };
}

/// Pins the header to `busy` and `housekeeping`, drawn still, for a screenshot; `None` releases it.
#[cfg(test)]
pub(crate) fn pin(pinned: Option<(Option<Busy>, bool)>) {
    PINNED.with(|cell| *cell.borrow_mut() = pinned);
}

fn still() -> bool {
    #[cfg(test)]
    if PINNED.with(|cell| cell.borrow().is_some()) {
        return true;
    }
    false
}

/// Windows "Animation effects" off (`SPI_GETCLIENTAREAANIMATION` false).
pub fn reduced_motion() -> bool {
    #[cfg(test)]
    if let Some(reduced) = REDUCED_MOTION.with(std::cell::Cell::get) {
        return reduced;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
        let mut enabled: i32 = 1;
        // Windows writes one BOOL into the caller-owned value.
        let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0) };
        read != 0 && enabled == 0
    }
    #[cfg(not(windows))]
    false
}

fn name_height(ui: &egui::Ui) -> f32 {
    ui.ctx().fonts_mut(|fonts| fonts.row_height(&egui::FontId::proportional(15.)))
}

/// The fixed height of the header content in every state.
pub fn height(ui: &egui::Ui) -> f32 {
    name_height(ui) + ROW_GAP + DETAIL_HEIGHT
}

/// The repository shown when no operation is: its name, with the branch below.
pub struct Idle<'a> {
    pub name: &'a str,
    pub root: &'a str,
    pub branch: &'a str,
    /// The checked-out commit when HEAD is on no branch: shown, short, in the branch's place.
    pub detached: Option<&'a str>,
    /// The last operation's summary, shown in the repository tooltip.
    pub last: Option<String>,
}

/// One frame's header content.
pub struct Header<'a> {
    pub owner: Option<&'a Path>,
    pub busy: Option<Busy>,
    pub housekeeping: bool,
    /// The running operation's full status, as its tooltip.
    pub hover: Option<String>,
    pub idle: Option<Idle<'a>>,
}

/// Draw the header into a fixed `width` by [`height`] block, clipped to it. `reach` is the
/// frame's horizontal inner margin: the progress bar spans the frame, not just the text.
pub fn show(ui: &mut egui::Ui, width: f32, reach: f32, header: Header<'_>, palette: &Palette) {
    let Header { owner, busy, housekeeping, hover, idle } = header;
    #[cfg(test)]
    let (busy, housekeeping) = PINNED.with(|cell| cell.borrow().clone()).unwrap_or((busy, housekeeping));
    let id = egui::Id::unique("header-status-roll");
    let now = ui.input(|input| input.time);
    if let Some(after) = busy.as_ref().and_then(|busy| busy.waiting_in).filter(|_| !still()) {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(after));
    }
    let mut roll = ui.ctx().data(|data| data.get_temp::<Roll>(id)).unwrap_or_default();
    let view = roll.update(now, owner, busy, housekeeping, &mut || still() || reduced_motion());
    ui.ctx().data_mut(|data| data.insert_temp(id, roll));
    match view.repaint {
        _ if still() => {}
        Some(0.) => ui.ctx().request_repaint(),
        Some(after) => ui.ctx().request_repaint_after(Duration::from_secs_f64(after)),
        None => {}
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height(ui)), egui::Sense::hover());
    let row = name_height(ui);
    let name_rect = egui::Rect::from_min_size(rect.min, egui::vec2(width, row));
    let clip = name_rect.intersect(ui.clip_rect());
    let offset = view.position * row;
    if view.position < 1. {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("header-idle").max_rect(name_rect.translate(egui::vec2(0., -offset))));
        child.set_clip_rect(clip);
        show_name(&mut child, idle.as_ref(), view.housekeeping, palette);
    }
    // Lay out the operation from the roll's first frame, while it is still below the clip:
    // screen readers get the status at once. Settled idle has no operation.
    if let Some(busy) = &view.busy {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("header-busy").max_rect(name_rect.translate(egui::vec2(0., row - offset))));
        child.set_clip_rect(clip);
        show_busy(&mut child, busy, hover, palette);
    }
    let branch_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left(), name_rect.bottom() + ROW_GAP),
        egui::vec2(width, DETAIL_HEIGHT),
    );
    // A waiting request takes the branch's place in its fixed slot; nothing else moves.
    match (view.busy.as_ref().and_then(|busy| busy.waiting.as_deref()), &idle) {
        (Some(waiting), _) => show_waiting(ui, branch_rect, waiting, palette),
        (None, Some(Idle { detached: Some(head), .. })) => show_detached(ui, branch_rect, head, palette),
        (None, Some(idle)) => show_branch(ui, branch_rect, idle.branch, palette),
        (None, None) => {}
    }
    if let Some(fill) = view.bar {
        // Over the frame's bottom border, so it keeps clear of the branch line's letters.
        let bar = egui::Rect::from_min_max(
            egui::pos2(rect.left() - reach + BAR_INSET, rect.bottom() - BAR_HEIGHT / 2.),
            egui::pos2(rect.right() + reach - BAR_INSET, rect.bottom() + BAR_HEIGHT / 2.),
        );
        paint_bar(ui, bar, fill, palette);
    }
}

/// A spinner like egui's, with a stroke that suits a small size, held still for screenshots.
fn spinner(ui: &mut egui::Ui, rect: egui::Rect, color: Color32) {
    let response = ui.allocate_rect(rect, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::Role::ProgressIndicator));
    if !ui.is_rect_visible(rect) {
        return;
    }
    paint_spinner(ui.ctx(), ui.painter(), rect, color);
}

/// [`spinner`]'s drawing alone, which takes no room: the repository tabs draw it in theirs.
pub(crate) fn paint_spinner(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let time = if still() {
        0.9
    } else {
        // It is animated.
        ctx.request_repaint();
        ctx.input(|input| input.time)
    };
    let radius = rect.height() / 2. - 1.;
    let start = time * std::f64::consts::TAU;
    let end = start + 240f64.to_radians() * time.sin();
    let points = (0..16)
        .map(|i| {
            let angle = egui::emath::lerp(start..=end, f64::from(i) / 15.);
            let (sin, cos) = angle.sin_cos();
            rect.center() + radius * egui::vec2(cos as f32, sin as f32)
        })
        .collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new((rect.height() / 6.).max(1.5), color)));
}

/// The project name, centred, with the housekeeping spinner to its right. The name's room
/// leaves space for the spinner on both sides, so the spinner never moves or cuts it.
fn show_name(ui: &mut egui::Ui, idle: Option<&Idle<'_>>, housekeeping: bool, palette: &Palette) {
    let rect = ui.max_rect();
    let Some(idle) = idle else {
        ui.put(rect, egui::Label::new(RichText::new(text("AppTitle")).size(15.).strong()));
        return;
    };
    let name = crate::path_text::PathText::new(ui.ctx(), idle.name);
    let root = crate::path_text::PathText::new(ui.ctx(), idle.root);
    let tooltip = match &idle.last {
        Some(last) => format!("{}\n{last}", root.visual()),
        None => root.visual().to_owned(),
    };
    let measured = ui
        .painter()
        .layout_no_wrap(name.visual().to_owned(), egui::FontId::proportional(15.), palette.text)
        .size()
        .x
        + 1.;
    let name_width = measured.min(rect.width() - 2. * (SMALL_SPINNER + GAP)).max(1.);
    let name_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(name_width, rect.height()));
    let label = ui
        .put(name_rect, egui::Label::new(RichText::new(name.visual()).size(15.).strong()).truncate())
        .on_hover_text(tooltip);
    if name.reordered() {
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_value(name.spoken()));
    }
    if housekeeping {
        let at = egui::pos2(name_rect.right() + GAP + SMALL_SPINNER / 2., rect.center().y);
        spinner(ui, egui::Rect::from_center_size(at, egui::Vec2::splat(SMALL_SPINNER)), palette.muted);
    }
}

/// The branch line: the toolbar's branch icon, then the branch, centred together.
fn show_branch(ui: &mut egui::Ui, rect: egui::Rect, branch: &str, palette: &Palette) {
    if branch.is_empty() {
        return;
    }
    let icon = 14.;
    let gap = 4.;
    let measured = ui
        .painter()
        .layout_no_wrap(branch.to_owned(), egui::FontId::proportional(14.), palette.text)
        .size()
        .x
        + 1.;
    let text_width = measured.min(rect.width() - icon - gap).max(1.);
    let left = rect.center().x - (icon + gap + text_width) / 2.;
    workspace_style::Icon::Branch.paint(
        ui,
        // A point low, so the icon sits on the text's baseline rather than its line box.
        egui::pos2(left + icon / 2., rect.center().y + 1.),
        icon,
        palette.muted,
    );
    let text_rect = egui::Rect::from_min_size(egui::pos2(left + icon + gap, rect.top()), egui::vec2(text_width, rect.height()));
    // A child UI: the 14-point line box is a little taller than the row, and allocating it
    // would grow the header block past its fixed height and off the progress bar.
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
    )
    .add(egui::Label::new(RichText::new(branch).size(14.)).truncate());
}

/// The branch line on a detached HEAD: History's pointed Detached label, then the commit's
/// short hash, centred together.
fn show_detached(ui: &mut egui::Ui, rect: egui::Rect, head: &str, palette: &Palette) {
    use crate::history_row::{DETACHED_POINT, detached_colors, paint_pointed_label};
    let short = &head[..head.len().min(8)];
    let label = crate::strings::text("HistoryDetached");
    let chip_font = egui::FontId::proportional(crate::workspace_style::type_scale::SMALL);
    let hash_font = egui::FontId::monospace(13.);
    let painter = ui.painter();
    let (text_color, fill) = if palette.high_contrast {
        (palette.text, None)
    } else {
        let (text, fill) = detached_colors(ui.visuals().dark_mode);
        (text, Some(fill))
    };
    let chip_text = painter.layout_no_wrap(label.clone(), chip_font, text_color);
    let hash = painter.layout_no_wrap(short.to_owned(), hash_font, palette.text);
    let chip_width = chip_text.size().x + 12. + DETACHED_POINT;
    let gap = 6.;
    let left = rect.center().x - (chip_width + gap + hash.size().x) / 2.;
    let chip = egui::Rect::from_center_size(
        egui::pos2(left + chip_width / 2., rect.center().y),
        egui::vec2(chip_width, 17f32.min(rect.height() + 2.)),
    );
    paint_pointed_label(painter, chip, fill, text_color);
    let text_left = chip.left() + DETACHED_POINT + (chip_width - DETACHED_POINT - chip_text.size().x) / 2.;
    painter.galley(egui::pos2(text_left, chip.center().y - chip_text.size().y / 2.), chip_text, text_color);
    let hash_pos = egui::pos2(chip.right() + gap, rect.center().y - hash.size().y / 2.);
    let hash_rect = egui::Rect::from_min_size(hash_pos, hash.size());
    painter.galley(hash_pos, hash, palette.text);
    // One name for screen readers and the tooltip: "Detached HEAD: 1a2b3c4d".
    let spoken = crate::strings::format("DetachedHead", &[short]);
    let response = ui.interact(rect.intersect(chip.union(hash_rect)), ui.scope_id().with("header-detached"), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &spoken));
    response.on_hover_text(crate::strings::text("HeaderDetachedHelp"));
}

/// The second line while a request waits: muted, centred, cut to the width, in the branch's slot.
fn show_waiting(ui: &mut egui::Ui, rect: egui::Rect, waiting: &str, palette: &Palette) {
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
    )
    .add(egui::Label::new(RichText::new(waiting).size(14.).color(palette.muted)).truncate());
}

/// Spinner, the operation's name, then its muted context. Centred while it all fits; otherwise
/// it starts at the left edge and the context is cut, so changing progress text never moves the name.
fn show_busy(ui: &mut egui::Ui, busy: &Busy, hover: Option<String>, palette: &Palette) {
    let rect = ui.max_rect();
    let measure = |text: &str, font: egui::FontId| ui.painter().layout_no_wrap(text.to_owned(), font, palette.text).size().x + 1.;
    let title_width = measure(&busy.title, egui::FontId::proportional(15.)).min(rect.width() - SPINNER - GAP).max(1.);
    let context = busy.context_line();
    let small = egui::TextStyle::Small.resolve(ui.style());
    let context_width = if context.is_empty() { 0. } else { measure(&context, small) };
    let head = SPINNER + GAP + title_width;
    let whole = head + if context.is_empty() { 0. } else { GAP + context_width };
    let left = if whole <= rect.width() { rect.center().x - whole / 2. } else { rect.left() };
    let center_y = rect.center().y;
    spinner(ui, egui::Rect::from_center_size(egui::pos2(left + SPINNER / 2., center_y), egui::Vec2::splat(SPINNER)), palette.text);
    let title_rect = egui::Rect::from_min_size(egui::pos2(left + SPINNER + GAP, rect.top()), egui::vec2(title_width, rect.height()));
    let response = ui.put(title_rect, egui::Label::new(RichText::new(&busy.title).size(15.).strong().color(palette.text)).truncate());
    if let Some(hover) = hover {
        response.on_hover_text(hover);
    }
    let room = rect.right() - (left + head + GAP);
    if !context.is_empty() && room >= 24. {
        let context_rect = egui::Rect::from_min_size(
            egui::pos2(left + head + GAP, rect.top()),
            egui::vec2(context_width.min(room), rect.height()),
        );
        ui.put(context_rect, egui::Label::new(RichText::new(context).small().color(palette.muted)).truncate());
    }
}

fn paint_bar(ui: &egui::Ui, rect: egui::Rect, fill: Fill, palette: &Palette) {
    // High contrast: the system highlight on the window color, as Windows draws progress; the
    // border would match the window text there, hiding the part done. Otherwise a subtle
    // gray on the border's track: the busy toolbar button already says what runs.
    let (color, track) = if palette.high_contrast { (palette.active_selection, palette.canvas) } else { (palette.muted, palette.border) };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    match fill {
        Fill::Fraction(fraction) => {
            painter.rect_filled(rect, 1., track);
            let done = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * fraction, rect.height()));
            painter.rect_filled(done, 1., color);
        }
        Fill::Sliding(Some(phase)) => {
            let segment = rect.width() * 0.3;
            let left = rect.left() - segment + (rect.width() + segment) * phase;
            painter.rect_filled(egui::Rect::from_min_size(egui::pos2(left, rect.top()), egui::vec2(segment, rect.height())), 1., color);
        }
        Fill::Sliding(None) => {
            painter.rect_filled(rect, 1., if palette.high_contrast { color } else { color.gamma_multiply(0.45) });
        }
    }
}

#[cfg(test)]
#[path = "header_status_tests.rs"]
mod tests;
