//! The optimistic display layer of Local Changes. Stage, Unstage and Discard move or hide
//! their rows the moment they are accepted, and Commit takes the staged rows away; Git runs
//! as before. Only the drawn snapshot
//! changes: the read Git produced stays in `verified` while any request is pending, every
//! request is validated against that real state (provisional rows are resolved against it on
//! the worker), and once the last request ends the drawn snapshot is the real one again. A
//! failed request drops its change, so its rows come back with its error. While Amend shows
//! the whole amended commit (`commit_amend`), its Staged rows lie under the pending changes.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Owner {
    /// A Stage or Unstage request of the working queue.
    Queue(u64),
    /// The editor's one file action (Discard).
    File,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Stage,
    Unstage,
    Discard,
    /// Every row staged by then leaves: a commit takes the whole index.
    Commit,
}
pub(super) struct Pending {
    owner: Owner,
    kind: Kind,
    entries: Vec<Change>,
}
impl Pending {
    /// Whether this change moves or hides a row of `path`.
    fn touches(&self, path: &str) -> bool {
        self.entries.iter().any(|entry| {
            entry.path == path || entry.original.as_deref() == Some(path)
        })
    }
}

/// `real` as it will look once `pending` has run, in order. Display only: a moved row is a
/// copy with its new group and the status letter Git would most likely print; anything
/// uncertain is only hidden from its old list and appears with the real read.
pub(super) fn overlay(real: &Context, pending: &[Pending]) -> Context {
    let mut context = real.clone();
    let entries = &mut context.entries;
    let find = |entries: &Vec<Change>, group: Group, path: &str| {
        entries.iter().position(|e| e.group == group && e.path == path)
    };
    let add = |entries: &mut Vec<Change>, template: &Change, group: Group, code: char, path: &str| {
        if find(entries, group, path).is_none() {
            let mut row = template.clone();
            row.group = group;
            row.code = code;
            path.clone_into(&mut row.path);
            row.original = None;
            entries.push(row);
        }
    };
    for change in pending {
        for entry in &change.entries {
            match change.kind {
                Kind::Stage => {
                    let Some(at) = find(entries, entry.group, &entry.path) else { continue };
                    entries.remove(at);
                    let code = match (entry.group, entry.code) {
                        (Group::Untracked, _) => 'A',
                        (_, code @ ('M' | 'D' | 'T')) => code,
                        _ => continue,
                    };
                    match find(entries, Group::Staged, &entry.path) {
                        // Added, then deleted in the worktree: staging leaves nothing.
                        Some(staged) if code == 'D' && entries[staged].code == 'A' => {
                            entries.remove(staged);
                        }
                        Some(_) => {}
                        None => add(entries, entry, Group::Staged, code, &entry.path),
                    }
                }
                Kind::Unstage => {
                    let Some(at) = find(entries, Group::Staged, &entry.path) else { continue };
                    entries.remove(at);
                    let unstaged = find(entries, Group::Unstaged, &entry.path);
                    match entry.code {
                        'A' | 'R' | 'C' => {
                            let deleted = unstaged.is_some_and(|at| entries[at].code == 'D');
                            if let Some(at) = unstaged {
                                entries.remove(at);
                            }
                            if !deleted {
                                add(entries, entry, Group::Untracked, '?', &entry.path);
                            }
                            if entry.code == 'R'
                                && let Some(old) = &entry.original
                                && find(entries, Group::Untracked, old).is_none()
                            {
                                add(entries, entry, Group::Unstaged, 'D', old);
                            }
                        }
                        'M' | 'T' if unstaged.is_none() => {
                            add(entries, entry, Group::Unstaged, entry.code, &entry.path);
                        }
                        'D' if unstaged.is_none() => {
                            match find(entries, Group::Untracked, &entry.path) {
                                Some(at) => {
                                    entries.remove(at);
                                    add(entries, entry, Group::Unstaged, 'M', &entry.path);
                                }
                                None => add(entries, entry, Group::Unstaged, 'D', &entry.path),
                            }
                        }
                        _ => {}
                    }
                }
                Kind::Discard if entry.group == Group::Staged => {
                    // `restore --staged --worktree` (or removal without HEAD) resets every side.
                    let paths = shovel_core::files::paths(std::slice::from_ref(entry));
                    entries.retain(|e| e.group == Group::Conflicted || !paths.contains(&e.path));
                }
                Kind::Discard => {
                    if let Some(at) = find(entries, entry.group, &entry.path) {
                        entries.remove(at);
                    }
                }
                Kind::Commit => {}
            }
        }
        if change.kind == Kind::Commit {
            entries.retain(|entry| entry.group != Group::Staged);
        }
    }
    entries.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.path.cmp(&b.path)));
    context
}

