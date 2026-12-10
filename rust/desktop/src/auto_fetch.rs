//! Background fetch owns cancellable work; accepted user commands preempt it.
//!
//! A tab is first fetched soon after it has been read (startup, or a newly opened tab),
//! staggered, then every interval. After the PC sleeps every tab is fetched soon again.
use eframe::egui;
use shovel_core::{
    divergence::State,
    git::{Git, Snapshot},
    process::Cancellation,
    scheduler::{Lane, Outcome, Scheduler},
    settings::Settings,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime},
};

/// The first fetch of a newly read tab, and the first after a wake, waits this long so
/// startup reads and the network come first.
const FIRST_DELAY: Duration = Duration::from_secs(5);
/// Later first fetches are this far apart; at most two run at once either way.
const STAGGER: Duration = Duration::from_secs(3);
/// The wall clock moving this much further than the monotonic clock between two frames,
/// or a frame arriving this late, means the PC slept.
const RESUME_JUMP: Duration = Duration::from_secs(60);

/// The checked-out branch's comparison right after an automatic fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counts {
    pub branch: Option<String>,
    pub state: State,
}

#[derive(Default)]
pub struct Finished {
    pub path: PathBuf,
    pub succeeded: bool,
    pub status: &'static str,
    pub output: String,
    /// The remote it fetched, for its Activity title.
    pub remote: Option<String>,
    /// Its one-line result ("Already up to date", "3 new commits", "Failed: …").
    pub result: Option<String>,
    /// Ahead and behind after a successful fetch, for the tab strip.
    pub counts: Option<Counts>,
    /// When Git last wrote `FETCH_HEAD`, after this fetch.
    pub fetched_at: Option<SystemTime>,
}

