//! Application-owned accepted work. Views hold IDs, never command cancellation.
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    thread,
};

#[path = "handoff.rs"]
mod handoff;
pub use handoff::Handoffs;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Read,
    Fetch,
    WorkingCopy,
    Exclusive,
}
impl Lane {
    /// Whether work in these lanes of one common directory waits for each other.
    pub fn conflicts(self, other: Self) -> bool {
        conflicts(self, other)
    }
}
fn conflicts(a: Lane, b: Lane) -> bool {
    if a == Lane::Read || b == Lane::Read {
        false
    } else if a == Lane::Exclusive || b == Lane::Exclusive {
        true
    } else {
        a == b
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed,
    WorkerFailed,
    Conflict,
    Removed,
    Coalesced,
    StoppedAfterFailure,
}
#[derive(Clone, Debug)]
pub struct Record {
    pub id: u64,
    pub repository: String,
    pub common: String,
    pub key: String,
    pub lane: Lane,
    pub running: bool,
    pub outcome: Option<Outcome>,
}
impl Record {
    pub fn is_automatic_fetch(&self) -> bool {
        self.lane == Lane::Fetch && self.key.starts_with("automatic-fetch:")
    }
}

struct Work {
    record: Record,
    run: Option<Box<dyn FnOnce() -> Outcome + Send>>,
    discard: Box<dyn FnOnce(Outcome) + Send>,
}
impl Work {
    fn report_discarded(self, outcome: Outcome) {
        // A result observer must not prevent the scheduler from releasing or dispatching work.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.discard)(outcome)));
    }
}

type Worker = Box<dyn FnOnce() + Send>;

struct State {
    next: u64,
    waiting: VecDeque<Work>,
    running: BTreeMap<u64, Record>,
    completed: VecDeque<Record>,
    /// Called once when no accepted work is left ([`Scheduler::wake_when_idle`]).
    idle: Option<Worker>,
}
impl State {
    fn is_idle(&self) -> bool {
        self.waiting.is_empty() && self.running.is_empty()
    }
    fn active(&self) -> impl Iterator<Item = &Record> {
        self.running
            .values()
            .chain(self.waiting.iter().map(|w| &w.record))
    }
    fn retain_completed(&mut self, record: Record) {
        self.completed.push_back(record);
        while self.completed.len() > 128 {
            self.completed.pop_front();
        }
    }
}
#[derive(Clone)]
pub struct Scheduler {
    state: Arc<Mutex<State>>,
    handoffs: Handoffs,
}
impl Default for Scheduler {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                next: 1,
                waiting: VecDeque::new(),
                running: BTreeMap::new(),
                completed: VecDeque::new(),
                idle: None,
            })),
            handoffs: Handoffs::default(),
        }
    }
}
impl Scheduler {
    /// The repository states Shovel's own accepted jobs handed on, for the jobs queued after
    /// them. A failed job forgets its repository's hand-off.
    pub fn handoffs(&self) -> Handoffs {
        self.handoffs.clone()
    }
    /// Duplicate action keys share an accepted request. Conflicting mutations
    /// preserve submission order even across linked worktrees; reads bypass it.
    pub fn submit(
        &self,
        repository: String,
        common: String,
        key: String,
        lane: Lane,
        run: impl FnOnce() -> Outcome + Send + 'static,
        discard: impl FnOnce(Outcome) + Send + 'static,
    ) -> (u64, bool) {
        self.enqueue(
            repository,
            common,
            key,
            lane,
            Some(Box::new(run)),
            Box::new(discard),
        )
    }

    /// Reserve a real waiting request before repository initialization resolves.
    /// It participates in exit guards, FIFO, deduplication and individual removal,
    /// but no worker may start until the owning controller supplies verified state.
    pub fn reserve(
        &self,
        repository: String,
        common: String,
        key: String,
        lane: Lane,
        discard: impl FnOnce(Outcome) + Send + 'static,
    ) -> (u64, bool) {
        self.enqueue(repository, common, key, lane, None, Box::new(discard))
    }

