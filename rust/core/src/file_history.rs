//! Immutable captured-tip file inspection. Reads never consult a newer HEAD,
//! change the index/worktree, run textconv, or fetch missing objects.
//!
//! History is one streamed `git log --first-parent --follow`: rows reach the
//! caller in batches while Git is still listing, so a view shows the newest
//! revisions at once and grows as older ones arrive.
use crate::{
    git::{self, Commit, Git},
    identity,
    operation::Error,
    process::{self, Cancellation, Lifetime},
    working::{self, Change, Context},
};
use chrono::{DateTime, Utc};
use std::{
    ffi::OsString,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Most revisions one history lists; older ones end the list with a marker.
/// A row past [`FULL_MESSAGES`] is a few hundred bytes, so the list stays
/// near 10 MiB at most.
pub const MAX_ROWS: usize = 20_000;
/// Rows that keep their whole message; deeper rows keep their subject and
/// read the rest on demand ([`Git::file_history_message`]).
pub const FULL_MESSAGES: usize = 1000;
/// Longest subject kept for a row past [`FULL_MESSAGES`], in bytes.
const SUBJECT_LIMIT: usize = 512;
/// The first batch is one screen, handed out as soon as it is read.
const FIRST_BATCH: usize = 200;
/// Later batches are handed out when this full or after [`BATCH_WAIT`].
const BATCH: usize = 2048;
const BATCH_WAIT: Duration = Duration::from_millis(100);
/// A hang guard only: following renames through a huge repository is slow.
const DEADLINE: Duration = Duration::from_secs(60 * 60);
#[derive(Clone, Debug)]
pub struct Entry {
    pub commit: Commit,
    /// The file's path at this revision; rows between renames share one.
    pub path: Arc<str>,
    pub code: char,
    pub original: Option<Arc<str>>,
}
/// How a history listing ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Every revision was listed.
    Complete,
    /// Only the newest [`MAX_ROWS`] revisions were listed.
    Capped,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLine {
    pub hash: String,
    pub author: String,
    pub email: String,
    pub date: DateTime<Utc>,
    pub number: usize,
    pub text: String,
    pub summary: String,
}
fn invalid() -> Error {
    Error::Code("GitErrorInvalidOutput")
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn scope(entry: &Change) -> &str {
    if entry.code == 'R' {
        entry.original.as_deref().unwrap_or(&entry.path)
    } else {
        &entry.path
    }
}
fn validate(context: &Context, entry: &Change, cancel: &Cancellation) -> Result<(), Error> {
    if cancel.is_cancelled() {
        return Err(Error::Code("ActionResultCancelled"));
    }
    if !context.entries.contains(entry) {
        return Err(Error::Code("CommitStale"));
    }
    working::path(&context.repository.worktree, &entry.path)?;
    working::path(&context.repository.worktree, scope(entry))?;
    if identity::read(&context.repository.worktree)? != context.repository.identity {
        return Err(Error::Code("ActionIdentityChanged"));
    }
    Ok(())
}
fn cancelled() -> Error {
    Error::Code("ActionResultCancelled")
}
/// Stops Git when the listing returns for any reason.
struct Stop(Cancellation);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
impl Git {
    /// Lists the file's revisions at the captured tip, newest first, handing
    /// them to `rows` in batches while Git is still listing. `cancel` stops Git.
    pub fn file_history(
        &self,
        context: &Context,
        entry: &Change,
        cancel: &Cancellation,
        mut rows: impl FnMut(Vec<Entry>),
    ) -> Result<End, Error> {
        validate(context, entry, cancel)?;
        let Some(head) = context.repository.head.as_deref() else {
            return Ok(End::Complete);
        };
        let relative = scope(entry);
        working::path(&context.repository.worktree, relative)?;
        let mut args = [
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "log",
            "--first-parent",
            "--follow",
            "--no-color",
            "--no-decorate",
            "--no-show-signature",
            "--no-notes",
            "--no-use-mailmap",
            "--name-status",
            "--no-ext-diff",
            "--no-textconv",
            "--encoding=UTF-8",
            "-z",
            "--format=tformat:%H%x00%P%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%B",
        ]
        .map(OsString::from)
        .to_vec();
        // One more than the cap tells a capped list from one exactly that long.
        args.extend([
            format!("--max-count={}", MAX_ROWS + 1).into(),
            head.into(),
            "--".into(),
            relative.into(),
        ]);
        let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(64);
        let mut request = self.request(&context.repository.worktree, args, Lifetime::Read, 1024 * 1024);
        // Holds a read slot only until the first output, like History's stream.
        request.stream = true;
        request.deadline = DEADLINE;
        let stop = Stop(Cancellation::default());
        let process_cancel = stop.0.clone();
        let callback: process::OutputCallback = Arc::new(move |error, bytes| {
            if !error {
                // Fails only after the listing returned; Git is being stopped then.
                let _ = sender.send(bytes.to_vec());
            }
        });
        let process = thread::Builder::new()
            .name("file history".into())
            .spawn(move || process::run(&request, &process_cancel, Some(callback)))
            .map_err(git::Error::from)?;
        let mut parser = Parser::new(relative, MAX_ROWS);
        let mut flushed = Instant::now();
        let mut first = true;
        let ended = loop {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let ended = match receiver.recv_timeout(Duration::from_millis(20)) {
                Ok(bytes) => {
                    parser.push(&bytes)?;
                    false
                }
                Err(mpsc::RecvTimeoutError::Timeout) => false,
                Err(mpsc::RecvTimeoutError::Disconnected) => true,
            };
            let ready = parser.out.len() >= if first { FIRST_BATCH } else { BATCH }
                || (!parser.out.is_empty() && flushed.elapsed() >= BATCH_WAIT);
            if ready && !ended {
                rows(std::mem::take(&mut parser.out));
                (first, flushed) = (false, Instant::now());
            }
            if ended || parser.capped {
                break ended;
            }
        };
        let capped = parser.capped;
        // A capped list stops Git: the one extra record is not needed. A list
        // whose output closed must not: Git closes its output before its
        // process ends, so a stop now could still turn its exit into Cancelled.
        if !ended {
            stop.0.cancel();
        }
        drop(receiver);
        let result = process.join().map_err(|_| std::io::Error::other("file history worker stopped"));
        if ended {
            git::require(result.map_err(git::Error::from)?.map_err(git::Error::from)?)?;
            parser.finish()?;
        }
        validate(context, entry, cancel)?;
        if !parser.out.is_empty() {
            rows(std::mem::take(&mut parser.out));
        }
        Ok(if capped { End::Capped } else { End::Complete })
    }
    /// The whole message of a row past [`FULL_MESSAGES`], read for its selection.
    pub fn file_history_message(&self, context: &Context, hash: &str, cancel: &Cancellation) -> Option<String> {
        self.history_commit(&context.repository, hash, cancel).map(|commit| commit.message)
    }
    pub fn file_blame(
        &self,
        context: &Context,
        entry: &Change,
        cancel: &Cancellation,
    ) -> Result<Vec<BlameLine>, Error> {
        validate(context, entry, cancel)?;
        let head = context
            .repository
            .head
            .as_deref()
            .ok_or(Error::Code("FileBlameNoHead"))?;
        let result = self.read(
            &context.repository.worktree,
            [
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "blame",
                // Each commit's header once: `--line-porcelain` repeats it on every line and
                // fills the read limit at about 12,000 lines.
                "--porcelain",
                "--no-textconv",
                "--encoding=UTF-8",
                "--root",
                head,
                "--",
                scope(entry),
            ],
            cancel,
            MAX_BYTES,
        )?;
        let lines = parse_blame(&result.stdout)?;
        validate(context, entry, cancel)?;
        Ok(lines)
    }
}
/// Turns `git log -z --name-status` output into rows as it arrives. A record
/// is its 9 format fields, then status and path fields until the next hash;
/// a row leaves `current` for `out` only once its status lines are complete.
struct Parser {
    buffer: Vec<u8>,
    /// First byte not yet consumed.
    start: usize,
    /// Ends of the complete fields after `start` (at most 9 are looked at).
    ends: Vec<usize>,
    scanned: usize,
    /// The path being followed; a rename switches it to the older name.
    relative: Arc<str>,
    current: Option<Entry>,
    /// Rows parsed so far, including `current`.
    count: usize,
    out: Vec<Entry>,
    /// Rows kept at most ([`MAX_ROWS`]); the next header sets `capped`.
    max_rows: usize,
    capped: bool,
}
impl Parser {
    fn new(relative: &str, max_rows: usize) -> Self {
        Self {
            buffer: Vec::new(),
            start: 0,
            ends: Vec::with_capacity(9),
            scanned: 0,
            relative: relative.into(),
            current: None,
            count: 0,
            out: Vec::new(),
            max_rows,
            capped: false,
        }
    }
    fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.capped {
            return Ok(());
        }
        self.buffer.extend_from_slice(bytes);
        self.parse()?;
        if self.buffer.len() - self.start > MAX_BYTES {
            return Err(Error::Code("GitErrorOutputLimit"));
        }
        if self.start >= 1024 * 1024 || self.start == self.buffer.len() {
            self.buffer.drain(..self.start);
            self.ends.iter_mut().for_each(|end| *end -= self.start);
            self.scanned -= self.start;
            self.start = 0;
        }
        Ok(())
    }
    /// Finds complete fields until `want` are known.
    fn scan(&mut self, want: usize) -> usize {
        while self.ends.len() < want {
            match self.buffer[self.scanned..].iter().position(|byte| *byte == 0) {
                Some(at) => {
                    self.ends.push(self.scanned + at);
                    self.scanned += at + 1;
                }
                None => {
                    self.scanned = self.buffer.len();
                    break;
                }
            }
        }
        self.ends.len()
    }
    fn field(&self, index: usize) -> Result<&str, Error> {
        let start = if index == 0 { self.start } else { self.ends[index - 1] + 1 };
        std::str::from_utf8(&self.buffer[start..self.ends[index]]).map_err(|_| invalid())
    }
    fn consume(&mut self, fields: usize) {
        self.start = self.ends[fields - 1] + 1;
        self.ends.drain(..fields);
    }
    fn parse(&mut self) -> Result<(), Error> {
        while !self.capped && self.scan(1) > 0 {
            let first = self.field(0)?;
            if self.current.is_none() || oid(first) {
                if self.scan(9) < 9 {
                    return Ok(());
                }
                if self.count == self.max_rows {
                    self.capped = true;
                    self.out.extend(self.current.take());
                    return Ok(());
                }
                let mut start = self.start;
                let ends = &self.ends;
                let buffer = &self.buffer;
                let fields: [&[u8]; 9] = std::array::from_fn(|index| {
                    let field = &buffer[start..ends[index]];
                    start = ends[index] + 1;
                    field
                });
                let full = self.count < FULL_MESSAGES;
                let mut commit = git::parse_record(fields, full)?;
                if !full && commit.message.len() > SUBJECT_LIMIT {
                    let mut end = SUBJECT_LIMIT;
                    while !commit.message.is_char_boundary(end) {
                        end -= 1;
                    }
                    commit.message.truncate(end);
                }
                self.consume(9);
                self.out.extend(self.current.take());
                self.current = Some(Entry { commit, path: self.relative.clone(), code: 'M', original: None });
                self.count += 1;
                continue;
            }
            let status = first.trim_start_matches('\n');
            if status.is_empty() {
                self.consume(1);
                continue;
            }
            let code = status.as_bytes()[0];
            if !b"MADRTCU".contains(&code) {
                return Err(invalid());
            }
            let pair = code == b'R' || code == b'C';
            let need = if pair { 3 } else { 2 };
            if self.scan(need) < need {
                return Ok(());
            }
            // A rename or copy names the source first, then the destination.
            let path = self.field(1)?;
            let destination = if pair { Some(self.field(2)?) } else { None };
            if path.is_empty() || destination.is_some_and(str::is_empty) {
                return Err(invalid());
            }
            let touches = *path == *self.relative;
            let source = destination.filter(|to| **to == *self.relative).map(|_| Arc::<str>::from(path));
            self.consume(need);
            let current = self.current.as_mut().ok_or_else(invalid)?;
            if touches || source.is_some() {
                current.code = code as char;
            }
            if let Some(source) = source {
                current.original = Some(source.clone());
                self.relative = source;
            }
        }
        Ok(())
    }
    /// Git closed its output: no partial field or record may remain.
    fn finish(&mut self) -> Result<(), Error> {
        if !self.capped && self.start != self.buffer.len() {
            return Err(invalid());
        }
        self.out.extend(self.current.take());
        Ok(())
    }
}
/// Parses `git blame --porcelain`: Git prints a commit's author and summary lines only the
/// first time the commit appears, so they are kept by hash for its later lines. Output that
/// repeats them on every line (`--line-porcelain`) parses the same.
pub fn parse_blame(bytes: &[u8]) -> Result<Vec<BlameLine>, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Code("GitErrorOutputLimit"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Code("FileBlameBinary"))?;
    if text.contains('\0') {
        return Err(Error::Code("FileBlameBinary"));
    }
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(invalid());
    }
    let mut lines = text.split_terminator('\n');
    let mut rows = vec![];
    // Author, email, time and summary of each commit seen so far.
    let mut commits = std::collections::HashMap::<&str, (&str, &str, i64, &str)>::new();
    while let Some(header) = lines.next() {
        let header = header.split(' ').collect::<Vec<_>>();
        if !(3..=4).contains(&header.len()) || !oid(header[0]) {
            return Err(invalid());
        }
        let number = header[2].parse::<usize>().map_err(|_| invalid())?;
        if number == 0
            || header[1].parse::<usize>().ok().filter(|n| *n > 0).is_none()
            || header
                .get(3)
                .is_some_and(|n| n.parse::<usize>().ok().filter(|n| *n > 0).is_none())
        {
            return Err(invalid());
        }
        let (mut author, mut email, mut seconds, mut summary) = (None, None, None, None);
        let mut content = None;
        for line in lines.by_ref() {
            if let Some(value) = line.strip_prefix('\t') {
                content = Some(value);
                break;
            }
            if let Some(value) = line.strip_prefix("author ") {
                author = Some(value);
            } else if let Some(value) = line.strip_prefix("author-mail ") {
                email = Some(value.trim_matches(['<', '>']));
            } else if let Some(value) = line.strip_prefix("author-time ") {
                seconds = Some(value.parse::<i64>().map_err(|_| invalid())?);
            } else if let Some(value) = line.strip_prefix("summary ") {
                summary = Some(value);
            }
        }
        let content = content.ok_or_else(invalid)?;
        if rows.len() >= 20000 || content.encode_utf16().count() + 1 > 16384 {
            return Err(Error::Code("GitErrorOutputLimit"));
        }
        let known = commits.get(header[0]);
        let (author, email, seconds, summary) = (
            author.or(known.map(|c| c.0)).ok_or_else(invalid)?,
            email.or(known.map(|c| c.1)).ok_or_else(invalid)?,
            seconds.or(known.map(|c| c.2)).ok_or_else(invalid)?,
            summary.or(known.map(|c| c.3)).ok_or_else(invalid)?,
        );
        commits.entry(header[0]).or_insert((author, email, seconds, summary));
        rows.push(BlameLine {
            hash: header[0].into(),
            author: author.into(),
            email: email.into(),
            date: DateTime::from_timestamp(seconds, 0).ok_or_else(invalid)?,
            number,
            text: content.into(),
            summary: summary.into(),
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(number: usize, status: &str) -> String {
        let date = "2024-01-01T00:00:00+00:00";
        format!("{number:040x}\0\0Author\0a@example.invalid\0{date}\0Committer\0c@example.invalid\0{date}\0subject {number}\n\nbody\0\n{status}")
    }
    /// Rows come out the same however Git's output is split, follow a rename to
    /// the older path, and stop at the cap without waiting for the rest.
    #[test]
    fn streamed_rows_follow_renames_across_any_split_and_stop_at_the_cap() {
        let output = [
            record(1, "R100\0old.txt\0new.txt\0"),
            record(2, "M\0old.txt\0"),
            record(3, "A\0old.txt\0"),
        ]
        .concat();
        let mut whole = Parser::new("new.txt", 10);
        whole.push(output.as_bytes()).unwrap();
        whole.finish().unwrap();
        let rows = |parser: &Parser| parser.out.iter().map(|e| (e.commit.subject().to_owned(), e.path.to_string(), e.code, e.original.as_deref().map(str::to_owned))).collect::<Vec<_>>();
        assert_eq!(
            rows(&whole),
            [
                ("subject 1".into(), "new.txt".into(), 'R', Some("old.txt".into())),
                ("subject 2".into(), "old.txt".into(), 'M', None),
                ("subject 3".into(), "old.txt".into(), 'A', None),
            ]
        );
        let mut split = Parser::new("new.txt", 2);
        for byte in output.as_bytes() {
            split.push(std::slice::from_ref(byte)).unwrap();
        }
        assert!(split.capped);
        split.finish().unwrap();
        assert_eq!(rows(&split), rows(&whole)[..2]);
        let mut truncated = Parser::new("new.txt", 10);
        truncated.push(&output.as_bytes()[..output.len() - 3]).unwrap();
        assert!(truncated.finish().is_err());
    }
}