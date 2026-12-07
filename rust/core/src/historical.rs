//! Immutable historical files and reviewed worktree-only restoration.
use crate::{
    diff,
    git::{Git, Snapshot},
    identity,
    operation::Error,
    process::Cancellation,
    working::{self, MutationGate},
};
use std::{
    fs,
    io::Write,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub struct Target {
    pub repository: Snapshot,
    /// None represents the absent state before a root commit.
    pub commit: Option<String>,
    pub path: String,
}
#[derive(Clone, Debug)]
pub struct Restore {
    pub source: Target,
    pub destination: String,
    index: String,
    config: String,
    content: String,
    head: Option<String>,
}
#[derive(Clone, Debug)]
pub struct TreeEntry {
    pub path: String,
    pub mode: String,
}

fn validate(target: &Target) -> Result<(), Error> {
    working::path(&target.repository.worktree, &target.path)?;
    if target
        .commit
        .as_ref()
        .is_some_and(|s| !matches!(s.len(), 40 | 64) || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Error::Code("GitErrorInvalidOutput"));
    }
    if identity::read(&target.repository.worktree)? != target.repository.identity {
        return Err(Error::Code("ActionIdentityChanged"));
    }
    Ok(())
}
fn safe_file(root: &Path, relative: &str) -> Result<PathBuf, Error> {
    let file = working::path(root, relative)?;
    let mut part = file.as_path();
    loop {
        match fs::symlink_metadata(part) {
            Ok(m) if m.file_attributes() & 0x400 != 0 || (part == file && !m.is_file()) => {
                return Err(Error::Code("FileActionUnsupported"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        if part == root {
            break;
        }
        part = part.parent().ok_or(Error::Code("CommitInvalidPath"))?;
    }
    Ok(file)
}
impl Git {
    pub fn historical_tree(
        &self,
        target: &Target,
        cancel: &Cancellation,
    ) -> Result<Vec<TreeEntry>, Error> {
        validate(target)?;
        let Some(commit) = &target.commit else {
            return Ok(vec![]);
        };
        let result = self.read(
            &target.repository.worktree,
            ["ls-tree", "-r", "-z", "--full-tree", commit],
            cancel,
            8 * 1024 * 1024,
        )?;
        let mut entries = vec![];
        for record in result.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let record =
                std::str::from_utf8(record).map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
            let (meta, path) = record
                .split_once('\t')
                .ok_or(Error::Code("GitErrorInvalidOutput"))?;
            let mode = meta.split(' ').next().unwrap_or_default();
            entries.push(TreeEntry {
                path: path.into(),
                mode: mode.into(),
            });
            if entries.len() > 100_000 {
                return Err(Error::Code("GitErrorOutputLimit"));
            }
        }
        validate(target)?;
        Ok(entries)
    }
    /// The file `target` names, smudged as Git would check it out at `destination`, written
    /// to a new temporary file in `directory`; none when the commit has no such file. Git's
    /// output goes straight to the file, so the size is unlimited and never held in memory.
    fn historical_file(
        &self,
        target: &Target,
        destination: &str,
        directory: &Path,
        cancel: &Cancellation,
    ) -> Result<Option<tempfile::TempPath>, Error> {
        validate(target)?;
        working::path(&target.repository.worktree, destination)?;
        let Some(commit) = &target.commit else {
            return Ok(None);
        };
        let root = &target.repository.worktree;
        let result = self.read(
            root,
            [
                "--literal-pathspecs",
                "ls-tree",
                "-z",
                commit,
                "--",
                &target.path,
            ],
            cancel,
            65536,
        )?;
        if result.stdout.is_empty() {
            return Ok(None);
        }
        let meta = result
            .stdout
            .split(|b| *b == b'\t')
            .next()
            .unwrap_or_default();
        let meta = std::str::from_utf8(meta).map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
        let parts = meta.split(' ').collect::<Vec<_>>();
        if parts.len() != 3 || !matches!(parts[0], "100644" | "100755") || parts[1] != "blob" {
            return Err(Error::Code("FileActionUnsupported"));
        }
        let temporary = tempfile::Builder::new()
            .prefix(".shovel-historical-")
            .tempfile_in(directory)?;
        let file = Mutex::new(temporary.as_file().try_clone()?);
        let failure = Arc::new(Mutex::new(None::<std::io::Error>));
        let failed = failure.clone();
        let callback: crate::process::OutputCallback = Arc::new(move |error, bytes| {
            let mut failed = failed.lock().unwrap_or_else(|e| e.into_inner());
            if !error && failed.is_none() {
                let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = file.write_all(bytes) {
                    *failed = Some(e);
                }
            }
        });
        let mut request = self.request(
            root,
            [
                "cat-file",
                "--filters",
                &format!("--path={destination}"),
                parts[2],
            ],
            crate::process::Lifetime::AcceptedCommand,
            1024 * 1024,
        );
        request.stream = true;
        let result = crate::process::run(&request, cancel, Some(callback))?;
        if !result.command_succeeded() {
            return Err(crate::git::Error::Command {
                outcome: result.outcome,
                code: result.exit_code,
                output: crate::network::captured_output(&result),
            }
            .into());
        }
        if let Some(e) = failure.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return Err(e.into());
        }
        temporary.as_file().sync_all()?;
        validate(target)?;
        Ok(Some(temporary.into_temp_path()))
    }
    pub fn export_historical(&self, target: &Target, destination: &Path) -> Result<usize, Error> {
        if !destination.is_absolute() {
            return Err(Error::Code("FilePatchDestination"));
        }
        let parent = destination
            .parent()
            .ok_or(Error::Code("FilePatchDestination"))?
            .canonicalize()?;
        let file = parent.join(
            destination
                .file_name()
                .ok_or(Error::Code("FilePatchDestination"))?,
        );
        let normalized = crate::case::path_key(&file);
        for root in [
            &target.repository.git_directory,
            &target.repository.common_directory,
        ] {
            let root = crate::case::path_key(&root.canonicalize()?);
            if normalized == root || normalized.starts_with(&(root + "\\")) {
                return Err(Error::Code("FilePatchDestination"));
            }
        }
        if normalized == crate::case::path_key(&target.repository.worktree.join(&target.path)) {
            return Err(Error::Code("FilePatchDestination"));
        }
        if fs::symlink_metadata(&file).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
            return Err(Error::Code("FileActionUnsupported"));
        }
        let temporary = self
            .historical_file(target, &target.path, &parent, &Cancellation::default())?
            .ok_or(Error::Code("HistoricalAbsent"))?;
        let size = fs::metadata(&temporary)?.len() as usize;
        crate::patches::replace_file(temporary, &file)?;
        Ok(size)
    }
    pub fn review_historical_restore(
        &self,
        source: Target,
        destination: String,
    ) -> Result<Restore, Error> {
        validate(&source)?;
        safe_file(&source.repository.worktree, &destination)?;
        let cancel = Cancellation::default();
        let context = self.working_copy(&source.repository.worktree, &cancel)?;
        if context.repository.identity != source.repository.identity
            || !context.repository.operations.is_empty()
            || context
                .entries
                .iter()
                .any(|e| e.path == destination && e.group == working::Group::Conflicted)
        {
            return Err(Error::Code("CommitStale"));
        }
        let content = diff::content_stamp(&source.repository.worktree, &destination, &cancel)?;
        Ok(Restore {
            source,
            destination,
            index: context.index_stamp,
            config: context.config_stamp,
            content,
            head: context.repository.head,
        })
    }
    pub fn restore_historical(&self, review: &Restore) -> Result<(), Error> {
        let root = &review.source.repository.worktree;
        let _gate = MutationGate::acquire(&review.source.repository.common_directory, false)?;
        validate(&review.source)?;
        let cancel = Cancellation::default();
        // Beside the index: never in the worktree, where status would list it.
        let temporary = self.historical_file(
            &review.source,
            &review.destination,
            &review.source.repository.git_directory,
            &cancel,
        )?;
        let current = self.working_copy(root, &cancel)?;
        if current.index_stamp != review.index
            || current.config_stamp != review.config
            || current.repository.head != review.head
            || !current.repository.operations.is_empty()
            || diff::content_stamp(root, &review.destination, &cancel)? != review.content
        {
            return Err(Error::Code("CommitStale"));
        }
        let destination = safe_file(root, &review.destination)?;
        if let Some(temporary) = temporary {
            // Only create validated in-worktree parents. Native filters ran above;
            // the real index and unrelated paths are never written.
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            safe_file(root, &review.destination)?;
            crate::patches::replace_file(temporary, &destination)?;
        } else {
            match crate::files::remove_file(&destination) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}
