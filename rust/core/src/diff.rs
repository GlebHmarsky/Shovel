//! Bounded comparisons and exact whole-hunk capabilities. A preview is created
//! only from native Git output; UI selection never supplies edited patch text.
use crate::{
    git::{self, Git},
    image_bytes::{Side, Sources, previewable},
    process::{self, Cancellation, Lifetime},
    working::{Change, Context, Error, Group, path},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
};

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub ignore_whitespace: bool,
    pub whole_file: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Binary,
    Submodule,
    Directory,
    UnsupportedPath,
    UnsupportedEncoding,
    TooLarge,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Metadata,
    Hunk,
    Context,
    Added,
    Removed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub text: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub bytes: Option<u64>,
    pub lfs: bool,
    pub binary: bool,
    pub absent: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkAvailability {
    Available,
    ChangeType,
    PreviewOptions,
    ContentType,
    Filtered,
    NoChanges,
}
#[derive(Clone, Debug)]
pub struct FileDiff {
    pub kind: Kind,
    pub lines: Vec<Line>,
    pub old: Summary,
    pub new: Summary,
    pub old_extension: Option<String>,
    pub new_extension: Option<String>,
    pub added: u32,
    pub removed: u32,
    pub availability: HunkAvailability,
    pub hunks: Option<Arc<HunkPreview>>,
    /// For a binary PNG, JPEG, GIF, BMP or ICO change: where its old and new bytes come from.
    pub image: Option<Sources>,
    pub(crate) patch: String,
    identity: u64,
}
#[derive(Clone, Debug)]
pub struct CommitFiles {
    pub commit: String,
    pub parent: Option<String>,
    pub entries: Vec<Change>,
}
impl FileDiff {
    /// A number no other diff built in this process has; a clone keeps it. Views key what
    /// they work out from the lines on it, so they redo it only for another diff.
    pub fn identity(&self) -> u64 {
        self.identity
    }

    fn empty(kind: Kind, old: Summary, new: Summary) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            kind,
            lines: vec![],
            old,
            new,
            old_extension: None,
            new_extension: None,
            added: 0,
            removed: 0,
            availability: HunkAvailability::ContentType,
            hunks: None,
            image: None,
            patch: String::new(),
            identity: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// A text diff from a unified patch (`@@` hunks), for views and their tests.
    pub fn text(patch: String) -> Result<Self, Error> {
        let mut diff = Self::empty(Kind::Text, Summary::default(), Summary::default());
        diff.lines = parse_lines(&patch)?;
        diff.added = diff.lines.iter().filter(|line| line.kind == LineKind::Added).count() as u32;
        diff.removed = diff.lines.iter().filter(|line| line.kind == LineKind::Removed).count() as u32;
        diff.patch = patch;
        Ok(diff)
    }

    fn with_file_extensions(mut self, entry: &Change) -> Self {
        if self.kind == Kind::Binary {
            let extension = |path: &str| {
                Path::new(path)
                    .extension()
                    .and_then(|value| value.to_str())
                    .filter(|value| !value.is_empty())
                    .map(|value| format!(".{value}"))
            };
            self.old_extension = extension(entry.original.as_deref().unwrap_or(&entry.path));
            self.new_extension = extension(&entry.path);
        }
        self
    }

