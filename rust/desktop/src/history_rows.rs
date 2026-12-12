//! The rows one tab's History shows: one continuous list over the whole
//! history, filled by a background stream (see `shovel_core::history_stream`).
//! The list is sized for every row from the start, so the scrollbar reaches the
//! oldest commit at once; rows the stream has not reached yet draw as
//! placeholders and fill in as segments arrive. Only visible rows are drawn,
//! and the last drawn range is kept so an idle repaint does not rebuild it.
//!
//! A view that rests far past the stream reads its rows ahead (see
//! [`Rows::read_ahead`]): their text shows without a graph until the stream
//! lists them.
//!
//! A commit Local Changes accepted and History does not list yet is drawn above the HEAD
//! row (see [`Rows::entries`] and `commit::pending`).
use super::*;
use shovel_core::{git::Commit, history_index::{HistoryIndex, Layout}, history_stream::AHEAD_ROWS};
use std::ops::Range;
use std::time::{Duration, Instant};

/// How long the view rests on rows past the stream before they are read ahead.
const SETTLE: Duration = Duration::from_millis(150);
/// Rows above the view that a read ahead also lists.
const ABOVE: usize = 32;
/// About one screen of rows: a pending commit's row is drawn only above a HEAD row this near
/// the top, so it never shifts a list read far down.
const PENDING_ROWS: usize = 50;

pub(crate) struct Rows {
    pub index: HistoryIndex,
    /// Generation of the read whose stream appends to these rows.
    pub stream: u64,
    /// The stream is still listing: rows past `index.len()` are placeholders.
    pub streaming: bool,
    /// The stream stopped early; these rows are all there are until a refresh.
    pub failed: Option<String>,
    /// Rows the whole listing will have, from Git's count, while streaming.
    pub expected: Option<usize>,
    /// How long the listing took to its first rows. A read ahead walks as many
    /// commits before its output, so it costs about as much.
    pub first_rows: Option<Duration>,
    /// A first screen kept from a longer listing (an Idle tab): the list keeps
    /// the size `expected` it had, so the view stays at its own position and
    /// draws placeholders there until a read lists those rows again.
    held: bool,
    cancel: Cancellation,
    /// The drawn rows of the last range, the row count and pending-commit generation
    /// (`commit::pending`) they were drawn at.
    drawn: Option<(Range<usize>, usize, u64, Vec<Entry>)>,
    /// Stash rows among the rows read so far.
    stashes: usize,
    /// When these rows started streaming and how many there were: the stream's speed.
    since: (Instant, usize),
    ahead: Option<Ahead>,
    reading: Option<Reading>,
    /// The first visible row past the stream, and since when the view rests there.
    settling: Option<(usize, Instant)>,
    /// The listing these rows replaced, kept while the new stream has not
    /// reached the view or the selection: rows past the stream draw from it
    /// and the selected commit is found in it, so a refresh never turns the
    /// rows in view into placeholders. See [`Rows::keep_previous`].
    previous: Option<HistoryIndex>,
}

/// Rows read ahead of the stream: display rows `start..start + asked`, of
/// which `index` holds those Git listed (none when the read failed).
struct Ahead {
    start: usize,
    asked: usize,
    index: HistoryIndex,
}
/// The read ahead in flight; at most one per listing.
struct Reading {
    start: usize,
    asked: usize,
    cancel: Cancellation,
    receiver: mpsc::Receiver<(u64, Option<HistoryIndex>)>,
}
/// A read ahead to start: the listing's commits after `skip`, at most `rows`,
/// shown from display row `start`. Its result names the read's `generation`.
pub(crate) struct AheadRead {
    pub start: usize,
    pub rows: usize,
    pub skip: usize,
    pub generation: u64,
}

impl Drop for Rows {
    // Rows replaced by a newer read stop the stream that was still filling them.
    fn drop(&mut self) {
        self.cancel.cancel();
        self.stop_ahead();
    }
}

fn stash_rows(index: &HistoryIndex) -> usize {
    (0..index.len()).filter(|row| index.is_stash(*row)).count()
}

impl Rows {
    /// Rows filled by the stream of read `stream` until `index` is complete;
    /// dropping them cancels that stream through `cancel`.
    pub fn new(index: HistoryIndex, stream: u64, cancel: Cancellation) -> Self {
        Self {
            streaming: !index.complete(),
            stashes: stash_rows(&index),
            since: (Instant::now(), index.len()),
            index,
            stream,
            failed: None,
            expected: None,
            first_rows: None,
            held: false,
            cancel,
            drawn: None,
            ahead: None,
            reading: None,
            settling: None,
            previous: None,
        }
    }
    /// Rows with no stream behind them: a cached or unverified first screen.
    pub fn fixed(index: HistoryIndex) -> Self {
        let mut rows = Self::new(index, 0, Cancellation::default());
        rows.streaming = false;
        rows
    }
    /// The first screen of a listing that had `total` rows, with no stream
    /// behind it: placeholders hold the rest of the list's size.
    pub fn held(first: HistoryIndex, total: usize) -> Self {
        let mut rows = Self::fixed(first);
        rows.expected = Some(total);
        rows.held = true;
        rows
    }