    fn enqueue(
        &self,
        repository: String,
        common: String,
        key: String,
        lane: Lane,
        run: Option<Box<dyn FnOnce() -> Outcome + Send>>,
        discard: Box<dyn FnOnce(Outcome) + Send>,
    ) -> (u64, bool) {
        let id;
        {
            let mut state = self.state.lock().unwrap();
            if let Some(record) = state
                .active()
                .find(|r| r.repository == repository && r.key == key)
            {
                return (record.id, false);
            }
            id = state.next;
            state.next += 1;
            state.waiting.push_back(Work {
                record: Record {
                    id,
                    repository,
                    common,
                    key,
                    lane,
                    running: false,
                    outcome: None,
                },
                run,
                discard,
            });
        }
        self.dispatch();
        (id, true)
    }
    /// Bind the whole pending owner before activating any request. Failure of
    /// the first action can then stop all its remaining requests consistently.
    pub fn bind_reserved(&self, bindings: &[(u64, String)], repository: &str, common: &str) {
        if bindings.is_empty() {
            return;
        }
        let duplicates = {
            let mut state = self.state.lock().unwrap();
            for work in &mut state.waiting {
                if work.run.is_none()
                    && let Some((_, key)) = bindings.iter().find(|(id, _)| *id == work.record.id)
                {
                    repository.clone_into(&mut work.record.repository);
                    common.clone_into(&mut work.record.common);
                    work.record.key.clone_from(key);
                }
            }
            // An already running command owns its key. Otherwise retain the first
            // matching reservation in actual queue order, including dialog handoffs.
            let mut keys: std::collections::HashSet<_> = state
                .running
                .values()
                .filter(|r| r.repository == repository)
                .map(|r| r.key.clone())
                .collect();
            let mut duplicates = Vec::new();
            let mut index = 0;
            while index < state.waiting.len() {
                let record = &state.waiting[index].record;
                if record.repository == repository && !keys.insert(record.key.clone()) {
                    let mut duplicate = state.waiting.remove(index).unwrap();
                    duplicate.record.outcome = Some(Outcome::Coalesced);
                    state.retain_completed(duplicate.record.clone());
                    duplicates.push(duplicate);
                } else {
                    index += 1;
                }
            }
            duplicates
        };
        for duplicate in duplicates {
            duplicate.report_discarded(Outcome::Coalesced);
        }
        self.dispatch();
    }

    pub fn activate(&self, id: u64, run: impl FnOnce() -> Outcome + Send + 'static) -> bool {
        {
            let mut state = self.state.lock().unwrap();
            let Some(work) = state
                .waiting
                .iter_mut()
                .find(|w| w.record.id == id && w.run.is_none())
            else {
                return false;
            };
            work.run = Some(Box::new(run));
        }
        self.dispatch();
        true
    }

    pub fn fail_reserved(&self, id: u64) -> bool {
        let discarded = {
            let mut state = self.state.lock().unwrap();
            let Some(repository) = state
                .waiting
                .iter()
                .find(|w| w.record.id == id && w.run.is_none())
                .map(|w| w.record.repository.clone())
            else {
                return false;
            };
            let mut discarded = Vec::new();
            let mut index = 0;
            while index < state.waiting.len() {
                if state.waiting[index].record.repository == repository {
                    let mut work = state.waiting.remove(index).unwrap();
                    work.record.outcome = Some(if work.record.id == id {
                        Outcome::Failed
                    } else {
                        Outcome::StoppedAfterFailure
                    });
                    state.retain_completed(work.record.clone());
                    discarded.push(work);
                } else {
                    index += 1;
                }
            }
            discarded
        };
        for work in discarded {
            let outcome = work.record.outcome.unwrap();
            work.report_discarded(outcome);
        }
        self.dispatch();
        true
    }

