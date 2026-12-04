//! Fetch all open repositories: one Fetch per open tab with that repository's saved Fetch
//! options. Every Fetch is accepted (an Activity entry, cancellable while it waits) at once,
//! but at most [`AT_ONCE`] start together on the scheduler's Fetch lane. A repository
//! without remotes is skipped. Failures do not stop the others; they end in one summary
//! failure window instead of a window per repository.
use super::*;

/// Fetches started together; the rest wait their turn.
pub(super) const AT_ONCE: usize = 3;

/// An open tab: its path and, once loaded, the snapshot its Fetch acts on. A tab not yet
/// loaded in this session loads first; its Fetch is bound to what that read finds.
pub struct OpenRepository {
    pub path: PathBuf,
    pub snapshot: Option<Snapshot>,
}

pub(super) struct Batch {
    /// Activity entries of the batch that have not ended.
    members: Vec<u64>,
    /// Accepted Fetches whose repository is known, waiting for room, oldest first.
    ready: VecDeque<((u64, u64), Options, Snapshot)>,
    /// Members started on the scheduler.
    started: Vec<u64>,
    /// One line per failed repository, for the summary.
    failures: Vec<String>,
    git: Arc<Git>,
    scheduler: Scheduler,
}

impl Controller {
    /// Taken once: the user chose Fetch all open repositories in the Fetch dropdown.
    pub fn take_fetch_all_request(&mut self) -> bool {
        std::mem::take(&mut self.fetch_all_requested)
    }

    /// Accepts a Fetch for every repository in `open` that has remotes (or is not loaded
    /// yet) and starts the first ones. A repository already fetching or queued to keeps
    /// its one request. Choosing it again while a batch runs adds to that batch.
    pub fn fetch_all(
        &mut self,
        open: Vec<OpenRepository>,
        settings: &Settings,
        git: &Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let mut batch = self.fetch_all.take().unwrap_or_else(|| Batch {
            members: vec![],
            ready: VecDeque::new(),
            started: vec![],
            failures: vec![],
            git: git.clone(),
            scheduler: scheduler.clone(),
        });
        for repository in open {
            match repository.snapshot {
                Some(snapshot) if snapshot.remotes.is_empty() => {}
                Some(snapshot) => {
                    let options = Options::load(settings, &snapshot, Kind::Fetch);
                    let common = shovel_core::case::path_key(&snapshot.common_directory);
                    let Some(ticket) = self.reserve_run(
                        RequestKind::Network(Kind::Fetch),
                        &snapshot.worktree,
                        (&snapshot.identity.fingerprint, &common),
                        options.queue_key(&snapshot),
                        scheduler,
                        ctx,
                    ) else {
                        continue;
                    };
                    if let Some(run) = self.runs.iter_mut().find(|run| run.sequence == ticket.1) {
                        run.target = options.header_target(&snapshot);
                    }
                    batch.members.push(ticket.1);
                    batch.ready.push_back((ticket, options, snapshot));
                }
                None => {
                    let before = self.pending.len();
                    self.defer(RequestKind::FetchAll, &repository.path, settings, scheduler, ctx);
                    if self.pending.len() > before
                        && let Some(pending) = self.pending.last()
                    {
                        batch.members.push(pending.sequence);
                    }
                }
            }
        }
        self.fetch_all = Some(batch);
        self.advance_fetch_all(ctx);
    }

    /// A batch member whose repository just loaded: skipped without remotes, else queued
    /// for room in the batch (or started, when the batch already ended).
    pub(super) fn admit_fetch_all(
        &mut self,
        ticket: (u64, u64),
        options: Options,
        snapshot: &Snapshot,
        git: &Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        if snapshot.remotes.is_empty() {
            let (sender, repaint, sequence) = (self.sender.clone(), ctx.clone(), ticket.1);
            scheduler.activate(ticket.0, move || {
                let _ = sender.send(Event::Skipped(sequence, "FetchAllSkipped"));
                repaint.request_repaint();
                Outcome::Succeeded
            });
        } else if let Some(batch) = &mut self.fetch_all {
            batch.ready.push_back((ticket, options, snapshot.clone()));
            self.advance_fetch_all(ctx);
        } else {
            self.activate_network(ticket, options, snapshot, git.clone(), scheduler, ctx);
        }
    }

    /// Notes members that ended, starts waiting ones while there is room, and at the end
    /// reports the failures together.
    pub(super) fn advance_fetch_all(&mut self, ctx: &egui::Context) {
        let Some(mut batch) = self.fetch_all.take() else {
            return;
        };
        let runs = &mut self.runs;
        batch.members.retain(|sequence| {
            let Some(run) = runs.iter_mut().find(|run| run.sequence == *sequence) else {
                return false;
            };
            if !run.done {
                return true;
            }
            if run.show_failure || run.ending == Some(Ending::Failed) {
                run.show_failure = false;
                let reason = run
                    .result
                    .clone()
                    .or_else(|| run.output.lines().find(|line| !line.trim().is_empty()).map(str::to_owned))
                    .unwrap_or_else(|| run.status.clone());
                batch.failures.push(strings::format("LabelWithValue", &[&run.path.to_string_lossy(), &reason]));
            }
            false
        });
        let members = &batch.members;
        batch.started.retain(|sequence| members.contains(sequence));
        while batch.started.len() < AT_ONCE
            && let Some((ticket, options, snapshot)) = batch.ready.pop_front()
        {
            // Removed from the queue while it waited.
            if !batch.members.contains(&ticket.1) {
                continue;
            }
            self.activate_network(ticket, options, &snapshot, batch.git.clone(), &batch.scheduler, ctx);
            batch.started.push(ticket.1);
        }
        if !batch.members.is_empty() {
            self.fetch_all = Some(batch);
        } else if !batch.failures.is_empty() {
            let count = batch.failures.len();
            let status = strings::plural("FetchAllFailed", count as u64, &[&count.to_string()]);
            let sequence = self.next;
            self.next += 1;
            self.runs.push(Run {
                status: status.clone(),
                output: crate::activity_output::bounded(batch.failures.join("\n")),
                done: true,
                show_failure: true,
                result: Some(status),
                ending: Some(Ending::Failed),
                ..Run::new(sequence, 0, PathBuf::new(), "FetchAllOpen", false)
            });
            ctx.request_repaint();
        }
    }
}
