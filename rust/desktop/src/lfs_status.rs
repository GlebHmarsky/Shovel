//! Git LFS store status: a rare background check of each open repository's local LFS store
//! (about once a day, persisted in settings), and the toolbar bar that suggests Prune once old
//! copies take more than 30 % on top of what the repository needs. Nothing prunes by itself.
use crate::{
    read_workers,
    strings::{self, text},
    workspace_style::{self, Palette, icon, radius, type_scale},
};
use eframe::egui;
use shovel_core::{
    git::{Git, Snapshot},
    lfs_prune::Check,
    process::Cancellation,
    scheduler::{Lane, Scheduler},
    settings::{LfsCheckRecord, Settings},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// A repository's store is checked again after a day, across restarts.
pub(crate) const INTERVAL_SECONDS: i64 = 24 * 3600;
/// A check that failed (no git-lfs, a timeout) is tried again after an hour.
const RETRY: Duration = Duration::from_secs(3600);
/// No check starts this soon after Shovel starts, so opening repositories has the machine.
const STARTUP_GRACE: Duration = Duration::from_secs(20);
/// How often open repositories are looked over for a due check.
const SCAN: Duration = Duration::from_secs(1);
/// The bar's height: the update card's.
const HEIGHT: f32 = 34.;
const MARGIN: f32 = 8.;
const ICON: f32 = 16.;
const GAP: f32 = 6.;

type Outcome = (PathBuf, Result<Option<Check>, String>);

pub(crate) struct Controller {
    sender: mpsc::Sender<Outcome>,
    receiver: mpsc::Receiver<Outcome>,
    /// The check in progress, one at a time across repositories.
    running: Option<PathBuf>,
    /// When each repository's check last started, for retrying a failed one.
    attempted: HashMap<String, Instant>,
    /// Repositories to check at the next chance whatever their last check (after a prune).
    due: Vec<PathBuf>,
    /// When open repositories were last looked over.
    scanned: Option<Instant>,
    /// A check ended: the next look over is owed even if nothing else repaints meanwhile.
    rescan: bool,
    started: Instant,
    pub(crate) grace: Duration,
    /// Checks started since Shovel started.
    pub(crate) checks: u64,
}

impl Default for Controller {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver,
            running: None,
            attempted: HashMap::new(),
            due: Vec::new(),
            scanned: None,
            rescan: false,
            started: Instant::now(),
            grace: STARTUP_GRACE,
            checks: 0,
        }
    }
}

fn key(path: &Path) -> String {
    shovel_core::case::path_key(path)
}

impl Controller {
    /// Checks `path` again at the next chance (its store just changed).
    pub(crate) fn due_now(&mut self, path: PathBuf) {
        if !self.due.iter().any(|due| crate::Workspace::same_path(due, &path)) {
            self.due.push(path);
        }
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.running.is_some()
    }

