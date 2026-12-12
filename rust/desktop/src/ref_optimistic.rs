//! Branches, tags and stashes shown at once. Creating, renaming or deleting a branch or tag,
//! stashing and dropping a stash change the sidebar and History labels the moment the request
//! is accepted; Git runs as before. Only what is drawn changes: the tab's snapshot stays the
//! last state Git reported, every request is validated against that real state, and these
//! changes are laid over it where the sidebar, History labels and the header read it.
//!
//! A change stays drawn while its request waits or runs and, once it succeeded, until a History
//! read that started after it publishes (that read shows the real result, so nothing blanks in
//! between). A failed or removed request drops its change at once, so the real state shows
//! again with the error; a partial failure shows whatever the next read finds.
use shovel_core::git::{Entry, Reference, Snapshot};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// One drawn change, with full ref names (`refs/heads/…`, `refs/tags/…`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// A branch or tag that appears at `hash` (empty when the target was not resolved: it
    /// shows in the sidebar but gets no History label until the real read).
    Create { name: String, hash: String },
    Rename { from: String, to: String },
    Delete { name: String },
    /// "Stashing…" at the top of the sidebar's Stashes.
    StashPush,
    /// Stash entries that leave, found by commit hash (their numbers shift).
    StashDrop { hashes: Vec<String> },
}

impl Change {
    pub(crate) fn branch(action: &shovel_core::branches::Action) -> Option<Self> {
        use shovel_core::branches::{Action, Manage};
        match action {
            Action::Create { name, start } => Some(Self::Create { name: format!("refs/heads/{name}"), hash: start.hash.clone() }),
            Action::Manage { branch, action: Manage::Rename(to) } => {
                Some(Self::Rename { from: branch.name.clone(), to: format!("refs/heads/{to}") })
            }
            Action::Manage { branch, action: Manage::Delete } => Some(Self::Delete { name: branch.name.clone() }),
            _ => None,
        }
    }
    pub(crate) fn stash(action: &shovel_core::stashes::Action) -> Option<Self> {
        use shovel_core::stashes::Action;
        match action {
            Action::Create { .. } => Some(Self::StashPush),
            Action::Drop(target) => Some(Self::StashDrop { hashes: vec![target.hash.clone()] }),
            Action::DropMany(targets) => Some(Self::StashDrop { hashes: targets.iter().map(|t| t.hash.clone()).collect() }),
            Action::Apply { .. } => None,
        }
    }
    pub(crate) fn repository(action: &shovel_core::repository_actions::Action, snapshot: &Snapshot) -> Option<Self> {
        use shovel_core::repository_actions::Action;
        match action {
            Action::BranchAt { name, target } => Some(Self::Create { name: format!("refs/heads/{name}"), hash: resolve(snapshot, target) }),
            Action::Tag { name, target, .. } => Some(Self::Create { name: format!("refs/tags/{name}"), hash: resolve(snapshot, target) }),
            Action::DeleteTag { name, .. } => Some(Self::Delete { name: format!("refs/tags/{name}") }),
            _ => None,
        }
    }
    /// A tag deleted on a remote is deleted here too.
    pub(crate) fn network(action: &shovel_core::network::Action) -> Option<Self> {
        match action {
            shovel_core::network::Action::DeleteTag { tag, .. } => Some(Self::Delete { name: format!("refs/tags/{tag}") }),
            _ => None,
        }
    }
}

/// The commit a revision typed in a form names, as far as the snapshot tells without Git:
/// a ref name, HEAD, or a hash (or a prefix of a known one). Empty when unknown.
fn resolve(snapshot: &Snapshot, target: &str) -> String {
    let target = target.trim();
    if target == "HEAD" {
        return snapshot.head.clone().unwrap_or_default();
    }
    let by_name = snapshot.references.iter().find(|r| {
        r.name == target || ["refs/heads/", "refs/tags/", "refs/remotes/"].iter().any(|p| r.name.strip_prefix(p) == Some(target))
    });
    if let Some(reference) = by_name {
        return reference.hash.clone();
    }
    let hex = target.len() >= 4 && target.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex {
        return String::new();
    }
    let target = target.to_ascii_lowercase();
    if matches!(target.len(), 40 | 64) {
        return target;
    }
    snapshot
        .head
        .iter()
        .chain(snapshot.references.iter().map(|r| &r.hash))
        .find(|hash| hash.starts_with(&target))
        .cloned()
        .unwrap_or_default()
}

struct Pending {
    sequence: u64,
    worktree: PathBuf,
    change: Change,
    /// When the request succeeded; a read started after this shows its result.
    succeeded: Option<Instant>,
}

/// The changes of accepted requests, in the order they were accepted, held by the Activity
/// controller that runs them (keyed by its run sequence).
#[derive(Default)]
pub(crate) struct Store {
    pending: Vec<Pending>,
    /// Changes whenever `pending` does; see [`Self::revision`].
    revision: u64,
}

