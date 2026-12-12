//! Working-copy reads and native index/commit mutations with captured-state
//! validation. All filesystem/Git calls belong on a repository worker.
use crate::{
    git::{self, Git, Snapshot},
    identity,
    index_file::ListingStamps,
    process::{self, Cancellation, Lifetime, OutputCallback},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::Read,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::*, System::Threading::*};
mod amend;
pub use amend::AmendView;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Group {
    Conflicted,
    Staged,
    Unstaged,
    Untracked,
    Ignored,
}
impl Group {
    pub fn can_stage(self) -> bool {
        matches!(self, Self::Unstaged | Self::Untracked)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub group: Group,
    pub path: String,
    pub original: Option<String>,
    pub code: char,
    pub submodule: String,
    pub head_object: String,
    pub index_object: String,
    pub head_mode: String,
    pub index_mode: String,
    pub worktree_mode: String,
}
#[derive(Clone, Debug)]
pub struct Context {
    pub repository: Snapshot,
    /// Working-copy status and targeted reconciliation both order rows by (group, path).
    pub entries: Vec<Change>,
    pub index_stamp: String,
    pub config_stamp: String,
    pub head_message: String,
    pub merge_message: String,
    pub(crate) filters: Vec<OsString>,
    pub(crate) standard_lfs: bool,
    pub(crate) index_copy: IndexCopy,
    /// The repository has more untracked files than Local Changes can list, so `entries`
    /// shows each wholly untracked folder as one `dir/` row (Git's `--untracked-files=normal`).
    pub collapsed_untracked: bool,
    /// A targeted reconciliation built this context right after its action, which
    /// confirmed the identity and configuration of `repository` under the mutation gate,
    /// so the full read that follows may take its directories instead of running
    /// `rev-parse` (that read compares the configuration stamp again).
    pub(crate) reconciled: bool,
}
/// The ordinary `.git/index` bytes that `index_stamp` was read from, with Git's
/// `ls-files --stage --debug` listing of them while that is small. Identical bytes
/// give an identical listing, so a check while the file is unchanged needs no Git process.
#[derive(Clone, Default)]
pub(crate) struct IndexCopy(Option<std::sync::Arc<CopiedIndex>>);
struct CopiedIndex {
    image: Vec<u8>,
    listing: Option<Vec<u8>>,
}
impl IndexCopy {
    fn new(image: Option<Vec<u8>>, listing: Option<Vec<u8>>) -> Self {
        Self(image.map(|image| std::sync::Arc::new(CopiedIndex { image, listing })))
    }
    /// Whether `current` (the index file now) is the copied file.
    fn unchanged(&self, current: Option<Vec<u8>>) -> bool {
        self.0.as_deref().is_some_and(|copy| current.as_ref() == Some(&copy.image))
    }
    /// The listing, while `current` is the copied file and the listing was kept.
    fn listing(&self, current: Option<Vec<u8>>) -> Option<&[u8]> {
        let copy = self.0.as_deref()?;
        (current.as_ref() == Some(&copy.image)).then_some(copy.listing.as_deref()).flatten()
    }
}
impl std::fmt::Debug for IndexCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IndexCopy({:?})", self.0.as_ref().map(|copy| copy.image.len()))
    }
}
impl Context {
    pub fn group(&self, group: Group) -> &[Change] {
        let start = self.entries.partition_point(|entry| entry.group < group);
        let rest = &self.entries[start..];
        &rest[..rest.partition_point(|entry| entry.group == group)]
    }

