//! Bytes of image files for diff previews: blobs by object id, working files, and LFS objects
//! already in the local store. Reads never run filters, hydrate LFS assets or use the network.
use crate::{
    diff::{file_stamp, has_reparse},
    git::{self, Git},
    object_id,
    process::{self, Cancellation, Lifetime},
    working::{Change, Error, path},
};
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

/// The largest side Shovel reads for a preview.
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// One side of an image comparison.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Absent,
    /// A blob by object id.
    Blob(String),
    /// A working file by repository-relative path, with the size and write time the diff saw.
    Worktree { path: String, stamp: Option<(u64, u64)> },
}

/// Where a binary image diff's old and new bytes come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sources {
    pub root: PathBuf,
    pub old: Side,
    pub new: Side,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Content {
    /// The file's bytes; `lfs` when they came from the local LFS store.
    Bytes { data: Vec<u8>, lfs: bool },
    /// Over [`MAX_BYTES`]; the size in bytes.
    TooLarge(u64),
    /// An LFS pointer whose object is not in the local store; the pointer text.
    LfsMissing(String),
}

/// Whether Shovel can preview a file with this name: PNG, JPEG, GIF, BMP or ICO.
pub fn is_image(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg", "gif", "bmp", "ico"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// A regular-file image change (not a link or submodule) that a preview can read.
pub(crate) fn previewable(entry: &Change) -> bool {
    let regular = |mode: &str| matches!(mode, "" | "000000" | "100644" | "100755");
    is_image(&entry.path)
        && entry.original.as_deref().is_none_or(is_image)
        && regular(&entry.head_mode)
        && regular(&entry.index_mode)
        && regular(&entry.worktree_mode)
}

impl Git {
    /// The bytes of one side, capped at [`MAX_BYTES`]. A working file that changed since the
    /// diff was read is [`Error::Stale`].
    pub fn image_content(&self, root: &Path, side: &Side, cancel: &Cancellation) -> Result<Content, Error> {
        let data = match side {
            Side::Absent => return Err(Error::Invalid),
            Side::Blob(id) => {
                if !object_id::is_full(id) {
                    return Err(Error::Invalid);
                }
                let request = self.request(root, ["cat-file", "blob", id], Lifetime::Read, MAX_BYTES as usize + 1);
                let result = process::run(&request, cancel, None)?;
                if result.outcome == process::Outcome::OutputLimit {
                    let size = self.read(root, ["cat-file", "-s", id], cancel, 128)?.stdout;
                    let size = std::str::from_utf8(&size).ok().and_then(|s| s.trim().parse().ok()).ok_or(Error::Invalid)?;
                    return Ok(Content::TooLarge(size));
                }
                git::require(result)?.stdout
            }
            Side::Worktree { path: relative, stamp } => {
                let file = path(root, relative)?;
                if has_reparse(root, &file)? {
                    return Err(Error::InvalidPath);
                }
                let data = match read_capped(&file)? {
                    Ok(data) => data,
                    Err(size) => return Ok(Content::TooLarge(size)),
                };
                if file_stamp(&file)? != *stamp {
                    return Err(Error::Stale);
                }
                data
            }
        };
        self.smudged(root, data, cancel)
    }

    /// `data`, or for an LFS pointer the object it names from the local store.
    fn smudged(&self, root: &Path, data: Vec<u8>, cancel: &Cancellation) -> Result<Content, Error> {
        let Some(pointer) = crate::lfs::pointer(&data) else {
            return Ok(Content::Bytes { data, lfs: false });
        };
        if pointer.size > MAX_BYTES {
            return Ok(Content::TooLarge(pointer.size));
        }
        let missing = || Ok(Content::LfsMissing(String::from_utf8_lossy(&data).into_owned()));
        let common = self
            .read(root, ["rev-parse", "--path-format=absolute", "--git-common-dir"], cancel, 32 * 1024)?
            .stdout;
        let common = PathBuf::from(std::str::from_utf8(&common).map_err(|_| Error::Invalid)?.trim_end());
        let oid = &pointer.oid;
        let object = common.join("lfs").join("objects").join(&oid[..2]).join(&oid[2..4]).join(oid);
        let content = match read_capped(&object) {
            Ok(Ok(content)) => content,
            Ok(Err(_)) => return missing(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return missing(),
            Err(error) => return Err(error.into()),
        };
        // A partial download or a damaged store object is not the image the pointer names.
        if content.len() as u64 != pointer.size || format!("{:x}", Sha256::digest(&content)) != *oid {
            return missing();
        }
        Ok(Content::Bytes { data: content, lfs: true })
    }
}

/// A file's bytes, or its size when it is over [`MAX_BYTES`].
fn read_capped(file: &Path) -> std::io::Result<Result<Vec<u8>, u64>> {
    let mut stream = OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(file)?;
    let size = stream.metadata()?.len();
    if size > MAX_BYTES {
        return Ok(Err(size));
    }
    let mut data = Vec::with_capacity(size as usize);
    stream.by_ref().take(MAX_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        return Ok(Err(data.len() as u64));
    }
    Ok(Ok(data))
}
