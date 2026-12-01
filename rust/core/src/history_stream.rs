//! One `git log --topo-order` streamed into History rows. The first segment is
//! the first screen ([`FIRST_ROWS`]); later segments are handed out as they
//! fill, so a caller can show rows while Git is still listing.
//!
//! The process holds a read slot only until its first output (see
//! `process::Request::stream`), so a long listing never blocks other reads. Git
//! reads the revisions it walks (from standard input, see [`Listing`]) before
//! its first output, which is why the refs check after the first segment
//! covers the whole stream.
use crate::git::{self, Commit, Error, Git};
use crate::history_index::{Builder, FIRST_ROWS, FULL_MESSAGES, HistoryIndex, Layout};
use crate::process::{self, Cancellation, Lifetime};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

/// Most rows in one later segment.
pub const SEGMENT_ROWS: usize = 4096;
/// A later segment is handed out after this long even when short, so a slow
/// listing still shows progress.
const SEGMENT_WAIT: Duration = Duration::from_millis(100);
/// Largest single commit record (mostly its message).
const MAX_RECORD: usize = 4 * 1024 * 1024;
/// A hang guard only: a million-commit listing takes well under a minute.
const DEADLINE: Duration = Duration::from_secs(60 * 60);

/// Git's side of a listing: its output and the thread running it. Dropping it stops Git.
struct Output {
    receiver: mpsc::Receiver<Vec<u8>>,
    process: Option<thread::JoinHandle<std::io::Result<process::Result>>>,
    cancel: Cancellation,
}

impl Drop for Output {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// A `git log` whose standard input (`--stdin` revisions) is sent after its
/// start, so that the start can overlap the refs read that finds them. While
/// unfed it holds a read slot, so `Git::read_history_and_remotes` starts it
/// only once the feeding read holds one, and feeds it before starting any
/// other Git. Dropping it unfed stops Git before it reads a revision.
pub(crate) struct Listing {
    git: Git,
    root: PathBuf,
    output: Output,
    revisions: Option<mpsc::SyncSender<Vec<u8>>>,
}

impl Listing {
    /// Start `git log` with `args`; its standard input waits for [`Self::feed`].
    pub(crate) fn start(git: &Git, root: PathBuf, args: Vec<String>) -> Result<Self, Error> {
        let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(64);
        let (revisions, input) = mpsc::sync_channel(1);
        let mut request = git.request(&root, args, Lifetime::Read, 1024 * 1024);
        request.stream = true;
        request.deadline = DEADLINE;
        request.later_input = Some(std::sync::Mutex::new(Some(input)));
        let cancel = Cancellation::default();
        let process_cancel = cancel.clone();
        let callback: process::OutputCallback = Arc::new(move |error, bytes| {
            if !error {
                // Fails only after the stream was dropped; Git is being stopped then.
                let _ = sender.send(bytes.to_vec());
            }
        });
        let process = thread::Builder::new()
            .name("history stream".into())
            .spawn(move || process::run(&request, &process_cancel, Some(callback)))?;
        let output = Output { receiver, process: Some(process), cancel };
        Ok(Self { git: git.clone(), root, output, revisions: Some(revisions) })
    }

    /// Hand Git its standard input. Only the first call counts.
    pub(crate) fn feed(&mut self, input: Vec<u8>) {
        if let Some(revisions) = self.revisions.take() {
            // Fails only when Git could not start; the stream reports why.
            let _ = revisions.send(input);
        }
    }

    /// The listing's rows. A listing not fed yet gets empty input.
    pub(crate) fn stream(mut self, builder: Builder, layout: Layout) -> Stream {
        self.feed(Vec::new());
        Stream(Box::new(Inner {
            git: self.git,
            root: self.root,
            builder,
            layout,
            output: self.output,
            buffer: Vec::new(),
            record_start: 0,
            scanned: 0,
            fields: Vec::with_capacity(9),
            ended: false,
            done: false,
        }))
    }

    /// Drop the listing unfed and wait for its Git: how the process ended.
    #[cfg(test)]
    pub(crate) fn stop(mut self) -> Option<process::Outcome> {
        drop(self.revisions.take());
        let process = self.output.process.take()?;
        Some(process.join().ok()?.ok()?.outcome)
    }
}

struct Inner {
    git: Git,
    root: PathBuf,
    builder: Builder,
    layout: Layout,
    output: Output,
    buffer: Vec<u8>,
    record_start: usize,
    scanned: usize,
    /// End positions of the current record's fields.
    fields: Vec<usize>,
    /// Git closed its output; no more bytes will arrive.
    ended: bool,
    /// Every row was handed out and Git succeeded.
    done: bool,
}

/// A running listing. Dropping it stops Git.
pub struct Stream(Box<Inner>);

fn cancelled() -> Error {
    Error::Command { outcome: process::Outcome::Cancelled, code: 0, output: String::new() }
}

impl Stream {
    /// Every row was handed out and Git finished successfully.
    pub fn is_done(&self) -> bool {
        self.0.done
    }
    /// Rows handed out or waiting so far.
    pub fn rows(&self) -> usize {
        self.0.builder.rows()
    }

    /// The first screen: up to [`FIRST_ROWS`] rows, or all when fewer.
    pub(crate) fn first(&mut self, cancel: &Cancellation) -> Result<HistoryIndex, Error> {
        match self.next_rows(FIRST_ROWS, cancel)? {
            Some(rows) => Ok(rows),
            None => Ok(self.0.builder.take()),
        }
    }

