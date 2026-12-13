//! Commits Local Changes accepted that History does not list yet, for History's temporary
//! top row. Process-wide and keyed by worktree: the editor that owns a commit publishes it
//! here, and a History listing of that worktree draws it above HEAD (`history_rows` marks the
//! HEAD row, `history_row::pending` paints the row) until a read lists the real commit. A
//! failed commit's row is removed at once; a created one stays, filled in with its hash, until
//! History lists it (or [`KEPT`] passes, when no History of that worktree reads again).
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How long a created commit's row may wait for History to list it.
const KEPT: Duration = Duration::from_secs(30);
/// A row name no Git ref can have (`:` is refused in ref names): marks the HEAD entry that
/// the pending row is drawn above.
pub(crate) const MARKER: &str = "::pending-commit";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pending {
    pub worktree: PathBuf,
    /// The editor's queue request, so a newer commit is never cleared by an older result.
    pub request: u64,
    /// HEAD when the commit was accepted: the row is drawn above it.
    pub parent: String,
    pub subject: String,
    /// The author Git will record (`git var GIT_AUTHOR_IDENT`); empty until read.
    pub author: String,
    pub email: String,
    /// The commit Git created: its dot fills and its hash shows until History lists it.
    pub created: Option<String>,
    finished: Option<Instant>,
}
impl Pending {
    pub fn new(worktree: PathBuf, request: u64, parent: String, subject: String, (author, email): (String, String)) -> Self {
        Self { worktree, request, parent, subject, author, email, created: None, finished: None }
    }
    fn of(&self, worktree: &Path) -> bool {
        self.worktree == worktree || shovel_core::case::path_key(&self.worktree) == shovel_core::case::path_key(worktree)
    }
}

struct Registry {
    /// Changes with every edit, so History redraws its cached rows.
    generation: u64,
    entries: Vec<Pending>,
}
static REGISTRY: Mutex<Registry> = Mutex::new(Registry { generation: 0, entries: Vec::new() });

fn edit<T>(change: impl FnOnce(&mut Vec<Pending>) -> T) -> T {
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    registry.generation += 1;
    change(&mut registry.entries)
}

/// `pending` was accepted; it replaces any earlier row of its worktree.
pub(crate) fn begin(pending: Pending) {
    edit(|entries| {
        entries.retain(|entry| !entry.of(&pending.worktree));
        entries.push(pending);
    });
}
/// The author was read after the row appeared.
pub(crate) fn set_author(worktree: &Path, request: u64, author: &str, email: &str) {
    edit(|entries| {
        for entry in entries.iter_mut().filter(|entry| entry.of(worktree) && entry.request == request) {
            author.clone_into(&mut entry.author);
            email.clone_into(&mut entry.email);
        }
    });
}
/// Git created `hash`: the row shows it until History lists it.
pub(crate) fn created(worktree: &Path, request: u64, hash: &str) {
    edit(|entries| {
        for entry in entries.iter_mut().filter(|entry| entry.of(worktree) && entry.request == request) {
            entry.created = Some(hash.to_owned());
            entry.finished = Some(Instant::now());
        }
    });
}
/// The commit failed or never ran: its row goes at once.
pub(crate) fn end(worktree: &Path, request: u64) {
    edit(|entries| entries.retain(|entry| !(entry.of(worktree) && entry.request == request)));
}
/// History listed `hash`: a created row of that commit is no longer needed.
pub(crate) fn listed(hash: &str) {
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    if registry.entries.iter().any(|entry| entry.created.as_deref() == Some(hash)) {
        registry.generation += 1;
        registry.entries.retain(|entry| entry.created.as_deref() != Some(hash));
    }
}
/// The rows History may draw now and the registry's generation. Created rows older than
/// [`KEPT`] are dropped here.
pub(crate) fn current() -> (u64, Vec<Pending>) {
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    if registry.entries.iter().any(|entry| entry.finished.is_some_and(|at| at.elapsed() > KEPT)) {
        registry.generation += 1;
        registry.entries.retain(|entry| entry.finished.is_none_or(|at| at.elapsed() <= KEPT));
    }
    (registry.generation, registry.entries.clone())
}
/// The row to draw above `parent` in `worktree`'s History, if any.
pub(crate) fn find(worktree: &Path, parent: &str) -> Option<Pending> {
    current().1.into_iter().find(|entry| entry.of(worktree) && entry.parent == parent)
}

/// `git var GIT_AUTHOR_IDENT` output ("Name <email> 1767261600 +0100") as name and email.
pub(crate) fn parse_ident(ident: &str) -> Option<(String, String)> {
    let open = ident.rfind('<')?;
    let close = open + ident[open..].find('>')?;
    Some((ident[..open].trim().to_owned(), ident[open + 1..close].to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_row_goes_and_a_created_row_waits_for_history_to_list_it() {
        let worktree = PathBuf::from(r"C:\fixture\pending-registry");
        begin(Pending::new(worktree.clone(), 4, "a".repeat(40), "Subject".into(), ("Ada".into(), "ada@example.invalid".into())));
        assert_eq!(find(&worktree, &"a".repeat(40)).unwrap().subject, "Subject");
        // An older request's result never clears the newer row.
        end(&worktree, 3);
        assert!(find(&worktree, &"a".repeat(40)).is_some());
        created(&worktree, 4, &"b".repeat(40));
        assert_eq!(find(&worktree, &"a".repeat(40)).unwrap().created, Some("b".repeat(40)));
        listed(&"b".repeat(40));
        assert!(find(&worktree, &"a".repeat(40)).is_none());
        begin(Pending::new(worktree.clone(), 5, "c".repeat(40), "Next".into(), Default::default()));
        end(&worktree, 5);
        assert!(find(&worktree, &"c".repeat(40)).is_none());
        assert_eq!(
            parse_ident("Ada Lovelace <ada@example.invalid> 1767261600 +0100"),
            Some(("Ada Lovelace".into(), "ada@example.invalid".into()))
        );
    }
}
