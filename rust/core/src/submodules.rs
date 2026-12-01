//! Indexed submodules: update (optionally recursive), sync, deinit, removal and
//! addition. Native Git owns dirty-file protections, authentication, filters
//! and partial initialization. Only removal forces, after its confirmation.
use crate::{
    authentication,
    branches::{Context, Progress, Stage},
    git::{Git, Snapshot},
    identity,
    operation::{Completed, Error, Transcript},
    process::{Cancellation, Lifetime},
    sidebar::Submodule,
    working::MutationGate,
};
use std::{
    ffi::OsString,
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Update,
    /// `update --init --recursive`: this submodule and the ones nested in it.
    UpdateRecursive,
    Sync,
    /// `deinit` without force: refused while the child has local changes.
    /// `.gitmodules` keeps the entry and `.git/modules` keeps the repository.
    Deinit,
    /// `deinit -f`, `git rm -f` and deletion of its `.git/modules` directory.
    /// The removal stays staged, never committed.
    Remove,
}
impl Operation {
    /// Whether the command can fetch, so it needs the sign-in helper.
    pub fn needs_authentication(self) -> bool {
        matches!(self, Self::Update | Self::UpdateRecursive)
    }
}
#[derive(Clone, Debug)]
pub struct Action {
    pub target: Submodule,
    pub operation: Operation,
}
/// Submodule commands that name no indexed submodule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `git submodule add [-b branch] -- url path`; the result stays staged.
    Add {
        url: String,
        path: String,
        branch: String,
    },
    /// `git submodule update --init --recursive` for every submodule.
    UpdateAll,
}
/// What deinit and removal touch, read off the UI thread for their reviews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    /// The name in `.gitmodules`.
    pub name: String,
    /// The child's repository, `<common>/modules/<name>`.
    pub modules: PathBuf,
    pub modules_present: bool,
    /// The working folder holds a checked-out child.
    pub initialized: bool,
    /// Tracked working files, the first [`LISTED`] of `file_count`.
    pub files: Vec<String>,
    pub file_count: usize,
    /// Uncommitted changes and untracked files, the first [`LISTED`] of `change_count`.
    pub changes: Vec<String>,
    pub change_count: usize,
}
pub const LISTED: usize = 40;
/// Allowed transports for submodule clones and fetches, so a local source
/// works as an explicit choice while unknown protocols stay refused.
const PROTOCOLS: [&str; 16] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "protocol.allow=never",
    "-c",
    "protocol.file.allow=always",
    "-c",
    "protocol.https.allow=always",
    "-c",
    "protocol.http.allow=always",
    "-c",
    "protocol.ssh.allow=always",
    "-c",
    "protocol.git.allow=always",
];
pub fn path(root: &Path, relative: &str) -> Result<PathBuf, Error> {
    if relative.is_empty()
        || relative.contains(['\0', ':'])
        || relative.starts_with(['\\', '/'])
        || Path::new(relative).is_absolute()
        || relative.split(['\\', '/']).any(|p| {
            p.is_empty()
                || p == "."
                || p == ".."
                || p.trim_end_matches([' ', '.']).eq_ignore_ascii_case(".git")
                || p.ends_with([' ', '.'])
        })
    {
        return Err(Error::Code("SidebarSubmodulePath"));
    }
    let mut path = root.to_path_buf();
    for part in relative.split(['\\', '/']) {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                return Err(Error::Code("SidebarSubmodulePath"));
            }
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
fn literal(relative: &str) -> OsString {
    format!(":(literal){relative}").into()
}
/// A URL or branch typed into the Add form: present, one line, never an option.
fn plain(value: &str, code: &'static str) -> Result<(), Error> {
    if value.is_empty() || value.starts_with('-') || value.chars().any(char::is_control) {
        return Err(Error::Code(code));
    }
    Ok(())
}
/// Deletes a child repository directory. Git marks its objects read-only, so
/// a failed first attempt clears those attributes and tries once more.
fn remove_tree(directory: &Path) -> std::io::Result<()> {
    if fs::remove_dir_all(directory).is_ok() {
        return Ok(());
    }
    #[allow(clippy::permissions_set_readonly_false)]
    fn writable(directory: &Path) -> std::io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.file_attributes() & 0x400 != 0 {
                continue;
            }
            if meta.is_dir() {
                writable(&entry.path())?;
            } else if meta.permissions().readonly() {
                let mut permissions = meta.permissions();
                permissions.set_readonly(false);
                fs::set_permissions(entry.path(), permissions)?;
            }
        }
        Ok(())
    }
    writable(directory)?;
    fs::remove_dir_all(directory)
}
fn records(bytes: &[u8]) -> Result<Vec<String>, Error> {
    Ok(std::str::from_utf8(bytes)
        .map_err(|_| Error::Code("GitErrorInvalidOutput"))?
        .split(['\0', '\n'])
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}
impl Git {
    pub fn superproject_worktree(
        &self,
        snapshot: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<Option<PathBuf>, Error> {
        let output = self.read(
            &snapshot.worktree,
            ["rev-parse", "--show-superproject-working-tree"],
            cancel,
            32768,
        )?;
        let root = std::str::from_utf8(&output.stdout)
            .map_err(|_| Error::Code("GitErrorInvalidOutput"))?
            .trim_end_matches(['\r', '\n']);
        if root.is_empty() {
            return Ok(None);
        }
        let root = PathBuf::from(root);
        if !root.is_absolute() || identity::read(&snapshot.worktree)? != snapshot.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        Ok(Some(root))
    }

    pub fn open_submodule(
        &self,
        expected: &Snapshot,
        target: &Submodule,
    ) -> Result<PathBuf, Error> {
        if identity::read(&expected.worktree)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let child = path(&expected.worktree, &target.path)?;
        if !self.checked_out(&child) {
            return Err(Error::Code("SidebarSubmoduleUnavailable"));
        }
        Ok(child)
    }
    /// Whether `child` is a repository's own root. Identity reads the exact
    /// directory's .git marker, never an ancestor.
    fn checked_out(&self, child: &Path) -> bool {
        identity::read(child).is_ok_and(|observed| {
            observed
                .root
                .to_string_lossy()
                .replace('/', "\\")
                .eq_ignore_ascii_case(&child.to_string_lossy().replace('/', "\\"))
        })
    }
    /// The one `.gitmodules` name whose path is `relative`.
    fn submodule_name(
        &self,
        root: &Path,
        relative: &str,
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        let result = self.read(
            root,
            [
                "config",
                "--file",
                ".gitmodules",
                "--null",
                "--get-regexp",
                r"^submodule\..*\.path$",
            ],
            cancel,
            1024 * 1024,
        )?;
        let data = std::str::from_utf8(&result.stdout)
            .map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
        let mut names = Vec::new();
        for record in data.split('\0').filter(|s| !s.is_empty()) {
            let (key, value) = record
                .split_once('\n')
                .ok_or(Error::Code("GitErrorInvalidOutput"))?;
            if value == relative {
                let name = key
                    .strip_prefix("submodule.")
                    .and_then(|key| key.strip_suffix(".path"))
                    .ok_or(Error::Code("GitErrorInvalidOutput"))?;
                names.push(name);
            }
        }
        names.sort_unstable();
        names.dedup();
        if names.len() != 1 {
            return Err(Error::Code("ActionChanged"));
        }
        Ok(names[0].to_owned())
    }
    /// `<common>/modules/<name>`, asking Git so linked worktrees route correctly.
    fn module_directory(&self, root: &Path, name: &str, cancel: &Cancellation) -> Result<PathBuf, Error> {
        let result = self.read(
            root,
            [
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "modules",
            ],
            cancel,
            32768,
        )?;
        let modules = PathBuf::from(
            std::str::from_utf8(&result.stdout)
                .map_err(|_| Error::Code("GitErrorInvalidOutput"))?
                .trim_end_matches(['\r', '\n']),
        );
        if !modules.is_absolute() {
            return Err(Error::Code("GitErrorInvalidOutput"));
        }
        if fs::symlink_metadata(&modules).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
            return Err(Error::Code("SidebarSubmodulePath"));
        }
        path(&modules, name)
    }
    /// The child's own mutation gate: an opened child must not overlap the
    /// command. With `reserve`, an uninitialized child's future repository is
    /// locked before clone creates its .git marker.
    fn child_gate(
        &self,
        root: &Path,
        relative: &str,
        reserve: Option<&str>,
        cancel: &Cancellation,
    ) -> Result<Option<MutationGate>, Error> {
        let child = path(root, relative)?;
        if child.join(".git").try_exists()? {
            let observed = identity::read(&child)?;
            let gate = MutationGate::acquire(&observed.common, false)?;
            let state = self.inspect(&child, cancel)?;
            if state.identity != observed {
                return Err(Error::Code("ActionIdentityChanged"));
            }
            if !state.operations.is_empty() {
                return Err(Error::Code("ActionSequence"));
            }
            Ok(Some(gate))
        } else if let Some(name) = reserve {
            Ok(Some(MutationGate::acquire(
                &self.module_directory(root, name, cancel)?,
                false,
            )?))
        } else {
            Ok(None)
        }
    }
    /// The changes `deinit` would refuse over: modified, staged and untracked
    /// files in the child, as `status --porcelain` lines.
    fn child_changes(&self, child: &Path, cancel: &Cancellation) -> Result<Vec<String>, Error> {
        records(
            &self
                .read(
                    child,
                    [
                        "-c",
                        "core.quotePath=false",
                        "status",
                        "--porcelain=v1",
                        "--untracked-files=all",
                    ],
                    cancel,
                    4 * 1024 * 1024,
                )?
                .stdout,
        )
    }
    /// Reads what deinit or removal of `target` would touch, for its review.
    pub fn submodule_details(
        &self,
        expected: &Snapshot,
        target: &Submodule,
        cancel: &Cancellation,
    ) -> Result<Details, Error> {
        let root = &expected.worktree;
        if identity::read(root)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let name = self.submodule_name(root, &target.path, cancel)?;
        let modules = self.module_directory(root, &name, cancel)?;
        let child = path(root, &target.path)?;
        let initialized = self.checked_out(&child);
        let (mut files, mut changes) = (Vec::new(), Vec::new());
        if initialized {
            files = records(&self.read(&child, ["ls-files", "-z"], cancel, 16 * 1024 * 1024)?.stdout)?;
            changes = self.child_changes(&child, cancel)?;
        }
        let (file_count, change_count) = (files.len(), changes.len());
        files.truncate(LISTED);
        changes.truncate(LISTED);
        Ok(Details {
            name,
            modules_present: modules.is_dir(),
            modules,
            initialized,
            files,
            file_count,
            changes,
            change_count,
        })
    }
    fn submodule_request(&self, root: &Path) -> crate::process::Request {
        self.request(root, PROTOCOLS, Lifetime::AcceptedCommand, 1024 * 1024)
    }
    pub fn execute_submodule(
        &self,
        context: &Context,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        let root = &context.repository.worktree;
        let cancel = Cancellation::default();
        let _parent = MutationGate::acquire(&context.repository.common_directory, false)?;
        self.validate_local(context, true, &cancel)?;
        if !self
            .indexed_submodules(root, &cancel)?
            .contains(&action.target)
        {
            return Err(Error::Code("ActionChanged"));
        }
        let relative = action.target.path.as_str();
        let child = path(root, relative)?;
        let operation = action.operation;
        // Initializing reserves the future child; removal needs its name before
        // `git rm` drops the `.gitmodules` entry.
        let name = match operation {
            Operation::Update | Operation::UpdateRecursive | Operation::Remove
                if !child.join(".git").try_exists()? || operation == Operation::Remove =>
            {
                Some(self.submodule_name(root, relative, &cancel)?)
            }
            _ => None,
        };
        let reserve = name.as_deref().filter(|_| operation != Operation::Remove);
        let _child = self.child_gate(root, relative, reserve, &cancel)?;
        let mut transcript = Transcript::default();
        let result = match operation {
            Operation::Update | Operation::UpdateRecursive | Operation::Sync => {
                let mut request = self.submodule_request(root);
                if operation.needs_authentication() {
                    request
                        .environment
                        .extend(self.network_environment(root, auth, &cancel)?);
                    request
                        .arguments
                        .extend(["submodule", "update", "--init", "--checkout"].map(Into::into));
                    if operation == Operation::UpdateRecursive {
                        request.arguments.push("--recursive".into());
                    }
                } else {
                    request.arguments.extend(["submodule", "sync"].map(Into::into));
                }
                request.arguments.extend(["--".into(), literal(relative)]);
                if let Some(progress) = &progress {
                    progress(Stage::UpdatingSubmodule);
                }
                transcript.run(&request).map(|_| None)
            }
            Operation::Deinit => {
                if !self.checked_out(&child) {
                    return Err(Error::Code("SubmoduleNotInitialized"));
                }
                if !self.child_changes(&child, &cancel)?.is_empty() {
                    return Err(Error::Code("SubmoduleDeinitDirty"));
                }
                if let Some(progress) = &progress {
                    progress(Stage::UpdatingSubmodule);
                }
                transcript
                    .write(self, root, ["submodule".into(), "deinit".into(), "--".into(), literal(relative)])
                    .map(|_| None)
            }
            Operation::Remove => {
                let modules = self.module_directory(root, name.as_deref().unwrap_or_default(), &cancel)?;
                if let Some(progress) = &progress {
                    progress(Stage::UpdatingSubmodule);
                }
                (|| -> Result<Option<&'static str>, Error> {
                    let deinit = ["submodule".into(), "deinit".into(), "-f".into(), "--".into(), literal(relative)];
                    if !transcript.write(self, root, deinit)?
                        || !transcript.write(self, root, ["rm".into(), "-f".into(), "--".into(), literal(relative)])?
                    {
                        return Ok(None);
                    }
                    if fs::symlink_metadata(&modules).is_ok() {
                        remove_tree(&modules).map_err(|_| Error::Code("SubmoduleModulesRemoveFailed"))?;
                    }
                    Ok(None)
                })()
            }
        };
        if let Some(progress) = &progress {
            progress(Stage::Reconciling);
        }
        let mut completed = transcript.finish(self, root, None, result)?;
        if operation != Operation::Remove {
            completed.related.push(child);
        }
        completed.authentication_failure = auth.and_then(authentication::Session::failure);
        Ok(completed)
    }
    /// Adds a submodule or updates every one recursively. Both can fetch.
    pub fn execute_submodule_change(
        &self,
        context: &Context,
        change: &Change,
        auth: Option<&authentication::Session>,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        let root = &context.repository.worktree;
        let cancel = Cancellation::default();
        let _parent = MutationGate::acquire(&context.repository.common_directory, false)?;
        self.validate_local(context, true, &cancel)?;
        let mut request = self.submodule_request(root);
        request
            .environment
            .extend(self.network_environment(root, auth, &cancel)?);
        let mut gates = Vec::new();
        let mut related = Vec::new();
        match change {
            Change::Add { url, path: relative, branch } => {
                plain(url, "SubmoduleUrlInvalid")?;
                let relative = relative.replace('\\', "/");
                let relative = relative.trim_end_matches('/');
                let child = path(root, relative)?;
                if !branch.is_empty() {
                    plain(branch, "RepositoryRefInvalid")?;
                    self.local_read(root, &["check-ref-format", "--branch", branch], &cancel)
                        .map_err(|_| Error::Code("RepositoryRefInvalid"))?;
                }
                // The new child is named after its path; lock its future repository.
                gates.extend(self.child_gate(root, relative, Some(relative), &cancel)?);
                request.arguments.extend(["submodule", "add"].map(Into::into));
                if !branch.is_empty() {
                    request.arguments.extend(["-b".into(), branch.into()]);
                }
                request
                    .arguments
                    .extend(["--".into(), url.into(), relative.into()]);
                related.push(child);
            }
            Change::UpdateAll => {
                let mut modules = self.indexed_submodules(root, &cancel)?;
                if modules.is_empty() {
                    return Err(Error::Code("SubmoduleNone"));
                }
                // One order for every caller, so two windows never wait on each other.
                modules.sort_by(|a, b| a.path.cmp(&b.path));
                for module in &modules {
                    gates.extend(self.child_gate(root, &module.path, None, &cancel)?);
                    related.push(path(root, &module.path)?);
                }
                request.arguments.extend(
                    ["submodule", "update", "--init", "--checkout", "--recursive"].map(Into::into),
                );
            }
        }
        if let Some(progress) = &progress {
            progress(Stage::UpdatingSubmodule);
        }
        let mut transcript = Transcript::default();
        let result = transcript.run(&request).map(|_| None);
        if let Some(progress) = &progress {
            progress(Stage::Reconciling);
        }
        let mut completed = transcript.finish(self, root, None, result)?;
        completed.related = related;
        completed.authentication_failure = auth.and_then(authentication::Session::failure);
        drop(gates);
        Ok(completed)
    }
}