    pub fn change(&self, group: Group, path: &str) -> Option<&Change> {
        let rows = self.group(group);
        rows.binary_search_by(|entry| entry.path.as_str().cmp(path))
            .ok()
            .map(|index| &rows[index])
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Stage(Vec<Change>),
    Unstage(Vec<Change>),
    Commit {
        message: String,
        amend: bool,
    },
    /// Takes Amend's rows (an [`AmendView`] of `head`) out of the amended commit: their
    /// index entries go back to `base`, the last commit's parent, and the worktree keeps
    /// every change, now unstaged.
    AmendUnstage {
        entries: Vec<Change>,
        head: String,
        base: String,
    },
    Hunks {
        preview: std::sync::Arc<crate::diff::HunkPreview>,
        ids: Vec<usize>,
    },
    /// Selected changed lines of the displayed diff of `change`. `lines` index
    /// `diff.lines`; execution refuses unless Git still produces the same patch.
    Lines {
        change: Box<Change>,
        diff: std::sync::Arc<crate::diff::FileDiff>,
        lines: Vec<usize>,
        target: LineTarget,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineTarget {
    /// Apply the selection to the index (unstaged or untracked rows).
    Stage,
    /// Remove the selection from the index (staged rows).
    Unstage,
    /// Remove the selection from the worktree file (unstaged or untracked rows).
    Discard,
}
impl LineTarget {
    pub fn accepts(self, entry: &Change) -> bool {
        let group = match self {
            Self::Stage | Self::Discard => matches!(entry.group, Group::Unstaged | Group::Untracked),
            Self::Unstage => entry.group == Group::Staged,
        };
        group && line_candidate(entry)
    }
}
/// Rows whose diff can be split by line: ordinary text files without a rename,
/// copy, type change or submodule. The patch header is checked again at execution.
pub fn line_candidate(entry: &Change) -> bool {
    entry.original.is_none()
        && entry.submodule == "N..."
        && match entry.group {
            Group::Untracked => entry.code == '?',
            Group::Unstaged => matches!(entry.code, 'M' | 'D'),
            Group::Staged => matches!(entry.code, 'M' | 'A' | 'D'),
            _ => false,
        }
}
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("CommitStale")]
    Stale,
    #[error("CommitSelectionGone")]
    SelectionGone,
    #[error("CommitInvalidPath")]
    InvalidPath,
    #[error("CommitMessageRequired")]
    Message,
    #[error("CommitUnresolved")]
    Unresolved,
    #[error("ActionSequence")]
    Sequence,
    #[error("ActionOtherInstance")]
    OtherInstance,
    /// Another program held this index lock for longer than Shovel waits; nothing changed.
    #[error("IndexLocked")]
    IndexLocked(PathBuf),
    #[error("GitErrorInvalidOutput")]
    Invalid,
    #[error("GitErrorOutputLimit")]
    Limit,
    #[error("HunkStale")]
    HunkStale,
    #[error("HunkSelectChange")]
    HunkSelection,
    #[error("HunkUnsupportedPath")]
    HunkPath,
    #[error("LineStale")]
    LineStale,
    #[error("LineSelectChange")]
    LineSelection,
    #[error("LineEndOfFile")]
    LineEndOfFile,
    #[error("LineUnavailableChangeType")]
    LineUnsupported,
    #[error("LineUnavailableContent")]
    LineContent,
    #[error("LineUnavailableFiltered")]
    LineFiltered,
    #[error("ActionReadFailed")]
    Io(#[from] std::io::Error),
    #[error("ActionReadFailed")]
    Git(#[from] git::Error),
}
pub struct Completed {
    pub command: process::Result,
    pub commit: Option<String>,
    pub updated: Result<Context, Error>,
    /// A verified path-limited result is usable while the editor refreshes other rows.
    pub needs_full_scan: bool,
    pub validation_elapsed: Duration,
    pub reconciliation_elapsed: Duration,
}
impl Completed {
    pub fn succeeded(&self) -> bool {
        self.command.command_succeeded()
    }
}
fn ordinary_modification(entry: &Change) -> bool {
    entry.code == 'M'
        && entry.original.is_none()
        && entry.submodule == "N..."
        && matches!(entry.group, Group::Staged | Group::Unstaged)
}
fn index_targets<'a>(context: &Context, action: &'a Action) -> BTreeSet<&'a str> {
    let entries = match action {
        Action::Stage(entries) | Action::Unstage(entries) => entries.as_slice(),
        Action::Hunks { preview, .. } => std::slice::from_ref(&preview.change),
        Action::Lines { change, .. } => std::slice::from_ref(&**change),
        Action::Commit { .. } | Action::AmendUnstage { .. } => return BTreeSet::new(),
    };
    // status takes pathspecs on the Windows command line. Wide selections and
    // rename/copy partners use the complete native status/reconciliation path.
    if entries.iter().any(|entry| !ordinary_modification(entry))
        || entries.iter().map(|e| e.path.len() + 3).sum::<usize>() > 12000
    {
        return BTreeSet::new();
    }
    let selected: BTreeSet<_> = entries.iter().map(|e| e.path.as_str()).collect();
    if context.entries.iter().any(|entry| {
        entry
            .original
            .as_deref()
            .is_some_and(|path| selected.contains(path))
            || selected.contains(entry.path.as_str()) && !ordinary_modification(entry)
    }) {
        BTreeSet::new()
    } else {
        selected
    }
}

// Git prints the object it created after running post-commit. HEAD may already
// point elsewhere by then. An incomplete or unrecognized summary has no safe ID.
fn created_commit(command: &process::Result) -> Option<String> {
    if !command.success() {
        return None;
    }
    let summary = command
        .stdout
        .split(|&b| b == b'\n')
        .rev()
        .find(|line| line.starts_with(b"["))?;
    let object = summary
        .split(|b| b.is_ascii_whitespace())
        .skip(1)
        .find_map(|word| word.strip_suffix(b"]"))?;
    (matches!(object.len(), 40 | 64) && object.iter().all(u8::is_ascii_hexdigit))
        .then(|| String::from_utf8_lossy(object).into_owned())
}
/// A Windows mutex must be released by the thread that acquired it.
/// Keep the guard on that worker through validation and mutation.
///
/// ```compile_fail
/// use shovel_core::working::MutationGate;
/// let gate = MutationGate::acquire(std::path::Path::new(r"C:\fixture\.git"), false).unwrap();
/// std::thread::spawn(move || drop(gate));
/// ```
pub struct MutationGate {
    _global: HeldMutex,
    _session: HeldMutex,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl MutationGate {
    pub fn acquire(common: &Path, fetch: bool) -> Result<Self, Error> {
        Self::acquire_named(common, if fetch { "Fetch" } else { "GitAction" })
    }
    pub(crate) fn acquire_named(common: &Path, scope: &str) -> Result<Self, Error> {
        let key = format!(
            "{:X}",
            Sha256::digest(
                crate::case::invariant_upper(&common.to_string_lossy().replace('/', "\\"))?
                    .as_bytes()
            )
        );
        let name = format!("Shovel.{scope}.{key}");
        // The session-local name matches earlier Shovel releases; the global
        // name also coordinates instances across Windows sessions.
        let session = HeldMutex::acquire(&format!("Local\\{name}"))?;
        let global = HeldMutex::acquire(&format!("Global\\{name}"))?;
        Ok(Self {
            _global: global,
            _session: session,
            _thread: std::marker::PhantomData,
        })
    }
}

struct HeldMutex(OwnedHandle);
impl HeldMutex {
    fn acquire(name: &str) -> Result<Self, Error> {
        let wide = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        let raw = unsafe {
            CreateMutexExW(
                std::ptr::null(),
                wide.as_ptr(),
                0,
                SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
            )
        };
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            WAIT_TIMEOUT => Err(Error::OtherInstance),
            _ => Err(std::io::Error::last_os_error().into()),
        }
    }
}
impl Drop for HeldMutex {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}
/// Each record from Git's scoped, NUL-delimited config list contains scope,
/// origin, and key/value. Callers that need only values can skip the first two.
pub(crate) fn config_values(raw: &[u8]) -> Result<impl Iterator<Item = &[u8]>, Error> {
    let fields = if raw.is_empty() {
        Vec::new()
    } else {
        raw.strip_suffix(b"\0")
            .ok_or(Error::Invalid)?
            .split(|byte| *byte == 0)
            .collect::<Vec<_>>()
    };
    if !fields.len().is_multiple_of(3) {
        return Err(Error::Invalid);
    }
    Ok(fields.into_iter().skip(2).step_by(3))
}

fn hash(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}
/// The stamp of a `config --null --list --show-origin --show-scope` listing.
pub(crate) fn config_stamp_of(listing: &[u8]) -> String {
    hash(listing)
}
pub fn path(root: &Path, relative: &str) -> Result<PathBuf, Error> {
    if relative.is_empty()
        || relative.contains('\0')
        || Path::new(relative).is_absolute()
        || relative.contains(':')
        || relative.starts_with(['\\', '/'])
        || relative
            .split(['\\', '/'])
            .any(|p| p == ".." || p.eq_ignore_ascii_case(".git"))
    {
        return Err(Error::InvalidPath);
    }
    Ok(root.join(relative))
}
/// The most rows a status read gives; the Local Changes list draws only the visible ones.
const MAX_ROWS: usize = 200_000;
/// The most status output read: the largest capture a process may have.
const MAX_STATUS: usize = 64 * 1024 * 1024;
/// The longest commit message, in bytes, that Commit accepts and that HEAD's and MERGE_MSG's
/// messages are read up to.
const MESSAGE_LIMIT: usize = 65536;
/// `bytes`, a message read up to [`MESSAGE_LIMIT`], as text: invalid UTF-8 is replaced as
/// [`String::from_utf8_lossy`] does, and a character the limit cut in two is dropped.
fn bounded_message(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    let mut chunks = bytes.utf8_chunks().peekable();
    while let Some(chunk) = chunks.next() {
        text.push_str(chunk.valid());
        let invalid = chunk.invalid();
        let cut = bytes.len() == MESSAGE_LIMIT
            && chunks.peek().is_none()
            && std::str::from_utf8(invalid).is_err_and(|error| error.error_len().is_none());
        if !invalid.is_empty() && !cut {
            text.push(char::REPLACEMENT_CHARACTER);
        }
    }
    text
}
pub fn parse_status(bytes: &[u8]) -> Result<Vec<Change>, Error> {
    parse_status_rows(bytes, MAX_ROWS)
}
fn parse_status_rows(bytes: &[u8], max_rows: usize) -> Result<Vec<Change>, Error> {
    if bytes.len() > MAX_STATUS {
        return Err(Error::Limit);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    if !text.is_empty() && !text.ends_with('\0') {
        return Err(Error::Invalid);
    }
    let records = text.split('\0').collect::<Vec<_>>();
    let mut entries = Vec::new();
    let mut i = 0;
    while i + 1 < records.len() {
        let record = records[i];
        i += 1;
        if record.starts_with("? ") || record.starts_with("! ") {
            entries.push(Change {
                group: if record.starts_with('?') {
                    Group::Untracked
                } else {
                    Group::Ignored
                },
                path: record[2..].into(),
                original: None,
                code: record.chars().next().unwrap(),
                submodule: "N...".into(),
                head_object: String::new(),
                index_object: String::new(),
                head_mode: String::new(),
                index_mode: String::new(),
                worktree_mode: String::new(),
            });
        } else {
            let count = if record.starts_with("1 ") {
                9
            } else if record.starts_with("2 ") {
                10
            } else if record.starts_with("u ") {
                11
            } else {
                return Err(Error::Invalid);
            };
            let fields = record.splitn(count, ' ').collect::<Vec<_>>();
            if fields.len() != count
                || fields[1].len() != 2
                || fields[2].len() != 4
                || !fields[1].chars().all(|c| ".MADRCUT".contains(c))
            {
                return Err(Error::Invalid);
            }
            let original = if count == 10 {
                if i + 1 >= records.len() || records[i].is_empty() {
                    return Err(Error::Invalid);
                }
                let value = Some(records[i].into());
                i += 1;
                value
            } else {
                None
            };
            let entry = |group, code| Change {
                group,
                path: fields[count - 1].into(),
                original: original.clone(),
                code,
                submodule: fields[2].into(),
                head_object: fields[6].into(),
                index_object: fields[7].into(),
                head_mode: fields[3].into(),
                index_mode: fields[4].into(),
                worktree_mode: fields[5].into(),
            };
            if count == 11 {
                let mut conflict = entry(Group::Conflicted, 'U');
                conflict.head_object.clear();
                conflict.index_object.clear();
                conflict.head_mode.clear();
                conflict.index_mode.clear();
                conflict.worktree_mode.clear();
                entries.push(conflict);
            } else {
                let xy = fields[1].as_bytes();
                if xy[0] != b'.' {
                    entries.push(entry(Group::Staged, xy[0] as char));
                }
                if xy[1] != b'.' {
                    entries.push(entry(Group::Unstaged, xy[1] as char));
                }
            }
        }
        if entries.len() > max_rows {
            return Err(Error::Limit);
        }
        if entries.last().is_some_and(|e| e.path.is_empty()) {
            return Err(Error::Invalid);
        }
    }
    entries.sort_by(|a, b| a.group.cmp(&b.group).then(a.path.cmp(&b.path)));
    Ok(entries)
}

/// The HEAD commit and branch a status read saw, and its rows.
type BranchRows = (Vec<u8>, Vec<u8>, Vec<Change>);
/// A status read with its branch header.
fn branch_rows(bytes: &[u8]) -> Result<BranchRows, Error> {
    let status = status_branch(bytes)?;
    Ok((status.head.to_vec(), status.branch.to_vec(), parse_status(status.rows)?))
}

struct BranchStatus<'a> {
    head: &'a [u8],
    branch: &'a [u8],
    rows: &'a [u8],
}
/// Whether a status branch header saw the HEAD commit and branch that `repository` has.
fn status_matches(head: &[u8], branch: &[u8], repository: &Snapshot) -> bool {
    head == repository.head.as_deref().unwrap_or("(initial)").as_bytes()
        && branch == repository.branch.as_deref().unwrap_or("(detached)").as_bytes()
}

fn status_branch(mut bytes: &[u8]) -> Result<BranchStatus<'_>, Error> {
    let mut head = None;
    let mut branch = None;
    while bytes.starts_with(b"# ") {
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(Error::Invalid)?;
        let header = &bytes[..end];
        if let Some(value) = header.strip_prefix(b"# branch.oid ") {
            head = Some(value);
        } else if let Some(value) = header.strip_prefix(b"# branch.head ") {
            branch = Some(value);
        }
        bytes = &bytes[end + 1..];
    }
    Ok(BranchStatus {
        head: head.ok_or(Error::Invalid)?,
        branch: branch.ok_or(Error::Invalid)?,
        rows: bytes,
    })
}

