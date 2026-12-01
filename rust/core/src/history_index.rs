//! The rows of one History listing in a compact, append-only form, so that a
//! whole repository (a million commits and more) can stay in memory while it is
//! listed. A row is a commit, or a stash shown above its base, in display order.
//!
//! Each row keeps its hash, parents, author, committer, dates and subject. The
//! whole message is kept only for the first [`FULL_MESSAGES`] rows; deeper rows
//! read it on demand. People are interned, hashes are packed bytes, and the
//! graph is not stored per row: every [`CHECKPOINT`] rows the open lanes are
//! saved, and the rows a view draws are replayed from the nearest checkpoint.
//!
//! A stream fills an index one [`Builder`] segment at a time; the owner appends
//! segments as they arrive. [`HistoryIndex::first_screen`] cuts an index down
//! to its first rows (for the startup cache or a tab that should give memory
//! back) and [`HistoryIndex::bytes`] estimates what it holds.
use crate::git::{Commit, Entry, Error, Reference};
use crate::graph::{self, Lanes, Placement, Row};
use chrono::{DateTime, FixedOffset, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;

/// Rows of the first screen: the first rows a read publishes and the rows the
/// startup cache keeps.
pub const FIRST_ROWS: usize = 200;
/// Rows that keep their whole commit message, for the details pane and the
/// interactive rebase editor without another read.
pub const FULL_MESSAGES: usize = 1000;
/// Rows between two saved graph states.
pub const CHECKPOINT: usize = 128;
/// Longest subject kept, in bytes; the details pane reads the whole message.
const SUBJECT_LIMIT: usize = 1024;

/// How the graph of a listing is drawn (see `history_filter`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    /// Real parents, with stashes beside their base when unfiltered.
    #[default]
    Lanes,
    /// Git's rewritten parents draw the lanes; rows keep their real parents.
    Rewritten,
    /// One column of unconnected dots.
    Dots,
}

/// Map keys are already uniformly distributed hash bytes.
#[derive(Default)]
struct KeyHasher(u64);
impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(*byte);
        }
    }
    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
    fn write_u32(&mut self, value: u32) {
        // Spread the bits: the map takes its slot tags from the top of the hash.
        self.0 = u64::from(value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}
/// Rows by the low half of their lane key: 8 bytes an entry. A row whose half
/// key another row holds (about n² / 2³³ of n rows) is searched linearly.
type KeyMap = HashMap<u32, u32, BuildHasherDefault<KeyHasher>>;
fn half(key: u64) -> u32 {
    key as u32
}
/// The row holding `hash` among rows indexed by `lookup` and `collisions`;
/// `row_hash` gives a row's whole hash, which every match is checked against.
fn find<'a>(lookup: &KeyMap, collisions: &[u32], hash: &[u8], row_hash: impl Fn(u32) -> &'a [u8]) -> Option<u32> {
    let matches = |row: &u32| row_hash(*row) == hash;
    lookup
        .get(&half(graph::key(hash)))
        .copied()
        .filter(matches)
        .or_else(|| collisions.iter().copied().find(matches))
}
/// Index `row` under its half key; a row whose half key is taken goes to `collisions`.
fn remember(lookup: &mut KeyMap, collisions: &mut Vec<u32>, hash: &[u8], row: u32) {
    use std::collections::hash_map::Entry as Slot;
    match lookup.entry(half(graph::key(hash))) {
        Slot::Vacant(slot) => {
            slot.insert(row);
        }
        Slot::Occupied(slot) if *slot.get() != row => collisions.push(row),
        Slot::Occupied(_) => {}
    }
}

const STASH: u8 = 1;
const FIRST: u8 = 2;
const SHARED: u8 = 4;
const VERTICAL: u8 = 8;
const BASE: u8 = 16;

fn encode(placement: Placement) -> u8 {
    match placement {
        Placement::Commit { stashes, vertical_stash } => {
            (if stashes > 0 { BASE } else { 0 })
                | (if stashes > 1 { SHARED } else { 0 })
                | (if vertical_stash { VERTICAL } else { 0 })
        }
        Placement::Stash { first, shared, vertical } => {
            STASH
                | (if first { FIRST } else { 0 })
                | (if shared { SHARED } else { 0 })
                | (if vertical { VERTICAL } else { 0 })
        }
    }
}
fn decode(bits: u8) -> Placement {
    if bits & STASH != 0 {
        Placement::Stash {
            first: bits & FIRST != 0,
            shared: bits & SHARED != 0,
            vertical: bits & VERTICAL != 0,
        }
    } else {
        Placement::Commit {
            stashes: if bits & BASE == 0 { 0 } else if bits & SHARED != 0 { 2 } else { 1 },
            vertical_stash: bits & VERTICAL != 0,
        }
    }
}

fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    let text = text.as_bytes();
    if text.is_empty() || !text.len().is_multiple_of(2) || text.len() > 128 {
        return Err(Error::Invalid);
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8).ok_or(Error::Invalid);
    text.chunks(2).map(|pair| Ok(digit(pair[0])? << 4 | digit(pair[1])?)).collect()
}
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[usize::from(byte >> 4)] as char);
        text.push(DIGITS[usize::from(byte & 15)] as char);
    }
    text
}
fn offset(len: usize) -> Result<u32, Error> {
    u32::try_from(len).map_err(|_| Error::Limit)
}
fn zone(time: &DateTime<FixedOffset>) -> i16 {
    (time.offset().local_minus_utc() / 60) as i16
}
fn time(seconds: i64, zone: i16) -> DateTime<FixedOffset> {
    let offset = FixedOffset::east_opt(i32::from(zone) * 60).unwrap_or(FixedOffset::east_opt(0).unwrap());
    offset
        .timestamp_opt(seconds, 0)
        .single()
        .unwrap_or_else(|| offset.timestamp_opt(0, 0).unwrap())
}
fn subject(message: &str) -> &str {
    let line = message.lines().next().unwrap_or("");
    let mut end = line.len().min(SUBJECT_LIMIT);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HistoryIndex {
    layout: Layout,
    /// Display position of the first row: zero, except for a stream segment.
    start: usize,
    /// Bytes per hash (20 for SHA-1, 32 for SHA-256); 0 before the first row.
    hash_len: usize,
    hashes: Vec<u8>,
    parent_end: Vec<u32>,
    parents: Vec<u8>,
    /// Rewritten parents per row; only a [`Layout::Rewritten`] listing has them.
    lane_end: Vec<u32>,
    lane_parents: Vec<u8>,
    people: Vec<(String, String)>,
    authors: Vec<u32>,
    committers: Vec<u32>,
    authored: Vec<i64>,
    authored_zone: Vec<i16>,
    committed: Vec<i64>,
    committed_zone: Vec<i16>,
    subject_end: Vec<u32>,
    subjects: String,
    /// Whole messages of the rows before [`FULL_MESSAGES`].
    messages: Vec<String>,
    placements: Vec<u8>,
    /// Lanes before each display row that is a multiple of [`CHECKPOINT`].
    checkpoints: Vec<Lanes>,
    /// Widest graph row of each checkpoint block.
    widths: Vec<u8>,
    /// The listing's refs, ordered by hash.
    references: Vec<Reference>,
    complete: bool,
    #[serde(skip)]
    lookup: KeyMap,
    /// Rows whose lookup key another row already holds.
    #[serde(skip)]
    collisions: Vec<u32>,
    #[serde(skip)]
    person_ids: HashMap<(String, String), u32>,
}

impl HistoryIndex {
    pub(crate) fn new(layout: Layout, references: &[Reference]) -> Self {
        let mut references = references.to_vec();
        references.sort_by(|a, b| a.hash.cmp(&b.hash));
        Self { layout, references, ..Self::default() }
    }
    /// A whole listing of commits already in display order, drawn with their
    /// real parents and no stashes.
    pub fn from_commits(commits: &[Commit], references: &[Reference]) -> Result<Self, Error> {
        let mut builder = Builder::new(Layout::Lanes, references, &[]);
        for commit in commits {
            builder.push(commit.clone(), None)?;
        }
        let mut rows = builder.take();
        rows.complete = true;
        Ok(rows)
    }
    fn segment(&self, start: usize) -> Self {
        Self { layout: self.layout, start, hash_len: self.hash_len, ..Self::default() }
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }
    pub fn len(&self) -> usize {
        self.placements.len()
    }
    pub fn is_empty(&self) -> bool {
        self.placements.is_empty()
    }
    /// Every row of the listing is here; a stream has finished.
    pub fn complete(&self) -> bool {
        self.complete
    }
    /// Mark the listing whole and give back the spare capacity it grew with.
    pub fn set_complete(&mut self) {
        self.complete = true;
        self.hashes.shrink_to_fit();
        self.parent_end.shrink_to_fit();
        self.parents.shrink_to_fit();
        self.lane_end.shrink_to_fit();
        self.lane_parents.shrink_to_fit();
        self.authors.shrink_to_fit();
        self.committers.shrink_to_fit();
        self.authored.shrink_to_fit();
        self.authored_zone.shrink_to_fit();
        self.committed.shrink_to_fit();
        self.committed_zone.shrink_to_fit();
        self.subject_end.shrink_to_fit();
        self.subjects.shrink_to_fit();
        self.placements.shrink_to_fit();
        self.checkpoints.shrink_to_fit();
        self.widths.shrink_to_fit();
        self.lookup.shrink_to_fit();
    }
    pub fn references(&self) -> &[Reference] {
        &self.references
    }

    fn hash_bytes(&self, row: usize) -> &[u8] {
        &self.hashes[row * self.hash_len..(row + 1) * self.hash_len]
    }
    pub fn hash(&self, row: usize) -> String {
        hex(self.hash_bytes(row))
    }
    fn range(ends: &[u32], row: usize) -> Range<usize> {
        let start = if row == 0 { 0 } else { ends[row - 1] as usize };
        start..ends[row] as usize
    }
    fn parent_hashes(&self, row: usize) -> impl Iterator<Item = &[u8]> {
        self.parents[Self::range(&self.parent_end, row)].chunks(self.hash_len.max(1))
    }
    pub fn is_stash(&self, row: usize) -> bool {
        self.placements[row] & STASH != 0
    }
    pub fn subject(&self, row: usize) -> &str {
        &self.subjects[Self::range(&self.subject_end, row)]
    }
    /// The row's whole message is kept (see [`FULL_MESSAGES`]).
    pub fn has_message(&self, row: usize) -> bool {
        row < self.messages.len()
    }
    pub fn author(&self, row: usize) -> (&str, &str) {
        let (name, email) = &self.people[self.authors[row] as usize];
        (name, email)
    }

    /// The row's commit. Past [`FULL_MESSAGES`] its message is only the subject.
    pub fn commit(&self, row: usize) -> Commit {
        let (author, email) = &self.people[self.authors[row] as usize];
        let (committer, committer_email) = &self.people[self.committers[row] as usize];
        Commit {
            hash: self.hash(row),
            parents: self.parent_hashes(row).map(hex).collect(),
            author: author.clone(),
            email: email.clone(),
            authored: time(self.authored[row], self.authored_zone[row]),
            committer: committer.clone(),
            committer_email: committer_email.clone(),
            committed: time(self.committed[row], self.committed_zone[row]),
            message: self.messages.get(row).cloned().unwrap_or_else(|| self.subject(row).to_owned()),
        }
    }

    /// The refs a row shows: a stash row its `stash@{n}`, a commit the others.
    pub fn references_of(&self, row: usize) -> Vec<Reference> {
        let hash = self.hash(row);
        let stash = self.is_stash(row);
        let start = self.references.partition_point(|r| r.hash < hash);
        self.references[start..]
            .iter()
            .take_while(|r| r.hash == hash)
            .filter(|r| r.name.starts_with("stash@{") == stash)
            .cloned()
            .collect()
    }

    /// The row showing `hash` (a stash row for a stash), if it was read.
    pub fn position(&self, hash: &str) -> Option<usize> {
        let bytes = unhex(hash).ok()?;
        if bytes.len() != self.hash_len {
            return None;
        }
        find(&self.lookup, &self.collisions, &bytes, |row| self.hash_bytes(row as usize)).map(|row| row as usize)
    }

    fn graph_parents(&self, row: usize) -> Vec<&[u8]> {
        if self.layout == Layout::Rewritten {
            return self.lane_parents[Self::range(&self.lane_end, row)].chunks(self.hash_len.max(1)).collect();
        }
        let parents = self.parent_hashes(row);
        if self.is_stash(row) { parents.take(1).collect() } else { parents.collect() }
    }

    /// Graph rows for `range`, replayed from the checkpoint before it.
    pub fn graph(&self, range: Range<usize>) -> Vec<Row> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let dot = |row: usize| Row {
            node: 0,
            color: 0,
            width: 1,
            is_merge: self.parent_end[row] - if row == 0 { 0 } else { self.parent_end[row - 1] }
                > self.hash_len as u32,
            stash_link: None,
            lines: Vec::new(),
        };
        if self.layout == Layout::Dots || self.start != 0 {
            return range.map(dot).collect();
        }
        let block = (range.start / CHECKPOINT).min(self.checkpoints.len().saturating_sub(1));
        let mut lanes = self.checkpoints.get(block).cloned().unwrap_or_default();
        let mut rows = Vec::with_capacity(range.len());
        for row in block * CHECKPOINT..range.end {
            let placement = decode(self.placements[row]);
            let drawn = lanes.step(self.hash_bytes(row), &self.graph_parents(row), placement, row >= range.start);
            if row >= range.start {
                rows.push(drawn.unwrap_or_else(|_| dot(row)));
            }
        }
        rows
    }

    /// The rows of `range` with commit, graph and refs, as History draws them.
    pub fn entries(&self, range: Range<usize>) -> Vec<Entry> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        self.graph(range.clone())
            .into_iter()
            .zip(range)
            .map(|(graph, row)| Entry { commit: self.commit(row), graph, references: self.references_of(row) })
            .collect()
    }
    pub fn entry(&self, row: usize) -> Option<Entry> {
        self.entries(row..row + 1).pop()
    }

    /// Lanes the graph column needs around `range` (two at least).
    pub fn width(&self, range: Range<usize>) -> usize {
        let first = (range.start / CHECKPOINT).saturating_sub(1);
        let last = range.end.div_ceil(CHECKPOINT) + 1;
        self.widths
            .get(first.min(self.widths.len())..last.min(self.widths.len()))
            .and_then(|widths| widths.iter().max())
            .map_or(1, |width| usize::from(*width))
            .max(2)
    }

    /// Approximate heap and inline bytes held, for memory budgets.
    pub fn bytes(&self) -> usize {
        let vector = |capacity: usize, size: usize| capacity * size;
        std::mem::size_of::<Self>()
            + self.hashes.capacity()
            + self.parents.capacity()
            + self.lane_parents.capacity()
            + vector(self.parent_end.capacity() + self.lane_end.capacity() + self.subject_end.capacity(), 4)
            + vector(self.authors.capacity() + self.committers.capacity(), 4)
            + vector(self.authored.capacity() + self.committed.capacity(), 8)
            + vector(self.authored_zone.capacity() + self.committed_zone.capacity(), 2)
            + self.subjects.capacity()
            + self.messages.iter().map(|m| m.capacity() + 24).sum::<usize>()
            + self.placements.capacity()
            + self.widths.capacity()
            + self.checkpoints.iter().map(Lanes::bytes).sum::<usize>()
            + self.people.iter().map(|(n, e)| 2 * (n.capacity() + e.capacity()) + 96).sum::<usize>()
            + self.references.iter().map(|r| 96 + r.name.capacity() + r.hash.capacity()).sum::<usize>()
            // A map entry is 8 bytes and a control byte; capacity counts the spare slots.
            + self.lookup.capacity() * 9
            + self.collisions.capacity() * 4
    }

    /// Only the first `rows` rows, as the first screen of this listing: for the
    /// startup cache, or to give a background tab's memory back. The result is
    /// incomplete unless this index already had no more rows.
    pub fn first_screen(&self, rows: usize) -> Self {
        let rows = rows.min(self.len());
        let mut first = self.segment(0);
        first.complete = self.complete && rows == self.len();
        for row in 0..rows {
            first.copy_row(self, row);
        }
        first.checkpoints = self.checkpoints[..rows.div_ceil(CHECKPOINT).min(self.checkpoints.len())].to_vec();
        if first.checkpoints.is_empty() {
            first.checkpoints.push(Lanes::default());
        }
        first.widths = self.widths[..rows.div_ceil(CHECKPOINT).min(self.widths.len())].to_vec();
        let kept = (0..rows).map(|row| self.hash(row)).collect::<HashSet<_>>();
        first.references = self.references.iter().filter(|r| kept.contains(&r.hash)).cloned().collect();
        first.reindex();
        first
    }

    fn intern(&mut self, name: &str, email: &str) -> u32 {
        let key = (name.to_owned(), email.to_owned());
        if let Some(id) = self.person_ids.get(&key) {
            return *id;
        }
        let id = self.people.len() as u32;
        self.people.push(key.clone());
        self.person_ids.insert(key, id);
        id
    }
    fn remember(&mut self, row: usize) {
        let hash = &self.hashes[row * self.hash_len..(row + 1) * self.hash_len];
        remember(&mut self.lookup, &mut self.collisions, hash, row as u32);
    }

    /// Append one row copied from another listing with the same hash width.
    fn copy_row(&mut self, from: &Self, row: usize) {
        self.hash_len = from.hash_len;
        self.hashes.extend_from_slice(from.hash_bytes(row));
        self.parents.extend_from_slice(&from.parents[Self::range(&from.parent_end, row)]);
        self.parent_end.push(self.parents.len() as u32);
        if from.layout == Layout::Rewritten {
            self.lane_parents.extend_from_slice(&from.lane_parents[Self::range(&from.lane_end, row)]);
            self.lane_end.push(self.lane_parents.len() as u32);
        }
        let (name, email) = &from.people[from.authors[row] as usize];
        let author = self.intern(name, email);
        let (name, email) = &from.people[from.committers[row] as usize];
        let committer = self.intern(name, email);
        self.authors.push(author);
        self.committers.push(committer);
        self.authored.push(from.authored[row]);
        self.authored_zone.push(from.authored_zone[row]);
        self.committed.push(from.committed[row]);
        self.committed_zone.push(from.committed_zone[row]);
        self.subjects.push_str(from.subject(row));
        self.subject_end.push(self.subjects.len() as u32);
        if let Some(message) = from.messages.get(row) {
            self.messages.push(message.clone());
        }
        self.placements.push(from.placements[row]);
        self.remember(self.len() - 1);
    }

    /// Add one row. `lanes` are the rewritten parents of a Rewritten listing.
    fn push(&mut self, commit: &Commit, hash: &[u8], placement: Placement, lanes: Option<&[String]>) -> Result<(), Error> {
        if self.hash_len == 0 {
            self.hash_len = hash.len();
        }
        if hash.len() != self.hash_len {
            return Err(Error::Invalid);
        }
        let row_parents = commit.parents.iter().map(|p| unhex(p)).collect::<Result<Vec<_>, _>>()?;
        let row_lanes = match (self.layout, lanes) {
            (Layout::Rewritten, Some(lanes)) => lanes.iter().map(|p| unhex(p)).collect::<Result<Vec<_>, _>>()?,
            (Layout::Rewritten, None) => row_parents.clone(),
            _ => Vec::new(),
        };
        if row_parents.iter().chain(&row_lanes).any(|p| p.len() != self.hash_len) {
            return Err(Error::Invalid);
        }
        self.hashes.extend_from_slice(hash);
        for parent in &row_parents {
            self.parents.extend_from_slice(parent);
        }
        self.parent_end.push(offset(self.parents.len())?);
        if self.layout == Layout::Rewritten {
            for parent in &row_lanes {
                self.lane_parents.extend_from_slice(parent);
            }
            self.lane_end.push(offset(self.lane_parents.len())?);
        }
        let author = self.intern(&commit.author, &commit.email);
        let committer = self.intern(&commit.committer, &commit.committer_email);
        self.authors.push(author);
        self.committers.push(committer);
        self.authored.push(commit.authored.timestamp());
        self.authored_zone.push(zone(&commit.authored));
        self.committed.push(commit.committed.timestamp());
        self.committed_zone.push(zone(&commit.committed));
        self.subjects.push_str(subject(&commit.message));
        self.subject_end.push(offset(self.subjects.len())?);
        if self.start + self.len() < FULL_MESSAGES && self.messages.len() == self.len() {
            self.messages.push(commit.message.clone());
        }
        self.placements.push(encode(placement));
        self.remember(self.len() - 1);
        Ok(())
    }

    fn note_width(&mut self, display_row: usize, width: usize) {
        let block = display_row / CHECKPOINT - self.start / CHECKPOINT;
        let width = width.min(usize::from(u8::MAX)) as u8;
        match self.widths.get_mut(block) {
            Some(widest) => *widest = (*widest).max(width),
            None => self.widths.push(width),
        }
    }

    /// Add a stream segment that starts where these rows end.
    pub fn append(&mut self, segment: HistoryIndex) {
        assert_eq!(segment.start, self.start + self.len(), "segments arrive in order");
        assert_eq!(self.start, 0, "only a whole listing grows");
        if self.is_empty() && self.checkpoints.is_empty() {
            // The first segment of a stream is a whole listing of its own rows.
            *self = segment;
            return;
        }
        if self.hash_len == 0 {
            self.hash_len = segment.hash_len;
        }
        if segment.hash_len != self.hash_len && !segment.is_empty() {
            return;
        }
        let first = self.len();
        let parents = self.parents.len() as u32;
        let lanes = self.lane_parents.len() as u32;
        let subjects = self.subjects.len() as u32;
        let people = segment
            .people
            .iter()
            .map(|(name, email)| self.intern(name, email))
            .collect::<Vec<_>>();
        self.hashes.extend_from_slice(&segment.hashes);
        self.parents.extend_from_slice(&segment.parents);
        self.parent_end.extend(segment.parent_end.iter().map(|end| end + parents));
        self.lane_parents.extend_from_slice(&segment.lane_parents);
        self.lane_end.extend(segment.lane_end.iter().map(|end| end + lanes));
        self.authors.extend(segment.authors.iter().map(|id| people[*id as usize]));
        self.committers.extend(segment.committers.iter().map(|id| people[*id as usize]));
        self.authored.extend_from_slice(&segment.authored);
        self.authored_zone.extend_from_slice(&segment.authored_zone);
        self.committed.extend_from_slice(&segment.committed);
        self.committed_zone.extend_from_slice(&segment.committed_zone);
        self.subjects.push_str(&segment.subjects);
        self.subject_end.extend(segment.subject_end.iter().map(|end| end + subjects));
        if self.messages.len() == first {
            self.messages.extend(segment.messages);
        }
        self.placements.extend_from_slice(&segment.placements);
        self.checkpoints.extend(segment.checkpoints);
        let first_block = segment.start / CHECKPOINT;
        for (index, width) in segment.widths.into_iter().enumerate() {
            match self.widths.get_mut(first_block + index) {
                Some(widest) => *widest = (*widest).max(width),
                None => self.widths.push(width),
            }
        }
        for row in first..self.len() {
            self.remember(row);
        }
        if segment.complete {
            self.set_complete();
        }
    }

    /// Rebuild the lookups a stored index does not keep. Call after reading
    /// one from disk, once [`Self::check`] has accepted it.
    pub fn reindex(&mut self) {
        self.lookup.clear();
        self.collisions.clear();
        self.person_ids = self.people.iter().enumerate().map(|(id, person)| (person.clone(), id as u32)).collect();
        for row in 0..self.len() {
            self.remember(row);
        }
    }

    /// The arrays agree with each other, so that no row access can panic.
    pub fn check(&self) -> bool {
        let rows = self.len();
        let ends = |ends: &[u32], bytes: usize, unit: usize| {
            ends.len() == rows
                && ends.windows(2).all(|pair| pair[0] <= pair[1])
                && ends.last().is_none_or(|end| *end as usize == bytes)
                && ends.iter().all(|end| unit == 0 || (*end as usize).is_multiple_of(unit))
        };
        let unit = self.hash_len;
        self.start == 0
            && (unit != 0 || rows == 0)
            && unit <= 64
            && self.hashes.len() == rows * unit
            && ends(&self.parent_end, self.parents.len(), unit.max(1))
            && (self.layout != Layout::Rewritten || ends(&self.lane_end, self.lane_parents.len(), unit.max(1)))
            && ends(&self.subject_end, self.subjects.len(), 0)
            && self.subject_end.iter().all(|end| self.subjects.is_char_boundary(*end as usize))
            && [self.authors.len(), self.committers.len(), self.authored.len(), self.committed.len()]
                .iter()
                .all(|len| *len == rows)
            && self.authored_zone.len() == rows
            && self.committed_zone.len() == rows
            && self.authors.iter().chain(&self.committers).all(|id| (*id as usize) < self.people.len())
            && self.messages.len() <= rows
            && self.checkpoints.len() == rows.div_ceil(CHECKPOINT).max(1)
            && self.checkpoints.iter().all(Lanes::valid)
            && self.widths.len() <= self.checkpoints.len()
    }
}

