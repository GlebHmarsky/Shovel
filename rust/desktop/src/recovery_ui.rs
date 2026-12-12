//! Verified, repository-owned recovery controls in History and Local Changes.
use super::*;
use shovel_core::{
    git::Snapshot,
    recovery,
    scheduler::{Lane, Record, Scheduler},
};
use std::time::{Duration, Instant};

/// How long a pause from outside Shovel must last before History shows it: a rebase
/// running in a terminal looks paused between its steps.
pub(super) const EXTERNAL_PAUSE: Duration = Duration::from_secs(2);

/// How long a recheck may run before its "checking" text shows. Shorter rechecks keep
/// the last answer drawn (disabled if it may be out of date) and show nothing else.
pub(super) const CHECKING_DELAY: Duration = Duration::from_millis(300);

/// Tracks in `since` how long something shown has been rechecked: true once that has
/// lasted [`CHECKING_DELAY`]; until then it asks for a repaint at that moment.
pub(super) fn checking_waited(since: &mut Option<Instant>, rechecking: bool, ctx: &egui::Context) -> bool {
    if !rechecking {
        *since = None;
        return false;
    }
    let elapsed = since.get_or_insert_with(Instant::now).elapsed();
    if elapsed >= CHECKING_DELAY {
        true
    } else {
        ctx.request_repaint_after(CHECKING_DELAY - elapsed);
        false
    }
}

/// The banner's last verified answer for a tab's paused sequence, kept while a focus
/// change, F5, a scan or a history read rechecks it, so its button stays in place.
#[derive(Clone, Copy, Debug, Default)]
struct BannerMemory {
    /// The sequence the answer was for and whether it had unresolved files.
    verified: Option<(recovery::Kind, bool)>,
    /// Since when the shown answer has been rechecked.
    checking: Option<Instant>,
}

/// Whether Shovel's own accepted write for this worktree (identity `fingerprint`) is
/// running now. Waiting work and other worktrees of the repository do not count.
pub(super) fn own_run(records: &[Record], fingerprint: &str) -> bool {
    records.iter().any(|record| {
        record.running
            && record.repository == fingerprint
            && matches!(record.lane, Lane::Exclusive | Lane::WorkingCopy)
    })
}

/// Decides when a read that found a paused sequence (rebase, merge, cherry-pick,
/// revert, bisect) may replace a shown snapshot that had none. Shovel's own runs pass
/// through that state on every clean rebase, and a read made meanwhile would show the
/// banner, a paused Sync and a disabled Branch button. So a read that started while
/// Shovel's run was running is held back, and the first read that started after the
/// run ended is believed at once. A pause from outside Shovel is believed once reads
/// have found it for [`EXTERNAL_PAUSE`]. Reads without a new pause always apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PauseGate {
    /// Shovel's own run for the worktree was running at the last look.
    running: bool,
    /// When that run was seen to end.
    ended: Option<Instant>,
    /// When a read outside Shovel's runs first found the pause.
    external: Option<Instant>,
    /// A paused read was held back and must be repeated.
    held: bool,
}

impl PauseGate {
    /// Notes whether Shovel's own run is running now.
    pub(super) fn observe(&mut self, running: bool, now: Instant) {
        if self.running && !running {
            self.ended = Some(now);
        }
        self.running = running;
    }

    /// Shovel's own run just delivered its result; reads started from now on follow it.
    pub(super) fn run_ended(&mut self, now: Instant) {
        self.running = false;
        self.ended = Some(now);
    }

    /// A read that started at `started` arrived; `paused` when it found a sequence the
    /// shown snapshot did not have, `running` when Shovel's own run is running now.
    /// Returns whether the read may be shown.
    pub(super) fn admit(&mut self, started: Instant, paused: bool, running: bool) -> bool {
        let after_run = self.ended.is_some_and(|ended| started >= ended);
        self.running |= running;
        let admitted = if !paused {
            true
        } else if self.running || self.ended.is_some_and(|ended| started < ended) {
            false
        } else if after_run {
            true
        } else {
            let since = *self.external.get_or_insert(started);
            started.saturating_duration_since(since) >= EXTERNAL_PAUSE
        };
        if admitted {
            self.external = None;
            self.held = false;
            if after_run {
                self.ended = None;
            }
        } else {
            self.held = true;
        }
        admitted
    }

    /// How long until a held read should be repeated, if one should.
    pub(super) fn retry(&self, now: Instant) -> Option<Duration> {
        if !self.held || self.running {
            None
        } else if self.ended.is_some() {
            Some(Duration::ZERO)
        } else {
            self.external
                .map(|since| (since + EXTERNAL_PAUSE).saturating_duration_since(now))
        }
    }
}

