//! The hand-off between Shovel's own accepted jobs in one repository.
//!
//! A queued request is reviewed against the repository as the user saw it when they clicked.
//! When an earlier accepted job of Shovel's (a stash, a new branch) changed the repository in
//! between, the request is checked against the state that job left instead, but only while
//! every change since the click was Shovel's own: each job records the state it read under the
//! mutation gate before it ran and the state it left, and a chain of such records joins the
//! click to the latest one. A change made elsewhere breaks the chain, so the request is checked
//! against what the user saw and is refused as before. Everything the action names (its branch,
//! start commit, stash) is still checked by the action itself against the current state.
use crate::git::Snapshot;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// At most this many states are remembered per repository; an older click is checked as before.
const CHAIN: usize = 32;

/// What a queued request's review compares: HEAD, the current branch and the refs fingerprint
/// (every branch, tag, remote-tracking ref and stash entry).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mark {
    branch: Option<String>,
    head: Option<String>,
    fingerprint: String,
}
impl Mark {
    fn of(snapshot: &Snapshot) -> Self {
        Self {
            branch: snapshot.branch.clone(),
            head: snapshot.head.clone(),
            fingerprint: snapshot.fingerprint.clone(),
        }
    }
}

#[derive(Default)]
struct Chain {
    /// States joined only by Shovel's own jobs, oldest first; the last is `latest`'s.
    marks: VecDeque<Mark>,
    latest: Option<Snapshot>,
}

/// Per repository (keyed as the scheduler's records are, by identity fingerprint), the states
/// Shovel's own jobs handed on. Shared by every clone of one [`super::Scheduler`].
#[derive(Clone, Default)]
pub struct Handoffs(Arc<Mutex<HashMap<String, Chain>>>);

impl Handoffs {
    fn chains(&self) -> MutexGuard<'_, HashMap<String, Chain>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A job of Shovel's in `repository` succeeded: `before` is the repository as the job read
    /// it under the mutation gate before it ran, `after` as it left it. When `before` is not the
    /// state the previous job left, something else changed the repository in between and the
    /// chain starts again from `before`.
    pub fn record(&self, repository: &str, before: &Snapshot, after: &Snapshot) {
        let mut chains = self.chains();
        let chain = chains.entry(repository.to_owned()).or_default();
        let before = Mark::of(before);
        if chain.marks.back() != Some(&before) {
            chain.marks.clear();
            chain.marks.push_back(before);
        }
        chain.marks.push_back(Mark::of(after));
        while chain.marks.len() > CHAIN {
            chain.marks.pop_front();
        }
        chain.latest = Some(after.clone());
    }

    /// Forgets `repository`'s chain: a job failed, or one ran whose starting state is unknown.
    pub fn forget(&self, repository: &str) {
        self.chains().remove(repository);
    }

    /// The state a request `captured` when the user clicked should be checked against instead:
    /// the state Shovel's latest job left, when only Shovel's own jobs changed the repository
    /// since `captured`; otherwise `None`, and `captured` stands. With `keeps_head` the request
    /// depends on HEAD and the current branch as reviewed (a reset, a checkout), so those must
    /// not have moved.
    pub fn reviewed(&self, repository: &str, captured: &Snapshot, keeps_head: bool) -> Option<Snapshot> {
        let chains = self.chains();
        chains.get(repository).and_then(|chain| {
            let latest = chain.latest.as_ref()?;
            let mark = Mark::of(captured);
            (mark != Mark::of(latest)
                && chain.marks.contains(&mark)
                && latest.identity == captured.identity
                && (!keeps_head || (latest.head == captured.head && latest.branch == captured.branch)))
                .then(|| Snapshot { superproject: captured.superproject.clone(), ..latest.clone() })
        })
    }
}