/// The whole hashes of a stream's rows so far, looked up by their first bytes.
/// The [`Builder`] keeps them while it streams: 20 bytes a row (32 for SHA-256)
/// besides the lookup, given back when the stream ends.
#[derive(Default)]
struct Listed {
    hashes: Vec<u8>,
    hash_len: usize,
    lookup: KeyMap,
    collisions: Vec<u32>,
}
impl Listed {
    fn hash(&self, row: u32) -> &[u8] {
        let row = row as usize;
        &self.hashes[row * self.hash_len..(row + 1) * self.hash_len]
    }
    fn contains(&self, hash: &[u8]) -> bool {
        hash.len() == self.hash_len && find(&self.lookup, &self.collisions, hash, |row| self.hash(row)).is_some()
    }
    /// Add a hash; `false` when it is already here.
    fn insert(&mut self, hash: &[u8]) -> Result<bool, Error> {
        if self.hash_len == 0 {
            self.hash_len = hash.len();
        }
        if hash.len() != self.hash_len {
            return Err(Error::Invalid);
        }
        if self.contains(hash) {
            return Ok(false);
        }
        let row = offset(self.hashes.len() / self.hash_len)?;
        self.hashes.extend_from_slice(hash);
        remember(&mut self.lookup, &mut self.collisions, hash, row);
        Ok(true)
    }
}