/// Each tab's gate lives in egui memory beside the tab's other per-frame state.
fn gate_id(tab: u64) -> egui::Id {
    egui::Id::unique(("history-pause-gate", tab))
}

fn with_gate<R>(ctx: &egui::Context, tab: u64, change: impl FnOnce(&mut PauseGate) -> R) -> R {
    ctx.data_mut(|data| change(data.get_temp_mut_or_default::<PauseGate>(gate_id(tab))))
}

pub(super) fn continue_label(kind: recovery::Kind) -> String {
    strings::format(
        "RecoveryContinueOperation",
        &[&branches::recovery_name(kind)],
    )
}

pub(super) fn sequence_busy(snapshot: &Snapshot, scheduler: &Scheduler) -> bool {
    let common = shovel_core::case::path_key(&snapshot.common_directory);
    scheduler
        .active_records()
        .iter()
        .any(|record| record.lane == Lane::Exclusive && record.common == common)
}

pub(super) fn submit_continue(
    operations: &mut operations::Controller,
    snapshot: &Snapshot,
    git: &Arc<Git>,
    scheduler: &Scheduler,
    ctx: &egui::Context,
) {
    if !sequence_busy(snapshot, scheduler) {
        operations.submit_recovery(
            "ActionTitleContinue",
            recovery::Action::Continue,
            snapshot,
            git.clone(),
            scheduler,
            ctx,
        );
    }
}

impl Workspace {
    /// Once a frame, before results apply: whose own runs are running (see [`PauseGate`]).
    pub(super) fn observe_own_runs(&self, ctx: &egui::Context) {
        let records = self.scheduler.active_records();
        let now = Instant::now();
        for tab in self.tabs.iter().chain(self.retained_tabs.iter()) {
            if let Some(snapshot) = tab.observed_snapshot() {
                let running = own_run(&records, &snapshot.identity.fingerprint);
                with_gate(ctx, tab.id, |gate| gate.observe(running, now));
            }
        }
    }

    /// Runs that delivered their results for these paths ended now; the reads they
    /// start next show their outcome, a paused sequence included, at once.
    pub(super) fn own_runs_ended(&self, paths: &[PathBuf], ctx: &egui::Context) {
        let now = Instant::now();
        for tab in self.tabs.iter().chain(self.retained_tabs.iter()) {
            if paths.iter().any(|path| tab.matches_path(path)) {
                with_gate(ctx, tab.id, |gate| gate.run_ended(now));
            }
        }
    }

    /// A history read of tab `id` found `snapshot`. False when it must not replace the
    /// shown one yet: the read is dropped as if interrupted and repeated later.
    pub(super) fn admit_read(&mut self, id: u64, snapshot: &Snapshot, ctx: &egui::Context) -> bool {
        let records = self.scheduler.active_records();
        let Some(tab) = self
            .tabs
            .iter_mut()
            .chain(self.retained_tabs.iter_mut())
            .find(|tab| tab.id == id)
        else {
            return true;
        };
        let paused = !snapshot.operations.is_empty()
            && tab
                .observed_snapshot()
                .is_some_and(|shown| shown.operations.is_empty());
        let started = tab.view.read_started.unwrap_or_else(Instant::now);
        let running = own_run(&records, &snapshot.identity.fingerprint);
        let admitted = with_gate(ctx, id, |gate| gate.admit(started, paused, running));
        if !admitted {
            tab.loading = false;
            tab.view.read_cancel.cancel();
            tab.view.filter.interrupted();
            ctx.request_repaint();
        }
        admitted
    }

