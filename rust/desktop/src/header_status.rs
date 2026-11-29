//! The header block's idle/busy roll: repository and branch when idle, the running operation when busy.
//!
//! The block keeps one fixed, clipped size. Starting work rolls the idle content up and out while the
//! busy content rolls in from below; the last operation ending rolls it back. Back-to-back operations
//! swap the busy text in place. With Windows client-area animations off the switch is instant.
use crate::{
    strings::{self, text},
    workspace_style::Palette,
};
use eframe::egui::{self, RichText};
use shovel_core::scheduler::Scheduler;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Length of one roll in seconds. The owner tunes this.
pub const ROLL_SECONDS: f64 = 1.0;
/// Busy content stays fully visible at least this long, so short operations do not flash.
pub const MIN_BUSY_SECONDS: f64 = 0.5;
/// Quick index edits from Local Changes stay out of the header; they would roll it on every click.
pub const QUIET_LABELS: [&str; 2] = ["CommitPhaseStage", "CommitPhaseUnstage"];
/// Gap between the name row and the branch row, as in the idle layout before the roll existed.
const ROW_GAP: f32 = 1.;
const DETAIL_HEIGHT: f32 = 17.;

/// A user operation for the header, from the cached Activity runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub label: &'static str,
    /// The remote, branch or commit it acts on ("origin/master").
    pub target: Option<String>,
    pub status: String,
    pub running: bool,
    /// Further user operations waiting for this repository.
    pub queued: usize,
}

/// What the busy content shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    pub title: String,
    pub detail: Option<String>,
    pub queued: usize,
    /// Automatic fetch: drawn quieter than user work.
    pub background: bool,
}

impl Busy {
    /// User work wins; automatic fetch shows only when no user operation is pending.
    pub fn choose(user: Option<Activity>, background: bool) -> Option<Self> {
        if let Some(activity) = user {
            let label = text(activity.label);
            let label = label.trim_end_matches('…');
            let title = match (activity.running, activity.label, activity.target.as_deref()) {
                (true, "Fetch", None) => text("HeaderFetching"),
                (true, "Pull", None) => text("HeaderPulling"),
                (true, "Push", None) => text("HeaderPushing"),
                (true, "Sync", None) => text("HeaderSyncing"),
                (true, "Commit", None) => text("HeaderCommitting"),
                (true, "Fetch", Some(target)) => strings::format("HeaderFetchingTarget", &[target]),
                (true, "Pull", Some(target)) => strings::format("HeaderPullingTarget", &[target]),
                (true, "Push", Some(target)) => strings::format("HeaderPushingTarget", &[target]),
                (true, "Sync", Some(target)) => strings::format("HeaderSyncingTarget", &[target]),
                (true, _, None) => strings::format("HeaderRunning", &[label]),
                (true, _, Some(target)) => strings::format("HeaderRunningTarget", &[label, target]),
                (false, _, None) => strings::format("ActionQueued", &[label]),
                (false, _, Some(target)) => strings::format(
                    "ActionQueued",
                    &[&strings::format("ActivityLabelTarget", &[label, target])],
                ),
            };
            let detail = Some(activity.status).filter(|status| activity.running && !status.is_empty());
            return Some(Self { title, detail, queued: activity.queued, background: false });
        }
        background.then(|| Self { title: text("HeaderAutoFetching"), background: true, ..Default::default() })
    }

    fn detail_line(&self) -> Option<String> {
        let queued = (self.queued > 0).then(|| strings::format("HeaderQueued", &[&self.queued.to_string()]));
        match (&self.detail, queued) {
            (Some(detail), Some(queued)) => Some(format!("{detail} · {queued}")),
            (detail, queued) => detail.clone().or(queued),
        }
    }
}

/// The selected repository's busy content: its user operation, else its running automatic fetch.
pub fn current(
    operations: &crate::operations::Controller,
    scheduler: &Scheduler,
    path: &Path,
) -> Option<Busy> {
    let user = operations.header_activity(path, scheduler);
    let background = user.is_none()
        && scheduler.active_records().iter().any(|record| {
            record.running
                && record.is_automatic_fetch()
                && record
                    .key
                    .strip_prefix("automatic-fetch:")
                    .is_some_and(|fetched| crate::Workspace::same_path(Path::new(fetched), path))
        });
    Busy::choose(user, background)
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
}

/// One frame of the roll.
#[derive(Debug, PartialEq)]
pub struct View {
    /// 0 shows idle content, 1 busy content; eased.
    pub position: f32,
    pub busy: Option<Busy>,
    /// When the next frame is needed for the roll itself, in seconds; `None` when settled.
    pub repaint: Option<f64>,
}