    pub fn records(&self) -> Vec<Record> {
        let state = self.state.lock().unwrap();
        state
            .completed
            .iter()
            .chain(state.active())
            .cloned()
            .collect()
    }
    pub fn active_records(&self) -> Vec<Record> {
        self.state.lock().unwrap().active().cloned().collect()
    }
    pub fn has_user_work(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .active()
            .any(|record| !record.is_automatic_fetch())
    }
    pub fn has_accepted_work(&self) -> bool {
        !self.state.lock().unwrap().is_idle()
    }
    /// Calls `wake` once no accepted work waits or runs: at once when none does, otherwise on
    /// the thread that ends the last of it. A view waiting for that (an exit) needs no timer.
    /// A later call replaces a `wake` not called yet.
    pub fn wake_when_idle(&self, wake: impl FnOnce() + Send + 'static) {
        let wake: Worker = Box::new(wake);
        let now = {
            let mut state = self.state.lock().unwrap();
            if state.is_idle() {
                Some(wake)
            } else {
                state.idle = Some(wake);
                None
            }
        };
        if let Some(wake) = now {
            wake();
        }
    }
    pub fn remove_waiting(&self, id: u64) -> bool {
        let work = {
            let mut state = self.state.lock().unwrap();
            let Some(index) = state.waiting.iter().position(|w| w.record.id == id) else {
                return false;
            };
            let mut work = state.waiting.remove(index).unwrap();
            work.record.outcome = Some(Outcome::Removed);
            state.retain_completed(work.record.clone());
            work
        };
        work.report_discarded(Outcome::Removed);
        self.dispatch();
        true
    }
    /// A queued options dialog already owns its place. Its submitted command
    /// must inherit that place before the dialog releases the conflicting lane.
    /// Independent repositories retain their ordering; running work is untouched.
    pub fn inherit_dialog_order(&self, dialog: u64, command: u64) -> bool {
        let mut state = self.state.lock().unwrap();
        let Some(owner) = state.running.get(&dialog) else {
            return false;
        };
        if !owner.key.starts_with("dialog:") {
            return false;
        }
        let Some(index) = state.waiting.iter().position(|w| {
            w.record.id == command
                && w.record.repository == owner.repository
                && w.record.common == owner.common
                && w.record.lane == owner.lane
        }) else {
            return false;
        };
        let work = state.waiting.remove(index).unwrap();
        let first = state
            .waiting
            .iter()
            .position(|other| {
                other.record.common == work.record.common
                    && conflicts(other.record.lane, work.record.lane)
            })
            .unwrap_or(state.waiting.len());
        state.waiting.insert(first, work);
        true
    }

    fn dispatch(&self) {
        self.dispatch_using(|worker| thread::Builder::new().spawn(worker).map(drop));
    }

    /// Starts the work that may run; every change that ends work comes through here.
    fn dispatch_using(&self, mut start: impl FnMut(Worker) -> std::io::Result<()>) {
        loop {
            let mut rejected = false;
            for work in self.take_ready() {
                rejected |= !self.start_worker(work, &mut start);
            }
            if !rejected {
                break;
            }
        }
        let wake = {
            let mut state = self.state.lock().unwrap();
            if state.is_idle() { state.idle.take() } else { None }
        };
        if let Some(wake) = wake {
            // A waiting view's wake must not stop the scheduler's own worker.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(wake));
        }
    }

    fn take_ready(&self) -> Vec<Work> {
        let mut state = self.state.lock().unwrap();
        let mut ready = Vec::new();
        let mut index = 0;
        while index < state.waiting.len() {
            let candidate = &state.waiting[index].record;
            let blocked = state.waiting[index].run.is_none()
                || state
                    .running
                    .values()
                    .any(|r| r.common == candidate.common && conflicts(r.lane, candidate.lane))
                || state.waiting.iter().take(index).any(|w| {
                    w.record.common == candidate.common && conflicts(w.record.lane, candidate.lane)
                });
            if blocked {
                index += 1;
            } else {
                let mut work = state.waiting.remove(index).unwrap();
                work.record.running = true;
                state.running.insert(work.record.id, work.record.clone());
                ready.push(work);
            }
        }
        ready
    }