    /// Every row is here or still streaming in: nothing failed or was cut off.
    pub fn whole(&self) -> bool {
        self.failed.is_none() && (self.streaming || self.index.complete())
    }
    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    /// Rows the list reserves: every row expected, read or not.
    pub fn total(&self) -> usize {
        if self.streaming || self.held { self.len().max(self.expected.unwrap_or(0)) } else { self.len() }
    }
    pub fn position(&self, hash: &str) -> Option<usize> {
        self.index.position(hash)
    }
    pub fn hash(&self, row: usize) -> Option<String> {
        (row < self.len()).then(|| self.index.hash(row))
    }
    pub fn first_hash(&self) -> Option<String> {
        self.hash(0)
    }
    pub fn commit(&self, hash: &str) -> Option<Commit> {
        self.position(hash).map(|row| self.index.commit(row)).or_else(|| {
            let previous = self.previous.as_ref()?;
            previous.position(hash).map(|row| previous.commit(row))
        })
    }

    /// Keeps `previous`, the listing a refresh replaces, until [`Self::drop_previous`].
    pub fn keep_previous(&mut self, previous: HistoryIndex) {
        if self.streaming {
            self.previous = Some(previous);
        }
    }
    pub fn drop_previous(&mut self) {
        self.previous = None;
    }
    /// The display row of `hash`: listed, or else in the kept previous listing past the stream.
    pub fn shown_position(&self, hash: &str) -> Option<usize> {
        self.position(hash).or_else(|| {
            self.previous.as_ref()?.position(hash).filter(|row| *row >= self.len())
        })
    }
    /// Rows drawn: those listed and kept previous rows past them.
    pub fn shown_len(&self) -> usize {
        self.len().max(self.previous.as_ref().map_or(0, HistoryIndex::len)).min(self.total())
    }
    /// The commit drawn at display row `row`, listed or kept from the previous listing.
    pub fn shown_hash(&self, row: usize) -> Option<String> {
        self.hash(row).or_else(|| (row < self.shown_len()).then(|| self.previous.as_ref().unwrap().hash(row)))
    }
    /// Author name and email of display row `row`.
    pub fn shown_author(&self, row: usize) -> Option<(String, String)> {
        let index = if row < self.len() { &self.index } else { self.previous.as_ref().filter(|p| row < p.len())? };
        let (name, email) = index.author(row);
        Some((name.to_owned(), email.to_owned()))
    }
    /// Previous rows of `range` past the stream, as they were drawn before the refresh.
    pub fn previous_entries(&self, range: Range<usize>) -> Vec<Entry> {
        let Some(previous) = &self.previous else { return vec![] };
        previous.entries(range.start.max(self.len())..range.end.min(self.shown_len()))
    }
    /// Graph lanes the drawn rows of `range` need.
    pub fn shown_width(&self, range: Range<usize>) -> usize {
        let previous = self.previous.as_ref().filter(|_| range.end > self.len()).map_or(0, |p| p.width(range.clone()));
        self.index.width(range).max(previous)
    }

    /// [`Self::prepare`], then [`Self::drawn`].
    #[cfg(test)]
    pub fn entries(&mut self, range: Range<usize>) -> &[Entry] {
        self.prepare(range);
        self.drawn()
    }
    /// Builds the drawn rows of `range` (clamped to the rows read so far) unless they are
    /// current; [`Self::drawn`] reads them while the rest of `self` is read too. A HEAD row
    /// a pending commit is drawn above carries [`crate::commit::pending::MARKER`] among its refs.
    pub fn prepare(&mut self, range: Range<usize>) {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let (generation, pending) = crate::commit::pending::current();
        let current = self
            .drawn
            .as_ref()
            .is_some_and(|(drawn, len, drawn_generation, _)| {
                *drawn == range && *len == self.len() && *drawn_generation == generation
            });
        if !current {
            let mut entries = self.index.entries(range.clone());
            self.mark_pending(&range, &mut entries, &pending);
            self.drawn = Some((range, self.len(), generation, entries));
        }
    }
    /// The rows the last [`Self::prepare`] built.
    pub fn drawn(&self) -> &[Entry] {
        self.drawn.as_ref().map_or(&[], |drawn| &drawn.3)
    }

