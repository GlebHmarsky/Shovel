//! The rows one tab's History shows: one continuous list over the whole
//! history, filled by a background stream (see `shovel_core::history_stream`).
//! The list is sized for every row from the start, so the scrollbar reaches the
//! oldest commit at once; rows the stream has not reached yet draw as
//! placeholders and fill in as segments arrive. Only visible rows are drawn,
//! and the last drawn range is kept so an idle repaint does not rebuild it.
use super::*;
use shovel_core::{git::Commit, history_index::HistoryIndex};
use std::ops::Range;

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
    /// A first screen kept from a longer listing (an Idle tab): the list keeps
    /// the size `expected` it had, so the view stays at its own position and
    /// draws placeholders there until a read lists those rows again.
    held: bool,
    cancel: Cancellation,
    /// The drawn rows of the last range and the row count they were drawn at.
    drawn: Option<(Range<usize>, usize, Vec<Entry>)>,
}

impl Drop for Rows {
    // Rows replaced by a newer read stop the stream that was still filling them.
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Rows {
    /// Rows filled by the stream of read `stream` until `index` is complete;
    /// dropping them cancels that stream through `cancel`.
    pub fn new(index: HistoryIndex, stream: u64, cancel: Cancellation) -> Self {
        Self {
            streaming: !index.complete(),
            index,
            stream,
            failed: None,
            expected: None,
            held: false,
            cancel,
            drawn: None,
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
        self.position(hash).map(|row| self.index.commit(row))
    }

    /// The drawn rows of `range` (clamped to the rows read so far).
    pub fn entries(&mut self, range: Range<usize>) -> &[Entry] {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let current = self
            .drawn
            .as_ref()
            .is_some_and(|(drawn, len, _)| *drawn == range && *len == self.len());
        if !current {
            let entries = self.index.entries(range.clone());
            self.drawn = Some((range, self.len(), entries));
        }
        &self.drawn.as_ref().unwrap().2
    }

    /// Drops the drawn rows kept for repaints; the next draw builds them again.
    pub fn release_drawn(&mut self) {
        self.drawn = None;
    }

    pub fn append(&mut self, segment: HistoryIndex) {
        self.index.append(segment);
        self.drawn = None;
        if self.index.complete() {
            self.streaming = false;
        }
    }
    pub fn finish(&mut self, result: Result<(), String>) {
        self.streaming = false;
        match result {
            Ok(()) => self.index.set_complete(),
            Err(error) => self.failed = Some(error),
        }
    }
}
