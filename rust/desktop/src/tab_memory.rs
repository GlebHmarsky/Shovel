//! Tiered memory for repository tabs. The shown tab keeps everything. A tab
//! left less than [`RECENT_FOR`] ago keeps everything too, so going back to it
//! repaints its rows, files and diffs at once. An older one, or the least
//! recently used one while background tabs hold more than [`BACKGROUND_BYTES`],
//! keeps only its first screen of rows and its comparison's file list and shown
//! diff, gives back other diffs, author pictures and drawn rows, and reads the
//! rest after it is shown again. Changing tier only drops data already in
//! memory: no Git and no filesystem. Tabs with accepted work or an open review
//! keep their rows until it ends.
use super::*;
use shovel_core::history_index::FIRST_ROWS;
use std::time::{Duration, Instant};

/// How long a left tab keeps its whole history index.
pub(crate) const RECENT_FOR: Duration = Duration::from_secs(5 * 60);
/// Estimated bytes all background tabs together may keep before the least
/// recently used one drops to its first screen.
pub(crate) const BACKGROUND_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tier {
    /// The shown tab: everything stays.
    #[default]
    Active,
    /// Left recently: rows, graph, selection and scroll stay.
    Recent,
    /// Not shown for a while: only the first screen, the list's size, selection
    /// and scroll stay.
    Idle,
}
impl Tier {
    fn label(self) -> String {
        strings::text(match self {
            Tier::Active => "TabMemoryActive",
            Tier::Recent => "TabMemoryRecent",
            Tier::Idle => "TabMemoryIdle",
        })
    }
}

impl Tab {
    /// Cuts the rows to their first screen and keeps the view's anchor for the
    /// read that lists the rest. The list keeps its size, so a tab left deep in
    /// history shows placeholders at its own scroll position, not its first
    /// rows, until that read fills them in place. (The index grows only from
    /// its first row, so rows around the anchor cannot be kept apart from it.)
    /// Returns whether any rows were dropped.
    pub(super) fn keep_first_screen(&mut self) -> bool {
        let Some(rows) = &self.rows else { return false };
        if rows.index.complete() && rows.len() <= FIRST_ROWS {
            return false;
        }
        let anchor = self.view.anchor.take().or_else(|| self.top_anchor());
        let first = rows.index.first_screen(FIRST_ROWS);
        let total = rows.total();
        // Dropping the old rows stops the stream still filling them.
        self.rows = Some(history_rows::Rows::held(first, total));
        self.view.restore_offset = Some(self.view.offset);
        self.view.anchor = anchor;
        self.view.stale = true;
        self.estimate_cache();
        true
    }
    /// Nothing is reading into or searching these rows right now.
    fn settled(&self) -> bool {
        !self.loading
            && !self.view.checking_identity
            && self.locating.is_none()
            && !self.view.identity_blocked
            && self.view.preview.is_none()
            && !self.view.initial_history
            && !self.view.filter.pending(&self.path)
    }
}

/// Gives back what an Idle tab can read again cheaply: the comparison's cached
/// diffs, a hidden Local Changes diff, drawn rows and author pictures that no
/// tab in `kept` shares.
fn release_views(tab: &mut Tab, editors: &mut [commit::Editor], kept: &[&std::path::Path], ctx: &egui::Context) {
    if let Some(rows) = &mut tab.rows {
        rows.release_drawn();
    }
    if let Some(pane) = &mut tab.comparison {
        pane.release();
    }
    for editor in editors.iter_mut().filter(|editor| !editor.open && tab.matches_path(&editor.path)) {
        editor.release_diff();
    }
    let mut released = vec![tab.path.as_path()];
    released.extend(tab.observed_snapshot().map(|snapshot| snapshot.worktree.as_path()));
    avatars::release(ctx, &released, kept);
}

/// Estimated bytes a background tab holds: rows, refs, its comparison and its last known
/// Local Changes rows. Those rows stay in every tier (capped by
/// [`tab_markers::PREVIEW_BYTES`]) so Local Changes opens with them; they only count here.
fn held_bytes(tab: &Tab, markers: &tab_markers::Controller) -> usize {
    tab.view.bytes + tab.comparison.as_ref().map_or(0, comparison::Pane::bytes) + markers.preview_bytes(tab.id)
}

impl Workspace {
    /// Accepted work, a running operation or an open review depends on the tab.
    pub(super) fn keeps_data(&self, tab: &Tab, records: &[shovel_core::scheduler::Record]) -> bool {
        self.operations.has_pending(&tab.path)
            || tab.observed_snapshot().is_some_and(|snapshot| {
                records.iter().any(|record| record.repository == snapshot.identity.fingerprint)
            })
            || self.editors.iter().any(|editor| tab.matches_path(&editor.path) && !editor.can_retire())
            || self.stash_views.iter().any(|view| tab.matches_path(&view.path) && !view.can_retire())
            || tab.comparison.as_ref().is_some_and(|pane| pane.actions.busy > 0 || pane.actions.modal())
    }

    /// A closed tab keeps its rows for reopening but gives back its views.
    pub(super) fn release_closed_tab(&mut self, tab: &mut Tab, ctx: &egui::Context) {
        let kept = self.shown_paths();
        let kept: Vec<_> = kept.iter().map(PathBuf::as_path).collect();
        if tab.view.tier == Tier::Active {
            tab.view.tier = Tier::Recent;
        }
        release_views(tab, &mut self.editors, &kept, ctx);
    }