/// Places a stream's commits as rows: stashes above their base, graph lanes
/// advanced and checkpointed, topology checked. Rows go into a segment that the
/// stream hands out with [`Builder::take`].
pub(crate) struct Builder {
    segment: HistoryIndex,
    lanes: Lanes,
    /// The rows so far, to refuse a commit listed twice or a parent listed before its child.
    seen: Listed,
    raw: usize,
    stashes: Vec<Commit>,
    /// Stashes by the hash of their base commit.
    bases: HashMap<String, Vec<usize>>,
    tips: HashSet<String>,
    /// Stash tips that were listed as ordinary commits; not shown again as stashes.
    ordinary: HashSet<String>,
}
impl Builder {
    /// `stashes` are listed beside their base; only unfiltered History has them.
    pub(crate) fn new(layout: Layout, references: &[Reference], stashes: &[Commit]) -> Self {
        let stashes = if layout == Layout::Lanes { stashes.to_vec() } else { Vec::new() };
        let mut bases: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, stash) in stashes.iter().enumerate() {
            if (2..=3).contains(&stash.parents.len()) {
                bases.entry(stash.parents[0].clone()).or_default().push(index);
            }
        }
        let tips = stashes.iter().map(|stash| stash.hash.clone()).collect();
        let mut segment = HistoryIndex::new(layout, references);
        segment.checkpoints.push(Lanes::default());
        Self { segment, lanes: Lanes::default(), seen: Listed::default(), raw: 0, stashes, bases, tips, ordinary: HashSet::new() }
    }
    /// Rows placed so far, including those already taken.
    pub(crate) fn rows(&self) -> usize {
        self.segment.start + self.segment.len()
    }
    pub(crate) fn pending(&self) -> usize {
        self.segment.len()
    }
    /// Commits read so far.
    pub(crate) fn commits(&self) -> usize {
        self.raw
    }

    pub(crate) fn push(&mut self, commit: Commit, lanes: Option<&[String]>) -> Result<(), Error> {
        let stashes = self
            .bases
            .get(&commit.hash)
            .map(|indices| {
                indices
                    .iter()
                    .map(|index| &self.stashes[*index])
                    .filter(|stash| !self.ordinary.contains(&stash.hash))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let count = stashes.len();
        let vertical = self.raw == 0 && count == 1;
        for (index, stash) in stashes.iter().enumerate() {
            self.place(stash, Placement::Stash { first: index == 0, shared: count > 1, vertical }, None)?;
        }
        self.place(&commit, Placement::Commit { stashes: count, vertical_stash: vertical }, lanes)?;
        if self.tips.contains(&commit.hash) {
            self.ordinary.insert(commit.hash);
        }
        self.raw += 1;
        Ok(())
    }

    fn place(&mut self, commit: &Commit, placement: Placement, lanes: Option<&[String]>) -> Result<(), Error> {
        let row = self.rows();
        if row.is_multiple_of(CHECKPOINT) && row != 0 {
            self.segment.checkpoints.push(self.lanes.clone());
        }
        let hash = unhex(&commit.hash)?;
        let width = if self.segment.layout == Layout::Dots {
            1
        } else {
            let graph_parents = match placement {
                Placement::Stash { .. } => commit.parents.iter().take(1).map(String::as_str).collect::<Vec<_>>(),
                Placement::Commit { .. } => lanes
                    .unwrap_or(commit.parents.as_slice())
                    .iter()
                    .map(String::as_str)
                    .collect(),
            };
            let graph_parents = graph_parents.into_iter().map(unhex).collect::<Result<Vec<_>, _>>()?;
            let graph_parents = graph_parents.iter().map(Vec::as_slice).collect::<Vec<_>>();
            if !self.seen.insert(&hash)? || graph_parents.iter().any(|p| self.seen.contains(p)) {
                return Err(graph::GraphError::InvalidTopology.into());
            }
            self.lanes.step(&hash, &graph_parents, placement, false)?.width
        };
        self.segment.push(commit, &hash, placement, lanes)?;
        self.segment.note_width(row, width);
        Ok(())
    }

    /// The rows placed since the last call, as a segment to append.
    pub(crate) fn take(&mut self) -> HistoryIndex {
        let next = self.segment.segment(self.rows());
        std::mem::replace(&mut self.segment, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(id: u16) -> String {
        let mut bytes = [7; 20];
        bytes[..2].copy_from_slice(&id.to_be_bytes());
        hex(&bytes)
    }
    fn commit(hash: u16, parents: &[u16], author: &str, message: &str) -> Commit {
        let time = DateTime::parse_from_rfc3339("2026-01-02T03:04:05+02:00").unwrap();
        Commit {
            hash: id(hash),
            parents: parents.iter().map(|p| id(*p)).collect(),
            author: author.into(),
            email: format!("{author}@example.invalid"),
            authored: time,
            committer: "C".into(),
            committer_email: "c@example.invalid".into(),
            committed: time,
            message: message.into(),
        }
    }

    #[test]
    fn segments_append_into_rows_that_match_one_build_and_cut_to_a_first_screen() {
        // A long first-parent chain with a side branch merged every tenth commit.
        let mut commits = Vec::new();
        for n in (1..=250u16).rev() {
            let parents = match n {
                1 => vec![],
                n if n % 10 == 0 => vec![n - 1, 1000 + n],
                n => vec![n - 1],
            };
            commits.push(commit(n, &parents, if n % 2 == 0 { "Ann" } else { "Bo" }, &format!("Commit {n}\n\nBody")));
            if n % 10 == 0 {
                commits.push(commit(1000 + n, &[n - 2], "Side", "Side work"));
            }
        }
        let tip = Reference { name: "refs/heads/main".into(), hash: commits[0].hash.clone(), upstream: None, date: 0 };
        let mut whole = Builder::new(Layout::Lanes, std::slice::from_ref(&tip), &[]);
        let mut streamed = Builder::new(Layout::Lanes, std::slice::from_ref(&tip), &[]);
        let mut index = HistoryIndex::default();
        for (n, commit) in commits.iter().enumerate() {
            whole.push(commit.clone(), None).unwrap();
            streamed.push(commit.clone(), None).unwrap();
            if n % 37 == 36 {
                index.append(streamed.take());
            }
        }
        index.append(streamed.take());
        let whole = whole.take();
        assert_eq!(index.len(), commits.len());
        assert!(index.check() && whole.check());
        assert_eq!(index.entries(0..index.len()).len(), index.len());
        let middle = 150..170;
        let rows = |index: &HistoryIndex| index.entries(middle.clone()).into_iter().map(|e| (e.commit.hash, e.graph)).collect::<Vec<_>>();
        assert_eq!(rows(&index), rows(&whole));
        assert_eq!(index.people.len(), 4);
        let side = commits.iter().position(|c| c.subject() == "Side work").unwrap();
        assert_eq!(index.position(&commits[side].hash), Some(side));
        assert_eq!(index.position(&id(999)), None);
        assert_eq!(index.commit(0).message, "Commit 250\n\nBody");
        assert_eq!(index.entry(0).unwrap().references.len(), 1);
        assert!(index.width(0..index.len()) >= 2);

        let first = index.first_screen(FIRST_ROWS);
        assert!(first.check() && !first.complete());
        assert_eq!(first.len(), FIRST_ROWS);
        assert_eq!(format!("{:?}", first.entries(120..140)), format!("{:?}", index.entries(120..140)));
        assert!(first.bytes() < index.bytes());
        let stored: HistoryIndex = serde_json::from_slice(&serde_json::to_vec(&first).unwrap()).unwrap();
        let mut stored = stored;
        assert!(stored.check());
        stored.reindex();
        assert_eq!(stored.position(&commits[3].hash), Some(3));
    }

    #[test]
    fn commits_whose_hashes_share_eight_bytes_keep_their_own_lanes() {
        // A merge of two commits whose hashes differ only in their last byte,
        // and the same history with hashes that differ from the first byte.
        let history = |left: &str, right: &str| {
            let mut commits = vec![commit(1, &[], "A", "merge"), commit(2, &[], "A", "left"), commit(3, &[], "A", "right"), commit(4, &[], "A", "base")];
            commits[1].hash = left.to_owned();
            commits[2].hash = right.to_owned();
            commits[0].parents = vec![left.to_owned(), right.to_owned()];
            commits[1].parents = vec![commits[3].hash.clone()];
            commits[2].parents = vec![commits[3].hash.clone()];
            HistoryIndex::from_commits(&commits, &[]).unwrap()
        };
        let shared = "ab".repeat(8);
        let (left, right) = (format!("{shared}{}01", "0".repeat(22)), format!("{shared}{}02", "0".repeat(22)));
        assert_eq!(graph::key(&unhex(&left).unwrap()), graph::key(&unhex(&right).unwrap()));
        let colliding = history(&left, &right);
        let distinct = history(&id(2), &id(3));
        let graph = |index: &HistoryIndex| format!("{:?}", index.graph(0..4));
        assert_eq!(graph(&colliding), graph(&distinct));
        assert!(colliding.graph(0..1)[0].is_merge);
        assert_eq!((colliding.position(&left), colliding.position(&right)), (Some(1), Some(2)));
        // Listing the same commit twice is still refused.
        let mut builder = Builder::new(Layout::Lanes, &[], &[]);
        let mut twice = commit(5, &[], "A", "twice");
        twice.hash = left.clone();
        builder.push(twice.clone(), None).unwrap();
        assert!(builder.push(twice, None).is_err());
    }
}
