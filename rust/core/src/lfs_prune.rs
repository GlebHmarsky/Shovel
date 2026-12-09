//! Git LFS prune support: the local object store's size, what `git lfs prune --dry-run` would
//! delete, and when that is worth suggesting. Sizes come from directory metadata only; no object
//! is opened, read or hashed. Prune itself is a repository action
//! ([`crate::repository_actions::Action::LfsPrune`]) that runs plain `git lfs prune`, so the
//! user's `lfs.prune*` and `lfs.fetchrecent*` settings decide what it keeps.
use crate::{
    git::{Error, Git},
    process::Cancellation,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// Directory entries a size walk visits at most. Past it the walk stops and reports what it
/// counted, a lower bound; a store that large is checked again a day later anyway.
pub const WALK_LIMIT: u64 = 4_000_000;
/// Object IDs a dry run collects at most for summing their sizes exactly. Past it the summary's
/// rounded size is used.
const OIDS_LIMIT: usize = 1_000_000;

/// The store where Git LFS keeps this repository's objects (`lfs.storage` is not followed).
pub fn store(common_directory: &Path) -> PathBuf {
    common_directory.join("lfs").join("objects")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
    /// The walk saw every entry: it was neither cut at [`WALK_LIMIT`] nor cancelled.
    pub complete: bool,
}

/// The total size of the files under `store`, from directory listings alone. Git LFS lays
/// objects out two folders deep; the walk goes at most four deep and never follows links or
/// junctions. A missing store is empty and complete.
pub fn store_size(store: &Path, cancel: &Cancellation) -> Size {
    let mut size = Size { complete: true, ..Size::default() };
    let mut visited = 0u64;
    let mut pending = vec![(store.to_path_buf(), 0u8)];
    while let Some((directory, depth)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > WALK_LIMIT || cancel.is_cancelled() {
                size.complete = false;
                return size;
            }
            // On Windows the listing itself carries type and size: no file is opened.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                if depth < 3 {
                    pending.push((entry.path(), depth + 1));
                }
            } else if metadata.is_file() {
                size.bytes += metadata.len();
                size.files += 1;
            }
        }
    }
    size
}

/// What `git lfs prune --dry-run` reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// Objects in the local store.
    pub local: u64,
    /// Objects prune keeps (recent, unpushed or checked out).
    pub retained: u64,
    /// Objects prune would delete.
    pub prunable: u64,
    /// Their size: each listed object's file size, or the summary's rounded size.
    pub reclaimable: u64,
}

/// One background check of a repository's store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// What the store's files take on disk.
    pub on_disk: u64,
    /// What prune would free.
    pub reclaimable: u64,
    /// How many objects prune would delete.
    pub prunable: u64,
}
impl Check {
    /// What stays after a prune.
    pub fn needed(&self) -> u64 {
        self.on_disk.saturating_sub(self.reclaimable)
    }
    /// Prune is worth suggesting: it would free at least 30 % of what stays (130 GB on disk
    /// with 100 GB needed qualifies).
    pub fn worth_pruning(&self) -> bool {
        self.reclaimable > 0 && u128::from(self.reclaimable) * 10 >= u128::from(self.needed()) * 3
    }
}

/// Reads `git lfs prune` output as it arrives. Lines end in `\n` or, for progress updates,
/// `\r`; Git LFS 2 prefixes them with `prune: `.
#[derive(Default)]
pub struct Report {
    partial: Vec<u8>,
    pub preview: Preview,
    /// Summary size of the objects prune would delete, rounded as Git LFS prints it.
    summary_bytes: Option<u64>,
    oids: BTreeSet<[u8; 32]>,
    oids_overflow: bool,
}
impl Report {
    pub fn push(&mut self, bytes: &[u8]) {
        self.partial.extend_from_slice(bytes);
        let Some(end) = self.partial.iter().rposition(|b| matches!(b, b'\r' | b'\n')) else {
            if self.partial.len() > 64 * 1024 {
                self.partial.clear();
            }
            return;
        };
        let complete: Vec<u8> = self.partial.drain(..=end).collect();
        for line in complete.split(|b| matches!(b, b'\r' | b'\n')) {
            if let Ok(line) = std::str::from_utf8(line) {
                self.line(line);
            }
        }
    }

    fn line(&mut self, line: &str) {
        let line = line.trim();
        let line = line.strip_prefix("prune:").map_or(line, str::trim_start);
        let line = line.strip_suffix(", done.").unwrap_or(line);
        if let Some(rest) = line.strip_prefix("* ") {
            // ` * <oid> (1.2 MB)`: one object --verbose lists.
            let oid = rest.split(' ').next().unwrap_or_default();
            match decode_oid(oid) {
                Some(_) if self.oids.len() >= OIDS_LIMIT => self.oids_overflow = true,
                Some(oid) => {
                    self.oids.insert(oid);
                }
                None => {}
            }
        } else if let Some((local, retained)) = line.split_once(", ")
            && let Some(local) = count_before(local, &[" local objects", " local object", " local object(s)"])
            && let Some(retained) = count_before(retained, &[" retained"])
        {
            self.preview.local = local;
            self.preview.retained = retained;
        } else if let Some((count, size)) = line.split_once(" would be pruned")
            && let Some(count) = count_before(count, &[" files", " file", " file(s)"])
        {
            self.preview.prunable = count;
            self.summary_bytes = size
                .trim()
                .strip_prefix('(')
                .and_then(|size| size.strip_suffix(')'))
                .and_then(parse_size);
        }
    }