fn filter_overrides<'a>(
    records: impl Iterator<Item = &'a [u8]>,
) -> Result<(Vec<OsString>, bool), Error> {
    let mut args = Vec::new();
    let mut lfs_process = false;
    let mut lfs_clean = false;
    let mut size = 0;
    for record in records {
        let key = record.split(|byte| *byte == b'\n').next().unwrap();
        let Some(driver_key) = key.strip_prefix(b"filter.") else {
            continue;
        };
        if ![b".clean".as_slice(), b".process", b".required"]
            .iter()
            .any(|suffix| driver_key.ends_with(suffix))
        {
            continue;
        }
        size += record.len() + 1;
        if size > 256 * 1024 {
            return Err(Error::Limit);
        }
        let item = std::str::from_utf8(record).map_err(|_| Error::Invalid)?;
        let (key, value) = item.split_once('\n').unwrap_or((item, "true"));
        if key.eq_ignore_ascii_case("filter.lfs.process") {
            lfs_process = value == "git-lfs filter-process";
        }
        if key.eq_ignore_ascii_case("filter.lfs.clean") {
            lfs_clean = value == "git-lfs clean -- %f";
        }
        args.push("-c".into());
        let value = if key.ends_with(".required") {
            "false"
        } else {
            ""
        };
        args.push(format!("{key}={value}").into());
    }
    Ok((args, lfs_process && lfs_clean))
}

impl Git {
    pub fn semantic_index(
        &self,
        repository: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        Ok(self.index_stamps(repository, &BTreeSet::new(), cancel)?.0)
    }
    /// Whether the index still has `context`'s stamp. While the index file is
    /// byte-identical to the one the stamp was read from, no Git process runs.
    pub(crate) fn index_unchanged(
        &self,
        context: &Context,
        cancel: &Cancellation,
    ) -> Result<bool, Error> {
        if context
            .index_copy
            .unchanged(self.regular_index_image(&context.repository))
        {
            return Ok(true);
        }
        Ok(self.semantic_index(&context.repository, cancel)? == context.index_stamp)
    }
    /// Git's listing of the index, stamped as it arrives: Unreal-size indexes list more than
    /// any capture holds. The listing itself is kept while it is at most `keep` bytes.
    fn index_listing(
        &self,
        repository: &Snapshot,
        targets: &BTreeSet<&str>,
        keep: usize,
        cancel: &Cancellation,
    ) -> Result<crate::index_file::Stamped, Error> {
        self.read_streamed(
            &repository.worktree,
            ["ls-files", "--stage", "--debug", "-z"],
            cancel,
            ListingStamps::new(targets, keep),
            ListingStamps::push,
        )?
        .finish()
    }
    fn index_stamps(
        &self,
        repository: &Snapshot,
        targets: &BTreeSet<&str>,
        cancel: &Cancellation,
    ) -> Result<(String, Option<String>), Error> {
        let stamped = self.index_listing(repository, targets, 0, cancel)?;
        Ok((stamped.stamp, stamped.outside))
    }
    /// The index stamp, and a copy of the index file when it held still while
    /// Git listed it.
    fn captured_index(
        &self,
        repository: &Snapshot,
        targets: &BTreeSet<&str>,
        cancel: &Cancellation,
    ) -> Result<(String, Option<String>, IndexCopy), Error> {
        let image = self.regular_index_image(repository);
        let keep = if image.is_some() { INDEX_COPY_LIMIT } else { 0 };
        let stamped = self.index_listing(repository, targets, keep, cancel)?;
        let image = image.filter(|before| self.regular_index_image(repository).as_ref() == Some(before));
        Ok((stamped.stamp, stamped.outside, IndexCopy::new(image, stamped.listing)))
    }
}

/// Listings above this are not kept, so a context holds at most this plus the index file.
/// The file alone still shows that the index is unchanged.
const INDEX_COPY_LIMIT: usize = 8 * 1024 * 1024;