    /// Marks the rows of `range` a pending commit is drawn above: its parent, when that is
    /// within [`PENDING_ROWS`] of the top of an unfiltered listing (a lanes graph; a filter by
    /// author, message or path draws another). A commit this listing already has is the real
    /// row, so its pending one is no longer needed anywhere. The painter checks the worktree.
    fn mark_pending(&self, range: &Range<usize>, entries: &mut [Entry], pending: &[crate::commit::pending::Pending]) {
        if self.index.layout() != Layout::Lanes {
            return;
        }
        for commit in pending {
            if let Some(created) = &commit.created
                && self.index.position(created).is_some()
            {
                crate::commit::pending::listed(created);
                continue;
            }
            let Some(row) = self.index.position(&commit.parent).filter(|row| *row < PENDING_ROWS && range.contains(row)) else {
                continue;
            };
            let references = &mut entries[row - range.start].references;
            if !references.iter().any(|reference| reference.name == crate::commit::pending::MARKER) {
                references.push(shovel_core::git::Reference {
                    name: crate::commit::pending::MARKER.to_owned(),
                    hash: commit.parent.clone(),
                    upstream: None,
                    date: 0,
                });
            }
        }
    }

    /// Drops the drawn rows kept for repaints; the next draw builds them again.
    pub fn release_drawn(&mut self) {
        self.drawn = None;
    }

    pub fn append(&mut self, segment: HistoryIndex) {
        self.stashes += stash_rows(&segment);
        self.index.append(segment);
        self.drawn = None;
        if self.ahead.as_ref().is_some_and(|ahead| self.len() >= ahead.start + ahead.index.len()) {
            self.ahead = None;
        }
        if self.index.complete() {
            self.streaming = false;
            self.previous = None;
            self.stop_ahead();
        }
    }
    pub fn finish(&mut self, result: Result<(), String>) {
        self.streaming = false;
        self.previous = None;
        self.stop_ahead();
        match result {
            Ok(()) => self.index.set_complete(),
            Err(error) => self.failed = Some(error),
        }
    }

    /// The row read ahead for display row `row`, which the stream has not listed yet.
    pub fn ahead_entry(&self, row: usize) -> Option<Entry> {
        let ahead = self.ahead.as_ref().filter(|_| row >= self.len())?;
        ahead.index.entry(row.checked_sub(ahead.start)?)
    }

    fn stop_ahead(&mut self) {
        if let Some(reading) = self.reading.take() {
            reading.cancel.cancel();
        }
        self.ahead = None;
        self.settling = None;
    }

