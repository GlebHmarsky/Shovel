//! The `.git/index` file and Git's `ls-files --stage --debug` listing of it, both read
//! without a size limit: the file is walked entry by entry, and the listing is stamped
//! piece by piece as Git writes it.
use crate::working::Error;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Whether `bytes` is a whole, ordinary index file: header, entries and extensions all
/// well formed up to the trailing hash, with no required extension. Required (lowercase)
/// extensions, today `link` (split index) and `sdir` (sparse index), make the file's
/// meaning depend on more than its bytes, so only Git's own reader may interpret it.
pub(crate) fn ordinary(bytes: &[u8]) -> bool {
    // The index does not name its hash; a SHA-1 and a SHA-256 walk cannot both fit.
    let walks = [20, 32].map(|hash| walk(bytes, hash));
    walks.iter().any(|walk| walk == &Some(true)) && !walks.contains(&Some(false))
}

/// `Some(true)` for an ordinary index with `hash`-byte object names and trailer,
/// `Some(false)` for a well-formed one with a required extension, `None` otherwise.
fn walk(bytes: &[u8], hash: usize) -> Option<bool> {
    let body = bytes.len().checked_sub(hash)?;
    let word = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(..4)? != b"DIRC" {
        return None;
    }
    let version = word(4)?;
    if !(2..=4).contains(&version) {
        return None;
    }
    let mut at = 12;
    // Version 4 names drop the previous name's prefix: only its length is needed here.
    let mut previous = 0usize;
    for _ in 0..word(8)? {
        let flags = u16::from_be_bytes(bytes.get(at + 40 + hash..at + 42 + hash)?.try_into().ok()?);
        let extended = flags & 0x4000 != 0;
        if extended && version < 3 {
            return None;
        }
        let mut name = at + 42 + hash + if extended { 2 } else { 0 };
        if version == 4 {
            let (strip, length) = varint(bytes.get(name..body)?)?;
            name += length;
            let suffix = bytes.get(name..body)?.iter().position(|b| *b == 0)?;
            previous = previous.checked_sub(strip)? + suffix;
            at = name + suffix + 1;
        } else {
            let length = bytes.get(name..body)?.iter().position(|b| *b == 0)?;
            // Names of 0xFFF bytes or more store 0xFFF.
            if usize::from(flags & 0xFFF) != length.min(0xFFF) {
                return None;
            }
            let end = (name - at + length + 8) / 8 * 8 + at;
            if bytes.get(name + length..end)?.iter().any(|b| *b != 0) {
                return None;
            }
            at = end;
        }
        if at > body {
            return None;
        }
    }
    let mut ordinary = true;
    while at < body {
        let signature = bytes.get(at..at + 4)?;
        let size = usize::try_from(word(at + 4)?).ok()?;
        ordinary &= signature[0].is_ascii_uppercase();
        at = at.checked_add(8 + size).filter(|end| *end <= body)?;
    }
    Some(ordinary)
}

/// Git's offset varint (`decode_varint`): the value and its length in bytes.
fn varint(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut value = usize::from(*bytes.first()? & 0x7F);
    let mut length = 1;
    while bytes[length - 1] & 0x80 != 0 {
        value = value.checked_add(1)?.checked_mul(128)? | usize::from(*bytes.get(length)? & 0x7F);
        length += 1;
    }
    Some((value, length))
}

/// One entry of the listing can be no longer than this: Git's longest path, its debug lines
/// and room to spare. A longer unfinished entry is malformed output.
const ENTRY_LIMIT: usize = 1024 * 1024;

/// The semantic stamp of an `ls-files --stage --debug -z` listing, fed in pieces of any size.
/// With targets it also stamps every other entry, and it can keep the listing itself while
/// that stays small.
pub(crate) struct ListingStamps {
    digest: Sha256,
    outside: Option<(Sha256, BTreeSet<String>)>,
    /// The start of an entry whose end has not arrived yet.
    pending: Vec<u8>,
    kept: Option<Vec<u8>>,
    keep_limit: usize,
    invalid: bool,
}

impl ListingStamps {
    /// A stamper that keeps the listing while it is at most `keep_limit` bytes (0 keeps none).
    pub(crate) fn new(targets: &BTreeSet<&str>, keep_limit: usize) -> Self {
        Self {
            digest: Sha256::new(),
            outside: (!targets.is_empty())
                .then(|| (Sha256::new(), targets.iter().map(|t| (*t).to_owned()).collect())),
            pending: Vec::new(),
            kept: (keep_limit > 0).then(Vec::new),
            keep_limit,
            invalid: false,
        }
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        if let Some(kept) = &mut self.kept {
            if kept.len() + bytes.len() <= self.keep_limit {
                kept.extend_from_slice(bytes);
            } else {
                self.kept = None;
            }
        }
        if self.invalid {
            return;
        }
        self.pending.extend_from_slice(bytes);
        let mut offset = 0;
        loop {
            match self.entry(offset) {
                Ok(Some(end)) => offset = end,
                Ok(None) => break,
                Err(_) => {
                    self.invalid = true;
                    break;
                }
            }
        }
        self.pending.drain(..offset);
        self.invalid |= self.pending.len() > ENTRY_LIMIT;
    }