/// The semantic stamp of an `ls-files --stage --debug -z` listing, and with
/// `targets` the stamp of every other entry.
fn listing_stamps(
    output: &[u8],
    targets: &BTreeSet<&str>,
) -> Result<(String, Option<String>), Error> {
    let mut stamps = ListingStamps::new(targets, 0);
    stamps.push(output);
    let stamped = stamps.finish()?;
    Ok((stamped.stamp, stamped.outside))
}
impl Git {
    fn working_filters(
        &self,
        root: &Path,
        cancel: &Cancellation,
    ) -> Result<(Vec<OsString>, bool), Error> {
        let result = process::run(
            &self.request(
                root,
                [
                    "config",
                    "--null",
                    "--get-regexp",
                    r"^filter\..*\.(clean|process|required)$",
                ],
                Lifetime::Read,
                256 * 1024,
            ),
            cancel,
            None,
        )?;
        if result.outcome != process::Outcome::Exited || result.exit_code > 1 {
            git::require(result)?;
            return Err(Error::Invalid);
        }
        filter_overrides(result.stdout.split(|byte| *byte == 0))
    }
    pub fn config_stamp(&self, root: &Path, cancel: &Cancellation) -> Result<String, Error> {
        let (stamp, _) = self.stamped_config(root, cancel)?;
        Ok(stamp)
    }
    pub(crate) fn stamped_config(
        &self,
        root: &Path,
        cancel: &Cancellation,
    ) -> Result<(String, Vec<u8>), Error> {
        let raw = self.config_listing(root, cancel)?;
        Ok((config_stamp_of(&raw), raw))
    }
    fn working_configuration(
        &self,
        root: &Path,
        cancel: &Cancellation,
    ) -> Result<(String, Vec<OsString>, bool, Vec<String>), Error> {
        let (stamp, raw) = self.stamped_config(root, cancel)?;
        let (filters, standard_lfs) = filter_overrides(config_values(&raw)?)?;
        Ok((stamp, filters, standard_lfs, crate::remotes::names(&raw)))
    }
    /// The whole worktree's status rows with every untracked file listed, or when those are
    /// more than `max_rows` rows or Git's output limit, with each wholly untracked folder
    /// collapsed into one `dir/` row, and `true`. The rest of the rows are the same either way.
    fn collapsing_status<T>(
        &self,
        root: &Path,
        filters: &[OsString],
        branch_header: bool,
        cancel: &Cancellation,
        parse: impl Fn(&[u8]) -> Result<T, Error>,
    ) -> Result<(T, bool), Error> {
        let none = BTreeSet::new();
        match self.status_bytes(root, filters, (true, true), &none, branch_header, cancel) {
            Ok(bytes) => match parse(&bytes) {
                Err(Error::Limit) => {}
                parsed => return Ok((parsed?, false)),
            },
            Err(Error::Limit) => {}
            Err(error) => return Err(error),
        }
        let bytes = self.status_bytes(root, filters, (false, true), &none, branch_header, cancel)?;
        Ok((parse(&bytes)?, true))
    }
    fn read_status_bytes(
        &self,
        root: &Path,
        filters: &[OsString],
        full: bool,
        paths: &BTreeSet<&str>,
        branch_header: bool,
        cancel: &Cancellation,
    ) -> Result<Vec<u8>, Error> {
        self.status_bytes(root, filters, (full, full), paths, branch_header, cancel)
    }
    /// `git status` of `paths` (all with none), every untracked file listed with
    /// `all_untracked`, renames found with `renames`.
    fn status_bytes(
        &self,
        root: &Path,
        filters: &[OsString],
        (all_untracked, renames): (bool, bool),
        paths: &BTreeSet<&str>,
        branch_header: bool,
        cancel: &Cancellation,
    ) -> Result<Vec<u8>, Error> {
        let mut args = filters.to_vec();
        args.extend(
            [
                "--literal-pathspecs",
                "-c",
                "status.submoduleSummary=false",
                "status",
                "--porcelain=v2",
                "-z",
                if all_untracked {
                    "--untracked-files=all"
                } else {
                    "--untracked-files=normal"
                },
                "--ignore-submodules=dirty",
                if renames { "--renames" } else { "--no-renames" },
                "--ignored=no",
            ]
            .map(OsString::from),
        );
        if branch_header {
            args.extend(["--branch", "--no-ahead-behind"].map(OsString::from));
        }
        args.push("--".into());
        args.extend(paths.iter().map(OsString::from));
        match self.read_while_working(root, args, cancel, MAX_STATUS) {
            Ok(result) => Ok(result.stdout),
            Err(git::Error::Command { outcome: process::Outcome::OutputLimit, .. }) => Err(Error::Limit),
            Err(error) => Err(error.into()),
        }
    }

    pub fn has_local_changes(
        &self,
        root: &Path,
        expected: Option<&str>,
        cancel: &Cancellation,
    ) -> Result<bool, Error> {
        Ok(!self
            .local_changes(root, expected, false, cancel)?
            .is_empty())
    }

    pub fn local_change_rows(
        &self,
        root: &Path,
        expected: &str,
        cancel: &Cancellation,
    ) -> Result<Vec<Change>, Error> {
        self.local_changes(root, Some(expected), true, cancel)
    }

    fn local_changes(
        &self,
        root: &Path,
        expected: Option<&str>,
        full: bool,
        cancel: &Cancellation,
    ) -> Result<Vec<Change>, Error> {
        let before = identity::read(root)?;
        if expected.is_some_and(|id| id != before.fingerprint) {
            return Err(Error::Stale);
        }
        let (filters, standard_lfs) = self.working_filters(root, cancel)?;
        let mut entries = if full {
            self.collapsing_status(root, &filters, false, cancel, parse_status)?.0
        } else {
            parse_status(&self.read_status_bytes(root, &filters, false, &BTreeSet::new(), false, cancel)?)?
        };
        if standard_lfs
            && (full
                || entries
                    .iter()
                    .all(|entry| entry.group == Group::Unstaged && entry.code == 'M'))
        {
            crate::lfs::normalize(self, root, &mut entries, cancel)?;
        }
        if identity::read(root)? != before || cancel.is_cancelled() {
            return Err(Error::Stale);
        }
        Ok(entries)
    }

    pub fn working_copy(&self, root: &Path, cancel: &Cancellation) -> Result<Context, Error> {
        self.working_copy_after(root, None, cancel)
    }
    /// [`Self::working_copy`] after `previous`, an earlier read of the same worktree.
    /// Only what provably did not change is reused: its index listing while the index
    /// file is byte-identical, and its HEAD message while every ref and the
    /// configuration are unchanged. Each reuse saves a Git start.
    pub fn working_copy_after(
        &self,
        root: &Path,
        previous: Option<&Context>,
        cancel: &Cancellation,
    ) -> Result<Context, Error> {
        self.working_copy_verified(root, None, previous, cancel)
    }

