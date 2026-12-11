//! Puts a repository back after Git stopped a Pull because another program holds a file open
//! and the user chose not to try again ([`crate::authentication::Kind::FileInUse`]).
//!
//! Git leaves one of three states: the autostash's reset died half done (`rebase-merge/`
//! holding only `autostash`, or a `MERGE_AUTOSTASH` ref) with the stash not applied; the
//! checkout of the new tip stopped half done and Git applied the autostash again; or a rebase
//! paused mid-way. Git's own `--quit` saves the autostash in the stash list, and `--abort`
//! returns a paused rebase. Then only files whose content is provably what Git wrote there
//! (the original commit's or the new tip's version) are written back to what they were before;
//! anything else is left alone. The autostash leaves the stash list only once every file
//! matches it again.
use crate::{
    git::Git,
    operation::Error,
    process::{self, Cancellation, Lifetime},
};
use std::{collections::BTreeMap, path::Path};

const LIMIT: usize = 64 * 1024 * 1024;
/// Paths per `git restore`, so its command line stays far below Windows' 32 767 characters.
const BATCH: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The branch, index and files are as they were before.
    Restored,
    /// Nothing is in progress, but some files could not be put back: the local changes are in
    /// the stash list as "autostash".
    Kept,
    /// The same without an autostash: some files differ from the branch.
    Unrestored,
    /// Git's operation is still paused; Abort in the recovery bar remains.
    Paused,
}
impl Stopped {
    pub fn code(self) -> &'static str {
        match self {
            Self::Restored => "FileInUseRestored",
            Self::Kept => "FileInUseKept",
            Self::Unrestored => "FileInUseUnrestored",
            Self::Paused => "FileInUsePaused",
        }
    }
}

/// Where the stopped operation started: `head` on `branch`, and the commit it moved toward.
pub(crate) struct Start<'a> {
    pub branch: &'a str,
    pub head: &'a str,
    pub tip: Option<&'a str>,
}

