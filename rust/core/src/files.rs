//! Exact selected-file actions. The caller freezes and confirms the paths before
//! submission; validation and native/file writes run under the common Git lock.
use crate::{
    diff,
    git::Git,
    operation::{Command, Error, Transcript},
    process::{Cancellation, Lifetime, OutputCallback, Request},
    working::{self, Change, Context, Group, MutationGate},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
pub(crate) struct PrivateIndex(pub tempfile::TempPath);
impl Drop for PrivateIndex {
    fn drop(&mut self) {
        // This random sibling and its own native lock belong to this attempt.
        // Never touch the repository's index.lock or recursively remove a path.
        let mut lock = self.0.as_os_str().to_owned();
        lock.push(".lock");
        let _ = fs::remove_file(lock);
    }
}
/// An accepted file command. Pathspecs must be [`literal`]: the global `--literal-pathspecs`
/// would reach hooks and filters as `GIT_LITERAL_PATHSPECS=1` and break their own globs.
pub(crate) fn file_request(
    git: &Git,
    root: &Path,
    args: impl IntoIterator<Item = impl Into<OsString>>,
) -> Request {
    let mut r = git.request(
        root,
        [
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
        ],
        Lifetime::AcceptedCommand,
        1024 * 1024,
    );
    r.arguments.extend(args.into_iter().map(Into::into));
    r.environment
        .insert("GIT_EDITOR".into(), Some("false".into()));
    r
}

/// Match the baseline's Windows File.Delete behavior: a read-only attribute or
/// denied sharing mode is a real failure, not permission to clear attributes.
pub(crate) fn remove_file(path: &Path) -> std::io::Result<()> {
    if !path.is_absolute() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut wide = path
        .as_os_str()
        .encode_wide()
        .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
        .collect::<Vec<_>>();
    if !wide.starts_with(&[92, 92, 63, 92]) {
        let mut extended = vec![92, 92, 63, 92];
        extended.extend(wide);
        wide = extended;
    }
    wide.push(0);
    // The validated absolute path is owned, UTF-16 and NUL-terminated for the
    // duration of this synchronous call; DeleteFileW never recurses.
    if unsafe { windows_sys::Win32::Storage::FileSystem::DeleteFileW(wide.as_ptr()) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub struct Completed {
    pub commands: Vec<Command>,
    pub output: String,
    pub output_truncated: bool,
    pub message: Option<String>,
    pub warning: Option<&'static str>,
    pub saved_stash: Option<String>,
    /// Filesystem-only work is reported without inventing a Git command/exit.
    pub filesystem_changes: usize,
    pub updated: Result<Context, working::Error>,
    /// `updated` re-read only the selected paths; a full read should follow for the rest.
    pub needs_full_scan: bool,
    /// Discard's batch download of missing Git LFS objects failed or could not start. Discard
    /// went on: `checkout-index` then downloaded each object itself, or failed.
    pub lfs_prefetch: Option<Error>,
}
impl Completed {
    pub fn succeeded(&self) -> bool {
        self.message.is_none() && self.commands.iter().all(Command::succeeded)
    }
}
pub fn paths(entries: &[Change]) -> Vec<String> {
    let mut paths = BTreeSet::new();
    for entry in entries {
        paths.insert(entry.path.clone());
        if entry.code == 'R'
            && let Some(old) = &entry.original
        {
            paths.insert(old.clone());
        }
    }
    paths.into_iter().collect()
}
/// The paths of tracked rows that HEAD has: a staged rename's original, never a renamed or
/// copied row's own path. HEAD's mode on such a row is the original's.
pub(crate) fn head_paths(entries: &[Change]) -> Vec<String> {
    entries
        .iter()
        .filter(|e| e.group != Group::Untracked && !e.head_mode.is_empty() && e.head_mode != "000000")
        .filter_map(|e| match &e.original {
            Some(original) => (e.group == Group::Staged && e.code == 'R').then(|| original.clone()),
            None => Some(e.path.clone()),
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
pub fn supported(entries: &[Change]) -> bool {
    !entries.is_empty()
        && entries.iter().all(|entry| {
            !matches!(entry.group, Group::Conflicted | Group::Ignored)
                && entry.head_mode != "160000"
                && entry.index_mode != "160000"
        })
}
pub fn discard_key(context: &Context, entries: &[Change]) -> String {
    let mut digest = Sha256::new();
    for value in [
        context.index_stamp.as_str(),
        context.config_stamp.as_str(),
        context.repository.head.as_deref().unwrap_or_default(),
    ] {
        digest.update(value.as_bytes());
        digest.update([0]);
    }
    digest.update([u8::from(
        entries.first().is_some_and(|e| e.group == Group::Staged),
    )]);
    for path in paths(entries) {
        digest.update(path.as_bytes());
        digest.update([0]);
    }
    format!("discard:{:x}", digest.finalize())
}
pub fn stash_key(context: &Context, entries: &[Change], message: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(discard_key(context, entries).as_bytes());
    digest.update([0]);
    digest.update(message.as_bytes());
    format!("stash-files:{:x}", digest.finalize())
}
pub(crate) fn regular(root: &Path, relative: &str) -> Result<PathBuf, Error> {
    let path = working::path(root, relative)?;
    if diff::has_reparse(root, &path)? {
        return Err(Error::Code("FileMenuLinkedPath"));
    }
    if path.is_dir() {
        return Err(Error::Code("FileActionUnsupported"));
    }
    Ok(path)
}
/// `path` as a pathspec that matches only itself.
pub(crate) fn literal(path: &str) -> String {
    format!(":(literal){path}")
}
/// [`input`] for `--pathspec-from-file`, each path [`literal`].
pub(crate) fn pathspec_input(paths: &[String]) -> Result<Vec<u8>, Error> {
    input(&paths.iter().map(|p| literal(p)).collect::<Vec<_>>())
}
/// NUL-terminated paths for `--stdin -z` and `--pathspec-file-nul`, at most 1 MiB.
pub(crate) fn input(paths: &[String]) -> Result<Vec<u8>, Error> {
    let mut input = Vec::new();
    for path in paths {
        if path.len() + 1 > (1024 * 1024usize).saturating_sub(input.len()) {
            return Err(Error::Code("FileActionSelectionLimit"));
        }
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    Ok(input)
}
impl Git {
    pub(crate) fn validate_file_selection(
        &self,
        context: &Context,
        entries: &[Change],
        cancel: &Cancellation,
    ) -> Result<(), Error> {
        let fresh = self.working_copy(&context.repository.worktree, cancel)?;
        if fresh.repository.identity != context.repository.identity
            || fresh.repository.head != context.repository.head
            || fresh.repository.branch != context.repository.branch
            || fresh.repository.operations != context.repository.operations
            || fresh.index_stamp != context.index_stamp
            || fresh.config_stamp != context.config_stamp
            || entries.iter().any(|e| !fresh.entries.contains(e))
        {
            return Err(Error::Code("CommitStale"));
        }
        for path in paths(entries) {
            regular(&context.repository.worktree, &path)?;
        }
        Ok(())
    }

    /// A full read after a discard that a targeted one could not reconcile, with the selected
    /// standard-LFS rows compared by content as in [`Self::discard_files_observed`].
    fn discard_context(
        &self,
        previous: &Context,
        entries: &[Change],
        attributes: &crate::lfs::Attributes,
        cancel: &Cancellation,
    ) -> Result<Context, working::Error> {
        let mut fresh = self.working_copy(&previous.repository.worktree, cancel)?;
        if fresh.repository.identity == previous.repository.identity
            && fresh.repository.head == previous.repository.head
            && fresh.repository.branch == previous.repository.branch
            && fresh.index_stamp == previous.index_stamp
            && fresh.config_stamp == previous.config_stamp
            && let Some(changed) = crate::lfs::discard_changes(self, &fresh, entries, attributes, cancel)?
        {
            replace_unstaged(&mut fresh.entries, entries, &changed);
        }
        Ok(fresh)
    }
    /// The context after a discard from a targeted read of the selection, adopted only while
    /// HEAD, configuration and every index entry outside it are unchanged
    /// ([`Self::reconcile_index_paths`]). The selected standard-LFS files are compared by
    /// content again, so an edit that kept size and time (a hook's) stays visible.
    fn discard_reconciled(
        &self,
        context: &Context,
        entries: &[Change],
        targets: &BTreeSet<&str>,
        (outside, attributes): (&str, &crate::lfs::Attributes),
        cancel: &Cancellation,
    ) -> Option<Context> {
        let mut updated = self
            .reconcile_index_paths(context, targets, outside, cancel)
            .ok()??;
        if let Some(changed) = crate::lfs::discard_changes(self, &updated, entries, attributes, cancel).ok()? {
            replace_unstaged(&mut updated.entries, entries, &changed);
        }
        Some(updated)
    }
    /// Copies the LFS objects of `paths` into the local store in one batch. `checkout-index`
    /// has no delayed checkout, so Git LFS would download its objects one at a time; `restore`
    /// lets Git LFS batch them. It writes into a scratch worktree with a copy of the index and
    /// no hooks, so the repository, its index and its files are untouched. The discard itself
    /// is unchanged and then finds the objects locally; when this fails it only costs time,
    /// since `checkout-index` downloads (or fails) as it always did.
    fn prefetch_lfs(
        &self,
        context: &Context,
        paths: &[String],
        output: Option<OutputCallback>,
    ) -> Result<(), Error> {
        let repository = &context.repository;
        if self.environment.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("GIT_INDEX_FILE") && value.is_some()
        }) {
            return Ok(());
        }
        // Beside the repository's own files, so the copies land on its volume; the watcher
        // ignores unknown names in the Git directory.
        let scratch = tempfile::Builder::new()
            .prefix("shovel-lfs-")
            .tempdir_in(&repository.git_directory)?;
        let (index, worktree, hooks) = (
            scratch.path().join("index"),
            scratch.path().join("w"),
            scratch.path().join("hooks"),
        );
        fs::copy(repository.git_directory.join("index"), &index)?;
        fs::create_dir(&worktree)?;
        fs::create_dir(&hooks)?;
        let mut git = self.clone();
        git.environment
            .insert("GIT_INDEX_FILE".into(), Some(index.into_os_string()));
        let mut work_tree = OsString::from("--work-tree=");
        work_tree.push(&worktree);
        let mut hooks_path = OsString::from("core.hooksPath=");
        hooks_path.push(&hooks);
        let mut request = file_request(
            &git,
            &repository.worktree,
            [
                work_tree,
                "-c".into(),
                hooks_path,
                "restore".into(),
                "--worktree".into(),
                "--progress".into(),
                "--pathspec-from-file=-".into(),
                "--pathspec-file-nul".into(),
            ],
        );
        request.input = pathspec_input(paths)?;
        crate::git::require(crate::process::run(&request, &Cancellation::default(), output)?)?;
        Ok(())
    }
    pub fn discard_files(&self, context: &Context, entries: &[Change]) -> Result<Completed, Error> {
        self.discard_files_observed(context, entries, None)
    }
    /// [`Self::discard_files`], handing Git's output to `output` as it arrives, such as
    /// Git LFS download progress ("Filtering content") for the header and Activity.
    pub fn discard_files_observed(
        &self,
        context: &Context,
        entries: &[Change],
        output: Option<OutputCallback>,
    ) -> Result<Completed, Error> {
        if entries.is_empty() || entries.iter().any(|e| !context.entries.contains(e)) {
            return Err(Error::Code("CommitStale"));
        }
        if !supported(entries) {
            return Err(Error::Code("FileActionUnsupported"));
        }
        let staged = entries[0].group == Group::Staged;
        if entries.iter().any(|e| (e.group == Group::Staged) != staged) {
            return Err(Error::Code("CommitStale"));
        }
        let _gate = MutationGate::acquire(&context.repository.common_directory, false)?;
        let root = &context.repository.worktree;
        let selected = paths(entries);
        for path in &selected {
            regular(root, path)?;
        }
        let targets = selected.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let cancel = Cancellation::default();
        // One `check-attr` answers every attribute question below.
        let attributes = if context.standard_lfs {
            crate::lfs::attributes(self, root, &selected.iter().map(String::as_str).collect::<Vec<_>>(), &cancel)?
        } else {
            Default::default()
        };
        // The standard-LFS rows compare local pointer hashes rather than trusting a
        // stat-only clean result or executing observation filters. When that check covers
        // the whole selection, which it requires to be unstaged stage-0 modifications, Git's
        // status of those paths adds nothing and would hash every file once more.
        let lfs = crate::lfs::discard_changes(self, context, entries, &attributes, &cancel)?;
        // Identity, HEAD, operations, recovery, configuration and the whole index must
        // still have the reviewed stamps; then only the selection's status is read again.
        let (mut rows, outside) = self
            .targeted_rows(context, &targets, lfs.is_none(), &cancel)
            .map_err(|e| match e {
                working::Error::Stale => Error::Code("CommitStale"),
                e => e.into(),
            })?;
        match &lfs {
            Some(changed) => replace_unstaged(&mut rows, entries, changed),
            None if context.standard_lfs => {
                crate::lfs::normalize_known(self, root, &mut rows, Some(&attributes), &cancel)?
            }
            None => {}
        }
        if entries.iter().any(|e| !rows.contains(e)) {
            return Err(Error::Code("CommitStale"));
        }
        let fresh = context;
        let tracked = paths(
            &entries
                .iter()
                .filter(|e| e.group != Group::Untracked)
                .cloned()
                .collect::<Vec<_>>(),
        );
        // Staged discard unstages, then writes HEAD's files like unstaged discard; neither
        // runs `post-checkout`, which `restore` would. Paths HEAD lacks become untracked
        // and are deleted, as `restore --staged --worktree` would.
        let (restored, added): (Vec<String>, Vec<String>) = if staged && fresh.repository.head.is_some() {
            let restored = head_paths(entries);
            let added = tracked.iter().filter(|p| !restored.contains(p)).cloned().collect();
            (restored, added)
        } else if staged {
            (Vec::new(), Vec::new())
        } else {
            (tracked.clone(), Vec::new())
        };
        let restore_input = input(&restored)?;
        let pathspecs = pathspec_input(&tracked)?;
        let mut log = Transcript::default();
        let mut filesystem_changes = 0;
        let mut lfs_prefetch = None;
        let request = |args: &[&str], stdin: Vec<u8>| {
            let mut request = file_request(self, root, args.iter().copied());
            request.input = stdin;
            request
                .environment
                .insert("GIT_EDITOR".into(), Some("false".into()));
            request
        };
        let result = (|| -> Result<(), Error> {
            if staged && !tracked.is_empty() {
                let unstage = match &fresh.repository.head {
                    Some(head) => request(
                        &["reset", "--quiet", "--no-refresh", head, "--pathspec-from-file=-", "--pathspec-file-nul"],
                        pathspecs.clone(),
                    ),
                    None => request(
                        &["rm", "--cached", "--ignore-unmatch", "-f", "--pathspec-from-file=-", "--pathspec-file-nul"],
                        pathspecs.clone(),
                    ),
                };
                if !log.run_observed(&unstage, output.clone())? {
                    return Ok(());
                }
            }
            if !restored.is_empty() {
                // `checkout-index` has no delayed checkout; download missing LFS objects
                // in one batch first. The index now holds the blobs it writes. A failure is
                // reported beside the result, and the discard goes on.
                lfs_prefetch = crate::lfs::missing_objects(self, context, entries, lfs.as_deref(), &attributes, &cancel)
                    .map_err(Error::from)
                    .and_then(|missing| {
                        if missing.is_empty() {
                            Ok(())
                        } else {
                            self.prefetch_lfs(context, &missing, output.clone())
                        }
                    })
                    .err();
                let write = request(&["checkout-index", "--index", "--force", "--stdin", "-z"], restore_input.clone());
                if !log.run_observed(&write, output.clone())? {
                    return Ok(());
                }
            }
            for path in &added {
                let target = regular(root, path)?;
                match remove_file(&target) {
                    Ok(()) => filesystem_changes += 1,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err(Error::Code("RustFileDeleteFailed")),
                }
            }
            for entry in entries.iter().filter(|e| {
                e.group == Group::Untracked || staged && fresh.repository.head.is_none()
            }) {
                let target = regular(root, &entry.path)?;
                match remove_file(&target) {
                    Ok(()) => filesystem_changes += 1,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err(Error::Code("RustFileDeleteFailed")),
                }
            }
            Ok(())
        })();
        let (commands, output, output_truncated) = log.into_parts();
        // The first command met another program's index lock for longer than Shovel waits
        // ([`crate::index_lock`]): nothing changed.
        if let ([first], 0) = (commands.as_slice(), filesystem_changes)
            && let Some(lock) = crate::index_lock::refused_command(first, &output)
        {
            return Err(working::Error::IndexLocked(if lock.as_os_str().is_empty() {
                context.repository.git_directory.join("index.lock")
            } else {
                lock
            })
            .into());
        }
        let completed = result.is_ok() && commands.iter().all(Command::succeeded);
        let reconciled = completed
            .then(|| self.discard_reconciled(context, entries, &targets, (&outside, &attributes), &cancel))
            .flatten();
        let needs_full_scan = reconciled.is_some();
        let updated = reconciled
            .map_or_else(|| self.discard_context(context, entries, &attributes, &cancel), Ok);
        let warning = if completed
            && updated.as_ref().is_ok_and(|fresh| {
                let selected = paths(entries).into_iter().collect::<BTreeSet<_>>();
                fresh.entries.iter().any(|e| {
                    selected.contains(&e.path)
                        && (staged || e.group != Group::Staged || !context.entries.contains(e))
                })
            }) {
            Some("RustDiscardRemaining")
        } else {
            None
        };
        // A later failure is a partial outcome. Keep the command result and
        // actual files; never retry, remove a Git lock, clean or roll back.
        Ok(Completed {
            commands,
            output,
            output_truncated,
            message: result.err().map(|e| e.code()),
            warning,
            saved_stash: None,
            filesystem_changes,
            updated,
            needs_full_scan,
            lfs_prefetch,
        })
    }
}
/// `rows` with the selected unstaged rows replaced by `changed`, the ones whose content
/// differs from their LFS pointer, in status order.
fn replace_unstaged(rows: &mut Vec<Change>, selected: &[Change], changed: &[(Change, crate::lfs::Pointer)]) {
    let paths = selected.iter().map(|e| e.path.as_str()).collect::<BTreeSet<_>>();
    rows.retain(|e| e.group != Group::Unstaged || !paths.contains(e.path.as_str()));
    rows.extend(changed.iter().map(|(e, _)| e.clone()));
    rows.sort_by(|a, b| (&a.group, &a.path).cmp(&(&b.group, &b.path)));
}