    /// [`Self::working_copy_after`] that also skips its leading `rev-parse` when
    /// `verified` (a snapshot whose directories a recent read confirmed) still has
    /// this worktree's on-disk identity, whose fingerprint covers the `.git` pointer
    /// and directory IDs. Refs, index, configuration and status are always read
    /// fresh and checked against each other as usual.
    ///
    /// A reconciled `previous` (see [`Context::reconciled`]) stands in for
    /// `verified` while the configuration still has its stamp, which also rules
    /// out a `core.worktree` change; otherwise the read runs again with `rev-parse`.
    pub fn working_copy_verified(
        &self,
        root: &Path,
        verified: Option<&crate::git::Snapshot>,
        previous: Option<&Context>,
        cancel: &Cancellation,
    ) -> Result<Context, Error> {
        let Some(reconciled) = previous.filter(|p| verified.is_none() && p.reconciled) else {
            return self.read_working_copy(root, verified, previous, cancel);
        };
        match self.read_working_copy(root, Some(&reconciled.repository), previous, cancel) {
            Ok(context) if context.config_stamp == reconciled.config_stamp => Ok(context),
            _ => self.read_working_copy(root, None, previous, cancel),
        }
    }
    fn read_working_copy(
        &self,
        root: &Path,
        verified: Option<&crate::git::Snapshot>,
        previous: Option<&Context>,
        cancel: &Cancellation,
    ) -> Result<Context, Error> {
        let reusable = verified.filter(|snapshot| {
            identity::read(root).is_ok_and(|current| current == snapshot.identity)
        });
        let directories = match reusable {
            Some(snapshot) => snapshot.directories(),
            None => self.inspect_directories(root, cancel)?,
        };
        let previous = previous.filter(|p| p.repository.identity == directories.identity);
        // Both halves use the bounded read lane. Keep repository discovery
        // ahead of the scan, and only combine status with the branch it saw.
        let (
            (mut repository, head_message),
            ((status_head, status_branch, collapsed_untracked), entries, (index_stamp, index_copy), config_stamp, filters, standard_lfs, remotes),
        ) = std::thread::scope(|scope| {
            let metadata = std::thread::Builder::new().spawn_scoped(scope, || {
                // Remote names come from the config listing the scan reads below.
                let repository = self.inspect_refs(directories.clone(), cancel)?;
                // The previous message is only adopted below, once the configuration
                // (log encoding) is known to match too.
                let head_message = if previous
                    .is_some_and(|p| p.repository.fingerprint == repository.fingerprint)
                {
                    None
                } else {
                    Some(self.working_head_message(root, &repository, cancel)?)
                };
                Ok::<_, Error>((repository, head_message))
            })?;
            let working = (|| {
                let index = match previous {
                    Some(p) if p.index_copy.unchanged(self.regular_index_image(&directories)) => {
                        (p.index_stamp.clone(), p.index_copy.clone())
                    }
                    _ => {
                        let (stamp, _, copy) =
                            self.captured_index(&directories, &BTreeSet::new(), cancel)?;
                        (stamp, copy)
                    }
                };
                let (config_stamp, filters, standard_lfs, remotes) =
                    self.working_configuration(root, cancel)?;
                if identity::read(root)? != directories.identity {
                    return Err(Error::Stale);
                }
                let ((head, branch, mut entries), collapsed) =
                    self.collapsing_status(root, &filters, true, cancel, branch_rows)?;
                if standard_lfs {
                    crate::lfs::normalize(self, root, &mut entries, cancel)?;
                }
                Ok((
                    (head, branch, collapsed),
                    entries,
                    index,
                    config_stamp,
                    filters,
                    standard_lfs,
                    remotes,
                ))
            })();
            let metadata = metadata
                .join()
                .map_err(|_| std::io::Error::other("repository metadata worker stopped"));
            Ok::<_, Error>((metadata??, working?))
        })?;
        repository.remotes = remotes;
        let head_message = match (head_message, previous) {
            (Some(message), _) => message,
            (None, Some(p)) if p.config_stamp == config_stamp => p.head_message.clone(),
            (None, _) => self.working_head_message(root, &repository, cancel)?,
        };
        if !status_matches(&status_head, &status_branch, &repository) {
            return Err(Error::Stale);
        }
        let merge_message = if repository.operations == ["merge"] {
            let file = repository.git_directory.join("MERGE_MSG");
            match fs::File::open(file) {
                Ok(file) => {
                    // Like HEAD's message, never a reason for Local Changes to fail.
                    let mut bytes = Vec::new();
                    file.take(MESSAGE_LIMIT as u64).read_to_end(&mut bytes)?;
                    bounded_message(&bytes)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e.into()),
            }
        } else {
            String::new()
        };
        let index_held = index_copy.unchanged(self.regular_index_image(&repository));
        if !index_held && index_stamp != self.semantic_index(&repository, cancel)?
            || identity::read(root)? != repository.identity
            || git::operation_markers(&repository.git_directory) != repository.operations
        {
            return Err(Error::Stale);
        }
        Ok(Context {
            repository,
            entries,
            index_stamp,
            config_stamp,
            head_message,
            merge_message,
            filters,
            standard_lfs,
            index_copy,
            collapsed_untracked,
            reconciled: false,
        })
    }
    fn working_head_message(
        &self,
        root: &Path,
        repository: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        let Some(head) = &repository.head else {
            return Ok(String::new());
        };
        let request = self.request(
            root,
            ["log", "-1", "--no-show-signature", "--no-notes", "--format=%B", head, "--"],
            Lifetime::Read,
            MESSAGE_LIMIT,
        );
        let output = process::run(&request, cancel, None)?;
        // A longer message is cut: the limit is also the longest message Commit accepts, so
        // Amend could never keep more of it.
        let output = if output.outcome == process::Outcome::OutputLimit && output.stdout.len() == MESSAGE_LIMIT {
            output
        } else {
            git::require(output)?
        };
        Ok(bounded_message(&output.stdout).trim_end_matches(['\r', '\n']).to_owned())
    }
    pub fn execute_working(
        &self,
        context: &Context,
        action: &Action,
        output: Option<OutputCallback>,
    ) -> Result<Completed, Error> {
        self.execute_working_inner(context, action, output, false)
    }
    pub fn refresh_working_copy(
        &self,
        reviewed: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<Context, Error> {
        self.refresh_after(reviewed, None, cancel)
    }
    fn refresh_after(
        &self,
        reviewed: &Snapshot,
        previous: Option<&Context>,
        cancel: &Cancellation,
    ) -> Result<Context, Error> {
        let root = &reviewed.worktree;
        // After an action, the reviewed directories stand in for `rev-parse` while the
        // configuration (where `core.worktree` lives) keeps its stamp; otherwise read again.
        let updated = match previous {
            Some(previous) => match self.working_copy_verified(root, Some(reviewed), Some(previous), cancel) {
                Ok(updated) if updated.config_stamp == previous.config_stamp => updated,
                _ => self.working_copy_after(root, Some(previous), cancel)?,
            },
            None => self.working_copy_after(root, None, cancel)?,
        };
        if updated.repository.identity != reviewed.identity {
            return Err(Error::Stale);
        }
        Ok(updated)
    }
    pub fn execute_working_for_editor(
        &self,
        context: &Context,
        action: &Action,
        output: Option<OutputCallback>,
    ) -> Result<Completed, Error> {
        let result = self.execute_working_inner(context, action, output.clone(), true);
        let (Action::Stage(entries) | Action::Unstage(entries)) = action else {
            return result;
        };
        if !matches!(result, Err(Error::Stale)) {
            return result;
        }
        let fresh = self.refresh_after(&context.repository, Some(context), &Cancellation::default())?;
        if fresh.repository.head != context.repository.head
            || fresh.repository.branch != context.repository.branch
            || fresh.repository.operations != context.repository.operations
            || fresh.config_stamp != context.config_stamp
        {
            return result;
        }
        // Carry only the original reviewed rows forward. A fresh scan may also
        // contain new work, a newly conflicted path, or a changed staged blob.
        let same = entries.iter().filter(|entry| fresh.change(entry.group, &entry.path) == Some(entry)).cloned().collect::<Vec<_>>();
        if same.is_empty() {
            return Err(Error::SelectionGone);
        }
        let refreshed = if matches!(action, Action::Stage(_)) { Action::Stage(same) } else { Action::Unstage(same) };
        self.execute_working_inner(&fresh, &refreshed, output, true)
    }
    fn execute_working_inner(
        &self,
        context: &Context,
        action: &Action,
        output: Option<OutputCallback>,
        targeted: bool,
    ) -> Result<Completed, Error> {
        let started = Instant::now();
        let _gate = MutationGate::acquire(&context.repository.common_directory, false)?;
        let cancel = Cancellation::default();
        let root = &context.repository.worktree;
        let reviewed = &context.repository;
        let targets = if targeted {
            index_targets(context, action)
        } else {
            BTreeSet::new()
        };
        let (index_stamp, outside) = self.validated_index(context, &targets, &cancel)?;
        if index_stamp != context.index_stamp {
            return Err(Error::Stale);
        }
        let mut input = Vec::new();
        let args: Vec<OsString> = match action {
            Action::Hunks { preview, ids } => {
                if preview.context.repository.identity != context.repository.identity
                    || preview.context.index_stamp != context.index_stamp
                    || preview.context.repository.head != context.repository.head
                    || context.change(preview.change.group, &preview.change.path)
                        != Some(&preview.change)
                {
                    return Err(Error::HunkStale);
                }
                let current = self.file_diff(
                    context,
                    &preview.change,
                    crate::diff::Options::default(),
                    &cancel,
                )?;
                let verified = current.hunks.ok_or(Error::HunkStale)?;
                if verified.patch != preview.patch
                    || verified.content_stamp != preview.content_stamp
                    || verified.attribute_stamp != preview.attribute_stamp
                {
                    return Err(Error::HunkStale);
                }
                input = verified.select(ids)?;
                let mut args = [
                    "-c",
                    "apply.ignoreWhitespace=false",
                    "apply",
                    "--cached",
                    "--whitespace=nowarn",
                ]
                .map(OsString::from)
                .to_vec();
                if preview.staged() {
                    args.push("--reverse".into());
                }
                let mut check = args.clone();
                check.extend(["--check", "--", "-"].map(OsString::from));
                let mut request = self.request(root, check, Lifetime::Read, 1024 * 1024);
                request.input = input.clone();
                let validation_elapsed = started.elapsed();
                let checked = process::run(&request, &cancel, output.clone())?;
                if !checked.success() {
                    let reconciling = Instant::now();
                    let updated = self.refresh_after(reviewed, Some(context), &cancel);
                    return Ok(Completed {
                        command: checked,
                        commit: None,
                        updated,
                        needs_full_scan: false,
                        validation_elapsed,
                        reconciliation_elapsed: reconciling.elapsed(),
                    });
                }
                if !self.current_index_target(reviewed, &cancel)?
                    || !self.index_unchanged(context, &cancel)?
                    || crate::diff::content_stamp(root, &preview.change.path, &cancel)?
                        != preview.content_stamp
                    || self.hunk_attributes(root, &preview.change.path, &cancel)?.1
                        != preview.attribute_stamp
                    || self.config_stamp(root, &cancel)? != context.config_stamp
                {
                    return Err(Error::HunkStale);
                }
                args.extend(["--", "-"].map(OsString::from));
                args
            }
            Action::Lines { change, diff, lines, target } => {
                if !target.accepts(change) || context.change(change.group, &change.path) != Some(&**change) {
                    return Err(if line_candidate(change) { Error::LineStale } else { Error::LineUnsupported });
                }
                if diff.kind != crate::diff::Kind::Text {
                    return Err(Error::LineContent);
                }
                let staged = change.group == Group::Staged;
                // The worktree file matters to every row but a staged one.
                let content = |cancel: &Cancellation| {
                    if staged { Ok(String::new()) } else { crate::diff::content_stamp(root, &change.path, cancel) }
                };
                let before = content(&cancel)?;
                let (supported, attributes) = self.hunk_attributes(root, &change.path, &cancel)?;
                if !supported {
                    return Err(Error::LineFiltered);
                }
                let current = self.file_diff(context, change, crate::diff::Options::default(), &cancel)?;
                if current.kind != crate::diff::Kind::Text {
                    return Err(Error::LineContent);
                }
                if current.patch != diff.patch || content(&cancel)? != before {
                    return Err(Error::LineStale);
                }
                input = crate::line_staging::select(&current.patch, lines, *target != LineTarget::Stage)?;
                let mut args = ["-c", "apply.ignoreWhitespace=false", "apply", "--whitespace=nowarn"]
                    .map(OsString::from)
                    .to_vec();
                if *target != LineTarget::Discard {
                    args.push("--cached".into());
                }
                if *target != LineTarget::Stage {
                    args.push("--reverse".into());
                }
                let mut check = args.clone();
                check.extend(["--check", "--", "-"].map(OsString::from));
                let mut request = self.request(root, check, Lifetime::Read, 1024 * 1024);
                request.input = input.clone();
                let validation_elapsed = started.elapsed();
                let checked = process::run(&request, &cancel, output.clone())?;
                if !checked.success() {
                    let reconciling = Instant::now();
                    let updated = self.refresh_after(reviewed, Some(context), &cancel);
                    return Ok(Completed {
                        command: checked,
                        commit: None,
                        updated,
                        needs_full_scan: false,
                        validation_elapsed,
                        reconciliation_elapsed: reconciling.elapsed(),
                    });
                }
                if !self.current_index_target(reviewed, &cancel)?
                    || !self.index_unchanged(context, &cancel)?
                    || content(&cancel)? != before
                    || self.hunk_attributes(root, &change.path, &cancel)?.1 != attributes
                    || self.config_stamp(root, &cancel)? != context.config_stamp
                {
                    return Err(Error::LineStale);
                }
                args.extend(["--", "-"].map(OsString::from));
                args
            }
            Action::Stage(entries) | Action::Unstage(entries) => {
                let unstage = matches!(action, Action::Unstage(_));
                if !unstage && entries.iter().any(|entry| {
                    entry.group == Group::Conflicted
                        || context.change(Group::Conflicted, &entry.path).is_some()
                        || (entry.code == 'R'
                            && entry.original.as_deref().is_some_and(|path| {
                                context.change(Group::Conflicted, path).is_some()
                            }))
                }) {
                    return Err(Error::Unresolved);
                }
                if entries.is_empty()
                    || entries.iter().any(|e| {
                        context.change(e.group, &e.path) != Some(e)
                            || if unstage {
                                e.group != Group::Staged
                            } else {
                                !e.group.can_stage()
                            }
                    })
                {
                    return Err(Error::Stale);
                }
                let mut targets = BTreeSet::new();
                for entry in entries {
                    let file = path(root, &entry.path)?;
                    if targeted && !unstage && entry.code != 'D'
                        && fs::symlink_metadata(file).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                    {
                        continue;
                    }
                    targets.insert(entry.path.clone());
                    if let Some(old) = &entry.original
                        && (unstage || entry.code == 'R')
                    {
                        path(root, old)?;
                        targets.insert(old.clone());
                    }
                }
                if targets.is_empty() {
                    return Err(Error::SelectionGone);
                }
                for target in targets {
                    input.extend_from_slice(crate::files::literal(&target).as_bytes());
                    input.push(0);
                }
                let mut args = if !unstage {
                    vec!["add".into(), "--all".into()]
                } else if let Some(head) = &reviewed.head {
                    vec![
                        "reset".into(),
                        "--quiet".into(),
                        "--no-refresh".into(),
                        head.into(),
                    ]
                } else {
                    ["rm", "--cached", "--ignore-unmatch", "-r", "-f"]
                        .map(OsString::from)
                        .to_vec()
                };
                args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"].map(OsString::from));
                args
            }
            Action::AmendUnstage { entries, head, base } => {
                if reviewed.head.as_ref() != Some(head)
                    || !reviewed.operations.is_empty()
                    || !crate::diff::object_id(base)
                    || entries.is_empty()
                    || entries.iter().any(|entry| entry.group != Group::Staged)
                {
                    return Err(Error::Stale);
                }
                // The view was read for this HEAD; a commit made since has other files.
                let current = self.read(root, ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"], &cancel, 4096)?;
                if String::from_utf8_lossy(&current.stdout).trim() != head {
                    return Err(Error::Stale);
                }
                let mut targets = BTreeSet::new();
                for entry in entries {
                    for name in std::iter::once(&entry.path).chain(&entry.original) {
                        path(root, name)?;
                        targets.insert(name.clone());
                    }
                }
                for target in targets {
                    input.extend_from_slice(crate::files::literal(&target).as_bytes());
                    input.push(0);
                }
                // `reset <tree-ish> -- <paths>` sets those index entries to the base's, and
                // drops the ones the base lacks; the worktree is not touched.
                let mut args: Vec<OsString> = vec!["reset".into(), "--quiet".into(), "--no-refresh".into(), base.into()];
                args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"].map(OsString::from));
                args
            }
            Action::Commit { message, amend } => {
                if message.trim().is_empty() || message.len() > MESSAGE_LIMIT || message.contains('\0') {
                    return Err(Error::Message);
                }
                if !reviewed.operations.is_empty() && reviewed.operations != ["merge"]
                    || *amend && (reviewed.head.is_none() || !reviewed.operations.is_empty())
                {
                    return Err(Error::Sequence);
                }
                if !self
                    .read(
                        root,
                        ["ls-files", "--unmerged", "-z"],
                        &cancel,
                        4 * 1024 * 1024,
                    )?
                    .stdout
                    .is_empty()
                {
                    return Err(Error::Unresolved);
                }
                input = message.as_bytes().to_vec();
                let mut args = [
                    "-c",
                    "i18n.commitEncoding=UTF-8",
                    "-c",
                    "core.abbrev=no",
                    "-c",
                    "color.ui=false",
                    "commit",
                    // As `git commit --file` in a terminal: lines starting with `#` stay.
                    "--cleanup=whitespace",
                    "--file=-",
                ]
                .map(OsString::from)
                .to_vec();
                if *amend {
                    args.push("--amend".into());
                }
                args
            }
        };
        // Pathspecs are `:(literal)`: the global `--literal-pathspecs` would reach hooks as
        // `GIT_LITERAL_PATHSPECS=1`, and a hook's own glob would then match nothing.
        let mut request = self.request(
            root,
            args,
            Lifetime::AcceptedCommand,
            1024 * 1024,
        );
        request.input = input;
        request
            .environment
            .insert("GIT_EDITOR".into(), Some("false".into()));
        let validation_elapsed = started.elapsed();
        // Every action here takes the index lock before it changes anything.
        let command = crate::index_lock::run(&request, &cancel, output)?;
        if let Some(lock) = crate::index_lock::refused(&command) {
            return Err(Error::IndexLocked(if lock.as_os_str().is_empty() {
                reviewed.git_directory.join("index.lock")
            } else {
                lock
            }));
        }
        let reconciling = Instant::now();
        let commit = if matches!(action, Action::Commit { .. }) {
            created_commit(&command)
        } else {
            None
        };
        // Reconciliation failure never changes a successful command into retryable mutation.
        let partial = if let Some(outside) = outside
            && command.command_succeeded()
        {
            self.reconcile_index_paths(context, &targets, &outside, &cancel)
                .ok()
                .flatten()
        } else {
            None
        };
        let needs_full_scan = partial.is_some();
        let updated = match partial {
            Some(partial) => Ok(partial),
            None => self.refresh_after(reviewed, Some(context), &cancel),
        };
        Ok(Completed {
            command,
            commit,
            updated,
            needs_full_scan,
            validation_elapsed,
            reconciliation_elapsed: reconciling.elapsed(),
        })
    }
    /// The status rows of `targets` alone (none unless `status`), once the repository, HEAD,
    /// operations, recovery state, configuration and the whole index are confirmed to still
    /// have `context`'s identity and stamps. LFS rows are not yet normalized. Also returns the
    /// stamp of the index outside `targets`, for [`Self::reconcile_index_paths`] after a write.
    pub(crate) fn targeted_rows(
        &self,
        context: &Context,
        targets: &BTreeSet<&str>,
        status: bool,
        cancel: &Cancellation,
    ) -> Result<(Vec<Change>, String), Error> {
        let reviewed = &context.repository;
        let root = &reviewed.worktree;
        let (stamp, outside) = self.validated_index(context, targets, cancel)?;
        if stamp != context.index_stamp
            || crate::recovery::read(&reviewed.git_directory, &reviewed.operations)?
                != reviewed.recovery
        {
            return Err(Error::Stale);
        }
        let rows = if status {
            // Pathspecs go on the Windows command line (`status` has no `--pathspec-from-file`);
            // a wide selection reads the whole status and keeps its rows.
            let wide = targets.iter().map(|p| p.len() + 3).sum::<usize>() > 12000;
            let pathspecs = if wide { &BTreeSet::new() } else { targets };
            let status = self.read_status_bytes(root, &context.filters, true, pathspecs, true, cancel)?;
            let status = status_branch(&status)?;
            if !status_matches(status.head, status.branch, reviewed) {
                return Err(Error::Stale);
            }
            let mut rows = parse_status(status.rows)?;
            if wide {
                rows.retain(|row| {
                    targets.contains(row.path.as_str())
                        || row.original.as_deref().is_some_and(|o| targets.contains(o))
                });
            }
            rows
        } else {
            Vec::new()
        };
        if identity::read(root)? != reviewed.identity
            || git::operation_markers(&reviewed.git_directory) != reviewed.operations
        {
            return Err(Error::Stale);
        }
        Ok((rows, outside.ok_or(Error::Invalid)?))
    }
    /// `context` with the worktree rows of `paths` read again, for worktree notifications that
    /// named them. It equals a full read when the index file is byte-identical to the one
    /// `context` was read from and HEAD, its branch, operations and recovery state are
    /// unchanged: staged and conflicted rows then cannot change, and an unstaged or untracked
    /// row can only change at a path whose file changed. `None` when that cannot be shown and
    /// a full read is needed: a changed index, an ignore or attribute file, renamed rows, a
    /// path whose case differs from a row's, or too many paths. Empty `paths` (only the index
    /// file was written) confirms the index is the one `context` has.
    pub fn refresh_paths(
        &self,
        context: &Context,
        paths: &BTreeSet<String>,
        cancel: &Cancellation,
    ) -> Result<Option<Context>, Error> {
        let reviewed = &context.repository;
        let root = &reviewed.worktree;
        let special = |path: &str| {
            path.split('/').any(|part| {
                [".git", ".gitignore", ".gitattributes", ".gitmodules"]
                    .iter()
                    .any(|name| part.eq_ignore_ascii_case(name))
            })
        };
        if paths.len() > 256
            || paths.iter().map(|p| p.len() + 3).sum::<usize>() > 12000
            || paths.iter().any(|p| path(root, p).is_err() || special(p))
        {
            return Ok(None);
        }
        let current = || -> Result<bool, Error> {
            Ok(identity::read(root)? == reviewed.identity
                && git::operation_markers(&reviewed.git_directory) == reviewed.operations
                && crate::recovery::read(&reviewed.git_directory, &reviewed.operations)? == reviewed.recovery
                && context.index_copy.unchanged(self.regular_index_image(reviewed)))
        };
        if !current()? {
            return Ok(None);
        }
        let lowered = paths.iter().map(|p| p.to_lowercase()).collect::<Vec<_>>();
        let under = |row: &str, p: &str| row == p || row.strip_prefix(p).is_some_and(|rest| rest.starts_with('/'));
        let within = |row: &str, case: bool| {
            if case {
                paths.iter().any(|p| under(row, p))
            } else {
                let row = row.to_lowercase();
                lowered.iter().any(|p| under(&row, p))
            }
        };
        if context.entries.iter().any(|e| {
            within(&e.path, false) && (!within(&e.path, true) || e.original.is_some())
                || e.original.as_deref().is_some_and(|old| within(old, false))
        }) {
            return Ok(None);
        }
        if paths.is_empty() {
            return Ok(Some(context.clone()));
        }
        // A path read lists each untracked file; collapsed folders need the full read.
        if context.collapsed_untracked {
            return Ok(None);
        }
        let targets = paths.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let status = self.read_status_bytes(root, &context.filters, true, &targets, true, cancel)?;
        let status = status_branch(&status)?;
        if !status_matches(status.head, status.branch, reviewed) {
            return Ok(None);
        }
        let mut rows = parse_status(status.rows)?;
        if rows.iter().any(|e| e.original.is_some() || !within(&e.path, true)) {
            return Ok(None);
        }
        // The index is unchanged, so its rows must be too; anything else needs a full read.
        let (index_rows, worktree_rows): (Vec<_>, Vec<_>) = rows
            .drain(..)
            .partition(|e| matches!(e.group, Group::Staged | Group::Conflicted));
        let before = context
            .entries
            .iter()
            .filter(|e| matches!(e.group, Group::Staged | Group::Conflicted) && within(&e.path, true))
            .collect::<Vec<_>>();
        if index_rows.iter().collect::<Vec<_>>() != before {
            return Ok(None);
        }
        let mut rows = worktree_rows;
        if context.standard_lfs {
            crate::lfs::normalize(self, root, &mut rows, cancel)?;
        }
        if !current()? {
            return Ok(None);
        }
        let mut updated = context.clone();
        updated
            .entries
            .retain(|e| matches!(e.group, Group::Staged | Group::Conflicted) || !within(&e.path, true));
        updated.entries.extend(rows);
        updated
            .entries
            .sort_by(|a, b| a.group.cmp(&b.group).then(a.path.cmp(&b.path)));
        Ok(Some(updated))
    }
    pub(crate) fn reconcile_index_paths(
        &self,
        context: &Context,
        targets: &BTreeSet<&str>,
        prior_outside: &str,
        cancel: &Cancellation,
    ) -> Result<Option<Context>, Error> {
        let reviewed = &context.repository;
        let root = &reviewed.worktree;
        let ((after, outside, index_copy), status) = std::thread::scope(|scope| {
            let index = std::thread::Builder::new()
                .spawn_scoped(scope, || self.captured_index(reviewed, targets, cancel))?;
            // The branch header confirms HEAD and its branch, as `for-each-ref HEAD` would.
            let status =
                self.read_status_bytes(root, &context.filters, true, targets, true, cancel);
            let index = index.join()
                .map_err(|_| std::io::Error::other("index reconciliation worker stopped"))??;
            Ok::<_, Error>((index, status?))
        })?;
        // A hook can stage another file. Only a full read may adopt that index.
        if outside.as_deref() != Some(prior_outside) {
            return Ok(None);
        }
        let status = status_branch(&status)?;
        if !status_matches(status.head, status.branch, reviewed) {
            return Ok(None);
        }
        let mut actual = parse_status(status.rows)?;
        if context.standard_lfs {
            crate::lfs::normalize(self, root, &mut actual, cancel)?;
        }
        // The configuration was confirmed under the mutation gate right before the write and is
        // not read again here: every later request validates it against this context's stamp
        // before it writes, and the next full read compares it too.
        if actual
            .iter()
            .any(|entry| !ordinary_modification(entry) || !targets.contains(entry.path.as_str()))
            || identity::read(root)? != reviewed.identity
            || git::operation_markers(&reviewed.git_directory) != reviewed.operations
            || !index_copy.unchanged(self.regular_index_image(reviewed))
                && self.semantic_index(reviewed, cancel)? != after
            || identity::read(root)? != reviewed.identity
        {
            return Ok(None);
        }
        let mut updated = context.clone();
        updated
            .entries
            .retain(|entry| !targets.contains(entry.path.as_str()));
        updated.entries.extend(actual);
        updated
            .entries
            .sort_by(|a, b| a.group.cmp(&b.group).then(a.path.cmp(&b.path)));
        updated.index_stamp = after;
        updated.index_copy = index_copy;
        updated.reconciled = true;
        Ok(Some(updated))
    }
    // Bound this fast check to an ordinary worktree index. Split and sparse
    // index extensions and alternate index locations require Git's reader.
    fn regular_index_image(&self, repository: &Snapshot) -> Option<Vec<u8>> {
        const LIMIT: u64 = 64 * 1024 * 1024;
        if self.environment.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("GIT_INDEX_FILE") && value.is_some()
        }) {
            return None;
        }
        let file = fs::File::open(repository.git_directory.join("index")).ok()?;
        if file.metadata().ok()?.len() > LIMIT {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= LIMIT && crate::index_file::ordinary(&bytes)).then_some(bytes)
    }

