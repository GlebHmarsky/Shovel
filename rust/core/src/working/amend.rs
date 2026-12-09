//! Amend's view of the last commit: the files the amended commit changes against its
//! first parent (the last commit's own files merged with what is staged now), and whether
//! that commit is already on a remote-tracking branch.
use super::{Change, Context, Error, Group};
use crate::{diff, git::Git, identity, process::Cancellation};

/// What amending HEAD would commit, read for one HEAD and one index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmendView {
    /// The commit being amended.
    pub head: String,
    /// The index the rows were read from ([`Context::index_stamp`]).
    pub index_stamp: String,
    /// What the amended commit is compared with: HEAD's first parent, or the empty tree for
    /// a root commit. A merge is shown against its first parent, as History shows it;
    /// amending keeps all its parents.
    pub base: String,
    /// HEAD is reachable from a remote-tracking branch: amending rewrites a pushed commit.
    pub pushed: bool,
    /// The index against `base`, as staged rows sorted by path.
    pub entries: Vec<Change>,
}

/// Git's empty tree, which every repository has without storing it.
fn empty_tree(head: &str) -> &'static str {
    if head.len() == 64 {
        "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
    } else {
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    }
}

impl Git {
    /// Reads [`AmendView`] for `context`, a real snapshot with a HEAD. Three reads: HEAD's
    /// parents, whether any remote-tracking ref contains HEAD (`rev-list HEAD --not
    /// --remotes` prints nothing when one does), and the index against the parent.
    pub fn amend_view(&self, context: &Context, cancel: &Cancellation) -> Result<AmendView, Error> {
        let head = context.repository.head.clone().ok_or(Error::Stale)?;
        let root = &context.repository.worktree;
        let parents = self.read(root, ["rev-list", "--parents", "-n", "1", &head, "--"], cancel, 64 * 1024)?;
        let parents = String::from_utf8(parents.stdout).map_err(|_| Error::Invalid)?;
        let mut ids = parents.split_whitespace();
        if ids.next() != Some(head.as_str()) {
            return Err(Error::Stale);
        }
        let base = ids.next().unwrap_or(empty_tree(&head)).to_owned();
        let unpushed = self.read(root, ["rev-list", "-n", "1", &head, "--not", "--remotes", "--"], cancel, 4096)?;
        let pushed = unpushed.stdout.iter().all(u8::is_ascii_whitespace);
        let args = [
            "diff-index",
            "--cached",
            "--raw",
            "-z",
            "--no-abbrev",
            "--find-renames",
            "--ignore-submodules=dirty",
            &base,
            "--",
        ];
        let raw = self.read(root, args, cancel, 4 * 1024 * 1024)?.stdout;
        let mut entries = diff::raw_changes(&raw)?;
        for entry in &mut entries {
            if entry.head_mode == "160000" || entry.index_mode == "160000" {
                entry.submodule = "SC..".into();
            }
            entry.worktree_mode.clone_from(&entry.index_mode);
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        debug_assert!(entries.iter().all(|entry| entry.group == Group::Staged));
        if !self.index_unchanged(context, cancel)? || identity::read(root)? != context.repository.identity {
            return Err(Error::Stale);
        }
        Ok(AmendView { head, index_stamp: context.index_stamp.clone(), base, pushed, entries })
    }
}