impl Store {
    /// Draws `change` for `worktree` until request `sequence` ends.
    pub(crate) fn begin(&mut self, sequence: u64, worktree: &Path, change: Change) {
        self.revision += 1;
        self.pending.push(Pending { sequence, worktree: worktree.to_path_buf(), change, succeeded: None });
    }
    /// A number that changes with every change begun or ended. A tab's [`Overlay`] stays the
    /// same while this and its published History do, so what is drawn from it can be kept.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    /// Request `sequence` ended. A failure drops its change now; a success keeps it until a
    /// read that started later is published.
    pub(crate) fn finish(&mut self, sequence: u64, succeeded: bool) {
        self.revision += 1;
        let now = Instant::now();
        if succeeded {
            for pending in self.pending.iter_mut().filter(|p| p.sequence == sequence && p.succeeded.is_none()) {
                pending.succeeded = Some(now);
            }
        } else {
            self.pending.retain(|p| p.sequence != sequence || p.succeeded.is_some());
        }
        // A tab closed before its next read never settles its changes; forget old ones.
        self.pending.retain(|p| p.succeeded.is_none_or(|done| now.duration_since(done) < Duration::from_secs(600)));
    }
    /// The changes drawn over `worktree` whose History was last published from a read
    /// started at `published`.
    pub(crate) fn overlay(&self, worktree: &Path, published: Option<Instant>) -> Overlay {
        let changes = self
            .pending
            .iter()
            .filter(|p| crate::Workspace::same_path(&p.worktree, worktree))
            .filter(|p| p.succeeded.is_none_or(|done| published.is_none_or(|read| read < done)))
            .map(|p| (p.sequence, p.change.clone()))
            .collect();
        Overlay { changes }
    }
    /// [`Self::overlay`] for a tab as it is published now.
    pub(crate) fn tab(&self, tab: &crate::Tab) -> Overlay {
        let worktree = tab.history.as_ref().map_or(tab.path.as_path(), |h| h.snapshot.worktree.as_path());
        self.overlay(worktree, tab.view.published_read)
    }
}

/// Pending changes for one repository, laid over its real refs.
#[derive(Default)]
pub(crate) struct Overlay {
    changes: Vec<(u64, Change)>,
}

/// The sidebar's refs with the pending changes on top, and which of them are only drawn.
pub(crate) struct Drawn {
    pub references: Vec<Reference>,
    /// Drawn refs with the text key of what is happening to them.
    notes: Vec<(String, &'static str)>,
}
impl Drawn {
    /// What is happening to a drawn ref ("Creating…"), `None` for a real one.
    pub(crate) fn note(&self, name: &str) -> Option<&'static str> {
        self.notes.iter().find(|(drawn, _)| drawn == name).map(|(_, note)| *note)
    }
}

impl Overlay {
    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
    /// `real` as it will look once every pending change has run.
    pub(crate) fn references(&self, real: &[Reference]) -> Drawn {
        let mut references = real.to_vec();
        let mut notes: Vec<(String, &'static str)> = vec![];
        let now = chrono::Utc::now().timestamp();
        for (sequence, change) in &self.changes {
            match change {
                Change::Create { name, hash } => {
                    if !references.iter().any(|r| &r.name == name) {
                        references.push(Reference { name: name.clone(), hash: hash.clone(), upstream: None, date: now });
                        notes.push((name.clone(), "RefCreating"));
                    }
                }
                Change::Rename { from, to } => {
                    if !references.iter().any(|r| &r.name == to)
                        && let Some(reference) = references.iter_mut().find(|r| &r.name == from)
                    {
                        reference.name = to.clone();
                        notes.retain(|(name, _)| name != from);
                        notes.push((to.clone(), "RefRenaming"));
                    }
                }
                Change::Delete { name } => {
                    references.retain(|r| &r.name != name);
                    notes.retain(|(drawn, _)| drawn != name);
                }
                Change::StashPush => {
                    let name = format!("stash@{{pending {sequence}}}");
                    let at = references.iter().position(|r| r.name.starts_with("stash@{")).unwrap_or(references.len());
                    references.insert(at, Reference { name: name.clone(), hash: String::new(), upstream: None, date: now });
                    notes.push((name, "RefStashing"));
                }
                Change::StashDrop { hashes } => {
                    references.retain(|r| !(r.name.starts_with("stash@{") && hashes.contains(&r.hash)));
                }
            }
        }
        Drawn { references, notes }
    }
    /// The current branch's name as drawn: a pending rename of it shows the new name.
    pub(crate) fn branch(&self, real: Option<&str>) -> Option<String> {
        let mut current = format!("refs/heads/{}", real?);
        for (_, change) in &self.changes {
            if let Change::Rename { from, to } = change
                && *from == current
            {
                current = to.clone();
            }
        }
        current.strip_prefix("refs/heads/").map(str::to_owned)
    }
    /// History rows with their labels as drawn: deleted and dropped ones gone, renamed ones
    /// under their new name, and created ones on their commit. Without pending changes the
    /// rows are `entries` themselves, not a copy.
    pub(crate) fn entries<'a>(&self, entries: &'a [Entry]) -> Cow<'a, [Entry]> {
        if self.is_empty() {
            return Cow::Borrowed(entries);
        }
        let mut entries = entries.to_vec();
        for entry in &mut entries {
            let refs = &mut entry.references;
            for (_, change) in &self.changes {
                match change {
                    Change::Create { name, hash } => {
                        if *hash == entry.commit.hash && !entry.graph.is_stash() && !refs.iter().any(|r| &r.name == name) {
                            refs.push(Reference { name: name.clone(), hash: hash.clone(), upstream: None, date: DRAWN });
                        }
                    }
                    Change::Rename { from, to } => {
                        if !refs.iter().any(|r| &r.name == to)
                            && let Some(reference) = refs.iter_mut().find(|r| &r.name == from)
                        {
                            reference.name = to.clone();
                            reference.date = DRAWN;
                        }
                    }
                    Change::Delete { name } => refs.retain(|r| &r.name != name),
                    Change::StashPush => {}
                    Change::StashDrop { hashes } => {
                        refs.retain(|r| !(r.name.starts_with("stash@{") && hashes.contains(&r.hash)));
                    }
                }
            }
        }
        Cow::Owned(entries)
    }
}

/// The `date` of a History label that is only drawn (being created or renamed), so the row
/// draws it muted. Real refs carry a Unix time or 0.
pub(crate) const DRAWN: i64 = i64::MIN;

#[cfg(test)]
#[path = "ref_optimistic_tests.rs"]
mod tests;