    /// Records the image sides of a binary image change; an absent side stays absent.
    fn with_image(mut self, root: &Path, entry: &Change, old: Side, new: Side) -> Self {
        if self.kind == Kind::Binary && previewable(entry) {
            let old = if self.old.absent { Side::Absent } else { old };
            let new = if self.new.absent { Side::Absent } else { new };
            if old != Side::Absent || new != Side::Absent {
                self.image = Some(Sources { root: root.to_path_buf(), old, new });
            }
        }
        self
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub id: usize,
    pub start: usize,
    pub count: usize,
    pub header: String,
}
#[derive(Clone, Debug)]
pub struct HunkPreview {
    pub(crate) context: Context,
    pub(crate) change: Change,
    pub(crate) patch: String,
    pub(crate) content_stamp: String,
    pub(crate) attribute_stamp: String,
    hunks: Vec<Hunk>,
}
impl HunkPreview {
    pub fn hunks(&self) -> &[Hunk] {
        &self.hunks
    }
    pub fn staged(&self) -> bool {
        self.change.group == Group::Staged
    }
    pub(crate) fn select(&self, ids: &[usize]) -> Result<Vec<u8>, Error> {
        let ids = ids.iter().copied().collect::<BTreeSet<_>>();
        if ids.is_empty() || ids.iter().any(|id| *id >= self.hunks.len()) {
            return Err(Error::HunkSelection);
        }
        let lines = self.patch.split('\n').collect::<Vec<_>>();
        let mut patch = String::new();
        for line in &lines[..self.hunks[0].start] {
            patch.push_str(line);
            patch.push('\n');
        }
        for id in ids {
            let hunk = &self.hunks[id];
            for line in &lines[hunk.start..hunk.start + hunk.count] {
                patch.push_str(line);
                patch.push('\n');
            }
        }
        Ok(patch.into_bytes())
    }
}
pub(crate) fn candidate(entry: &Change) -> bool {
    entry.code == 'M'
        && entry.original.is_none()
        && matches!(entry.group, Group::Staged | Group::Unstaged)
        && matches!(entry.index_mode.as_str(), "100644" | "100755")
        && entry.head_mode == entry.index_mode
}
fn hash(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}
pub(crate) fn object_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}
pub(crate) fn has_reparse(root: &Path, file: &Path) -> std::io::Result<bool> {
    let mut current = file;
    while current != root {
        match fs::symlink_metadata(current) {
            Ok(m) => {
                if m.file_attributes() & 0x400 != 0 {
                    return Ok(true);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        current = current.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    }
    Ok(false)
}
pub(crate) fn content_stamp(
    root: &Path,
    relative: &str,
    cancel: &Cancellation,
) -> Result<String, Error> {
    let file = path(root, relative)?;
    if has_reparse(root, &file)? || file.is_dir() {
        return Err(Error::HunkPath);
    }
    let mut file = match OpenOptions::new()
        .read(true)
        .share_mode(1 | 2 | 4)
        .open(&file)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok("missing".into()),
        Err(e) => return Err(e.into()),
    };
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Io(std::io::ErrorKind::Interrupted.into()));
        }
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:X}", digest.finalize()))
}
pub(crate) fn file_stamp(file: &Path) -> std::io::Result<Option<(u64, u64)>> {
    match fs::metadata(file) {
        Ok(m) => Ok(Some((m.len(), m.last_write_time()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
pub(crate) fn lfs_size(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() >= 1024 {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let lines = text.split('\n').collect::<Vec<_>>();
    if lines.len() < 4
        || lines[0] != "version https://git-lfs.github.com/spec/v1"
        || lines.last() != Some(&"")
    {
        return None;
    }
    let mut keys = BTreeSet::new();
    let mut size = None;
    let mut oid = false;
    for line in &lines[1..lines.len() - 1] {
        let (key, value) = line.split_once(' ')?;
        if key.is_empty() || line.contains('\r') || !keys.insert(key) {
            return None;
        }
        if key == "oid" {
            oid = value.strip_prefix("sha256:").is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
        }
        if key == "size" {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            size = Some(value.parse::<u64>().ok()?);
        }
    }
    if oid { size } else { None }
}
impl Git {
    pub fn commit_files(
        &self,
        root: &Path,
        commit: &str,
        parent: Option<&str>,
        cancel: &Cancellation,
    ) -> Result<CommitFiles, Error> {
        if !object_id(commit) || parent.is_some_and(|p| !object_id(p)) {
            return Err(Error::Invalid);
        }
        if parent.is_none() {
            // Ask for parents the way history lists them: a shallow boundary
            // commit (or a grafted or replaced one) has none, although its
            // object still names a parent that is not available here.
            let raw = self
                .read(
                    root,
                    ["log", "--no-walk", "--no-show-signature", "--format=%P", commit, "--"],
                    cancel,
                    64 * 1024,
                )?
                .stdout;
            if !std::str::from_utf8(&raw)
                .map_err(|_| Error::Invalid)?
                .trim()
                .is_empty()
            {
                return Err(Error::Stale);
            }
        }
        let mut args = [
            "diff-tree",
            "--root",
            "--no-commit-id",
            "-r",
            "--raw",
            "-z",
            "--no-abbrev",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=dirty",
        ]
        .map(OsString::from)
        .to_vec();
        args.extend(parent.map(OsString::from));
        args.push(commit.into());
        args.push("--".into());
        let bytes = self.read(root, args, cancel, 4 * 1024 * 1024)?.stdout;
        let entries = raw_changes(&bytes)?;
        Ok(CommitFiles {
            commit: commit.into(),
            parent: parent.map(str::to_owned),
            entries,
        })
    }
    pub fn worktree_files(
        &self,
        snapshot: &git::Snapshot,
        commit: &str,
        cancel: &Cancellation,
    ) -> Result<CommitFiles, Error> {
        let root = &snapshot.worktree;
        if !object_id(commit) || crate::identity::read(root)? != snapshot.identity {
            return Err(Error::Stale);
        }
        let mut args = vec!["diff".into()];
        args.extend(common_args());
        args.extend(["--raw", "-z", "--no-abbrev", commit, "--"].map(OsString::from));
        let bytes = self.read(root, args, cancel, 4 * 1024 * 1024)?.stdout;
        if crate::identity::read(root)? != snapshot.identity {
            return Err(Error::Stale);
        }
        let entries = raw_changes(&bytes)?;
        Ok(CommitFiles {
            commit: commit.into(),
            parent: None,
            entries,
        })
    }

    pub fn worktree_file_diff(
        &self,
        snapshot: &git::Snapshot,
        comparison: &CommitFiles,
        entry: &Change,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        let root = &snapshot.worktree;
        if !object_id(&comparison.commit)
            || !comparison.entries.contains(entry)
            || crate::identity::read(root)? != snapshot.identity
        {
            return Err(Error::Stale);
        }
        let file = path(root, &entry.path)?;
        let submodule = entry.head_mode == "160000" || entry.index_mode == "160000";
        let deleted = entry.index_mode == "000000";
        if !submodule && !deleted && has_reparse(root, &file)? {
            return Err(Error::InvalidPath);
        }
        let before = file_stamp(&file)?;
        let (old, mut new) = if submodule {
            (Summary::default(), Summary::default())
        } else {
            let new = if deleted {
                Summary {
                    bytes: Some(0),
                    absent: true,
                    ..Summary::default()
                }
            } else {
                worktree_summary(&file)?
            };
            (self.blob_summary(root, &entry.head_object, cancel)?, new)
        };
        if old.lfs && !new.absent {
            new.lfs = true;
        }
        let mut args = ["--literal-pathspecs", "-c", "core.quotepath=false", "diff"]
            .map(OsString::from)
            .to_vec();
        args.extend(common_args());
        args.push(comparison.commit.clone().into());
        let mut paths = vec![entry.path.clone()];
        paths.extend(entry.original.iter().cloned());
        let diff = self.read_comparison(
            root,
            args,
            paths,
            old,
            new,
            submodule,
            Options::default(),
            false,
            cancel,
        )?;
        if crate::identity::read(root)? != snapshot.identity || file_stamp(&file)? != before {
            return Err(Error::Stale);
        }
        let old = Side::Blob(entry.head_object.clone());
        let new = Side::Worktree { path: entry.path.clone(), stamp: before };
        Ok(diff.with_file_extensions(entry).with_image(root, entry, old, new))
    }
    pub fn commit_file_diff(
        &self,
        root: &Path,
        comparison: &CommitFiles,
        entry: &Change,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        if !object_id(&comparison.commit)
            || comparison.parent.as_deref().is_some_and(|p| !object_id(p))
            || !comparison.entries.contains(entry)
        {
            return Err(Error::Invalid);
        }
        let mut args = [
            "--literal-pathspecs",
            "-c",
            "core.quotepath=false",
            "diff-tree",
            "--root",
            "--no-commit-id",
            "-r",
        ]
        .map(OsString::from)
        .to_vec();
        args.extend(common_args());
        args.extend(comparison.parent.iter().map(OsString::from));
        args.push(comparison.commit.clone().into());
        let mut paths = vec![entry.path.clone()];
        paths.extend(entry.original.iter().cloned());
        let blob = |mode: &str, object: &str| if mode == "160000" { "" } else { object }.to_owned();
        let objects = [blob(&entry.head_mode, &entry.head_object), blob(&entry.index_mode, &entry.index_object)];
        // The blob summaries and the patch are independent reads; running them side by side
        // saves a Git start (about 150 ms on Windows) from every expanded file.
        let (summaries, diff) = std::thread::scope(|scope| {
            let summaries = scope.spawn(|| self.blob_summaries(root, objects.clone(), cancel));
            let diff = self.read_comparison(
                root,
                args,
                paths,
                Summary::default(),
                Summary::default(),
                entry.head_mode == "160000" || entry.index_mode == "160000",
                Options::default(),
                false,
                cancel,
            );
            (summaries.join(), diff)
        });
        let [old, new] = summaries.map_err(|_| Error::Invalid)??;
        let mut diff = diff?;
        if old.lfs || new.lfs {
            // LFS pointers show as binary, as read_comparison would with the summaries in hand.
            diff.kind = Kind::Binary;
            diff.lines.clear();
            diff.patch.clear();
        }
        diff.old = old;
        diff.new = new;
        let [old, new] = objects.map(Side::Blob);
        Ok(diff.with_file_extensions(entry).with_image(root, entry, old, new))
    }
    fn blob_summary(
        &self,
        root: &Path,
        object: &str,
        cancel: &Cancellation,
    ) -> Result<Summary, Error> {
        if object.is_empty() {
            return Ok(Summary::default());
        }
        if !object_id(object) {
            return Err(Error::Invalid);
        }
        if object.bytes().all(|b| b == b'0') {
            return Ok(Summary {
                bytes: Some(0),
                absent: true,
                ..Default::default()
            });
        }
        let result = self.read(root, ["cat-file", "-s", object], cancel, 128)?;
        let size = std::str::from_utf8(&result.stdout)
            .map_err(|_| Error::Invalid)?
            .trim()
            .parse::<u64>()
            .map_err(|_| Error::Invalid)?;
        let mut summary = Summary {
            bytes: Some(size),
            ..Default::default()
        };
        if size > 0 && size < 1024 {
            let result = self.read(root, ["cat-file", "blob", object], cancel, 1024)?;
            let logical = lfs_size(&result.stdout);
            summary.lfs = logical.is_some();
            summary.binary = summary.lfs || result.stdout.contains(&0);
            summary.bytes = Some(logical.unwrap_or(size));
        }
        Ok(summary)
    }
    /// [`Self::blob_summary`] for two blobs in at most two Git processes instead of four:
    /// one `--batch-check` for sizes, then one `--batch` only for blobs under 1 KiB (LFS
    /// pointer and NUL checks). Each Git start costs about 150 ms on Windows.
    fn blob_summaries(
        &self,
        root: &Path,
        objects: [String; 2],
        cancel: &Cancellation,
    ) -> Result<[Summary; 2], Error> {
        let mut summaries = [Summary::default(), Summary::default()];
        let mut pending = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            if object.is_empty() {
                continue;
            }
            if !object_id(object) {
                return Err(Error::Invalid);
            }
            if object.bytes().all(|b| b == b'0') {
                summaries[index] = Summary { bytes: Some(0), absent: true, ..Default::default() };
            } else {
                pending.push(index);
            }
        }
        if pending.is_empty() {
            return Ok(summaries);
        }
        let batch = |format: &str, wanted: &[usize], max: usize| -> Result<Vec<u8>, Error> {
            let mut request = self.request(root, ["cat-file", format], Lifetime::Read, max);
            request.input = wanted.iter().map(|&i| format!("{}\n", objects[i])).collect::<String>().into_bytes();
            Ok(crate::git::require(process::run(&request, cancel, None)?)?.stdout)
        };
        let sizes = batch("--batch-check", &pending, 1024)?;
        let sizes = std::str::from_utf8(&sizes).map_err(|_| Error::Invalid)?;
        let mut small = Vec::new();
        for (&index, line) in pending.iter().zip(sizes.lines()) {
            // "<object> blob <size>"; anything else (missing, not a blob) is invalid.
            let mut fields = line.split(' ');
            let (Some(id), Some("blob"), Some(size), None) = (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(Error::Invalid);
            };
            let size = size.parse::<u64>().map_err(|_| Error::Invalid)?;
            if id != objects[index] {
                return Err(Error::Invalid);
            }
            summaries[index].bytes = Some(size);
            if size > 0 && size < 1024 {
                small.push(index);
            }
        }
        if sizes.lines().count() != pending.len() {
            return Err(Error::Invalid);
        }
        if small.is_empty() {
            return Ok(summaries);
        }
        let contents = batch("--batch", &small, 4096)?;
        let mut rest = contents.as_slice();
        for index in small {
            // "<object> blob <size>\n<content>\n"
            let end = rest.iter().position(|&b| b == b'\n').ok_or(Error::Invalid)?;
            let header = std::str::from_utf8(&rest[..end]).map_err(|_| Error::Invalid)?;
            let size = header
                .strip_prefix(&format!("{} blob ", objects[index]))
                .and_then(|size| size.parse::<usize>().ok())
                .ok_or(Error::Invalid)?;
            let content = rest.get(end + 1..end + 1 + size).ok_or(Error::Invalid)?;
            let logical = lfs_size(content);
            let summary = &mut summaries[index];
            summary.lfs = logical.is_some();
            summary.binary = summary.lfs || content.contains(&0);
            summary.bytes = Some(logical.unwrap_or(size as u64));
            rest = rest.get(end + 2 + size..).ok_or(Error::Invalid)?;
        }
        Ok(summaries)
    }
    pub(crate) fn hunk_attributes(
        &self,
        root: &Path,
        relative: &str,
        cancel: &Cancellation,
    ) -> Result<(bool, String), Error> {
        let output = self
            .read(
                root,
                [
                    "--literal-pathspecs",
                    "check-attr",
                    "-z",
                    "filter",
                    "working-tree-encoding",
                    "ident",
                    "text",
                    "eol",
                    "--",
                    relative,
                ],
                cancel,
                256 * 1024,
            )?
            .stdout;
        let text = std::str::from_utf8(&output).map_err(|_| Error::Invalid)?;
        let fields = text.split('\0').collect::<Vec<_>>();
        if fields.len() != 16 || !fields[15].is_empty() {
            return Err(Error::Invalid);
        }
        let mut supported = true;
        for triple in fields[..15].as_chunks::<3>().0 {
            if triple[0] != relative {
                return Err(Error::Invalid);
            }
            if matches!(triple[1], "filter" | "working-tree-encoding" | "ident")
                && !matches!(triple[2], "unspecified" | "unset")
            {
                supported = false;
            }
        }
        Ok((supported, hash(&output)))
    }
    pub fn file_diff(
        &self,
        context: &Context,
        entry: &Change,
        options: Options,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        self.file_diff_inner(context, entry, options, true, None, cancel)
    }

    pub fn file_diff_preview(
        &self,
        context: &Context,
        entry: &Change,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        self.file_diff_inner(context, entry, Options::default(), false, None, cancel)
    }
    /// [`Self::file_diff_preview`] of a staged row compared with `base` instead of HEAD:
    /// Amend's rows, which show the index against the last commit's parent
    /// ([`crate::working::AmendView`]).
    pub fn file_diff_preview_against(
        &self,
        context: &Context,
        entry: &Change,
        base: &str,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        if entry.group != Group::Staged || !object_id(base) {
            return Err(Error::Stale);
        }
        self.file_diff_inner(context, entry, Options::default(), false, Some(base), cancel)
    }

    fn file_diff_inner(
        &self,
        context: &Context,
        entry: &Change,
        options: Options,
        prepare_hunks: bool,
        base: Option<&str>,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        if !context.entries.contains(entry) {
            return Err(Error::Stale);
        }
        let root = &context.repository.worktree;
        let file = path(root, &entry.path)?;
        let staged = entry.group == Group::Staged;
        let new = matches!(entry.group, Group::Untracked | Group::Ignored);
        let submodule = entry.head_mode == "160000" || entry.index_mode == "160000";
        if !staged && has_reparse(root, &file)? {
            return Ok(FileDiff::empty(
                Kind::UnsupportedPath,
                Summary::default(),
                Summary::default(),
            ));
        }
        if !staged && file.is_dir() && !submodule {
            return Ok(FileDiff::empty(
                Kind::Directory,
                Summary::default(),
                Summary::default(),
            ));
        }
        // A read-only preview can check the selected index entry. Hunk
        // capabilities and complex paths still require the complete index stamp.
        let scoped_preview = !prepare_hunks && candidate(entry);
        if crate::identity::read(root)? != context.repository.identity
            || !scoped_preview && !self.index_unchanged(context, cancel)?
        {
            return Err(Error::Stale);
        }
        let before = file_stamp(&file)?;
        let (old, mut new_info) = if submodule {
            (Summary::default(), Summary::default())
        } else if staged {
            // Two blobs in one batch pair instead of a size and content read per blob.
            let [old, new] = self.blob_summaries(
                root,
                [entry.head_object.clone(), entry.index_object.clone()],
                cancel,
            )?;
            (old, new)
        } else if new {
            let absent = Summary {
                bytes: Some(0),
                absent: true,
                ..Default::default()
            };
            (absent, worktree_summary(&file)?)
        } else {
            (
                self.blob_summary(root, &entry.index_object, cancel)?,
                worktree_summary(&file)?,
            )
        };
        if !staged && old.lfs && !new_info.absent {
            new_info.lfs = true;
        }
        if old.absent && !new_info.absent {
            if !staged && !new_info.lfs {
                let attributes = self.read(
                    root,
                    [
                        "--literal-pathspecs",
                        "check-attr",
                        "-z",
                        "filter",
                        "--",
                        &entry.path,
                    ],
                    cancel,
                    128 * 1024,
                )?;
                new_info.lfs =
                    attributes.stdout == format!("{}\0filter\0lfs\0", entry.path).as_bytes();
            }
            new_info.binary |= new_info.lfs
                || Path::new(&entry.path)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("uasset"));
        }
        let hunk_candidate = prepare_hunks && candidate(entry) && !options.ignore_whitespace && !options.whole_file;
        let content = if hunk_candidate {
            content_stamp(root, &entry.path, cancel)?
        } else {
            String::new()
        };
        let mut result = if entry.group != Group::Conflicted && (old.binary || new_info.binary) {
            FileDiff::empty(Kind::Binary, old, new_info)
        } else {
            let mut args = context.filters.clone();
            args.extend(
                ["--literal-pathspecs", "-c", "core.quotepath=false", "diff"].map(OsString::from),
            );
            args.extend(common_args());
            if new {
                args.push("--no-index".into());
            } else if staged {
                args.push("--cached".into());
                args.extend(base.or(context.repository.head.as_deref()).map(OsString::from));
            }
            if options.ignore_whitespace {
                args.push("--ignore-all-space".into());
            }
            let mut paths = vec![];
            if new {
                paths.push("/dev/null".into());
            }
            paths.push(entry.path.clone());
            if staged && let Some(old) = &entry.original {
                paths.push(old.clone());
            }
            self.read_comparison(
                root, args, paths, old, new_info, submodule, options, new, cancel,
            )?
        };
        let index_matches = if scoped_preview {
            let output = self.read(
                root,
                ["--literal-pathspecs", "ls-files", "--stage", "-z", "--", &entry.path],
                cancel,
                128 * 1024,
            )?;
            let expected = format!("{} {} 0\t{}\0", entry.index_mode, entry.index_object, entry.path);
            output.stdout == expected.as_bytes()
        } else {
            self.index_unchanged(context, cancel)?
        };
        if !index_matches
            || crate::identity::read(root)? != context.repository.identity
            || !staged && file_stamp(&file)? != before
        {
            return Err(Error::Stale);
        }
        result.availability = if result.kind != Kind::Text {
            HunkAvailability::ContentType
        } else if !candidate(entry) {
            HunkAvailability::ChangeType
        } else if options.ignore_whitespace || options.whole_file {
            HunkAvailability::PreviewOptions
        } else {
            HunkAvailability::NoChanges
        };
        if hunk_candidate && result.kind == Kind::Text && !result.patch.is_empty() {
            if content_stamp(root, &entry.path, cancel)? != content {
                return Err(Error::HunkStale);
            }
            let (supported, attribute_stamp) = self.hunk_attributes(root, &entry.path, cancel)?;
            let hunks = parse_hunks(&result.patch);
            result.availability = if !supported {
                HunkAvailability::Filtered
            } else if hunks.is_none() {
                HunkAvailability::ChangeType
            } else if hunks.as_ref().unwrap().is_empty() {
                HunkAvailability::NoChanges
            } else {
                HunkAvailability::Available
            };
            if result.availability == HunkAvailability::Available {
                result.hunks = Some(Arc::new(HunkPreview {
                    context: context.clone(),
                    change: entry.clone(),
                    patch: result.patch.clone(),
                    content_stamp: content,
                    attribute_stamp,
                    hunks: hunks.unwrap(),
                }));
            }
        }
        let (old, new) = if staged {
            (Side::Blob(entry.head_object.clone()), Side::Blob(entry.index_object.clone()))
        } else {
            let old = if new { Side::Absent } else { Side::Blob(entry.index_object.clone()) };
            (old, Side::Worktree { path: entry.path.clone(), stamp: before })
        };
        Ok(result.with_file_extensions(entry).with_image(root, entry, old, new))
    }
    #[allow(clippy::too_many_arguments)]
    fn read_comparison(
        &self,
        root: &Path,
        args: Vec<OsString>,
        paths: Vec<String>,
        old: Summary,
        new: Summary,
        submodule: bool,
        options: Options,
        allow_one: bool,
        cancel: &Cancellation,
    ) -> Result<FileDiff, Error> {
        let read = |args| {
            process::run(&self.request(root, args, Lifetime::Read, MAX_BYTES), cancel, None)
        };
        let mut patch = args.clone();
        patch.push("--patch".into());
        patch.push(if options.whole_file { "--unified=20000" } else { "--unified=3" }.into());

        let mut combined = patch.clone();
        combined.extend(["--numstat", "-z", "--"].map(OsString::from));
        combined.extend(paths.iter().map(OsString::from));
        let output = read(combined)?;
        let limited = output.outcome == process::Outcome::OutputLimit;
        let combined = if limited {
            None
        } else {
            let output = diff_require(output, allow_one)?;
            split_comparison(output.stdout)
        };
        let (stats, patch_bytes) = if let Some((stats, patch)) = combined {
            (stats, Some(patch))
        } else {
            // Preserve bounded summaries for large output and Git formats
            // that do not combine the two sections with a NUL separator.
            let mut stat = args;
            stat.extend(["--numstat", "-z", "--"].map(OsString::from));
            stat.extend(paths.iter().map(OsString::from));
            let stat = diff_require(read(stat)?, allow_one)?;
            (parse_stats(&stat.stdout)?, None)
        };
        let (binary, added, removed) = stats;
        let mut diff = FileDiff::empty(
            if binary || old.lfs || new.lfs {
                Kind::Binary
            } else if submodule {
                Kind::Submodule
            } else {
                Kind::Text
            },
            old,
            new,
        );
        diff.added = added;
        diff.removed = removed;
        if diff.kind == Kind::Binary {
            return Ok(diff);
        }
        let patch_bytes = if let Some(bytes) = patch_bytes {
            bytes
        } else if limited {
            diff.kind = Kind::TooLarge;
            return Ok(diff);
        } else {
            patch.push("--".into());
            patch.extend(paths.into_iter().map(OsString::from));
            let output = read(patch)?;
            if output.outcome == process::Outcome::OutputLimit {
                diff.kind = Kind::TooLarge;
                return Ok(diff);
            }
            diff_require(output, allow_one)?.stdout
        };
        match String::from_utf8(patch_bytes) {
            Ok(patch) => match parse_lines(&patch) {
                Ok(lines) => {
                    diff.patch = patch;
                    diff.lines = lines;
                }
                Err(Error::Limit) => diff.kind = Kind::TooLarge,
                Err(e) => return Err(e),
            },
            Err(_) => diff.kind = Kind::UnsupportedEncoding,
        }
        Ok(diff)
    }
}
pub(crate) fn raw_changes(bytes: &[u8]) -> Result<Vec<Change>, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    if !text.is_empty() && !text.ends_with('\0') {
        return Err(Error::Invalid);
    }
    let records = text.split_terminator('\0').collect::<Vec<_>>();
    let mut i = 0;
    let mut entries = vec![];
    while i < records.len() {
        let fields = records[i].split(' ').collect::<Vec<_>>();
        if fields.len() != 5
            || !fields[0].starts_with(':')
            || fields[0].len() != 7
            || fields[1].len() != 6
            || !object_id(fields[2])
            || !object_id(fields[3])
        {
            return Err(Error::Invalid);
        }
        let code = fields[4]
            .chars()
            .next()
            .filter(|c| "MADRCT".contains(*c))
            .ok_or(Error::Invalid)?;
        i += 1;
        let mut name = *records.get(i).ok_or(Error::Invalid)?;
        i += 1;
        let original = if matches!(code, 'R' | 'C') {
            let old = Some(name.into());
            name = *records.get(i).ok_or(Error::Invalid)?;
            i += 1;
            old
        } else {
            None
        };
        if name.is_empty() || entries.len() >= 20000 {
            return Err(Error::Limit);
        }
        entries.push(Change {
            group: Group::Staged,
            path: name.into(),
            original,
            code,
            submodule: "N...".into(),
            head_object: fields[2].into(),
            index_object: fields[3].into(),
            head_mode: fields[0][1..].into(),
            index_mode: fields[1].into(),
            worktree_mode: String::new(),
        });
    }
    Ok(entries)
}
fn diff_require(result: process::Result, allow_one: bool) -> Result<process::Result, Error> {
    if result.success()
        || allow_one && result.outcome == process::Outcome::Exited && result.exit_code == 1
    {
        Ok(result)
    } else {
        Ok(git::require(result)?)
    }
}
fn common_args() -> Vec<OsString> {
    [
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--find-renames",
        "--submodule=short",
        "--ignore-submodules=dirty",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--no-relative",
        "--inter-hunk-context=0",
        "--output-indicator-new=+",
        "--output-indicator-old=-",
        "--output-indicator-context= ",
    ]
    .map(OsString::from)
    .to_vec()
}
fn worktree_summary(file: &Path) -> Result<Summary, Error> {
    let mut stream = match OpenOptions::new()
        .read(true)
        .share_mode(1 | 2 | 4)
        .open(file)
    {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Summary {
                bytes: Some(0),
                absent: true,
                ..Default::default()
            });
        }
        Err(e) => return Err(e.into()),
    };
    let size = stream.metadata()?.len();
    let mut prefix = vec![0u8; size.min(8192) as usize];
    stream.read_exact(&mut prefix)?;
    let logical = if size < 1024 { lfs_size(&prefix) } else { None };
    Ok(Summary {
        bytes: Some(logical.unwrap_or(size)),
        lfs: logical.is_some(),
        binary: logical.is_some() || prefix.contains(&0),
        absent: false,
    })
}
type DiffStats = (bool, u32, u32);
fn split_comparison(mut bytes: Vec<u8>) -> Option<(DiffStats, Vec<u8>)> {
    if bytes.is_empty() {
        return Some(((false, 0, 0), bytes));
    }
    let boundary = bytes.windows(2).position(|pair| pair == b"\0\0")?;
    let stats = parse_stats(&bytes[..=boundary]).ok()?;
    let patch = bytes.split_off(boundary + 2);
    Some((stats, patch))
}

fn parse_stats(bytes: &[u8]) -> Result<DiffStats, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    if !text.is_empty() && !text.ends_with('\0') {
        return Err(Error::Invalid);
    }
    let records = text.split_terminator('\0').collect::<Vec<_>>();
    let (mut binary, mut added, mut removed, mut i) = (false, 0u32, 0u32, 0usize);
    while i < records.len() {
        let fields = records[i].splitn(3, '\t').collect::<Vec<_>>();
        if fields.len() != 3 {
            return Err(Error::Invalid);
        }
        if fields[0] == "-" && fields[1] == "-" {
            binary = true;
        } else {
            added = added
                .checked_add(fields[0].parse::<u32>().map_err(|_| Error::Invalid)?)
                .ok_or(Error::Limit)?;
            removed = removed
                .checked_add(fields[1].parse::<u32>().map_err(|_| Error::Invalid)?)
                .ok_or(Error::Limit)?;
        }
        i += 1;
        if fields[2].is_empty() {
            if i + 1 >= records.len() {
                return Err(Error::Invalid);
            }
            i += 2;
        }
    }
    Ok((binary, added, removed))
}
fn range(value: &str, prefix: char) -> Option<(u32, u32)> {
    let value = value.strip_prefix(prefix)?;
    let (start, count) = value.split_once(',').unwrap_or((value, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}
fn header(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let tail = line.strip_prefix("@@ ")?;
    let (numbers, _) = tail.split_once(" @@")?;
    let (old, new) = numbers.split_once(' ')?;
    Some((range(old, '-')?, range(new, '+')?))
}
pub fn parse_lines(patch: &str) -> Result<Vec<Line>, Error> {
    if patch.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    let (mut old, mut new) = (None, None);
    let mut lines = vec![];
    for text in patch.split('\n') {
        if lines.len() >= 20000 || text.encode_utf16().count() > 16384 {
            return Err(Error::Limit);
        }
        let mut row = Line {
            kind: LineKind::Metadata,
            text: text.into(),
            old: None,
            new: None,
        };
        if text.starts_with("@@") {
            let counts = header(text);
            old = counts.map(|p| p.0.0);
            new = counts.map(|p| p.1.0);
            row.kind = LineKind::Hunk;
        } else if old.is_some() && new.is_some() {
            match text.as_bytes().first() {
                Some(b'+') => {
                    row.kind = LineKind::Added;
                    row.new = new;
                    new = new.and_then(|n| n.checked_add(1));
                    row.text = text[1..].into();
                }
                Some(b'-') => {
                    row.kind = LineKind::Removed;
                    row.old = old;
                    old = old.and_then(|n| n.checked_add(1));
                    row.text = text[1..].into();
                }
                Some(b' ') => {
                    row.kind = LineKind::Context;
                    row.old = old;
                    row.new = new;
                    old = old.and_then(|n| n.checked_add(1));
                    new = new.and_then(|n| n.checked_add(1));
                    row.text = text[1..].into();
                }
                _ => {
                    if text.starts_with("diff ") {
                        old = None;
                        new = None;
                    }
                }
            }
        }
        lines.push(row);
    }
    Ok(lines)
}
fn parse_hunks(patch: &str) -> Option<Vec<Hunk>> {
    let lines = patch.split('\n').collect::<Vec<_>>();
    if lines.len() < 6 || lines.last() != Some(&"") || !lines[0].starts_with("diff --git ") {
        return None;
    }
    let fields = lines[1].split(' ').collect::<Vec<_>>();
    if fields.len() != 3 || fields[0] != "index" || !matches!(fields[2], "100644" | "100755") {
        return None;
    }
    let (old, new) = fields[1].split_once("..")?;
    if old.is_empty()
        || new.is_empty()
        || !old
            .bytes()
            .chain(new.bytes())
            .all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    if !(lines[2].starts_with("--- a/") || lines[2].starts_with("--- \"a/"))
        || !(lines[3].starts_with("+++ b/") || lines[3].starts_with("+++ \"b/"))
    {
        return None;
    }
    let mut hunks = vec![];
    let mut i = 4;
    while i < lines.len() - 1 {
        let start = i;
        let expected = header(lines[i])?;
        i += 1;
        let (mut old, mut new, mut changed) = (0u32, 0u32, false);
        while i < lines.len() - 1 && !lines[i].starts_with("@@") {
            match lines[i].as_bytes().first() {
                Some(b' ') => {
                    old += 1;
                    new += 1;
                }
                Some(b'+') => {
                    new += 1;
                    changed = true;
                }
                Some(b'-') => {
                    old += 1;
                    changed = true;
                }
                Some(b'\\') if lines[i] == "\\ No newline at end of file" => {}
                _ => return None,
            }
            i += 1;
        }
        if !changed || old != expected.0.1 || new != expected.1.1 {
            return None;
        }
        hunks.push(Hunk {
            id: hunks.len(),
            start,
            count: i - start,
            header: lines[start].into(),
        });
    }
    Some(hunks)
}
