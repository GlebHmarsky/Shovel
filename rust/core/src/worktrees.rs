//! Linked worktrees as `git worktree list --porcelain -z` reports them. The
//! sidebar reads this list off the UI thread; removal and pruning are
//! repository actions that check it again before Git runs.
use crate::{
    git::Git,
    operation::Error,
    process::Cancellation,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    /// As Git prints it, with forward slashes.
    pub path: PathBuf,
    /// The checked-out commit; `None` for a bare main repository.
    pub head: Option<String>,
    /// The full branch name (`refs/heads/x`), or `None` when detached or bare.
    pub branch: Option<String>,
    pub bare: bool,
    /// The lock reason; empty when locked without one.
    pub locked: Option<String>,
    /// Why Git would prune this entry, usually a missing directory.
    pub prunable: Option<String>,
    /// The main worktree, which Git lists first and never removes.
    pub main: bool,
}

impl Worktree {
    /// The folder name the sidebar shows.
    pub fn name(&self) -> String {
        let text = self.path.to_string_lossy();
        text.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&text)
            .to_owned()
    }
    pub fn same_path(&self, path: &Path) -> bool {
        let key = |p: &Path| crate::case::path_key(p).trim_end_matches('\\').to_owned();
        key(&self.path) == key(path)
    }
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Vec<Worktree>, Error> {
    let invalid = || Error::Code("GitErrorInvalidOutput");
    let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    if !text.is_empty() && !text.ends_with('\0') {
        return Err(invalid());
    }
    let mut worktrees: Vec<Worktree> = Vec::new();
    let mut current: Option<Worktree> = None;
    for line in text.split('\0') {
        if line.is_empty() {
            // A record ends with an empty line; the output ends with two.
            worktrees.extend(current.take());
            continue;
        }
        if let Some(path) = line.strip_prefix("worktree ") {
            if current.is_some() || path.is_empty() {
                return Err(invalid());
            }
            current = Some(Worktree {
                path: PathBuf::from(path),
                head: None,
                branch: None,
                bare: false,
                locked: None,
                prunable: None,
                main: worktrees.is_empty(),
            });
            continue;
        }
        let entry = current.as_mut().ok_or_else(invalid)?;
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "HEAD" if oid(value) => entry.head = Some(value.to_owned()),
            "branch" if value.starts_with("refs/") => entry.branch = Some(value.to_owned()),
            "bare" => entry.bare = true,
            "detached" => entry.branch = None,
            "locked" => entry.locked = Some(value.to_owned()),
            "prunable" => entry.prunable = Some(value.to_owned()),
            "HEAD" | "branch" => return Err(invalid()),
            // Newer Git may add attributes; they do not change what Shovel shows.
            _ => {}
        }
    }
    worktrees.extend(current);
    if worktrees.len() > 1024 {
        return Err(Error::Code("GitErrorInvalidOutput"));
    }
    Ok(worktrees)
}

impl Git {
    pub fn worktrees(&self, root: &Path, cancel: &Cancellation) -> Result<Vec<Worktree>, Error> {
        parse(
            &self
                .read(root, ["worktree", "list", "--porcelain", "-z"], cancel, 4 * 1024 * 1024)?
                .stdout,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn porcelain_records_keep_branch_detached_locked_and_prunable_states() {
        let head = "a".repeat(40);
        let data = format!(
            "worktree C:/repo\0HEAD {head}\0branch refs/heads/main\0\0\
             worktree C:/linked one\0HEAD {head}\0detached\0locked on a USB drive\0\0\
             worktree C:/gone\0HEAD {head}\0branch refs/heads/old\0prunable gitdir file points to non-existent location\0\0"
        );
        let list = parse(data.as_bytes()).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list[0].main && !list[1].main);
        assert_eq!(list[0].branch.as_deref(), Some("refs/heads/main"));
        assert_eq!(list[1].name(), "linked one");
        assert_eq!(list[1].branch, None);
        assert_eq!(list[1].locked.as_deref(), Some("on a USB drive"));
        assert!(list[2].prunable.as_deref().is_some_and(|r| r.contains("non-existent")));
        assert!(list[2].same_path(Path::new(r"c:\GONE")));
        assert!(parse(b"HEAD x\0").is_err());
        assert!(parse(b"worktree C:/repo").is_err());
    }
}
