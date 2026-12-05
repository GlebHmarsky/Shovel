//! Local Changes while Shovel's own stash push runs in its worktree. The rows the stash takes
//! (every staged and unstaged file, and untracked ones when it includes them) stay, dimmed and
//! marked "being stashed", and nothing can be staged, discarded or edited. While the stash
//! runs, no read replaces the last confirmed list, so a half-finished state never shows. When
//! it ends, the next read shows the result. If it failed, its rows are editable again with the
//! error; if it failed after saving the stash (another program held some files), the files
//! left over show normally with a warning that the stash also holds them. Whether a stash was
//! saved is read from the stash list before and after, never assumed.
use super::*;

pub(super) struct Hold {
    /// The stash push's scheduler request.
    request: u64,
    untracked: bool,
    /// Stash commits when the push started running; `None` while it waits.
    before: Option<Vec<String>>,
    /// The push ended with this outcome; its rows stay marked until the next read is shown.
    ended: Option<Outcome>,
}

/// The stash commits of `context`, newest first.
fn stashes(context: &Context) -> Vec<String> {
    context
        .repository
        .references
        .iter()
        .filter(|reference| reference.name.starts_with("stash@{"))
        .map(|reference| reference.hash.clone())
        .collect()
}

impl Editor {
    /// Follows a stash push of Shovel's in this worktree through the scheduler's records.
    pub(super) fn observe_stash(&mut self) {
        let Some(fingerprint) = self.owner_fingerprint.clone() else { return };
        #[cfg(test)]
        if self.stash_hold.as_ref().is_some_and(|hold| hold.request == u64::MAX) {
            return;
        }
        let records = self.scheduler.active_records();
        let push = records
            .iter()
            .find(|record| record.repository == fingerprint && record.key.starts_with("stash:Create"));
        let held = self.stash_hold.as_ref().map(|hold| (hold.request, hold.before.is_some(), hold.ended.is_some()));
        let stashed = || self.real_context().map(|context| stashes(context));
        match (held, push) {
            (Some((request, started, _)), Some(record)) if request == record.id => {
                if record.running && !started {
                    let before = stashed();
                    if let Some(hold) = &mut self.stash_hold {
                        hold.before = before;
                    }
                    self.hold_reads();
                }
            }
            (_, Some(record)) => {
                // The key is the action's Debug text: `Create { message: "…", include_untracked: true }`.
                let untracked = record.key.ends_with("include_untracked: true }");
                let before = if record.running { stashed() } else { None };
                self.stash_hold = Some(Hold { request: record.id, untracked, before, ended: None });
                self.operation_error = None;
                self.file_menu = None;
                self.line_discard = None;
                if record.running {
                    self.hold_reads();
                }
            }
            (Some((request, _, false)), None) => {
                let outcome = self
                    .scheduler
                    .records()
                    .iter()
                    .find(|record| record.id == request)
                    .and_then(|record| record.outcome);
                if let Some(hold) = &mut self.stash_hold {
                    hold.ended = Some(outcome.unwrap_or(Outcome::Succeeded));
                }
                // The stash's own read: the rows leave, or come back editable.
                self.refresh_pending = true;
                self.pause_gate.run_ended(Instant::now());
            }
            _ => {}
        }
    }
    /// The stash runs: a read in flight could show it half done, so it is dropped and done
    /// again once the stash ends.
    fn hold_reads(&mut self) {
        if self.loading {
            self.generation += 1;
            self.scan_cancel.cancel();
            self.loading = false;
            self.refresh_pending = true;
        }
    }
    /// A stash push of Shovel's runs here: reads wait for it.
    pub(super) fn stash_running(&self) -> bool {
        self.stash_hold.as_ref().is_some_and(|hold| hold.ended.is_none() && hold.before.is_some())
    }
    /// A stash push of Shovel's waits, runs, or ended without its result shown yet.
    pub(super) fn stash_holding(&self) -> bool {
        self.stash_hold.is_some()
    }
    /// Whether `entry`'s row is one the stash push takes.
    pub(super) fn being_stashed(&self, entry: &Change) -> bool {
        self.stash_hold.as_ref().is_some_and(|hold| match entry.group {
            Group::Staged | Group::Unstaged => true,
            Group::Untracked => hold.untracked,
            Group::Conflicted | Group::Ignored => false,
        })
    }
    /// A newer real snapshot is shown: once the stash ended, it is the stash's result.
    pub(super) fn settle_stash(&mut self, context: &Context) {
        if self.stash_hold.as_ref().is_none_or(|hold| hold.ended.is_none()) {
            return;
        }
        let Some(hold) = self.stash_hold.take() else { return };
        if hold.ended == Some(Outcome::Succeeded) {
            return;
        }
        let saved = hold
            .before
            .as_ref()
            .is_some_and(|before| stashes(context).first().is_some_and(|newest| !before.contains(newest)));
        let left = context.entries.iter().any(|entry| {
            matches!(entry.group, Group::Staged | Group::Unstaged) || hold.untracked && entry.group == Group::Untracked
        });
        self.operation_error = Some(text(if saved && left { "CommitStashPartial" } else { "CommitStashFailed" }));
    }
}

#[cfg(test)]
impl Editor {
    /// Screenshots: rows marked as being stashed, for as long as the scene runs.
    pub(crate) fn pin_stash_hold(&mut self) {
        let before = self.real_context().map(|context| stashes(context));
        self.stash_hold = Some(Hold { request: u64::MAX, untracked: false, before, ended: None });
    }
}