    fn start_worker(&self, work: Work, start: impl FnOnce(Worker) -> std::io::Result<()>) -> bool {
        // A rejected thread launch drops its closure. Keep the request available to report
        // a terminal result even when the OS could not start the worker.
        let pending = Arc::new(Mutex::new(Some(work)));
        let worker_request = pending.clone();
        let scheduler = self.clone();
        if start(Box::new(move || {
            let mut work = worker_request.lock().unwrap().take().expect("ready request");
            let id = work.record.id;
            let action = work.run.take().expect("ready action");
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)) {
                Ok(outcome) => scheduler.finish(id, outcome),
                Err(_) => scheduler.worker_failed(work),
            }
            scheduler.dispatch();
        }))
        .is_ok()
        {
            return true;
        }
        let work = pending.lock().unwrap().take().expect("rejected request");
        self.worker_failed(work);
        false
    }

    fn worker_failed(&self, work: Work) {
        let id = work.record.id;
        work.report_discarded(Outcome::WorkerFailed);
        self.finish(id, Outcome::WorkerFailed);
    }

    fn finish(&self, id: u64, outcome: Outcome) {
        let stopped = {
            let mut state = self.state.lock().unwrap();
            let Some(mut record) = state.running.remove(&id) else {
                return;
            };
            record.running = false;
            record.outcome = Some(outcome);
            let mut stopped = Vec::new();
            if !record.is_automatic_fetch()
                && matches!(outcome, Outcome::Failed | Outcome::Conflict | Outcome::WorkerFailed)
            {
                self.handoffs.forget(&record.repository);
                let mut index = 0;
                while index < state.waiting.len() {
                    if state.waiting[index].record.repository == record.repository {
                        let mut work = state.waiting.remove(index).unwrap();
                        work.record.outcome = Some(Outcome::StoppedAfterFailure);
                        state.retain_completed(work.record.clone());
                        stopped.push(work);
                    } else {
                        index += 1;
                    }
                }
            }
            state.retain_completed(record);
            stopped
        };
        for work in stopped {
            work.report_discarded(Outcome::StoppedAfterFailure);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;
    #[test]
    fn dialog_submission_inherits_order_without_reordering_other_owners() {
        let scheduler = Scheduler::default();
        let (release, held) = mpsc::channel();
        let (entered, started) = mpsc::channel();
        let (order, received) = mpsc::channel();
        let (dialog, _) = scheduler.submit(
            "repo".into(),
            "common".into(),
            "dialog:NewBranch".into(),
            Lane::Exclusive,
            move || {
                entered.send(()).unwrap();
                held.recv_timeout(Duration::from_secs(5)).unwrap();
                Outcome::Succeeded
            },
            |_| panic!("dialog discarded"),
        );
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let later = order.clone();
        scheduler.submit(
            "repo".into(),
            "common".into(),
            "later".into(),
            Lane::Exclusive,
            move || {
                later.send("later").unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        let (other, _) = scheduler.reserve(
            "other".into(),
            "common".into(),
            "other".into(),
            Lane::Exclusive,
            |_| {},
        );
        assert!(!scheduler.inherit_dialog_order(dialog, other));
        let (command, _) = scheduler.submit(
            "repo".into(),
            "common".into(),
            "create".into(),
            Lane::Exclusive,
            move || {
                order.send("create").unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        assert!(scheduler.inherit_dialog_order(dialog, command));
        release.send(()).unwrap();
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            "create"
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            "later"
        );
        assert!(scheduler.remove_waiting(other));
    }

    #[test]
    fn reserved_initialization_coalesces_removes_and_orders_bound_linked_work() {
        let scheduler = Scheduler::default();
        let (a, accepted) = scheduler.reserve(
            "pending".into(),
            "pending".into(),
            "push".into(),
            Lane::Exclusive,
            |_| {},
        );
        assert!(accepted);
        let duplicate = scheduler.reserve(
            "pending".into(),
            "pending".into(),
            "push".into(),
            Lane::Exclusive,
            |_| panic!("duplicate"),
        );
        assert_eq!(duplicate, (a, false));
        let (b, _) = scheduler.reserve(
            "pending".into(),
            "pending".into(),
            "pull".into(),
            Lane::Exclusive,
            |_| {},
        );
        let (removed, _) = scheduler.reserve(
            "pending".into(),
            "pending".into(),
            "fetch".into(),
            Lane::Fetch,
            |_| {},
        );
        assert!(scheduler.remove_waiting(removed));
        assert!(!scheduler.activate(removed, || panic!("removed reservation started")));
        assert!(scheduler.has_accepted_work());
        assert!(scheduler.records().iter().all(|r| !r.running));
        scheduler.bind_reserved(
            &[(a, "push".into()), (b, "pull".into())],
            "worktree-A",
            "common",
        );
        let (sent, received) = mpsc::channel();
        let tx = sent.clone();
        // Activating a later request cannot overtake an earlier unresolved one.
        assert!(scheduler.activate(b, move || {
            tx.send("second").unwrap();
            Outcome::Succeeded
        }));
        assert!(received.recv_timeout(Duration::from_millis(40)).is_err());
        let tx = sent.clone();
        scheduler.submit(
            "worktree-B".into(),
            "common".into(),
            "linked".into(),
            Lane::Exclusive,
            move || {
                tx.send("linked").unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        let tx = sent.clone();
        scheduler.submit(
            "other".into(),
            "other".into(),
            "independent".into(),
            Lane::Exclusive,
            move || {
                tx.send("independent").unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            "independent"
        );
        assert!(scheduler.activate(a, move || {
            sent.send("first").unwrap();
            Outcome::Succeeded
        }));
        for expected in ["first", "second", "linked"] {
            assert_eq!(
                received.recv_timeout(Duration::from_secs(5)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn failed_initialization_stops_only_its_waiting_requests_without_running_them() {
        let scheduler = Scheduler::default();
        let (tx, rx) = mpsc::channel();
        let sent = tx.clone();
        let (first, _) = scheduler.reserve(
            "a".into(),
            "a".into(),
            "push".into(),
            Lane::Exclusive,
            move |outcome| {
                sent.send(outcome).unwrap();
            },
        );
        let (second, _) = scheduler.reserve(
            "a".into(),
            "a".into(),
            "pull".into(),
            Lane::Exclusive,
            move |outcome| {
                tx.send(outcome).unwrap();
            },
        );
        let (other, _) =
            scheduler.reserve("b".into(), "b".into(), "fetch".into(), Lane::Fetch, |_| {});
        assert!(scheduler.fail_reserved(first));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            Outcome::Failed
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            Outcome::StoppedAfterFailure
        );
        assert!(!scheduler.activate(second, || panic!("failed initialization ran")));
        assert!(
            scheduler
                .records()
                .iter()
                .any(|r| r.id == other && r.outcome.is_none())
        );
        assert!(scheduler.remove_waiting(other));
        assert!(!scheduler.has_accepted_work());
    }

    #[test]
    fn waiting_removals_bound_completed_history_without_evicting_running_work() {
        let scheduler = Scheduler::default();
        let (release, held) = mpsc::channel();
        let (started, running) = mpsc::channel();
        let (active, _) = scheduler.submit(
            "repo".into(),
            "common".into(),
            "held".into(),
            Lane::Exclusive,
            move || {
                started.send(()).unwrap();
                held.recv_timeout(Duration::from_secs(10)).unwrap();
                Outcome::Succeeded
            },
            |_| panic!("running work must never be discarded"),
        );
        running.recv_timeout(Duration::from_secs(5)).unwrap();
        let (discarded, received) = mpsc::channel();
        let mut latest = 0;
        for n in 0..160 {
            let discarded = discarded.clone();
            let (id, accepted) = scheduler.submit(
                "repo".into(),
                "common".into(),
                format!("waiting-{n}"),
                Lane::WorkingCopy,
                || panic!("removed request must not start"),
                move |outcome| {
                    discarded.send(outcome).unwrap();
                },
            );
            assert!(accepted);
            assert!(scheduler.remove_waiting(id));
            assert_eq!(
                received.recv_timeout(Duration::from_secs(1)).unwrap(),
                Outcome::Removed
            );
            latest = id;
            let records = scheduler.records();
            assert!(records.iter().filter(|r| r.outcome.is_some()).count() <= 128);
            assert!(records.iter().any(|r| r.id == active && r.running));
            assert!(scheduler.has_accepted_work());
        }
        assert!(!scheduler.remove_waiting(active));
        let records = scheduler.records();
        assert_eq!(records.len(), 129);
        assert!(
            records
                .iter()
                .any(|r| r.id == latest && r.outcome == Some(Outcome::Removed))
        );
        assert!(!records.iter().any(|r| r.id == active + 1));
        release.send(()).unwrap();
        let start = std::time::Instant::now();
        while scheduler.has_accepted_work() {
            assert!(start.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(5));
        }
        let records = scheduler.records();
        assert_eq!(records.len(), 128);
        assert!(
            records
                .iter()
                .any(|r| r.id == active && r.outcome == Some(Outcome::Succeeded))
        );
    }

    #[test]
    fn fetch_overlaps_working_copy_but_conflicting_jobs_wait_and_coalesce() {
        let scheduler = Scheduler::default();
        let (started_tx, started) = mpsc::channel();
        let (release_tx, release) = mpsc::channel();
        let (id, _) = scheduler.submit(
            "a".into(),
            "common".into(),
            "stage".into(),
            Lane::WorkingCopy,
            move || {
                started_tx.send(()).unwrap();
                release.recv().unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            scheduler.submit(
                "a".into(),
                "common".into(),
                "stage".into(),
                Lane::WorkingCopy,
                || panic!("duplicate ran"),
                |_| {}
            ),
            (id, false)
        );
        let (fetch_tx, fetch) = mpsc::channel();
        scheduler.submit(
            "a".into(),
            "common".into(),
            "fetch".into(),
            Lane::Fetch,
            move || {
                fetch_tx.send(()).unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        fetch.recv_timeout(Duration::from_secs(2)).unwrap();
        let (next_tx, next) = mpsc::channel();
        scheduler.submit(
            "linked".into(),
            "common".into(),
            "commit".into(),
            Lane::WorkingCopy,
            move || {
                next_tx.send(()).unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        assert!(next.try_recv().is_err());
        assert!(!scheduler.remove_waiting(id));
        release_tx.send(()).unwrap();
        next.recv_timeout(Duration::from_secs(2)).unwrap();
    }
    #[test]
    fn worker_unwind_notifies_the_owner_and_stops_only_its_remaining_work() {
        let scheduler = Scheduler::default();
        let (release, held) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let failed = events.clone();
        let (request, accepted) = scheduler.submit(
            "original".into(),
            "common".into(),
            "panicking action".into(),
            Lane::Exclusive,
            move || {
                held.recv().unwrap();
                panic!("fixture worker unwind");
            },
            move |outcome| failed.send(outcome).unwrap(),
        );
        assert!(accepted);
        scheduler.submit(
            "original".into(),
            "common".into(),
            "stop after failure".into(),
            Lane::WorkingCopy,
            || unreachable!(),
            move |outcome| events.send(outcome).unwrap(),
        );
        let (other, started) = mpsc::channel();
        scheduler.submit(
            "linked".into(),
            "common".into(),
            "unrelated worktree".into(),
            Lane::WorkingCopy,
            move || {
                other.send(()).unwrap();
                Outcome::Succeeded
            },
            |_| unreachable!(),
        );
        release.send(()).unwrap();
        assert_eq!(
            received.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            Outcome::WorkerFailed
        );
        assert_eq!(
            received.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            Outcome::StoppedAfterFailure
        );
        started.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(scheduler.records().iter().any(|record| {
            record.id == request && record.outcome == Some(Outcome::WorkerFailed)
        }));
    }

    #[test]
    fn rejected_worker_launch_reports_failure_and_releases_the_linked_worktree_lane() {
        let scheduler = Scheduler::default();
        let (events, received) = mpsc::channel();
        let failed = events.clone();
        let (request, _) = scheduler.reserve(
            "original".into(),
            "common".into(),
            "first command".into(),
            Lane::Exclusive,
            move |outcome| failed.send(outcome).unwrap(),
        );
        let (stopped, _) = scheduler.submit(
            "original".into(),
            "common".into(),
            "follow-up command".into(),
            Lane::WorkingCopy,
            || unreachable!("a command for the failed owner must stop"),
            move |outcome| {
                events.send(outcome).unwrap();
                panic!("fixture result observer unwind");
            },
        );
        let (linked, _) = scheduler.submit(
            "linked".into(),
            "common".into(),
            "linked worktree command".into(),
            Lane::WorkingCopy,
            || Outcome::Succeeded,
            |_| unreachable!(),
        );
        let mut state = scheduler.state.lock().unwrap();
        let work = state.waiting.front_mut().unwrap();
        assert_eq!(work.record.id, request);
        work.run = Some(Box::new(|| unreachable!("the rejected worker never ran")));
        drop(state);

        let mut attempts = 0;
        scheduler.dispatch_using(|worker| {
            attempts += 1;
            if attempts == 1 {
                return Err(std::io::Error::other("fixture rejected thread launch"));
            }
            worker();
            Ok(())
        });

        assert_eq!(attempts, 2);
        assert!(!scheduler.has_accepted_work());
        assert_eq!(
            received.try_iter().collect::<Vec<_>>(),
            [Outcome::WorkerFailed, Outcome::StoppedAfterFailure]
        );
        let mut outcomes = scheduler
            .records()
            .into_iter()
            .map(|record| (record.id, record.outcome.unwrap()))
            .collect::<Vec<_>>();
        outcomes.sort_unstable_by_key(|(id, _)| *id);
        assert_eq!(
            outcomes,
            [
                (request, Outcome::WorkerFailed),
                (stopped, Outcome::StoppedAfterFailure),
                (linked, Outcome::Succeeded),
            ]
        );
    }

    #[test]
    fn background_worker_unwind_keeps_accepted_work_for_the_same_repository() {
        let scheduler = Scheduler::default();
        let (release, held) = mpsc::channel();
        let (failed, notified) = mpsc::channel();
        scheduler.submit(
            "repo".into(),
            "common".into(),
            "automatic-fetch:fixture".into(),
            Lane::Fetch,
            move || {
                held.recv().unwrap();
                panic!("fixture background unwind");
            },
            move |outcome| failed.send(outcome).unwrap(),
        );
        let (foreground, completed) = mpsc::channel();
        scheduler.submit(
            "repo".into(),
            "common".into(),
            "pull".into(),
            Lane::Exclusive,
            move || {
                foreground.send(Outcome::Succeeded).unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        release.send(()).unwrap();
        assert_eq!(
            notified.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            Outcome::WorkerFailed
        );
        assert_eq!(
            completed.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            Outcome::Succeeded
        );
    }

    #[test]
    fn remove_one_waiting_and_stop_own_queue_on_failure() {
        let scheduler = Scheduler::default();
        let (start_tx, start) = mpsc::channel();
        let (release_tx, release) = mpsc::channel();
        scheduler.submit(
            "a".into(),
            "common".into(),
            "held".into(),
            Lane::Exclusive,
            move || {
                start_tx.send(()).unwrap();
                release.recv().unwrap();
                Outcome::Failed
            },
            |_| {},
        );
        start.recv_timeout(Duration::from_secs(2)).unwrap();
        let (discard_tx, discard) = mpsc::channel();
        let removed = discard_tx.clone();
        let (waiting, _) = scheduler.submit(
            "a".into(),
            "common".into(),
            "remove".into(),
            Lane::WorkingCopy,
            || panic!("removed ran"),
            move |o| {
                removed.send(o).unwrap();
            },
        );
        scheduler.submit(
            "a".into(),
            "common".into(),
            "stop".into(),
            Lane::WorkingCopy,
            || panic!("stopped ran"),
            move |o| {
                discard_tx.send(o).unwrap();
            },
        );
        let (other_tx, other) = mpsc::channel();
        scheduler.submit(
            "other".into(),
            "other common".into(),
            "commit".into(),
            Lane::WorkingCopy,
            move || {
                other_tx.send(()).unwrap();
                Outcome::Succeeded
            },
            |_| {},
        );
        other.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(scheduler.remove_waiting(waiting));
        assert_eq!(
            discard.recv_timeout(Duration::from_secs(2)).unwrap(),
            Outcome::Removed
        );
        release_tx.send(()).unwrap();
        assert_eq!(
            discard.recv_timeout(Duration::from_secs(2)).unwrap(),
            Outcome::StoppedAfterFailure
        );
    }
}
