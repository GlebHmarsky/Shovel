//! Standard LFS status uses local pointer hashes; reads never invoke filters or
//! hydrate assets. Unsupported pointers and uncertain file reads stay visible.
use crate::{
    git::{self, Git},
    process::{self, Cancellation, Lifetime},
    working::{Change, Error, Group, path},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::Mutex,
};
impl crate::working::Context {
    /// Whether this read found a Git LFS filter configured, so a command that writes
    /// files (checkout, discard) may download LFS objects and need to sign in.
    pub fn lfs_filter(&self) -> bool {
        self.filters
            .iter()
            .any(|f| f.to_str().is_some_and(|f| f.starts_with("filter.lfs.")))
    }
}
#[derive(Clone)]
pub(crate) struct Pointer {
    pub(crate) oid: String,
    pub(crate) size: u64,
}
pub(crate) fn pointer(bytes: &[u8]) -> Option<Pointer> {
    let text = std::str::from_utf8(bytes).ok()?;
    let lines = text.split('\n').collect::<Vec<_>>();
    if lines.len() != 4
        || lines[0] != "version https://git-lfs.github.com/spec/v1"
        || !lines[3].is_empty()
    {
        return None;
    }
    let oid = lines[1].strip_prefix("oid sha256:")?;
    if oid.len() != 64
        || !oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let size = lines[2].strip_prefix("size ")?;
    if size.is_empty() || !size.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Pointer {
        oid: oid.into(),
        size: size.parse().ok()?,
    })
}
/// `filter`, `text` and `working-tree-encoding` of each path, as `check-attr` printed them.
pub(crate) type Attributes = BTreeMap<String, [String; 3]>;
/// The [`Attributes`] of `paths` from one `check-attr`, so one action that asks several
/// questions about the same files (discard: content check, status, downloads) starts Git once.
pub(crate) fn attributes(
    git: &Git,
    root: &Path,
    paths: &[&str],
    cancel: &Cancellation,
) -> Result<Attributes, Error> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut request = git.request(
        root,
        [
            "--literal-pathspecs",
            "check-attr",
            "--stdin",
            "-z",
            "filter",
            "text",
            "working-tree-encoding",
        ],
        Lifetime::Read,
        4 * 1024 * 1024,
    );
    request.input = paths.iter().flat_map(|p| p.bytes().chain([0])).collect();
    let output = git::require(process::run(&request, cancel, None)?)?.stdout;
    let fields = std::str::from_utf8(&output)
        .map_err(|_| Error::Invalid)?
        .split_terminator('\0')
        .collect::<Vec<_>>();
    if output.last() != Some(&0) || fields.len() != paths.len() * 9 {
        return Err(Error::Invalid);
    }
    let mut known = BTreeMap::new();
    for f in fields.as_chunks::<9>().0 {
        if f[0] != f[3] || f[0] != f[6] || [f[1], f[4], f[7]] != ["filter", "text", "working-tree-encoding"] {
            return Err(Error::Invalid);
        }
        known.insert(f[0].to_owned(), [f[2].to_owned(), f[5].to_owned(), f[8].to_owned()]);
    }
    Ok(known)
}
pub(crate) fn normalize(
    git: &Git,
    root: &Path,
    entries: &mut Vec<Change>,
    cancel: &Cancellation,
) -> Result<(), Error> {
    normalize_known(git, root, entries, None, cancel)
}
/// [`normalize`], taking the `filter` of paths in `known` from it instead of `check-attr`.
pub(crate) fn normalize_known(
    git: &Git,
    root: &Path,
    entries: &mut Vec<Change>,
    known: Option<&Attributes>,
    cancel: &Cancellation,
) -> Result<(), Error> {
    let candidates = entries
        .iter()
        .filter(|e| {
            e.group == Group::Unstaged
                && e.code == 'M'
                && e.original.is_none()
                && matches!(e.index_mode.as_str(), "100644" | "100755")
                && e.index_mode == e.worktree_mode
                && matches!(e.index_object.len(), 40 | 64)
                && e.index_object.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .collect::<Vec<_>>();
    let mut clean = BTreeSet::new();
    let mut pointers = BTreeMap::new();
    for batch in candidates.chunks(64) {
        if batch
            .iter()
            .map(|e| e.path.encode_utf16().count() + 3)
            .sum::<usize>()
            > 16000
        {
            continue;
        }
        let mut lfs = BTreeSet::new();
        let unknown = batch
            .iter()
            .filter(|e| match known.and_then(|known| known.get(&e.path)) {
                Some([filter, ..]) => {
                    if filter == "lfs" {
                        lfs.insert(e.path.clone());
                    }
                    false
                }
                None => true,
            })
            .collect::<Vec<_>>();
        if !unknown.is_empty() {
            let mut args = ["--literal-pathspecs", "check-attr", "-z", "filter", "--"]
                .map(OsString::from)
                .to_vec();
            args.extend(unknown.iter().map(|e| OsString::from(&e.path)));
            let attributes = git.read(root, args, cancel, 256 * 1024)?.stdout;
            let fields = std::str::from_utf8(&attributes)
                .map_err(|_| Error::Invalid)?
                .split_terminator('\0')
                .collect::<Vec<_>>();
            if fields.len() % 3 != 0 {
                return Err(Error::Invalid);
            }
            lfs.extend(
                fields
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|f| f[1] == "filter" && f[2] == "lfs")
                    .map(|f| f[0].to_owned()),
            );
        }
        let selected = batch
            .iter()
            .filter(|e| lfs.contains(e.path.as_str()))
            .collect::<Vec<_>>();
        let hashes = selected
            .iter()
            .map(|e| e.index_object.clone())
            .filter(|h| !pointers.contains_key(h))
            .collect::<BTreeSet<_>>();
        read_pointers(git, root, &hashes, &mut pointers, cancel)?;
        for entry in selected {
            if cancel.is_cancelled() {
                return Err(Error::Io(std::io::ErrorKind::Interrupted.into()));
            }
            if let Some(Some(pointer)) = pointers.get(&entry.index_object)
                && remembered_content(root, &entry.path, pointer, cancel) == Some(true)
            {
                clean.insert(entry.path.clone());
            }
        }
    }
    entries.retain(|e| e.group != Group::Unstaged || !clean.contains(&e.path));
    Ok(())
}
fn read_pointers(
    git: &Git,
    root: &Path,
    hashes: &BTreeSet<String>,
    pointers: &mut BTreeMap<String, Option<Pointer>>,
    cancel: &Cancellation,
) -> Result<(), Error> {
    // An object's bytes never change, so neither does whether it is a pointer.
    let hashes = {
        let cache = POINTERS.lock().unwrap_or_else(|e| e.into_inner());
        let mut unknown = BTreeSet::new();
        for hash in hashes {
            match cache.get(hash) {
                Some(pointer) => {
                    pointers.insert(hash.clone(), pointer.clone());
                }
                None => {
                    unknown.insert(hash.clone());
                }
            }
        }
        unknown
    };
    let hashes = &hashes;
    if !hashes.is_empty() {
        let mut request = git.request(
            root,
            [
                "cat-file",
                "--batch-check=%(objectname) %(objecttype) %(objectsize)",
            ],
            Lifetime::Read,
            65536,
        );
        request.input = hashes
            .iter()
            .map(|h| format!("{h}\n"))
            .collect::<String>()
            .into_bytes();
        let sizes = git::require(process::run(&request, cancel, None)?)?.stdout;
        let mut small = Vec::new();
        for line in std::str::from_utf8(&sizes)
            .map_err(|_| Error::Invalid)?
            .lines()
        {
            let fields = line.split(' ').collect::<Vec<_>>();
            if fields.len() != 3 || !hashes.contains(fields[0]) {
                return Err(Error::Invalid);
            }
            let size = fields[2].parse::<usize>().map_err(|_| Error::Invalid)?;
            if fields[1] == "blob" && size > 0 && size < 1024 {
                small.push((fields[0].to_owned(), size));
            } else {
                pointers.insert(fields[0].to_owned(), None);
            }
        }
        if !small.is_empty() {
            // Each small blob prints a header line, at most 1023 bytes and a newline.
            let limit = (small.len() * 1104).max(128 * 1024);
            let mut request = git.request(root, ["cat-file", "--batch"], Lifetime::Read, limit);
            request.input = small
                .iter()
                .map(|(h, _)| format!("{h}\n"))
                .collect::<String>()
                .into_bytes();
            let bytes = git::require(process::run(&request, cancel, None)?)?.stdout;
            let mut offset = 0;
            for (hash, size) in small {
                let end = bytes
                    .get(offset..)
                    .ok_or(Error::Invalid)?
                    .iter()
                    .position(|b| *b == b'\n')
                    .ok_or(Error::Invalid)?
                    + offset;
                if bytes.get(offset..end) != Some(format!("{hash} blob {size}").as_bytes())
                    || bytes.get(end + size + 1) != Some(&b'\n')
                {
                    return Err(Error::Invalid);
                }
                pointers.insert(hash, pointer(&bytes[end + 1..end + size + 1]));
                offset = end + size + 2;
            }
            if offset != bytes.len() {
                return Err(Error::Invalid);
            }
        }
        let mut cache = POINTERS.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() > 65536 {
            cache.clear();
        }
        for hash in hashes {
            if let Some(pointer) = pointers.get(hash) {
                cache.insert(hash.clone(), pointer.clone());
            }
        }
    }
    Ok(())
}
/// Each object's pointer (or that it is none), process-wide: object IDs name immutable bytes.
static POINTERS: std::sync::LazyLock<Mutex<HashMap<String, Option<Pointer>>>> =
    std::sync::LazyLock::new(Default::default);

/// Recheck the reviewed standard-LFS subset independently of Git's stat cache:
/// the selected rows whose files differ from their index pointer, each with that
/// pointer. Unsupported attributes/index flags/objects fall back to normal status.
/// `attributes` holds the selection's [`attributes`]; the files are always hashed again.
pub(crate) fn discard_changes(
    git: &Git,
    context: &crate::working::Context,
    selected: &[Change],
    attributes: &Attributes,
    cancel: &Cancellation,
) -> Result<Option<Vec<(Change, Pointer)>>, Error> {
    if !context.standard_lfs
        || selected.is_empty()
        || selected.len() > 128
        || selected.iter().any(|e| {
            e.group != Group::Unstaged
                || e.code != 'M'
                || e.original.is_some()
                || e.submodule != "N..."
                || e.index_mode != "100644"
                || e.worktree_mode != e.index_mode
        })
    {
        return Ok(None);
    }
    let paths = selected
        .iter()
        .map(|e| e.path.as_str())
        .collect::<BTreeSet<_>>();
    if paths.len() != selected.len()
        || paths
            .iter()
            .map(|p| p.encode_utf16().count() + 3)
            .sum::<usize>()
            >= 16000
    {
        return Ok(None);
    }
    // Attributes first: a selection without Git LFS needs no index read.
    if paths.iter().any(|path| {
        attributes.get(*path).is_none_or(|[filter, text, encoding]| {
            filter != "lfs" || text != "unset" || encoding != "unspecified"
        })
    }) {
        return Ok(None);
    }
    let root = &context.repository.worktree;
    let mut args = vec![
        "--literal-pathspecs",
        "ls-files",
        "--stage",
        "-v",
        "-z",
        "--",
    ];
    args.extend(paths.iter().copied());
    let index = git.read(root, args, cancel, 256 * 1024)?.stdout;
    let actual = std::str::from_utf8(&index)
        .map_err(|_| Error::Invalid)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    let expected = selected
        .iter()
        .map(|e| format!("H {} {} 0\t{}", e.index_mode, e.index_object, e.path))
        .collect();
    if index.last() != Some(&0) || actual != expected {
        return Ok(None);
    }
    let mut pointers = BTreeMap::new();
    read_pointers(
        git,
        root,
        &selected.iter().map(|e| e.index_object.clone()).collect(),
        &mut pointers,
        cancel,
    )?;
    let mut changed = Vec::new();
    for entry in selected {
        let Some(Some(pointer)) = pointers.get(&entry.index_object) else {
            return Ok(None);
        };
        if pointer.size < 1024 {
            return Ok(None);
        }
        match matches_content(root, &entry.path, pointer, cancel) {
            Some(true) => {}
            Some(false) => changed.push((entry.clone(), pointer.clone())),
            None => return Ok(None),
        }
    }
    Ok(Some(changed))
}
/// The paths of selected rows whose restored blob is a standard Git LFS pointer without a
/// complete object in the local store, so writing them would download it. `known` is
/// [`discard_changes`]'s result when it applied; otherwise pointers are read, with the
/// `filter` of each selected path from `attributes`.
/// A store elsewhere (`lfs.storage`) only makes objects look missing, which costs time.
pub(crate) fn missing_objects(
    git: &Git,
    context: &crate::working::Context,
    selected: &[Change],
    known: Option<&[(Change, Pointer)]>,
    attributes: &Attributes,
    cancel: &Cancellation,
) -> Result<Vec<String>, Error> {
    if !context.standard_lfs {
        return Ok(Vec::new());
    }
    let root = &context.repository.worktree;
    let mut objects = Vec::new();
    if let Some(known) = known {
        objects.extend(known.iter().map(|(e, p)| (e.path.clone(), p.clone())));
    } else {
        // The blob each row's file is written from: the index's for unstaged rows, HEAD's
        // (at the original path of a rename) for staged ones.
        let candidates = selected
            .iter()
            .filter_map(|e| {
                let (path, mode, object) = match (e.group, e.code) {
                    (Group::Unstaged, _) => (&e.path, &e.index_mode, &e.index_object),
                    (Group::Staged, 'A' | 'C') => return None,
                    (Group::Staged, 'R') => (e.original.as_ref()?, &e.head_mode, &e.head_object),
                    (Group::Staged, _) => (&e.path, &e.head_mode, &e.head_object),
                    _ => return None,
                };
                (matches!(mode.as_str(), "100644" | "100755")
                    && matches!(object.len(), 40 | 64)
                    && object.bytes().all(|b| b.is_ascii_hexdigit()))
                .then_some((path, object))
            })
            .collect::<Vec<_>>();
        let candidates = candidates
            .into_iter()
            .map(|(path, object)| match attributes.get(path) {
                Some([filter, ..]) => Ok((filter == "lfs").then_some((path, object))),
                None => Err(Error::Invalid),
            })
            .filter_map(Result::transpose)
            .collect::<Result<Vec<_>, _>>()?;
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let mut pointers = BTreeMap::new();
        read_pointers(
            git,
            root,
            &candidates.iter().map(|(_, object)| (*object).clone()).collect(),
            &mut pointers,
            cancel,
        )?;
        for (path, object) in candidates {
            if let Some(Some(pointer)) = pointers.get(object) {
                objects.push((path.clone(), pointer.clone()));
            }
        }
    }
    let store = context.repository.common_directory.join("lfs").join("objects");
    Ok(objects
        .into_iter()
        .filter(|(_, p)| {
            fs::metadata(store.join(&p.oid[..2]).join(&p.oid[2..4]).join(&p.oid))
                .map_or(true, |m| !m.is_file() || m.len() != p.size)
        })
        .map(|(path, _)| path)
        .collect())
}
/// The stat data that every write to a file changes: size, the file's identity on its volume,
/// and its creation, last-write and change times. The change time (NTFS `ChangeTime`) also
/// moves when a tool restores the last-write time afterwards.
#[derive(Clone, PartialEq, Eq)]
struct Stamp([u64; 7]);
fn stamp(file: &fs::File) -> Option<Stamp> {
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };
    let handle = file.as_raw_handle();
    let mut basic = FILE_BASIC_INFO::default();
    let mut identity = BY_HANDLE_FILE_INFORMATION::default();
    // Both write only into the structures passed, sized as declared, for an open handle.
    let ok = unsafe {
        GetFileInformationByHandleEx(handle, FileBasicInfo, (&raw mut basic).cast(), size_of::<FILE_BASIC_INFO>() as u32) != 0
            && GetFileInformationByHandle(handle, &mut identity) != 0
    };
    ok.then(|| {
        Stamp([
            u64::from(identity.nFileSizeHigh) << 32 | u64::from(identity.nFileSizeLow),
            u64::from(identity.nFileIndexHigh) << 32 | u64::from(identity.nFileIndexLow),
            u64::from(identity.dwVolumeSerialNumber),
            basic.CreationTime as u64,
            basic.LastWriteTime as u64,
            basic.ChangeTime as u64,
            u64::from(basic.FileAttributes),
        ])
    })
}
/// Whether the last write and change in `stamp` are at least 2 s old.
fn settled(stamp: &Stamp) -> bool {
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| UNIX_EPOCH_AS_FILETIME + (d.as_nanos() / 100) as u64);
    let newest = stamp.0[4].max(stamp.0[5]);
    newest.saturating_add(20_000_000) <= now
}
/// Hash results of status reads by file and pointer, with the file's [`Stamp`] when hashed.
/// A file's stamp when hashed, the pointer object it was compared with, and whether it matched.
type Hashed = (Stamp, String, bool);
static HASHED: std::sync::LazyLock<Mutex<HashMap<PathBuf, Hashed>>> =
    std::sync::LazyLock::new(Default::default);