    /// Records finished checks into `settings` and starts the next one that is due. Candidates
    /// are open repositories, the selected first: each is checked when its last check is a day
    /// old (or it was never checked), never while accepted work runs in it, and only one check
    /// runs at a time, as a background read that exit cancels. Returns whether `settings` changed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick<'a>(
        &mut self,
        ctx: &egui::Context,
        enabled: bool,
        repositories: impl IntoIterator<Item = (&'a Path, &'a Snapshot)>,
        settings: &mut Settings,
        git: Option<&Arc<Git>>,
        workers: &read_workers::Workers,
        scheduler: &Scheduler,
        now: i64,
    ) -> bool {
        let mut changed = false;
        let mut finished = false;
        while let Ok((path, result)) = self.receiver.try_recv() {
            self.running = None;
            finished = true;
            let record = match result {
                Ok(Some(check)) => LfsCheckRecord {
                    checked: now,
                    on_disk: check.on_disk,
                    reclaimable: check.reclaimable,
                    objects: check.prunable,
                },
                // No local LFS objects: nothing to show, checked again in a day.
                Ok(None) => LfsCheckRecord { checked: now, ..LfsCheckRecord::default() },
                // Tried again after an hour; until then the last result stays shown.
                Err(_) => continue,
            };
            // Only a failure waits for its retry; a result's own time decides the next check.
            self.attempted.remove(&key(&path));
            settings.set_repository_lfs_check(&path, record);
            changed = true;
        }
        let Some(git) = git.filter(|_| enabled && self.running.is_none() && !workers.stopping()) else {
            return changed;
        };
        let waited = self.started.elapsed();
        if waited < self.grace {
            ctx.request_repaint_after(self.grace - waited);
            return changed;
        }
        // An idle window still notices a day passing.
        ctx.request_repaint_after(RETRY);
        // Candidates are looked over about once a second, or at once when one is due. After
        // a check ends, the next repository's starts a second later even if nothing else
        // repaints meanwhile; otherwise nothing repaints for this.
        self.rescan |= finished;
        if let Some(waited) = self.scanned.map(|at| at.elapsed()).filter(|waited| self.due.is_empty() && *waited < SCAN) {
            // Asked again until the look over runs: a timer can wake a little early, and a
            // single ask would then leave the next repository unchecked for an hour.
            if self.rescan {
                ctx.request_repaint_after(SCAN - waited + Duration::from_millis(10));
            }
            return changed;
        }
        self.rescan = false;
        self.scanned = Some(Instant::now());
        let active = scheduler.active_records();
        let repositories: Vec<_> = repositories.into_iter().collect();
        // A closed repository is no longer due.
        self.due.retain(|due| repositories.iter().any(|(path, _)| crate::Workspace::same_path(due, path)));
        for (path, snapshot) in repositories {
            let due = self.due.iter().any(|due| crate::Workspace::same_path(due, path));
            let stale = settings
                .repository_lfs_check(path)
                .is_none_or(|record| (now - record.checked).abs() >= INTERVAL_SECONDS);
            let retry = self.attempted.get(&key(path)).is_none_or(|at| at.elapsed() >= RETRY);
            if !(due || (stale && retry)) {
                continue;
            }
            // Never beside a pull, checkout, prune or other accepted work in this repository.
            let common = key(&snapshot.common_directory);
            if active
                .iter()
                .any(|record| record.common == common && record.lane != Lane::Read && !record.is_automatic_fetch())
            {
                continue;
            }
            self.due.retain(|due| !crate::Workspace::same_path(due, path));
            self.attempted.insert(key(path), Instant::now());
            self.start(ctx, path.to_path_buf(), snapshot, git.clone(), workers);
            break;
        }
        changed
    }

    fn start(&mut self, ctx: &egui::Context, path: PathBuf, snapshot: &Snapshot, git: Arc<Git>, workers: &read_workers::Workers) {
        let cancel = Cancellation::default();
        let lease = workers.start(cancel.clone());
        let (root, common) = (snapshot.worktree.clone(), snapshot.common_directory.clone());
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        self.running = Some(path.clone());
        self.checks += 1;
        std::thread::spawn(move || {
            let _lease = lease;
            let result = git.lfs_cache_check(&root, &common, &cancel).map_err(|error| error.to_string());
            let _ = sender.send((path, result));
            ctx.request_repaint();
        });
    }
}

/// What the toolbar shows for a repository.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar {
    pub(crate) check: Check,
    /// Past the 30 % rule: the warning icon shows.
    pub(crate) warn: bool,
    /// Why Prune is greyed (a text key): nothing to prune, a prune already waiting or running,
    /// or the Repository menu's own reason.
    pub(crate) refusal: Option<&'static str>,
}

/// The bar for `path`'s last check: past the 30 % rule, or always with "Always show LFS
/// status" while the repository has local LFS objects. `refusal` is why Prune cannot start now.
pub(crate) fn bar(settings: &Settings, path: &Path, refusal: Option<&'static str>) -> Option<Bar> {
    let record = settings.repository_lfs_check(path)?;
    let check = Check { on_disk: record.on_disk, reclaimable: record.reclaimable, prunable: record.objects };
    let warn = check.worth_pruning();
    (check.on_disk > 0 && (warn || settings.lfs_always_show_for(path))).then_some(Bar {
        check,
        warn,
        refusal: refusal.or((check.reclaimable == 0).then_some("LfsPruneNothing")),
    })
}