    /// Takes the rows of a finished read ahead; a failed read leaves its range empty.
    fn poll_ahead(&mut self) {
        let Some(reading) = &self.reading else { return };
        let index = match reading.receiver.try_recv() {
            Ok((generation, index)) => index.filter(|_| generation == self.stream),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let Reading { start, asked, .. } = self.reading.take().unwrap();
        self.ahead = Some(Ahead { start, asked, index: index.unwrap_or_default() });
    }

    /// The read ahead that `visible` needs now, if any. Rows past the stream are
    /// read ahead once the view has rested on them for [`SETTLE`] and only when
    /// the stream, at its speed so far, would take longer to reach them than
    /// its own first rows took. One read runs at a time and is cancelled when
    /// its rows leave the view; a range already read or being read is not read
    /// again, so repaints never start one. Held rows have no stream and never
    /// read ahead; the rows of their reload do once its stream runs.
    pub fn read_ahead(&mut self, visible: Range<usize>, now: Instant) -> Option<AheadRead> {
        self.poll_ahead();
        if !self.streaming {
            return None;
        }
        let len = self.len();
        let wanted = visible.start.max(len)..visible.end.min(self.total());
        if let Some(reading) = &self.reading
            && (wanted.start >= reading.start + reading.asked || wanted.end <= reading.start)
        {
            reading.cancel.cancel();
            self.reading = None;
        }
        // A view taller than one read shows its first rows; the rest stay placeholders.
        let needed = wanted.start..wanted.end.min(wanted.start + AHEAD_ROWS - ABOVE);
        let covered = self
            .ahead
            .as_ref()
            .is_some_and(|ahead| ahead.start <= needed.start && needed.end <= ahead.start + ahead.asked);
        if needed.is_empty() || covered || self.reading.is_some() {
            self.settling = None;
            return None;
        }
        match self.settling {
            Some((row, since)) if row == needed.start => {
                if now.saturating_duration_since(since) < SETTLE {
                    return None;
                }
            }
            _ => {
                self.settling = Some((needed.start, now));
                return None;
            }
        }
        let (started, from) = self.since;
        let speed = len.saturating_sub(from) as f64 / now.saturating_duration_since(started).as_secs_f64().max(0.001);
        let worth = (needed.start - len) as f64 / speed > self.first_rows?.as_secs_f64();
        if !worth {
            return None;
        }
        let start = needed.start.saturating_sub(ABOVE).max(len);
        Some(AheadRead {
            start,
            rows: AHEAD_ROWS,
            // Stashes not listed yet are assumed below the view; one above it
            // shifts these rows until the stream lists them.
            skip: start.saturating_sub(self.stashes),
            generation: self.stream,
        })
    }

    /// `read` started; its worker sends the rows (or `None`) through the
    /// returned sender, and `cancel` stops it.
    pub fn reading_ahead(&mut self, read: &AheadRead, cancel: Cancellation) -> mpsc::Sender<(u64, Option<HistoryIndex>)> {
        let (sender, receiver) = mpsc::channel();
        self.settling = None;
        self.reading = Some(Reading { start: read.start, asked: read.rows, cancel, receiver });
        sender
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shovel_core::git::Commit;

    fn listing(rows: usize) -> HistoryIndex {
        let time = chrono::DateTime::parse_from_rfc3339("2026-01-02T03:04:05+00:00").unwrap();
        let commits = (0..rows)
            .map(|n| Commit {
                hash: format!("{:040x}", n + 1),
                parents: if n + 1 < rows { vec![format!("{:040x}", n + 2)] } else { vec![] },
                author: "A".into(),
                email: "a@example.invalid".into(),
                authored: time,
                committer: "A".into(),
                committer_email: "a@example.invalid".into(),
                committed: time,
                message: format!("Commit {n}"),
            })
            .collect::<Vec<_>>();
        HistoryIndex::from_commits(&commits, &[]).unwrap()
    }

    #[test]
    fn a_pending_commit_marks_its_head_row_until_a_listing_has_the_commit() {
        use crate::commit::pending::{self, MARKER, Pending};
        let mut rows = Rows::fixed(listing(5));
        let worktree = std::path::PathBuf::from("rows-pending-fixture");
        let head = rows.hash(0).unwrap();
        pending::begin(Pending::new(worktree.clone(), 1, head.clone(), "Next".into(), Default::default()));
        let marked = |rows: &mut Rows| rows.entries(0..5).iter().position(|e| e.references.iter().any(|r| r.name == MARKER));
        assert_eq!(marked(&mut rows), Some(0));
        // Git created it and this listing has it: the real row replaces the pending one.
        pending::created(&worktree, 1, &rows.hash(3).unwrap());
        assert_eq!(marked(&mut rows), None);
        assert!(pending::find(&worktree, &head).is_none());
    }

    #[test]
    fn a_view_resting_far_past_the_stream_reads_its_rows_once_and_cancels_when_it_moves() {
        let mut rows = Rows::new(listing(1000), 3, Cancellation::default());
        rows.streaming = true;
        rows.expected = Some(1_000_000);
        rows.first_rows = Some(Duration::from_millis(400));
        // The stream listed its 1000 rows in the first 700 ms.
        let start = rows.since.0;
        rows.since = (start, 0);
        let at = |ms: u64| start + Duration::from_millis(ms);
        // Near the stream, the stream gets there first: no read.
        assert!(rows.read_ahead(1500..1550, at(500)).is_none());
        assert!(rows.read_ahead(1500..1550, at(700)).is_none());
        // Far past it, a read starts only once the view has rested.
        let far = 500_000..500_050;
        assert!(rows.read_ahead(far.clone(), at(800)).is_none());
        assert!(rows.read_ahead(far.clone(), at(900)).is_none());
        let read = rows.read_ahead(far.clone(), at(1000)).expect("the view rested far past the stream");
        assert_eq!((read.start, read.rows, read.skip, read.generation), (far.start - ABOVE, AHEAD_ROWS, far.start - ABOVE, 3));
        let cancel = Cancellation::default();
        let sender = rows.reading_ahead(&read, cancel.clone());
        // Repaints while it runs, or after its rows arrived, start nothing.
        assert!(rows.read_ahead(far.clone(), at(2000)).is_none());
        let block = listing(AHEAD_ROWS);
        sender.send((3, Some(block))).unwrap();
        assert!(rows.read_ahead(far.clone(), at(3000)).is_none());
        let entry = rows.ahead_entry(far.start).unwrap();
        assert_eq!(entry.commit.subject(), format!("Commit {ABOVE}"));
        assert!(rows.ahead_entry(far.start - ABOVE - 1).is_none());
        // Moving away cancels the read in flight.
        assert!(rows.read_ahead(700_000..700_050, at(3100)).is_none());
        let read = rows.read_ahead(700_000..700_050, at(3300)).unwrap();
        let _sender = rows.reading_ahead(&read, cancel.clone());
        assert!(rows.read_ahead(900_000..900_050, at(3400)).is_none());
        assert!(cancel.is_cancelled());
    }
}