/// [`matches_content`] for a status read: a file whose [`Stamp`] is the one it had when it was
/// last hashed against the same pointer keeps that answer instead of being read again. Every
/// write moves the stamp, so this never hides a change; a file is hashed again after any write,
/// rename over it or attribute change. Discard does not use it and always hashes.
fn remembered_content(
    root: &Path,
    relative: &str,
    pointer: &Pointer,
    cancel: &Cancellation,
) -> Option<bool> {
    let file = path(root, relative).ok()?;
    let before = OpenOptions::new()
        .read(true)
        .share_mode(7)
        .open(&file)
        .ok()
        .and_then(|handle| stamp(&handle));
    if let Some(before) = &before
        && let Some((known, oid, clean)) = HASHED.lock().unwrap_or_else(|e| e.into_inner()).get(&file)
        && known == before
        && *oid == pointer.oid
    {
        return Some(*clean);
    }
    let result = matches_content(root, relative, pointer, cancel)?;
    let after = OpenOptions::new()
        .read(true)
        .share_mode(7)
        .open(&file)
        .ok()
        .and_then(|handle| stamp(&handle));
    // Remembered only when nothing moved while the file was read, and only once its last
    // write is older than the clock's granularity (as Git does for racily clean entries): a
    // same-size write in the same tick would otherwise keep the stamp.
    if let (Some(before), Some(after)) = (before, after)
        && before == after
        && settled(&after)
        && !cancel.is_cancelled()
    {
        let mut cache = HASHED.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() > 16384 {
            cache.clear();
        }
        cache.insert(file, (after, pointer.oid.clone(), result));
    }
    Some(result)
}
fn matches_content(
    root: &Path,
    relative: &str,
    pointer: &Pointer,
    cancel: &Cancellation,
) -> Option<bool> {
    fn read(
        root: &Path,
        relative: &str,
        pointer: &Pointer,
        cancel: &Cancellation,
    ) -> std::io::Result<bool> {
        let file = path(root, relative).map_err(std::io::Error::other)?;
        let mut ancestor = file.as_path();
        while ancestor != root {
            if fs::symlink_metadata(ancestor)?.file_attributes() & 0x400 != 0 {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            ancestor = ancestor.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        }
        let mut stream = OpenOptions::new().read(true).share_mode(1).open(&file)?;
        let before = stream.metadata()?;
        if !before.is_file() || before.len() != pointer.size {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            if cancel.is_cancelled() {
                return Ok(false);
            }
            let count = stream.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        let after = stream.metadata()?;
        Ok(before.len() == after.len()
            && before.last_write_time() == after.last_write_time()
            && format!("{:x}", digest.finalize()) == pointer.oid)
    }
    read(root, relative, pointer, cancel).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves the file's write and change times an hour back, as if it settled long ago.
    fn age(file: &Path) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx, SetFileInformationByHandle,
        };
        let handle = fs::File::options().write(true).open(file).unwrap();
        let mut basic = FILE_BASIC_INFO::default();
        let size = size_of::<FILE_BASIC_INFO>() as u32;
        // Both use only the structure passed, sized as declared, for an open handle.
        unsafe {
            assert_ne!(GetFileInformationByHandleEx(handle.as_raw_handle(), FileBasicInfo, (&raw mut basic).cast(), size), 0);
            basic.LastWriteTime -= 36_000_000_000;
            basic.ChangeTime -= 36_000_000_000;
            assert_ne!(SetFileInformationByHandle(handle.as_raw_handle(), FileBasicInfo, (&raw const basic).cast(), size), 0);
        }
    }

    #[test]
    fn remembered_hashes_follow_every_write_even_one_that_restores_size_and_time() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("asset.bin");
        fs::write(&file, b"original bytes").unwrap();
        let pointer = |bytes: &[u8]| Pointer { oid: format!("{:x}", Sha256::digest(bytes)), size: bytes.len() as u64 };
        let clean = pointer(b"original bytes");
        let cancel = Cancellation::default();
        // A file written just now is hashed but not remembered.
        assert_eq!(remembered_content(temp.path(), "asset.bin", &clean, &cancel), Some(true));
        assert!(HASHED.lock().unwrap().get(&file).is_none());
        age(&file);
        assert_eq!(remembered_content(temp.path(), "asset.bin", &clean, &cancel), Some(true));
        assert!(HASHED.lock().unwrap().get(&file).is_some_and(|(_, oid, clean)| *oid == pointer(b"original bytes").oid && *clean));
        assert_eq!(remembered_content(temp.path(), "asset.bin", &clean, &cancel), Some(true));
        // Same size, and the last-write time put back as a careful tool would.
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        fs::write(&file, b"replaced bytes").unwrap();
        fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
        assert_eq!(remembered_content(temp.path(), "asset.bin", &clean, &cancel), Some(false));
        assert_eq!(remembered_content(temp.path(), "asset.bin", &pointer(b"replaced bytes"), &cancel), Some(true));
    }
}