/// `bytes` as Windows Explorer shows sizes: binary units named KB, MB, GB and TB, one decimal
/// below ten.
pub(crate) fn size(bytes: u64) -> String {
    let units = [(1u64 << 40, "SizeTerabytes"), (1 << 30, "SizeGigabytes"), (1 << 20, "SizeMegabytes"), (1 << 10, "SizeKilobytes")];
    let Some((unit, key)) = units.into_iter().find(|(unit, _)| bytes >= *unit) else {
        return strings::format("SizeValueWhole", &[&bytes.to_string(), &text("SizeBytes")]);
    };
    let value = bytes as f64 / unit as f64;
    if value < 9.95 {
        strings::format("SizeValueTenths", &[&format!("{value:.1}"), &text(key)])
    } else {
        strings::format("SizeValueWhole", &[&format!("{value:.0}"), &text(key)])
    }
}

fn lines(ui: &egui::Ui, bar: &Bar) -> (std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>) {
    let palette = Palette::current(ui);
    let top = ui.painter().layout_no_wrap(
        strings::format("LfsBarSize", &[&size(bar.check.on_disk)]),
        egui::FontId::proportional(type_scale::BODY),
        palette.text,
    );
    let bottom = ui.painter().layout_no_wrap(
        strings::format("LfsBarNeeded", &[&size(bar.check.needed())]),
        egui::FontId::proportional(type_scale::SMALL),
        palette.muted,
    );
    (top, bottom)
}

fn prune_button() -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text("LfsBarPrune")).size(type_scale::BODY))
}

/// The bar's width: the icon (when it warns), the two lines and Prune.
pub(crate) fn width(ui: &egui::Ui, bar: &Bar) -> f32 {
    let (top, bottom) = lines(ui, bar);
    let button = ui
        .painter()
        .layout_no_wrap(text("LfsBarPrune"), egui::FontId::proportional(type_scale::BODY), egui::Color32::WHITE)
        .size()
        .x
        + 2. * workspace_style::spacing::BUTTON_PADDING.x
        + 2.;
    let icon = if bar.warn { ICON + GAP } else { 0. };
    (2. * MARGIN + icon + top.size().x.max(bottom.size().x) + GAP + button).ceil()
}

/// Draws the bar in `rect`; returns whether Prune was clicked.
pub(crate) fn show(ui: &mut egui::Ui, rect: egui::Rect, bar: &Bar) -> bool {
    let palette = Palette::current(ui);
    let rect = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), HEIGHT.min(rect.height())));
    let (top, bottom) = lines(ui, bar);
    let summary = strings::format(
        "LfsBarSummary",
        &[&size(bar.check.on_disk), &size(bar.check.needed())],
    );
    let response = ui.interact(rect, ui.scope_id().with("lfs-status"), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &summary));
    response.on_hover_text(text("LfsBarTip"));
    let painter = ui.painter();
    painter.rect(rect, radius::MEDIUM, palette.raised, egui::Stroke::new(1., palette.border), egui::StrokeKind::Inside);
    let mut x = rect.left() + MARGIN;
    if bar.warn {
        workspace_style::paint_icon(ui, egui::pos2(x + ICON / 2., rect.center().y), icon::WARNING, ICON, workspace_style::warning_color(ui));
        x += ICON + GAP;
    }
    let text_height = top.size().y + bottom.size().y;
    let y = rect.center().y - text_height / 2.;
    let text_width = top.size().x.max(bottom.size().x);
    ui.painter().galley(egui::pos2(x, y), top.clone(), palette.text);
    ui.painter().galley(egui::pos2(x, y + top.size().y), bottom, palette.muted);
    x += text_width + GAP;
    let button_rect = egui::Rect::from_min_max(
        egui::pos2(x, rect.top() + 6.),
        egui::pos2(rect.right() - MARGIN, rect.bottom() - 6.),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let tip = match bar.refusal {
        None => strings::format("LfsBarPruneTip", &[&size(bar.check.reclaimable)]),
        Some(key) => text(key),
    };
    child
        .add_enabled(bar.refusal.is_none(), prune_button().min_size(button_rect.size()))
        .on_hover_text(&tip)
        .on_disabled_hover_text(&tip)
        .clicked()
}

#[cfg(test)]
#[path = "lfs_status_tests.rs"]
mod tests;