    fn validated_index(
        &self,
        context: &Context,
        targets: &BTreeSet<&str>,
        cancel: &Cancellation,
    ) -> Result<(String, Option<String>), Error> {
        self.validate_index_state(context, cancel, || {
            // An index file identical to the reviewed one has the reviewed listing.
            match context
                .index_copy
                .listing(self.regular_index_image(&context.repository))
            {
                Some(listing) => listing_stamps(listing, targets),
                None => self.index_stamps(&context.repository, targets, cancel),
            }
        })
    }

    fn validate_index_state<T>(
        &self,
        context: &Context,
        cancel: &Cancellation,
        read_index: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let reviewed = &context.repository;
        let root = &reviewed.worktree;
        if identity::read(root)? != reviewed.identity {
            return Err(Error::Stale);
        }
        // These reads are independent. Both use normal process admission, and
        // the mutation gate stays on the owning thread until they have joined.
        std::thread::scope(|scope| {
            let head = std::thread::Builder::new()
                .spawn_scoped(scope, || self.current_index_target(reviewed, cancel))?;
            let index = read_index().and_then(|index| {
                if self.config_stamp(root, cancel)? == context.config_stamp {
                    Ok(index)
                } else {
                    Err(Error::Stale)
                }
            });
            let matches = head
                .join()
                .map_err(|_| std::io::Error::other("repository validation worker stopped"))??;
            if !matches || identity::read(root)? != reviewed.identity {
                return Err(Error::Stale);
            }
            index
        })
    }
    pub fn working_diff(
        &self,
        context: &Context,
        entry: &Change,
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        Ok(self
            .file_diff(context, entry, crate::diff::Options::default(), cancel)?
            .patch)
    }
}