    /// The preview, its reclaimable size summed from each listed object's file in `store`
    /// when every object was listed, otherwise from the summary.
    pub fn finish(mut self, store: &Path) -> Preview {
        let listed = !self.oids_overflow
            && !self.oids.is_empty()
            && self.oids.len() as u64 == self.preview.prunable;
        self.preview.reclaimable = if listed {
            self.oids
                .iter()
                .map(|oid| {
                    let hex: String = oid.iter().map(|b| format!("{b:02x}")).collect();
                    fs::symlink_metadata(store.join(&hex[..2]).join(&hex[2..4]).join(&hex))
                        .map_or(0, |m| if m.is_file() { m.len() } else { 0 })
                })
                .sum()
        } else if self.preview.prunable == 0 {
            0
        } else {
            self.summary_bytes.unwrap_or(0)
        };
        self.preview
    }
}

fn count_before(text: &str, suffixes: &[&str]) -> Option<u64> {
    suffixes.iter().find_map(|suffix| text.trim().strip_suffix(suffix)?.trim().parse().ok())
}

fn decode_oid(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut oid = [0u8; 32];
    for (index, pair) in text.as_bytes().chunks(2).enumerate() {
        oid[index] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(oid)
}

/// Git LFS's humanized size ("600 KB", "1.2 GB", "15 B"): decimal units.
fn parse_size(text: &str) -> Option<u64> {
    let (number, unit) = text.trim().split_once(' ')?;
    let value: f64 = number.parse().ok()?;
    let scale = match unit {
        "B" => 1.,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "PB" => 1e15,
        _ => return None,
    };
    Some((value * scale).round() as u64)
}

impl Git {
    /// `git lfs prune --dry-run --verbose` in `root`, streamed, with `store` the repository's
    /// object store. It changes nothing. As a read it is cancellable, holds a read slot only
    /// until Git LFS's first progress line, and stops only when Git LFS shows no sign of work
    /// for a whole deadline, so a very large store takes as long as it needs.
    pub fn lfs_prune_preview(&self, root: &Path, store: &Path, cancel: &Cancellation) -> Result<Preview, Error> {
        let mut git = self.clone();
        // Git LFS lists objects and counts progress only to a terminal unless asked.
        git.environment.insert("GIT_LFS_FORCE_PROGRESS".into(), Some("1".into()));
        let report = git.read_streamed(
            root,
            ["lfs", "prune", "--dry-run", "--verbose"],
            cancel,
            Report::default(),
            |report, bytes| report.push(bytes),
        )?;
        Ok(report.finish(store))
    }

    /// The background check: the store's size and what prune would free. `None` when the
    /// repository has no local Git LFS objects, so there is nothing to check.
    pub fn lfs_cache_check(&self, root: &Path, common_directory: &Path, cancel: &Cancellation) -> Result<Option<Check>, Error> {
        let store = store(common_directory);
        let size = store_size(&store, cancel);
        if cancel.is_cancelled() {
            return Err(Error::Io(std::io::ErrorKind::Interrupted.into()));
        }
        if size.files == 0 {
            return Ok(None);
        }
        let preview = self.lfs_prune_preview(root, &store, cancel)?;
        Ok(Some(Check {
            on_disk: size.bytes,
            reclaimable: preview.reclaimable.min(size.bytes),
            prunable: preview.prunable,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_from_git_lfs_2_and_3_and_the_thirty_percent_rule() {
        let oid = |n: u8| format!("{n:02x}").repeat(32);
        let mut report = Report::default();
        // Git LFS 3 with forced progress: carriage-return updates, then the listing.
        let text = format!(
            "1 local object, 0 retained   \r2 local objects, 1 retained\r2 local objects, 1 retained, done.\n\
             1 file would be pruned (1.2 MB)\n\n * {} (1.2 MB)\n\n * {} (1.2 MB), done.\n",
            oid(7),
            oid(7)
        );
        // Split mid-line, as a pipe may.
        let (a, b) = text.as_bytes().split_at(20);
        report.push(a);
        report.push(b);
        let store = tempfile::tempdir().unwrap();
        let path = store.path().join("07").join("07");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(oid(7)), vec![0u8; 1_234_567]).unwrap();
        let preview = report.finish(store.path());
        assert_eq!(preview, Preview { local: 2, retained: 1, prunable: 1, reclaimable: 1_234_567 });
        assert_eq!(store_size(store.path(), &Cancellation::default()), Size { bytes: 1_234_567, files: 1, complete: true });

        // Git LFS 2, without a listing: the summary's rounded size.
        let mut old = Report::default();
        old.push(b"prune: 10 local object(s), 2 retained, done.\nprune: 8 file(s) would be pruned (600 KB), done.\n");
        assert_eq!(old.finish(store.path()), Preview { local: 10, retained: 2, prunable: 8, reclaimable: 600_000 });
        let mut nothing = Report::default();
        nothing.push(b"10 local objects, 10 retained, done.\n");
        assert_eq!(nothing.finish(store.path()).reclaimable, 0);

        let gb = 1_000_000_000;
        assert!(Check { on_disk: 130 * gb, reclaimable: 30 * gb, prunable: 1 }.worth_pruning());
        assert!(!Check { on_disk: 130 * gb, reclaimable: 29 * gb, prunable: 1 }.worth_pruning());
        assert!(!Check { on_disk: gb, reclaimable: 0, prunable: 0 }.worth_pruning());
        assert_eq!(Check { on_disk: 130 * gb, reclaimable: 30 * gb, prunable: 1 }.needed(), 100 * gb);
    }
}