impl Editor {
    /// The last snapshot Git produced: what every request is validated against.
    pub(super) fn real_context(&self) -> Option<&Arc<Context>> {
        self.verified.as_ref().or(self.context.as_ref())
    }
    /// Rows a request names that only the display shows, or that a pending change touches;
    /// the worker resolves them by group and path against the real state it runs on.
    pub(super) fn provisional(&self, entries: &[Change]) -> BTreeSet<(Group, String)> {
        let real = self.real_context();
        entries
            .iter()
            .filter(|entry| {
                real.is_none_or(|real| real.change(entry.group, &entry.path) != Some(entry))
                    || self.optimistic.iter().any(|pending| pending.touches(&entry.path))
            })
            .map(|entry| (entry.group, entry.path.clone()))
            .collect()
    }
    /// Shows `entries` as `kind` will leave them, until `owner` ends.
    pub(super) fn begin_optimistic(&mut self, owner: Owner, kind: Kind, entries: Vec<Change>, ctx: &egui::Context) {
        if entries.is_empty() || self.context.is_none() {
            return;
        }
        if self.verified.is_none() {
            self.verified = self.context.clone();
        }
        self.optimistic.push(Pending { owner, kind, entries });
        self.redisplay(ctx);
    }
    /// `owner` ended: its rows go back to the real state, which its own result then updates.
    pub(super) fn end_optimistic(&mut self, owner: Owner, ctx: &egui::Context) {
        if self.settle_optimistic(owner) {
            self.redisplay(ctx);
        }
    }
    /// Drops `owner`'s change without drawing: its result brings the newer real snapshot,
    /// which `finish_optimistic` draws in one step. Drawing the older one in between would
    /// put the moved rows back for a moment, and a focus that followed them would be lost.
    pub(super) fn settle_optimistic(&mut self, owner: Owner) -> bool {
        let before = self.optimistic.len();
        self.optimistic.retain(|pending| pending.owner != owner);
        self.optimistic.len() != before
    }
    /// Draws what is real after a settled change whose result had no snapshot to `apply`.
    pub(super) fn finish_optimistic(&mut self, settled: bool, applied: bool, ctx: &egui::Context) {
        if settled && !applied {
            self.redisplay(ctx);
        }
    }
    /// Whether a pending Discard hides rows of `path`.
    pub(super) fn discarding(&self, path: &str) -> bool {
        self.optimistic.iter().any(|pending| pending.kind == Kind::Discard && pending.touches(path))
    }
    /// Whether a pending Stage or Unstage moves rows of `path` to the other list.
    pub(super) fn moving(&self, path: &str) -> bool {
        self.optimistic
            .iter()
            .any(|pending| matches!(pending.kind, Kind::Stage | Kind::Unstage) && pending.touches(path))
    }
    /// Draws the real snapshot with Amend's rows and every pending change on top, or the real
    /// one alone.
    pub(super) fn redisplay(&mut self, ctx: &egui::Context) {
        let Some(real) = self.verified.clone() else {
            return;
        };
        let amended = self.amend_layer(&real);
        if self.optimistic.is_empty() && amended.is_none() {
            self.verified = None;
            self.show_context(real, ctx);
        } else {
            let base = amended.as_ref().unwrap_or(&real);
            self.show_context(Arc::new(overlay(base, &self.optimistic)), ctx);
        }
    }
}