#[cfg(test)]
mod large_repository_tests {
    use super::*;

    /// A new repository in its own folder, Git with isolated configuration, and a runner.
    fn fixture() -> (tempfile::TempDir, PathBuf, Git, impl Fn(&[&str]) -> String) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.gitconfig");
        fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let (runner, directory) = (git.clone(), root.clone());
        let run = move |args: &[&str]| {
            let request = runner.request(&directory, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            let result = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(result.success(), "{result:?}");
            String::from_utf8(result.stdout).unwrap()
        };
        run(&["init", "--quiet", "--initial-branch=main"]);
        (temp, root, git, run)
    }

    /// The streamed stamps are the stamps of the whole captured listing, which hash each
    /// entry's record and its intent-to-add, skip-worktree and assume-unchanged flags, in
    /// pieces of any size; the outside stamp leaves the targets out.
    #[test]
    fn streamed_index_stamps_equal_the_stamps_of_the_captured_listing() {
        let (_temp, root, git, run) = fixture();
        let root = root.as_path();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(root.join(name), name).unwrap();
        }
        run(&["add", "a.txt", "b.txt"]);
        run(&["add", "--intent-to-add", "c.txt"]);
        run(&["update-index", "--assume-unchanged", "b.txt"]);
        let listing = git
            .read(root, ["ls-files", "--stage", "--debug", "-z"], &Cancellation::default(), 1 << 20)
            .unwrap()
            .stdout;
        let targets = BTreeSet::from(["b.txt"]);
        let (mut all, mut outside) = (Sha256::new(), Sha256::new());
        let mut flagged = 0;
        let mut rest = std::str::from_utf8(&listing).unwrap();
        while let Some((record, after)) = rest.split_once('\0') {
            let mut lines = after.splitn(6, '\n');
            let size = lines.nth(4).unwrap();
            rest = lines.next().unwrap();
            let flags = u32::from_str_radix(size.rsplit_once("flags: ").unwrap().1.trim_end(), 16).unwrap();
            let semantic = (flags & 0x6000_8000).to_le_bytes();
            flagged += usize::from(semantic != [0; 4]);
            let record = format!("{record}\0");
            all.update(&record);
            all.update(semantic);
            if !targets.contains(record.split_once('\t').unwrap().1.trim_end_matches('\0')) {
                outside.update(&record);
                outside.update(semantic);
            }
        }
        assert!(rest.is_empty() && flagged == 2, "{flagged} flagged entries");
        let expected = (format!("{:X}", all.finalize()), Some(format!("{:X}", outside.finalize())));
        for piece in [1, 7, listing.len()] {
            let mut stamps = ListingStamps::new(&targets, usize::MAX);
            listing.chunks(piece).for_each(|chunk| stamps.push(chunk));
            let stamped = stamps.finish().unwrap();
            assert_eq!((stamped.stamp, stamped.outside), expected);
            assert_eq!(stamped.listing.as_deref(), Some(listing.as_slice()));
        }
        let repository = git.inspect_directories(root, &Cancellation::default()).unwrap();
        assert_eq!(git.index_stamps(&repository, &targets, &Cancellation::default()).unwrap(), expected);
        assert_eq!(listing_stamps(&listing[..listing.len() - 1], &targets).ok(), None);
    }

    /// More untracked rows than the limit read again with each wholly untracked folder as one
    /// row; tracked rows and untracked files beside tracked ones stay as they are.
    #[test]
    fn too_many_untracked_rows_collapse_untracked_folders() {
        let (_temp, root, git, run) = fixture();
        let root = root.as_path();
        fs::write(root.join("tracked.txt"), "one").unwrap();
        run(&["add", "tracked.txt"]);
        run(&["commit", "--quiet", "-m", "Tracked"]);
        fs::write(root.join("tracked.txt"), "two").unwrap();
        fs::write(root.join("new.txt"), "new").unwrap();
        fs::create_dir(root.join("build")).unwrap();
        for index in 0..6 {
            fs::write(root.join(format!("build/{index}.o")), "object").unwrap();
        }
        let read = |max_rows: usize| {
            git.collapsing_status(root, &[], true, &Cancellation::default(), |bytes| {
                parse_status_rows(status_branch(bytes)?.rows, max_rows)
            })
            .unwrap()
        };
        let rows = |entries: &[Change]| entries.iter().map(|e| (e.group, e.path.clone())).collect::<Vec<_>>();
        let (listed, collapsed) = read(100);
        assert!(!collapsed);
        assert_eq!(listed.len(), 8);
        let (entries, collapsed) = read(5);
        assert!(collapsed);
        assert_eq!(
            rows(&entries),
            [
                (Group::Unstaged, "tracked.txt".to_owned()),
                (Group::Untracked, "build/".to_owned()),
                (Group::Untracked, "new.txt".to_owned()),
            ]
        );
    }
}