/// When Git last fetched in this worktree, by anyone: `FETCH_HEAD`'s modification time.
pub fn last_fetch(git_directory: &Path) -> Option<SystemTime> {
    std::fs::metadata(git_directory.join("FETCH_HEAD"))
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// The remote saved in the repository's Fetch options, when it still exists.
fn saved_remote(settings: &Settings, snapshot: &Snapshot) -> Option<String> {
    const FETCH: u64 = 2;
    settings
        .get("NetworkActions")?
        .as_array()?
        .iter()
        .find(|entry| {
            entry["Action"].as_u64() == Some(FETCH)
                && entry["Path"]
                    .as_str()
                    .is_some_and(|p| crate::Workspace::same_path(Path::new(p), &snapshot.worktree))
        })
        .filter(|entry| entry["ExplicitTarget"].as_bool() == Some(true))
        .and_then(|entry| entry["Remote"].as_str())
        .filter(|remote| snapshot.remotes.iter().any(|r| r == remote))
        .map(str::to_owned)
}

pub struct Controller {
    due: HashMap<PathBuf, Instant>,
    /// Worktrees given their first fetch this session; later ones wait an interval.
    seen: HashSet<PathBuf>,
    /// The next free slot for a first fetch.
    next_first: Option<Instant>,
    /// The last frame's clocks and the wake it asked for, to notice a sleep.
    clock: Option<(Instant, SystemTime, Option<Instant>)>,
    /// Each worktree's interval at its last tick; a change restarts its timer.
    intervals: HashMap<PathBuf, Duration>,
    active: HashMap<u64, (PathBuf, Cancellation)>,
    tx: mpsc::Sender<(u64, Finished)>,
    /// Git's progress for the header while a fetch runs.
    pub progress: crate::header_status::Board,
    rx: mpsc::Receiver<(u64, Finished)>,
    next: u64,
}

impl Default for Controller {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            due: Default::default(),
            seen: Default::default(),
            next_first: None,
            clock: None,
            intervals: Default::default(),
            active: Default::default(),
            tx,
            progress: Default::default(),
            rx,
            next: 1,
        }
    }
}
impl Controller {
    #[cfg(test)]
    pub(crate) fn due_now(&mut self, path: PathBuf) {
        self.seen.insert(path.clone());
        self.due
            .insert(path, Instant::now() - Duration::from_secs(1));
    }
    pub fn drained(&self) -> bool {
        self.active.is_empty()
    }
    pub fn forget(&mut self, path: &std::path::Path) {
        self.due
            .retain(|p, _| !crate::Workspace::same_path(p, path));
        self.seen
            .retain(|p| !crate::Workspace::same_path(p, path));
        self.intervals
            .retain(|p, _| !crate::Workspace::same_path(p, path));
    }
    pub fn cancel(&self) {
        for (_, cancel) in self.active.values() {
            cancel.cancel();
        }
    }
    /// The next staggered slot for a first fetch.
    fn first_slot(&mut self, now: Instant) -> Instant {
        let slot = self
            .next_first
            .filter(|slot| *slot > now + FIRST_DELAY)
            .unwrap_or(now + FIRST_DELAY);
        self.next_first = Some(slot + STAGGER);
        slot
    }
    /// After a sleep every tab fetches soon, staggered, instead of at its old time.
    fn notice_sleep(&mut self, now: Instant) {
        let wall = SystemTime::now();
        if let Some((last, last_wall, wake)) = self.clock {
            let monotonic = now.saturating_duration_since(last);
            let elapsed = wall.duration_since(last_wall).unwrap_or_default();
            let overslept = wake.is_some_and(|wake| now > wake + RESUME_JUMP);
            if elapsed > monotonic + RESUME_JUMP || overslept {
                self.next_first = None;
                let mut paths: Vec<_> = self.due.iter().map(|(p, d)| (*d, p.clone())).collect();
                paths.sort();
                for (_, path) in paths {
                    let slot = self.first_slot(now);
                    self.due.insert(path, slot);
                }
            }
        }
        self.clock = Some((now, wall, None));
    }
    #[allow(clippy::too_many_arguments)]
    pub fn tick<'a>(
        &mut self,
        ctx: &egui::Context,
        enabled: bool,
        seconds: u64,
        settings: &Settings,
        snapshots: impl Iterator<Item = &'a Snapshot>,
        git: Option<Arc<Git>>,
        scheduler: &Scheduler,
    ) -> Vec<Finished> {
        let mut completed = vec![];
        let now = Instant::now();
        let app_interval = Duration::from_secs(seconds);
        let app_enabled = settings.get("AutoFetchEnabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
        while let Ok((id, result)) = self.rx.try_recv() {
            self.active.remove(&id);
            let interval = self.intervals.get(&result.path).copied().unwrap_or(app_interval);
            if let Some(due) = self.due.get_mut(&result.path) {
                *due = now + interval;
            }
            completed.push(result);
        }
        if !enabled {
            self.intervals.clear();
            self.clock = None;
            self.due.clear();
            self.cancel();
            return completed;
        }
        self.notice_sleep(now);
        if scheduler.has_user_work() {
            self.cancel();
            return completed;
        }
        let Some(git) = git else { return completed };
        let mut candidates = Vec::new();
        let mut wake = None;
        for snapshot in snapshots {
            if snapshot.remotes.is_empty() || !snapshot.operations.is_empty() {
                continue;
            }
            // Repository settings may turn fetching on or off, or change its interval, here.
            let own = |key| settings.repository_override(&snapshot.worktree, key);
            if !own("AutoFetchEnabled").and_then(serde_json::Value::as_bool).unwrap_or(app_enabled) {
                self.due.remove(&snapshot.worktree);
                self.intervals.remove(&snapshot.worktree);
                continue;
            }
            let interval = own("AutoFetchIntervalSeconds")
                .and_then(serde_json::Value::as_u64)
                .map_or(app_interval, |seconds| Duration::from_secs(seconds.clamp(10, 3600)));
            if self.intervals.insert(snapshot.worktree.clone(), interval).is_some_and(|old| old != interval) {
                self.due.remove(&snapshot.worktree);
            }
            let due = match self.due.get(&snapshot.worktree) {
                Some(due) => *due,
                None => {
                    let initial = if self.seen.insert(snapshot.worktree.clone()) {
                        self.first_slot(now)
                    } else {
                        now + interval
                    };
                    self.due.insert(snapshot.worktree.clone(), initial);
                    initial
                }
            };
            if due > now {
                wake = Some(wake.map_or(due, |old: Instant| old.min(due)));
            } else if !self
                .active
                .values()
                .any(|(path, _)| path == &snapshot.worktree)
            {
                candidates.push((due, snapshot));
            }
        }
        if let Some(next) = wake {
            ctx.request_repaint_after(next - now);
        }
        if let Some(clock) = &mut self.clock {
            clock.2 = wake;
        }
        candidates.sort_by_key(|(due, _)| *due);
        for (_, snapshot) in candidates
            .into_iter()
            .take(2usize.saturating_sub(self.active.len()))
        {
            let interval = self.intervals.get(&snapshot.worktree).copied().unwrap_or(app_interval);
            self.due.insert(snapshot.worktree.clone(), now + interval);
            let id = self.next;
            self.next += 1;
            let cancel = Cancellation::default();
            let token = cancel.clone();
            let tx = self.tx.clone();
            let discard = tx.clone();
            let g = git.clone();
            let ctx = ctx.clone();
            let dc = ctx.clone();
            let path = snapshot.worktree.clone();
            let dp = path.clone();
            let expected = snapshot.identity.clone();
            let board = self.progress.clone();
            let saved = saved_remote(settings, snapshot);
            let (_, accepted) = scheduler.submit(
                snapshot.identity.fingerprint.clone(),
                shovel_core::case::path_key(&snapshot.common_directory),
                format!("automatic-fetch:{}", path.display()),
                Lane::Fetch,
                move || {
                    let key = crate::header_status::Key::Automatic(path.clone());
                    let mut remote = None;
                    let mut before = None;
                    let mut chosen = None;
                    let result = (|| {
                        if shovel_core::identity::read(&path)? != expected {
                            return Err(shovel_core::network::Error::Code("ActionIdentityChanged"));
                        }
                        let context = g.prepare_network(&path, &token)?;
                        if context.repository.identity != expected {
                            return Err(shovel_core::network::Error::Code("ActionIdentityChanged"));
                        }
                        // The saved Fetch options' remote while it exists, else Git's default.
                        chosen = saved.filter(|saved| context.remotes.iter().any(|r| &r.name == saved));
                        // The header names the remote; the fetch itself resolves it again.
                        if let Ok(fetched) = chosen.clone().map(Ok).unwrap_or_else(|| g.default_fetch(&context, &token)) {
                            board.set_remote(&key, fetched.clone());
                            remote = Some(fetched);
                        }
                        let fetched = g.automatic_fetch(&context, chosen.clone(), &token, Some(board.observe(key.clone(), &ctx, None)));
                        before = Some(context.repository);
                        fetched
                    })();
                    board.forget(&key);
                    let mut line;
                    let mut counts = None;
                    let mut fetched_at = None;
                    let (succeeded, mut status, output) = match result {
                        Ok(mut result) => {
                            let fetch = shovel_core::network::Action::Fetch { remote: chosen, all: false };
                            let news = before.as_ref().and_then(|before| crate::activity_record::news(&g, before, &fetch, &result));
                            line = Some(crate::activity_record::prepare_git(&mut result, news));
                            let ok = result.succeeded() && !result.has_conflicts;
                            if ok && let Ok(updated) = &result.updated {
                                // Every open tab's counts come from here, not only the selected one's.
                                counts = g.divergence(updated, &token).ok().map(|state| Counts {
                                    branch: updated.branch.clone(),
                                    state,
                                });
                                fetched_at = last_fetch(&updated.git_directory);
                            }
                            let status = match (ok, result.warning.is_some()) {
                                (true, true) => "RustActionWarning",
                                (true, false) => "RustAutoFetchDone",
                                (false, _) => "RustAutoFetchFailed",
                            };
                            (ok, status, result.output)
                        }
                        Err(error) => {
                            let output = crate::operations::error_log(&error);
                            line = Some(crate::activity_record::failed_line(&output));
                            (false, "RustAutoFetchFailed", output)
                        }
                    };
                    if !succeeded && token.is_cancelled() {
                        status = "ActionStoppedShort";
                        line = None;
                    }
                    let _ = tx.send((
                        id,
                        Finished {
                            path,
                            succeeded,
                            status,
                            output,
                            remote,
                            result: line,
                            counts,
                            fetched_at,
                        },
                    ));
                    ctx.request_repaint();
                    // A background failure must not clear queued user work.
                    Outcome::Succeeded
                },
                move |outcome| {
                    let (status, detail) = if outcome == Outcome::WorkerFailed {
                        ("RustAutoFetchFailed", "ActionWorkerFailed")
                    } else {
                        ("ActionStoppedShort", "ActionResultCancelled")
                    };
                    let _ = discard.send((
                        id,
                        Finished {
                            path: dp,
                            succeeded: false,
                            status,
                            output: crate::strings::text(detail),
                            ..Default::default()
                        },
                    ));
                    dc.request_repaint();
                },
            );
            if accepted {
                self.active.insert(id, (snapshot.worktree.clone(), cancel));
            }
        }
        completed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn scheduled_fetch_rejects_a_replaced_worktree_and_fetches_after_reopening() {
        use crate::history_view::tests::Fixture;
        let fixture = Fixture::with_origin();
        let remote = fixture._temp.path().join("remote.git");
        let git = Arc::new(fixture.git.clone());
        let observed = git
            .inspect(&fixture.root, &Cancellation::default())
            .unwrap();
        let original = fixture.root.join(".git");
        let moved = fixture._temp.path().join("original.git");
        assert!(
            original
                .canonicalize()
                .unwrap()
                .starts_with(fixture._temp.path().canonicalize().unwrap())
        );
        assert_eq!(moved.parent().unwrap(), fixture._temp.path());
        std::fs::rename(original, moved).unwrap();
        fixture.command(&["init", "--initial-branch=main"], &[]);
        fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()], &[]);
        std::fs::write(fixture.root.join("local"), "replacement work").unwrap();
        let before = fixture.command(&["status", "--porcelain=v1"], &[]);
        let reopened = git
            .inspect(&fixture.root, &Cancellation::default())
            .unwrap();
        assert_ne!(observed.identity, reopened.identity);
        let mut controller = Controller::default();
        let scheduler = Scheduler::default();
        let ctx = egui::Context::default();
        let mut fetch = |snapshot: &Snapshot| {
            controller.due_now(snapshot.worktree.clone());
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let mut results = controller.tick(
                    &ctx,
                    true,
                    60,
                    &Settings::default(),
                    std::iter::once(snapshot),
                    Some(git.clone()),
                    &scheduler,
                );
                if let Some(result) = results.pop() {
                    break result;
                }
                assert!(Instant::now() < deadline, "automatic fetch did not finish");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let rejected = fetch(&observed);
        assert!(!rejected.succeeded);
        assert!(
            rejected
                .output
                .contains(&crate::strings::text("ActionIdentityChanged"))
        );
        assert!(
            fixture
                .command(&["for-each-ref", "refs/remotes"], &[])
                .is_empty()
        );
        assert!(!fixture.root.join(".git/FETCH_HEAD").exists());
        let accepted = fetch(&reopened);
        assert!(accepted.succeeded, "{}", accepted.output);
        assert_eq!(
            fixture.command(&["rev-parse", "refs/remotes/origin/main"], &[]),
            observed.head.unwrap()
        );
        assert_eq!(fixture.command(&["status", "--porcelain=v1"], &[]), before);
        assert_eq!(
            std::fs::read(fixture.root.join("local")).unwrap(),
            b"replacement work"
        );
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn older_due_repositories_take_the_two_slots_and_active_sequences_are_skipped() {
        use crate::history_view::tests::{Fixture, run_git};
        // The repository fetches from itself; five clones of it sit beside it.
        let fixture = Fixture::from("history-five-clones", |git, root| {
            run_git(git, root, &["remote", "add", "origin", "."], &[]);
            for index in 0..5 {
                let clone = root.parent().unwrap().join(format!("other-{index}"));
                run_git(git, root, &["clone", "--quiet", ".", clone.to_str().unwrap()], &[]);
            }
        });
        let git = Arc::new(fixture.git.clone());
        let base = git
            .inspect(&fixture.root, &Cancellation::default())
            .unwrap();
        let mut snapshots = Vec::new();
        for index in 0..5 {
            let root = fixture._temp.path().join(format!("other-{index}"));
            snapshots.push(git.inspect(&root, &Cancellation::default()).unwrap());
        }
        snapshots[3].operations.push("merge".into());
        snapshots[4].remotes.clear();
        let now = Instant::now();
        let mut controller = Controller::default();
        for (index, snapshot) in snapshots.iter().enumerate() {
            controller.due.insert(
                snapshot.worktree.clone(),
                now - Duration::from_secs(index as u64 + 1),
            );
        }
        // The base was fetched before; it waits a whole interval.
        controller.seen.insert(base.worktree.clone());
        let scheduler = Scheduler::default();
        let ctx = egui::Context::default();
        let tick = |c: &mut Controller| {
            c.tick(
                &ctx,
                true,
                60,
                &Settings::default(),
                snapshots.iter().chain(std::iter::once(&base)),
                Some(git.clone()),
                &scheduler,
            )
        };
        assert!(tick(&mut controller).is_empty());
        assert_eq!(controller.active.len(), 2);
        assert!(
            controller
                .active
                .values()
                .any(|(p, _)| p == &snapshots[2].worktree)
        );
        assert!(
            controller
                .active
                .values()
                .any(|(p, _)| p == &snapshots[1].worktree)
        );
        assert!(controller.due[&base.worktree] > now);
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut results = Vec::new();
        while results.len() != 3 {
            results.extend(tick(&mut controller));
            assert!(controller.active.len() <= 2);
            assert!(
                Instant::now() < deadline,
                "expected the three eligible fetches"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(results.iter().all(|r| r.succeeded));
        assert!(controller.drained());
        assert!(
            results
                .iter()
                .all(|r| snapshots[..3].iter().any(|s| s.worktree == r.path))
        );
    }

    #[test]
    fn changing_the_interval_restarts_the_timer_and_tab_closure_releases_it() {
        let fixture = crate::history_view::tests::Fixture::new();
        fixture.command(&["remote", "add", "origin", "unused-local-remote"], &[]);
        let snapshot = fixture
            .git
            .inspect(&fixture.root, &Cancellation::default())
            .unwrap();
        let path = &snapshot.worktree;
        let git = Arc::new(fixture.git);
        let ctx = egui::Context::default();
        let scheduler = Scheduler::default();
        let mut controller = Controller::default();
        let tick = |controller: &mut Controller, seconds| {
            controller.tick(
                &ctx,
                true,
                seconds,
                &Settings::default(),
                std::iter::once(&snapshot),
                Some(git.clone()),
                &scheduler,
            );
        };
        tick(&mut controller, 60);
        let initial = controller.due[path];
        tick(&mut controller, 60);
        assert_eq!(controller.due[path], initial);
        controller.due_now(path.clone());
        let before = Instant::now();
        tick(&mut controller, 10);
        assert!(controller.due[path] >= before + Duration::from_secs(10));
        assert!(scheduler.records().is_empty());
        controller.tick(
            &ctx,
            false,
            10,
            &Settings::default(),
            std::iter::from_fn(|| panic!("disabled fetch visited a tab")),
            Some(git.clone()),
            &scheduler,
        );
        assert!(controller.due.is_empty());
        tick(&mut controller, 10);
        controller.forget(path);
        // A worker may finish after its tab closes. Keep its actual outcome
        // in Activity without restoring a timer for the closed repository.
        controller
            .tx
            .send((
                1,
                Finished {
                    path: path.clone(),
                    succeeded: true,
                    status: "RustAutoFetchDone",
                    output: String::new(),
                    ..Default::default()
                },
            ))
            .unwrap();
        let completed = controller.tick(
            &ctx,
            true,
            10,
            &Settings::default(),
            std::iter::empty(),
            Some(git.clone()),
            &scheduler,
        );
        assert_eq!(completed.len(), 1);
        assert_eq!(&completed[0].path, path);
        assert!(completed[0].succeeded);
        assert!(controller.due.is_empty());
    }

    #[test]
    fn first_fetches_come_soon_and_staggered_and_again_after_a_sleep() {
        let fixture = crate::history_view::tests::Fixture::new();
        fixture.command(&["remote", "add", "origin", "unused-local-remote"], &[]);
        let snapshot = fixture
            .git
            .inspect(&fixture.root, &Cancellation::default())
            .unwrap();
        let mut other = snapshot.clone();
        other.worktree = other.worktree.join("other");
        let git = Arc::new(fixture.git.clone());
        let ctx = egui::Context::default();
        let scheduler = Scheduler::default();
        let mut controller = Controller::default();
        let tick = |controller: &mut Controller, seconds| {
            controller.tick(
                &ctx,
                true,
                seconds,
                &Settings::default(),
                [&snapshot, &other].into_iter(),
                Some(git.clone()),
                &scheduler,
            );
        };
        let before = Instant::now();
        tick(&mut controller, 600);
        let first = controller.due[&snapshot.worktree];
        assert!(first >= before + FIRST_DELAY && first <= Instant::now() + FIRST_DELAY);
        assert_eq!(controller.due[&other.worktree], first + STAGGER);
        // Later timers, an interval change included, wait a whole interval.
        let before = Instant::now();
        tick(&mut controller, 300);
        assert!(controller.due.values().all(|due| *due >= before + Duration::from_secs(300)));
        // The wall clock jumped an hour past the monotonic one: the PC slept.
        controller.clock = Some((Instant::now(), SystemTime::now() - Duration::from_secs(3600), None));
        tick(&mut controller, 300);
        let latest = Instant::now() + FIRST_DELAY + STAGGER;
        assert!(controller.due.values().all(|due| *due <= latest), "fetch soon after waking");
        assert!(scheduler.records().is_empty(), "nothing was due yet");
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn fetches_the_saved_fetch_remote_and_reports_counts_and_fetch_time() {
        use crate::history_view::tests::Fixture;
        let fixture = Fixture::with_origin();
        let remote = fixture._temp.path().join("remote.git");
        fixture.command(&["remote", "add", "mirror", remote.to_str().unwrap()], &[]);
        let git = Arc::new(fixture.git.clone());
        let snapshot = git.inspect(&fixture.root, &Cancellation::default()).unwrap();
        let mut settings = Settings::default();
        settings.set(
            "NetworkActions",
            serde_json::json!([{
                "Path": snapshot.worktree.to_string_lossy(), "Action": 2, "Branch": "main",
                "SourceBranch": "main", "Remote": "mirror", "RemoteBranch": "main",
                "ExplicitTarget": true,
            }]),
        );
        let mut controller = Controller::default();
        let scheduler = Scheduler::default();
        let ctx = egui::Context::default();
        controller.due_now(snapshot.worktree.clone());
        let deadline = Instant::now() + Duration::from_secs(60);
        let result = loop {
            let mut results = controller.tick(&ctx, true, 60, &settings, std::iter::once(&snapshot), Some(git.clone()), &scheduler);
            if let Some(result) = results.pop() {
                break result;
            }
            assert!(Instant::now() < deadline, "automatic fetch did not finish");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(result.succeeded, "{}", result.output);
        assert_eq!(result.remote.as_deref(), Some("mirror"));
        assert_eq!(
            fixture.command(&["for-each-ref", "--format=%(refname)", "refs/remotes"], &[]),
            "refs/remotes/mirror/main",
            "Git's default remote, origin, was not fetched"
        );
        assert_eq!(result.counts, Some(Counts { branch: Some("main".into()), state: State::NoUpstream }));
        assert!(result.fetched_at.is_some_and(|time| time == last_fetch(&snapshot.git_directory).unwrap()));
    }
}