/// A path's blob in the original commit, the tip and the state to put back (`None`: absent).
struct Versions {
    head: Option<String>,
    tip: Option<String>,
    want: Option<String>,
    /// Every version is a regular file or absent; links and submodules are left alone.
    plain: bool,
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The abbreviated hash in Git's last "Created autostash: 1a2b3c4" line.
fn created(output: &str) -> Option<&str> {
    output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("Created autostash: "))
        .map(str::trim)
        .filter(|hash| hash.len() >= 4 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `diff-tree -r -z --no-renames` records: path, old blob, new blob, both regular or absent.
fn parse_changes(raw: &str) -> Vec<(String, Option<String>, Option<String>, bool)> {
    let mut fields = raw.split('\0');
    let mut changes = Vec::new();
    while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
        let parts = meta.trim_start_matches(':').split(' ').collect::<Vec<_>>();
        if parts.len() < 5 || path.is_empty() {
            break;
        }
        let side = |mode: &str, hash: &str| {
            (mode != "000000" && oid(hash)).then(|| hash.to_owned())
        };
        let plain = [parts[0], parts[1]]
            .iter()
            .all(|mode| matches!(*mode, "000000" | "100644" | "100755"));
        changes.push((path.to_owned(), side(parts[0], parts[2]), side(parts[1], parts[3]), plain));
    }
    changes
}

impl Git {
    fn put_back_read(&self, root: &Path, args: &[&str], input: Vec<u8>) -> Result<String, Error> {
        let mut request = self.request(root, args.iter().copied(), Lifetime::Read, LIMIT);
        request.input = input;
        let result = process::run(&request, &Cancellation::default(), None)?;
        if !result.success() {
            return Err(Error::Code("ActionReadFailed"));
        }
        String::from_utf8(result.stdout).map_err(|_| Error::Code("GitErrorInvalidOutput"))
    }
    fn commit(&self, root: &Path, name: &str) -> Option<String> {
        let name = format!("{name}^{{commit}}");
        self.put_back_read(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &name], Vec::new())
            .ok()
            .map(|hash| hash.trim().to_owned())
            .filter(|hash| oid(hash))
    }
    /// Each path's blob as Git would store the file now (with its filters), `None` when it is
    /// absent; `Err` for a path that is neither a file nor absent.
    fn current(&self, root: &Path, paths: &[&String]) -> Result<Vec<Result<Option<String>, ()>>, Error> {
        let mut current = Vec::with_capacity(paths.len());
        let mut files = Vec::new();
        for path in paths {
            match std::fs::symlink_metadata(root.join(path)) {
                Ok(metadata) if metadata.is_file() => {
                    files.push(current.len());
                    current.push(Ok(None));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => current.push(Ok(None)),
                _ => current.push(Err(())),
            }
        }
        if !files.is_empty() {
            let input = files.iter().map(|&i| format!("{}\n", paths[i])).collect::<String>();
            let hashes = self.put_back_read(root, &["hash-object", "--stdin-paths"], input.into_bytes())?;
            let hashes = hashes.lines().map(str::trim).collect::<Vec<_>>();
            if hashes.len() != files.len() || !hashes.iter().all(|hash| oid(hash)) {
                return Err(Error::Code("GitErrorInvalidOutput"));
            }
            for (&i, hash) in files.iter().zip(hashes) {
                current[i] = Ok(Some(hash.to_owned()));
            }
        }
        Ok(current)
    }
    fn stash_position(&self, root: &Path, stash: &str) -> Option<usize> {
        self.put_back_read(root, &["stash", "list", "--format=%H"], Vec::new())
            .ok()?
            .lines()
            .position(|line| line.trim() == stash)
    }

    /// Ends the stopped operation and puts back what it changed; `run` records each command.
    pub(crate) fn put_back(
        &self,
        root: &Path,
        git_directory: &Path,
        start: &Start,
        output: &str,
        run: &mut dyn FnMut(Vec<String>) -> Result<bool, Error>,
    ) -> Result<Stopped, Error> {
        let state = ["rebase-merge", "rebase-apply"]
            .into_iter()
            .map(|name| git_directory.join(name))
            .find(|directory| directory.is_dir());
        // The autostash this operation made: its base must be the commit it started from.
        let stash = state
            .as_ref()
            .and_then(|directory| std::fs::read_to_string(directory.join("autostash")).ok())
            .and_then(|hash| self.commit(root, hash.trim()))
            .or_else(|| self.commit(root, "MERGE_AUTOSTASH"))
            .or_else(|| created(output).and_then(|hash| self.commit(root, hash)))
            .filter(|stash| self.commit(root, &format!("{stash}^1")).as_deref() == Some(start.head));
        if let Some(directory) = &state {
            let complete = directory.join("head-name").is_file() && directory.join("onto").is_file();
            if !run(vec!["rebase".into(), if complete { "--abort" } else { "--quit" }.into()])? {
                return Ok(Stopped::Paused);
            }
            if complete {
                // Git went back to the original commit and applied the autostash, or kept it
                // in the stash list when it did not apply.
                let kept = stash.as_ref().is_some_and(|s| self.stash_position(root, s).is_some());
                return Ok(if kept { Stopped::Kept } else { Stopped::Restored });
            }
        } else if git_directory.join("MERGE_HEAD").exists()
            || (self.commit(root, "MERGE_AUTOSTASH").is_some()
                && !run(vec!["merge".into(), "--quit".into()])?)
        {
            // A merge Git paused stays for its own Abort.
            return Ok(Stopped::Paused);
        }

        let keep = |run: &mut dyn FnMut(Vec<String>) -> Result<bool, Error>| -> Result<Stopped, Error> {
            let Some(stash) = &stash else {
                return Ok(Stopped::Unrestored);
            };
            if self.stash_position(root, stash).is_none()
                && !run(["stash", "store", "-m", "autostash", stash].map(str::to_owned).to_vec())?
            {
                return Ok(Stopped::Unrestored);
            }
            Ok(Stopped::Kept)
        };
        let branch = self.put_back_read(root, &["symbolic-ref", "--quiet", "HEAD"], Vec::new()).ok();
        if branch.as_deref().map(str::trim) != Some(&format!("refs/heads/{}", start.branch))
            || self.commit(root, "HEAD").as_deref() != Some(start.head)
        {
            return keep(run);
        }

        let mut versions = BTreeMap::<String, Versions>::new();
        let mut changes = |to: &str, tip: bool| -> Result<(), Error> {
            let raw = self.put_back_read(
                root,
                &["diff-tree", "-r", "-z", "--no-renames", "--no-commit-id", start.head, to],
                Vec::new(),
            )?;
            for (path, head, new, plain) in parse_changes(&raw) {
                let entry = versions.entry(path).or_insert_with(|| Versions {
                    tip: head.clone(),
                    want: head.clone(),
                    head,
                    plain: true,
                });
                entry.plain &= plain;
                if tip {
                    entry.tip = new;
                } else {
                    entry.want = new;
                }
            }
            Ok(())
        };
        if let Some(tip) = start.tip.filter(|tip| oid(tip)) {
            changes(tip, true)?;
        }
        if let Some(stash) = &stash {
            changes(stash, false)?;
        }
        let paths = versions.keys().collect::<Vec<_>>();
        let mut left = false;
        let mut write = Vec::new();
        let mut remove = Vec::new();
        for (path, current) in paths.iter().zip(self.current(root, &paths)?) {
            let v = &versions[*path];
            match current {
                Ok(current) if current == v.want => {}
                Ok(current) if v.plain && (current == v.head || current == v.tip) => {
                    if v.want.is_some() {
                        write.push(*path);
                    } else {
                        remove.push(*path);
                    }
                }
                _ => left = true,
            }
        }

        if let Some(stash) = &stash {
            // The index as it was, without checking files against it (`-i`); entries that
            // already match keep their cached file times (`-m`).
            left |= !run(vec!["read-tree".into(), "-i".into(), "-m".into(), format!("{stash}^2")])?;
        }
        let source = stash.as_deref().unwrap_or(start.head);
        let mut batches = Vec::<Vec<String>>::new();
        let mut length = BATCH;
        for path in &write {
            if length + path.len() > BATCH {
                batches.push(["--literal-pathspecs", "restore", &format!("--source={source}"), "--worktree", "--"]
                    .map(str::to_owned)
                    .to_vec());
                length = 0;
            }
            length += path.len() + 3;
            batches.last_mut().unwrap().push((*path).clone());
        }
        // A file that stays unwritten shows in the check below.
        for args in batches {
            run(args)?;
        }
        for path in &remove {
            left |= std::fs::remove_file(root.join(path)).is_err();
        }
        let changed = write.iter().chain(&remove).copied().collect::<Vec<_>>();
        for (path, current) in changed.iter().zip(self.current(root, &changed)?) {
            left |= current != Ok(versions[*path].want.clone());
        }
        if left {
            return keep(run);
        }
        if let Some(stash) = &stash
            && let Some(position) = self.stash_position(root, stash)
        {
            run(vec!["stash".into(), "drop".into(), "-q".into(), format!("stash@{{{position}}}")])?;
        }
        Ok(Stopped::Restored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn autostash_line_and_raw_changes_parse_as_git_writes_them() {
        assert_eq!(created("x\nCreated autostash: 65d9234\nerror: y\n"), Some("65d9234"));
        assert_eq!(created("Created autostash: not-hex"), None);
        let a = "a".repeat(40);
        let z = "0".repeat(40);
        let raw = format!(
            ":100644 100644 {a} {a} M\0dir/file name\0:000000 100644 {z} {a} A\0new\0:160000 160000 {a} {a} M\0sub\0"
        );
        let changes = parse_changes(&raw);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0], ("dir/file name".into(), Some(a.clone()), Some(a.clone()), true));
        assert_eq!(changes[1], ("new".into(), None, Some(a.clone()), true));
        assert!(!changes[2].3);
    }
}