    /// Repeats held reads once they can be believed: as soon as Shovel's run ended, or
    /// when an outside pause has lasted [`EXTERNAL_PAUSE`].
    pub(super) fn retry_held_reads(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
            match with_gate(ctx, tab.id, |gate| gate.retry(now)) {
                Some(due) if due.is_zero() => {
                    if !tab.loading {
                        tab.refresh_again = true;
                    }
                }
                Some(due) => ctx.request_repaint_after(due),
                None => {}
            }
        }
    }

    pub(super) fn show_recovery_banner(&mut self, ui: &mut egui::Ui, enabled: bool) {
        let Some(tab) = self.tabs.get(self.selected) else {
            return;
        };
        let Some(history) = &tab.history else { return };
        let snapshot = &history.snapshot;
        let memory_id = egui::Id::unique(("recovery-banner", tab.id));
        if snapshot.operations.is_empty() || tab.view.identity_blocked {
            ui.data_mut(|data| data.remove::<BannerMemory>(memory_id));
            self.show_conflict_banner(ui, enabled);
            return;
        }
        let palette = workspace_style::Palette::current(ui);
        let busy = sequence_busy(snapshot, &self.scheduler);
        let fresh = if tab.loading || tab.view.stale || busy {
            None
        } else {
            self.tab_markers.verified_conflicts(tab)
        };
        // Keep the last verified button drawn, disabled, while it is rechecked; the
        // checking text shows only after [`CHECKING_DELAY`], after Abort so nothing moves.
        let kind = snapshot.recovery.as_ref().map(|state| state.kind);
        let mut memory = ui.data(|data| data.get_temp::<BannerMemory>(memory_id)).unwrap_or_default();
        if let (Some(kind), Some(conflicted)) = (kind, fresh) {
            memory.verified = Some((kind, conflicted));
        }
        let conflicts = memory
            .verified
            .filter(|(verified, _)| Some(*verified) == kind)
            .map(|(_, conflicted)| conflicted);
        let checking = checking_waited(&mut memory.checking, fresh.is_none(), ui.ctx());
        ui.data_mut(|data| data.insert_temp(memory_id, memory));
        let current = fresh.is_some();
        let mut resolve = false;
        let ready = snapshot
            .recovery
            .as_ref()
            .is_some_and(|state| state.can_continue() && conflicts == Some(false));
        egui::Panel::top("repository-recovery")
            .frame(attention_frame(ui, &palette, ready))
            .show(ui, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    let Some(state) = &snapshot.recovery else {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.;
                            attention_icon(ui);
                            ui.label(attention_text(strings::text(if snapshot.operations == ["bisect"] {
                                "RepositoryBisectActive"
                            } else {
                                "RecoveryUnavailable"
                            })));
                        });
                        return;
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        attention_icon(ui);
                        ui.label(attention_text(if state.unstarted {
                            strings::text("RecoveryRebaseUnstarted")
                        } else if state.editing && !state.current.is_empty() {
                            strings::format("RecoveryRebaseEditing", &[&state.current[..8]])
                        } else if conflicts == Some(true) && state.can_continue() {
                            strings::format(
                                "RecoverySequenceConflicts",
                                &[&branches::recovery_name(state.kind)],
                            )
                        } else if ready {
                            strings::format(
                                "RecoverySequenceReady",
                                &[&branches::recovery_name(state.kind)],
                            )
                        } else {
                            strings::format(
                                "RecoverySequencePaused",
                                &[&branches::recovery_name(state.kind)],
                            )
                        }));
                        // A rebase that never began has nothing to resolve or continue.
                        match conflicts.filter(|_| state.can_continue()) {
                            Some(true) => {
                                let (fill, text) = workspace_style::resolve_control(&palette);
                                resolve = workspace_style::filled_button(
                                    ui,
                                    current && self.git.is_some() && self.draft_store.is_some(),
                                    banner_button(strings::text("ConflictResolve"), Some(text)),
                                    fill,
                                )
                                .clicked();
                            }
                            Some(false) => {
                                let (fill, text) = workspace_style::continue_control(&palette);
                                if workspace_style::filled_button(
                                    ui,
                                    current && self.git.is_some(),
                                    banner_button(continue_label(state.kind), Some(text)),
                                    fill,
                                )
                                .on_hover_text(strings::text("RecoveryContinueHelp"))
                                .clicked()
                                    && current
                                    && let Some(git) = &self.git
                                {
                                    submit_continue(
                                        &mut self.operations,
                                        snapshot,
                                        git,
                                        &self.scheduler,
                                        ui.ctx(),
                                    );
                                }
                            }
                            // Nothing verified yet: the checking text follows Abort below.
                            None => {}
                        }
                        // A paused rebase can also move past its current commit.
                        if state.kind == recovery::Kind::Rebase
                            && state.can_skip()
                            && ui
                                .add_enabled(
                                    !busy && self.git.is_some(),
                                    banner_button(strings::text("ActionTitleSkip"), None),
                                )
                                .on_hover_text(strings::text("RecoverySkipHelp"))
                                .clicked()
                        {
                            self.branches
                                .confirm_recovery(snapshot, recovery::Action::Skip);
                        }
                        if ui
                            .add_enabled(
                                !busy && self.git.is_some(),
                                banner_button(strings::text("ActionTitleAbort"), None),
                            )
                            .on_hover_text(strings::text("RecoveryAbortHelp"))
                            .clicked()
                        {
                            self.branches
                                .confirm_recovery(snapshot, recovery::Action::Abort);
                        }
                        if checking {
                            ui.weak(strings::text("RecoveryStatusChecking"));
                        }
                    });
                });
            });
        if resolve {
            self.reveal_conflicts(ui.ctx());
        }
    }

    /// Opens Local Changes on the first unresolved file.
    fn reveal_conflicts(&mut self, ctx: &egui::Context) {
        self.open_commit();
        let tab = &self.tabs[self.selected];
        if let Some(editor) = self
            .editors
            .iter_mut()
            .find(|editor| editor.open && tab.owns_editor(editor))
        {
            editor.reveal_conflict();
        }
        ctx.request_repaint();
    }

    /// Unresolved files with no paused sequence (a stash applied or popped with conflicts,
    /// or a merge state Git already cleared): a band that leads to them. It follows the last
    /// verified read and stays drawn while Local Changes is read again.
    fn show_conflict_banner(&mut self, ui: &mut egui::Ui, enabled: bool) {
        let Some(tab) = self.tabs.get(self.selected) else { return };
        let memory_id = egui::Id::unique(("conflict-banner", tab.id));
        let busy = tab.history.as_ref().is_some_and(|history| sequence_busy(&history.snapshot, &self.scheduler));
        let fresh = if tab.loading || tab.view.stale || busy || tab.view.identity_blocked {
            None
        } else {
            self.tab_markers.verified_conflicts(tab)
        };
        let shown = fresh.unwrap_or_else(|| ui.data(|data| data.get_temp::<bool>(memory_id)).unwrap_or(false))
            && !tab.view.identity_blocked;
        ui.data_mut(|data| data.insert_temp(memory_id, shown));
        if !shown {
            return;
        }
        let palette = workspace_style::Palette::current(ui);
        let mut resolve = false;
        egui::Panel::top("repository-conflicts")
            .frame(attention_frame(ui, &palette, false))
            .show(ui, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        attention_icon(ui);
                        ui.label(attention_text(strings::text("ConflictsBanner")));
                        let (fill, text) = workspace_style::resolve_control(&palette);
                        resolve = workspace_style::filled_button(
                            ui,
                            fresh.is_some() && self.git.is_some() && self.draft_store.is_some(),
                            banner_button(strings::text("ConflictResolve"), Some(text)),
                            fill,
                        )
                        .clicked();
                    });
                });
            });
        if resolve {
            self.reveal_conflicts(ui.ctx());
        }
    }
}