    /// Stamps the entry starting at `start` of the pending bytes, if it is all there, and
    /// returns where it ends.
    fn entry(&mut self, start: usize) -> Result<Option<usize>, Error> {
        let output = &self.pending[start..];
        let Some(nul) = output.iter().position(|b| *b == 0) else {
            return Ok(None);
        };
        let record = &output[..=nul];
        let mut offset = nul + 1;
        let mut last = "";
        for prefix in ["  ctime: ", "  mtime: ", "  dev: ", "  uid: ", "  size: "] {
            let Some(end) = output[offset..].iter().position(|b| *b == b'\n') else {
                return Ok(None);
            };
            last = std::str::from_utf8(&output[offset..offset + end])
                .map_err(|_| Error::Invalid)?
                .trim_end_matches('\r');
            offset += end + 1;
            if !last.starts_with(prefix) {
                return Err(Error::Invalid);
            }
        }
        let flags = u32::from_str_radix(last.split_once("flags: ").ok_or(Error::Invalid)?.1, 16)
            .map_err(|_| Error::Invalid)?;
        let semantic_flags = (flags & 0x60008000).to_le_bytes();
        self.digest.update(record);
        self.digest.update(semantic_flags);
        if let Some((outside, targets)) = &mut self.outside {
            let tab = record.iter().position(|b| *b == b'\t').ok_or(Error::Invalid)?;
            let path = std::str::from_utf8(&record[tab + 1..record.len() - 1]);
            if !path.is_ok_and(|p| targets.contains(p)) {
                outside.update(record);
                outside.update(semantic_flags);
            }
        }
        Ok(Some(start + offset))
    }

    pub(crate) fn finish(self) -> Result<Stamped, Error> {
        if self.invalid || !self.pending.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(Stamped {
            stamp: format!("{:X}", self.digest.finalize()),
            outside: self.outside.map(|(hash, _)| format!("{:X}", hash.finalize())),
            listing: self.kept,
        })
    }
}

/// A finished [`ListingStamps`].
pub(crate) struct Stamped {
    pub stamp: String,
    /// The stamp of the entries outside the targets, when there were targets.
    pub outside: Option<String>,
    /// The listing, when it was kept.
    pub listing: Option<Vec<u8>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::Git,
        process::{self, Cancellation, Lifetime},
    };

    /// Paths that merely contain `link` or `sdir` keep the fast check, in every index version
    /// Git writes; a real split index does not.
    #[test]
    fn ordinary_index_walk_accepts_any_path_and_refuses_a_split_index() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let config = root.join("isolated.gitconfig");
        std::fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |args: &[&str]| {
            let request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            let result = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(result.success(), "{result:?}");
        };
        let index = || std::fs::read(root.join(".git/index")).unwrap();
        run(&["init", "--quiet", "--initial-branch=main"]);
        std::fs::create_dir(root.join("sdir")).unwrap();
        for name in ["Hyperlink.h", "sdirFile", "sdir/link", "a-name-long-enough-to-need-more-padding.txt"] {
            std::fs::write(root.join(name), name).unwrap();
        }
        run(&["add", "Hyperlink.h", "sdirFile", "sdir"]);
        // An intent-to-add entry carries extended flags, which only version 3 writes.
        run(&["add", "--intent-to-add", "a-name-long-enough-to-need-more-padding.txt"]);
        let version3 = index();
        assert_eq!(version3[7], 3);
        assert!(version3.windows(4).any(|w| w == b"link") && ordinary(&version3));
        run(&["rm", "--cached", "--quiet", "a-name-long-enough-to-need-more-padding.txt"]);
        run(&["update-index", "--index-version", "2"]);
        run(&["commit", "--quiet", "-m", "Files"]);
        let version2 = index();
        assert_eq!(version2[7], 2);
        assert!(ordinary(&version2), "an index with a TREE extension");
        run(&["update-index", "--index-version", "4"]);
        let version4 = index();
        assert_eq!(version4[7], 4);
        assert!(ordinary(&version4));
        assert!(!ordinary(&version4[..version4.len() - 1]), "a cut file is malformed");

        run(&["update-index", "--split-index"]);
        assert!(!ordinary(&index()));
    }
}