    fn shown_paths(&self) -> Vec<PathBuf> {
        let Some(tab) = self.tabs.get(self.selected) else { return vec![] };
        let mut paths = vec![tab.path.clone()];
        paths.extend(tab.observed_snapshot().map(|snapshot| snapshot.worktree.clone()));
        paths
    }

    /// Moves tabs between tiers as of `now`: the shown tab becomes Active, a
    /// left one Recent, one left [`RECENT_FOR`] ago Idle, and while background
    /// tabs hold more than [`BACKGROUND_BYTES`] the least recently used ones go
    /// Idle first. Called every frame and on tab selection; cheap unless a tab
    /// changes tier, and it never starts a read.
    pub(super) fn update_tab_memory(&mut self, now: Instant, ctx: &egui::Context) {
        let mut changes = Vec::new();
        let selected = self.selected;
        if let Some(tab) = self.tabs.get_mut(selected)
            && tab.view.tier != Tier::Active
        {
            let from = std::mem::replace(&mut tab.view.tier, Tier::Active);
            if let Some(pane) = &mut tab.comparison {
                pane.reload(ctx);
            }
            changes.push((selected, from, Tier::Active));
        }
        let mut wake: Option<Duration> = None;
        let mut idle = Vec::new();
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if index == selected {
                continue;
            }
            match tab.view.tier {
                Tier::Active => {
                    // Views stay until the tab goes Idle: going back to a tab just
                    // left must not blank its files and diffs.
                    tab.view.last_use.get_or_insert(now);
                    tab.view.tier = Tier::Recent;
                    changes.push((index, Tier::Active, Tier::Recent));
                }
                Tier::Recent => {
                    let age = tab.view.last_use.map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
                    match RECENT_FOR.checked_sub(age).filter(|left| !left.is_zero()) {
                        Some(left) => wake = Some(wake.map_or(left, |wake| wake.min(left))),
                        None => idle.push(index),
                    }
                }
                Tier::Idle => {}
            }
        }
        let background = |tabs: &[Tab]| -> usize {
            tabs.iter().enumerate().filter(|(index, _)| *index != selected).map(|(_, tab)| held_bytes(tab, &self.tab_markers)).sum()
        };
        if !idle.is_empty() || background(&self.tabs) > BACKGROUND_BYTES {
            let records = self.scheduler.active_records();
            let free: Vec<bool> =
                self.tabs.iter().map(|tab| tab.settled() && !self.keeps_data(tab, &records)).collect();
            let kept = self.shown_paths();
            let kept: Vec<_> = kept.iter().map(PathBuf::as_path).collect();
            for index in idle {
                if free[index] {
                    let tab = &mut self.tabs[index];
                    tab.view.tier = Tier::Idle;
                    tab.keep_first_screen();
                    release_views(tab, &mut self.editors, &kept, ctx);
                    changes.push((index, Tier::Recent, Tier::Idle));
                }
            }
            while background(&self.tabs) > BACKGROUND_BYTES {
                let Some(index) = (0..self.tabs.len())
                    .filter(|index| *index != selected && free[*index] && self.tabs[*index].view.tier == Tier::Recent)
                    .min_by_key(|index| self.tabs[*index].view.last_use)
                else {
                    break;
                };
                let tab = &mut self.tabs[index];
                tab.view.tier = Tier::Idle;
                tab.keep_first_screen();
                release_views(tab, &mut self.editors, &kept, ctx);
                changes.push((index, Tier::Recent, Tier::Idle));
            }
        }
        if let Some(wake) = wake {
            ctx.request_repaint_after(wake);
        }
        self.record_tab_memory(&changes);
    }

    /// Rewrites the Tab memory Activity entry after a tab holding rows enters or
    /// leaves Idle; switching between shown and recently used tabs is not logged.
    fn record_tab_memory(&mut self, changes: &[(usize, Tier, Tier)]) {
        let mut lines: Vec<String> = changes
            .iter()
            .filter(|(index, from, to)| {
                (*from == Tier::Idle || *to == Tier::Idle) && self.tabs[*index].rows.is_some()
            })
            .map(|(index, from, to)| {
                strings::format("TabMemoryChange", &[&self.tabs[*index].name(), &from.label(), &to.label()])
            })
            .collect();
        if lines.is_empty() {
            return;
        }
        lines.push(String::new());
        let mut background = (0, 0usize);
        for (index, tab) in self.tabs.iter().enumerate() {
            if index != self.selected {
                background = (background.0 + 1, background.1 + held_bytes(tab, &self.tab_markers));
            }
            lines.push(strings::format(
                "TabMemoryTab",
                &[&tab.name(), &tab.view.tier.label(), &diff_view::binary_size(held_bytes(tab, &self.tab_markers) as u64)],
            ));
        }
        let status = strings::plural(
            "TabMemoryStatus",
            background.0 as u64,
            &[&diff_view::binary_size(background.1 as u64), &background.0.to_string()],
        );
        self.operations.record_memory(status, lines.join("\n"));
    }
}

#[cfg(test)]
#[path = "tab_memory_tests.rs"]
mod tests;