/// The banner's frame: a tinted band ([`workspace_style::attention_band`]) with room to
/// read, and a 2 px edge in its hue along the bottom.
fn attention_frame(ui: &egui::Ui, palette: &workspace_style::Palette, ready: bool) -> egui::Frame {
    let (fill, edge) = workspace_style::attention_band(palette, ui.visuals().dark_mode, ready);
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 8 })
        .stroke(egui::Stroke::new(if palette.high_contrast { 1. } else { 2. }, edge))
}

/// The banner's warning sign, in the warning color, at the size of its text.
fn attention_icon(ui: &mut egui::Ui) {
    let size = workspace_style::type_scale::SECTION + 3.;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let color = workspace_style::warning_color(ui);
    workspace_style::paint_icon(ui, rect.center(), workspace_style::icon::WARNING, size, color);
}

/// The banner's message, at section size so it reads first.
fn attention_text(text: String) -> RichText {
    RichText::new(text).size(workspace_style::type_scale::SECTION).strong()
}

/// A banner button: taller than a row button, with section-size text; `text` colors a
/// filled one's label.
fn banner_button(label: String, text: Option<egui::Color32>) -> egui::Button<'static> {
    let mut label = RichText::new(label).size(workspace_style::type_scale::SECTION);
    if let Some(color) = text {
        label = label.strong().color(color);
    }
    egui::Button::new(label).min_size(egui::vec2(88., 30.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_shows_after_shovels_run_at_once_and_from_outside_after_two_seconds() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut gate = PauseGate::default();
        // Shovel's clean rebase: reads during the run, or started before it ended, are held.
        gate.observe(true, at(0));
        assert!(!gate.admit(at(10), true, false));
        assert_eq!(gate.retry(at(20)), None);
        gate.observe(false, at(100));
        assert!(!gate.admit(at(50), true, false));
        assert_eq!(gate.retry(at(110)), Some(Duration::ZERO));
        // The first read after the run is believed, paused (a conflict) or not.
        assert!(gate.admit(at(120), true, false));
        assert_eq!(gate.retry(at(130)), None);
        // A run seen only by its result: its paused outcome shows at once too.
        gate.run_ended(at(200));
        assert!(gate.admit(at(200), true, false));
        // A pause from outside Shovel shows once reads have found it for two seconds.
        assert!(!gate.admit(at(1_000), true, false));
        assert_eq!(gate.retry(at(1_500)), Some(Duration::from_millis(1_500)));
        assert!(!gate.admit(at(2_900), true, false));
        assert!(gate.admit(at(3_000), true, false));
        // One that ended sooner never shows; reads without a new pause always apply.
        assert!(!gate.admit(at(4_000), true, false));
        assert!(gate.admit(at(4_500), false, false));
        assert!(!gate.admit(at(6_000), true, false));
        assert_eq!(gate.retry(at(6_000)), Some(EXTERNAL_PAUSE));
    }
}