fn ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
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

    /// Advance to `now` with this frame's busy content. `reduce` reads the Windows animation
    /// setting; it is asked only when a roll starts.
    pub fn update(
        &mut self,
        now: f64,
        owner: Option<&Path>,
        current: Option<Busy>,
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
                instant: false,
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
        let mut hold = None;
        match current {
            Some(busy) => {
                if !self.busy {
                    self.turn(true, now, reduce);
                }
                self.shown = Some(busy);
            }
            None if self.busy => match self.visible_since {
                Some(since) if now - since >= MIN_BUSY_SECONDS => self.turn(false, now, reduce),
                Some(since) => hold = Some(since + MIN_BUSY_SECONDS - now),
                // Still rolling in: the next frames continue the roll.
                None => {}
            },
            None => {}
        }
        let raw = self.raw(now);
        if !self.busy && raw <= 0. {
            self.shown = None;
        }
        let rolling = if self.busy { raw < 1. } else { raw > 0. };
        View {
            position: ease_in_out(raw) as f32,
            busy: self.shown.clone(),
            repaint: if rolling { Some(0.) } else { hold },
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests pin the Windows animation setting so results do not depend on the machine.
    pub static REDUCED_MOTION: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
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

/// The fixed height of the header content in every state.
pub fn height(ui: &egui::Ui) -> f32 {
    ui.ctx().fonts_mut(|fonts| fonts.row_height(&egui::FontId::proportional(15.))) + ROW_GAP + DETAIL_HEIGHT
}

/// Idle content: the repository name, with the branch below.
pub struct Idle<'a> {
    pub name: &'a str,
    pub root: &'a str,
    pub branch: &'a str,
    /// The last operation's summary, shown in the repository tooltip.
    pub last: Option<String>,
}

/// Draw the header content into a fixed `width` by [`height`] block, clipped to it.
pub fn show(
    ui: &mut egui::Ui,
    width: f32,
    owner: Option<&Path>,
    current: Option<Busy>,
    hover: Option<String>,
    idle: Option<Idle<'_>>,
    palette: &Palette,
) {
    let id = egui::Id::unique("header-status-roll");
    let now = ui.input(|input| input.time);
    let mut roll = ui.ctx().data(|data| data.get_temp::<Roll>(id)).unwrap_or_default();
    let view = roll.update(now, owner, current, &mut reduced_motion);
    ui.ctx().data_mut(|data| data.insert_temp(id, roll));
    match view.repaint {
        Some(0.) => ui.ctx().request_repaint(),
        Some(after) => ui.ctx().request_repaint_after(Duration::from_secs_f64(after)),
        None => {}
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height(ui)), egui::Sense::hover());
    let clip = rect.intersect(ui.clip_rect());
    let offset = view.position * rect.height();
    if view.position < 1. {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("header-idle")
                .max_rect(rect.translate(egui::vec2(0., -offset)))
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        child.set_clip_rect(clip);
        show_idle(&mut child, idle, palette);
    }
    // Lay out busy content from the roll's first frame, while it is still below the clip:
    // screen readers get the status at once. Settled idle has no busy content.
    if let Some(busy) = view.busy {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("header-busy")
                .max_rect(rect.translate(egui::vec2(0., rect.height() - offset))),
        );
        child.set_clip_rect(clip);
        show_busy(&mut child, &busy, hover, palette);
    }
}

fn show_idle(ui: &mut egui::Ui, idle: Option<Idle<'_>>, palette: &Palette) {
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    let Some(idle) = idle else {
        ui.label(RichText::new(text("AppTitle")).size(15.).strong());
        return;
    };
    let name = crate::path_text::PathText::new(ui.ctx(), idle.name);
    let root = crate::path_text::PathText::new(ui.ctx(), idle.root);
    let tooltip = match &idle.last {
        Some(last) => format!("{}\n{last}", root.visual()),
        None => root.visual().to_owned(),
    };
    let label = ui
        .add(egui::Label::new(RichText::new(name.visual()).size(15.).strong()).truncate())
        .on_hover_text(tooltip);
    if name.reordered() {
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_value(name.spoken()));
    }
    if !idle.branch.is_empty() {
        let width = ui.available_width();
        let branch_width = ui
            .painter()
            .layout_no_wrap(idle.branch.to_owned(), egui::FontId::proportional(14.), palette.text)
            .size()
            .x
            .min(width);
        ui.add_sized(
            egui::vec2(branch_width, DETAIL_HEIGHT),
            egui::Label::new(RichText::new(idle.branch).size(14.)).truncate(),
        )
        .on_hover_text(idle.branch);
    }
}

fn show_busy(ui: &mut egui::Ui, busy: &Busy, hover: Option<String>, palette: &Palette) {
    let rect = ui.max_rect();
    let title_height = rect.height() - ROW_GAP - DETAIL_HEIGHT;
    let (size, spinner, text_color, title) = if busy.background {
        (14., 11., palette.muted, RichText::new(&busy.title).size(14.).color(palette.muted))
    } else {
        (15., 13., palette.text, RichText::new(&busy.title).size(15.).strong().color(palette.text))
    };
    let gap = 6.;
    let measured = ui
        .painter()
        .layout_no_wrap(busy.title.clone(), egui::FontId::proportional(size), text_color)
        .size()
        .x;
    let title_width = measured.min(rect.width() - spinner - gap).max(1.);
    let left = rect.center().x - (spinner + gap + title_width) / 2.;
    let center_y = rect.top() + title_height / 2.;
    let spinner_rect = egui::Rect::from_center_size(
        egui::pos2(left + spinner / 2., center_y),
        egui::Vec2::splat(spinner),
    );
    // A widget, so it is a progress indicator for screen readers; it repaints only while visible.
    ui.put(spinner_rect, egui::Spinner::new().size(spinner).color(text_color));
    let title_rect = egui::Rect::from_min_size(
        egui::pos2(left + spinner + gap, rect.top()),
        egui::vec2(title_width, title_height),
    );
    let response = ui.put(title_rect, egui::Label::new(title).truncate());
    if let Some(hover) = hover {
        response.on_hover_text(hover);
    }
    if let Some(detail) = busy.detail_line() {
        let detail_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.top() + title_height + ROW_GAP),
            egui::vec2(rect.width(), DETAIL_HEIGHT),
        );
        ui.put(
            detail_rect,
            egui::Label::new(RichText::new(&detail).small().color(palette.muted)).truncate(),
        );
    }
}

#[cfg(test)]
#[path = "header_status_tests.rs"]
mod tests;