    /// The next segment, or `None` after the last one. Waits for Git without
    /// blocking any other read; `cancel` stops Git.
    pub fn next(&mut self, cancel: &Cancellation) -> Result<Option<HistoryIndex>, Error> {
        self.next_rows(SEGMENT_ROWS, cancel)
    }

    fn next_rows(&mut self, rows: usize, cancel: &Cancellation) -> Result<Option<HistoryIndex>, Error> {
        let inner = &mut *self.0;
        if inner.done {
            return Ok(None);
        }
        let started = Instant::now();
        let mut pending = Vec::new();
        loop {
            if cancel.is_cancelled() {
                inner.output.cancel.cancel();
                return Err(cancelled());
            }
            while inner.builder.pending() + pending.len() < rows {
                let full = inner.builder.commits() + pending.len() < FULL_MESSAGES;
                match inner.record(full)? {
                    Some(commit) => pending.push(commit),
                    None => break,
                }
            }
            let have = inner.builder.pending() + pending.len();
            let waited = rows > FIRST_ROWS && have > 0 && started.elapsed() >= SEGMENT_WAIT;
            if have >= rows || inner.ended || waited {
                inner.place(std::mem::take(&mut pending), cancel)?;
                if inner.ended && have < rows {
                    inner.finish()?;
                }
                if inner.builder.pending() == 0 {
                    return Ok(None);
                }
                let mut segment = inner.builder.take();
                if inner.done {
                    segment.set_complete();
                }
                return Ok(Some(segment));
            }
            match inner.output.receiver.recv_timeout(Duration::from_millis(20)) {
                Ok(bytes) => inner.buffer.extend_from_slice(&bytes),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => inner.ended = true,
            }
        }
    }
}

/// Most rows one read ahead lists.
pub const AHEAD_ROWS: usize = 256;

impl Git {
    /// Up to `rows` commits of All Commits after the first `skip`, read apart
    /// from the stream so that a view far past it shows text sooner. Git still
    /// walks the skipped commits but formats none of them. The tips are the
    /// stream's own (`git::snapshot_tips`), so the commits are the stream's at
    /// those positions. The rows draw as dots and do not append to a listing.
    pub fn read_ahead(&self, history: &git::History, skip: usize, rows: usize, cancel: &Cancellation) -> Result<HistoryIndex, Error> {
        let snapshot = &history.snapshot;
        let tips = git::snapshot_tips(snapshot);
        let mut builder = Builder::new(Layout::Dots, &snapshot.references, &[]);
        let rows = rows.min(AHEAD_ROWS);
        if tips.is_empty() || rows == 0 {
            return Ok(builder.take());
        }
        let mut args = vec!["log".into(), "--topo-order".into()];
        args.extend(git::log_options());
        args.extend([format!("--skip={skip}"), format!("--max-count={rows}"), "--stdin".into(), "--".into()]);
        let mut request = self.request(&snapshot.worktree, args, Lifetime::Read, 4 * 1024 * 1024);
        request.input = tips;
        let result = git::require(process::run(&request, cancel, None)?)?;
        for commit in git::parse_commits(&result.stdout, rows)? {
            builder.push(commit, None)?;
        }
        Ok(builder.take())
    }
}

impl Inner {
    /// The next whole record in the buffer, if one has arrived.
    fn record(&mut self, full_message: bool) -> Result<Option<Commit>, Error> {
        while self.fields.len() < 9 {
            match self.buffer[self.scanned..].iter().position(|byte| *byte == 0) {
                Some(at) => {
                    self.scanned += at + 1;
                    self.fields.push(self.scanned - 1);
                }
                None => {
                    self.scanned = self.buffer.len();
                    if self.scanned - self.record_start > MAX_RECORD {
                        return Err(Error::Limit);
                    }
                    return Ok(None);
                }
            }
        }
        let mut start = self.record_start;
        let fields: [&[u8]; 9] = std::array::from_fn(|index| {
            let field = &self.buffer[start..self.fields[index]];
            start = self.fields[index] + 1;
            field
        });
        let commit = git::parse_record(fields, full_message)?;
        self.record_start = self.scanned;
        self.fields.clear();
        if self.record_start >= 1024 * 1024 {
            self.buffer.drain(..self.record_start);
            self.scanned -= self.record_start;
            self.record_start = 0;
        }
        Ok(Some(commit))
    }

    fn place(&mut self, mut commits: Vec<Commit>, cancel: &Cancellation) -> Result<(), Error> {
        if commits.is_empty() {
            return Ok(());
        }
        if self.layout == Layout::Rewritten {
            let lanes = self.git.restore_real_parents(&self.root, &mut commits, cancel)?;
            for (commit, lanes) in commits.into_iter().zip(lanes) {
                self.builder.push(commit, Some(&lanes))?;
            }
        } else {
            for commit in commits {
                self.builder.push(commit, None)?;
            }
        }
        Ok(())
    }

    /// All output was parsed: Git must have exited successfully with no partial record.
    fn finish(&mut self) -> Result<(), Error> {
        self.done = true;
        let result = self.output.process.take().map(|process| process.join());
        if self.record_start != self.buffer.len() {
            return Err(Error::Invalid);
        }
        match result {
            Some(Ok(Ok(result))) => git::require(result).map(drop),
            Some(Ok(Err(error))) => Err(error.into()),
            Some(Err(_)) => Err(std::io::Error::other("history stream worker stopped").into()),
            None => Ok(()),
        }
    }
}
