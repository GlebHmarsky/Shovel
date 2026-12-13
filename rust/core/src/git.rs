//! Native Git reads and immutable history snapshots. UI owners schedule these
//! blocking calls on workers and discard obsolete generations.
use crate::graph;
use crate::history_filter::{Filter, Graph};
use crate::history_index::{Builder, HistoryIndex, Layout};
use crate::history_stream::{Listing, Stream};
use crate::process::{self, Cancellation, Lifetime, Request};
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::{OsStr, OsString},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_HISTORY: usize = 4 * 1024 * 1024;
/// The refs listing may be as large as a capture can be: large repositories carry many
/// thousands of tags and remote branches.
const MAX_REFS: usize = 64 * 1024 * 1024;
/// A snapshot lists at most this many stashes, newest first; older ones stay in Git.
pub const STASHES_SHOWN: usize = 256;
const FORMAT: &str = "--format=tformat:%H%x00%P%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%B";
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Git for Windows 2.47 or newer is required")]
    MissingGit,
    #[error("Git could not read the repository")]
    Command {
        outcome: process::Outcome,
        code: u32,
        output: String,
    },
    #[error("Git returned unsupported or malformed data")]
    Invalid,
    #[error("the selected directory is not a working-tree root")]
    NotWorktree,
    #[error("repository state changed during the read; refresh to retry")]
    Changed,
    #[error("repository data exceeds the supported read limit")]
    Limit,
    #[error("repository data could not be read")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Graph(#[from] graph::GraphError),
}
#[derive(Clone, Debug)]
pub struct Git {
    pub executable: PathBuf,
    pub version: String,
    pub environment: BTreeMap<OsString, Option<OsString>>,
    foreground_reads: bool,
    /// Added to accepted commands only, after [`Self::environment`]; reads never see it.
    /// [`Self::authenticated_commands`] puts a sign-in session here.
    command_environment: CommandEnvironment,
}
/// A sign-in session's variables include its pipe token, so `Debug` shows only the names.
#[derive(Clone, Default)]
struct CommandEnvironment(BTreeMap<OsString, Option<OsString>>);
impl std::fmt::Debug for CommandEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reference {
    pub name: String,
    pub hash: String,
    pub upstream: Option<String>,
    /// Unix seconds of the tip commit, or of the tag for annotated tags; 0 when unknown.
    #[serde(default)]
    pub date: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub identity: crate::identity::Identity,
    pub worktree: PathBuf,
    pub git_directory: PathBuf,
    pub common_directory: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    #[serde(default)]
    pub upstream_target: Option<crate::network::Target>,
    /// The upstream comes from `branch.<branch>.remote` and `.merge` alone: the remote's
    /// fetch refspecs leave that branch out (a single-branch clone), so Git derives none.
    /// `upstream` is then `refs/remotes/<remote>/<branch>`, which Fetch, Pull and Sync
    /// fetch by name ([`configured_upstream`]).
    #[serde(default)]
    pub upstream_by_name: bool,
    pub remotes: Vec<String>,
    pub operations: Vec<String>,
    #[serde(default)]
    pub recovery: Option<crate::recovery::State>,
    pub shallow: bool,
    pub fingerprint: String,
    pub references: Vec<Reference>,
    /// Each remote's default branch, from `refs/remotes/<remote>/HEAD` (e.g. `refs/remotes/origin/main`).
    #[serde(default)]
    pub remote_defaults: Vec<String>,
    /// The superproject's worktree as the history read saw it: `None` when that
    /// read did not ask, `Some(None)` outside a submodule. Never stored on disk.
    #[serde(skip)]
    pub superproject: Option<Option<PathBuf>>,
}
impl Snapshot {
    fn with_directories(
        identity: crate::identity::Identity,
        worktree: PathBuf,
        git_directory: PathBuf,
        common_directory: PathBuf,
    ) -> Self {
        Self {
            identity,
            worktree,
            git_directory,
            common_directory,
            branch: None,
            head: None,
            upstream: None,
            upstream_target: None,
            upstream_by_name: false,
            remotes: vec![],
            operations: vec![],
            recovery: None,
            shallow: false,
            fingerprint: String::new(),
            references: vec![],
            remote_defaults: vec![],
            superproject: None,
        }
    }
    /// Only this snapshot's verified directories, with no refs or remote state.
    pub(crate) fn directories(&self) -> Self {
        Self::with_directories(
            self.identity.clone(),
            self.worktree.clone(),
            self.git_directory.clone(),
            self.common_directory.clone(),
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub authored: DateTime<FixedOffset>,
    pub committer: String,
    pub committer_email: String,
    pub committed: DateTime<FixedOffset>,
    pub message: String,
}
impl Commit {
    pub fn subject(&self) -> &str {
        self.message.lines().next().unwrap_or("")
    }
}
#[derive(Clone, Debug)]
pub struct History {
    pub snapshot: Snapshot,
    pub stashes: Vec<Commit>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub commit: Commit,
    pub graph: graph::Row,
    pub references: Vec<Reference>,
}
pub enum HistoryRead {
    Unchanged(Box<Snapshot>),
    /// The first screen of rows, and the stream that lists the rest unless
    /// those were all.
    Rows(Box<History>, Box<HistoryIndex>, Option<Stream>),
}

impl HistoryRead {
    pub fn snapshot(&self) -> &Snapshot {
        match self {
            Self::Unchanged(snapshot) => snapshot,
            Self::Rows(history, ..) => &history.snapshot,
        }
    }

    /// The running listing of the remaining rows, for the caller to drive.
    pub fn take_stream(&mut self) -> Option<Stream> {
        match self {
            Self::Unchanged(_) => None,
            Self::Rows(_, _, stream) => stream.take(),
        }
    }

    fn apply_directories(&mut self, native: Snapshot) {
        let snapshot = match self {
            Self::Unchanged(snapshot) => snapshot.as_mut(),
            Self::Rows(history, ..) => &mut history.snapshot,
        };
        snapshot.worktree = native.worktree;
        snapshot.git_directory = native.git_directory;
        snapshot.common_directory = native.common_directory;
        snapshot.remotes = native.remotes;
        snapshot.superproject = native.superproject;
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
/// Looser than `object_id::is_full`: any 4 to 128 hex digits.
fn oid(value: &str) -> bool {
    crate::object_id::is_hex_len(value, 4..=128)
}
fn lines(bytes: &[u8]) -> Vec<String> {
    text(bytes).lines().map(str::to_owned).collect()
}

impl Git {
    pub fn discover(explicit: Option<&Path>, cancel: &Cancellation) -> Result<Self, Error> {
        let mut candidates = Vec::new();
        if let Some(path) = explicit {
            candidates.push(path.to_path_buf());
        } else {
            for root in [
                std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("Git")),
                std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs/Git")),
            ]
            .into_iter()
            .flatten()
            {
                for relative in [
                    "ucrt64/bin/git.exe",
                    "mingw64/bin/git.exe",
                    "mingw32/bin/git.exe",
                    "cmd/git.exe",
                ] {
                    candidates.push(root.join(relative));
                }
            }
        }
        Self::discover_candidates(candidates, cancel)
    }

    fn discover_candidates(
        candidates: impl IntoIterator<Item = PathBuf>,
        cancel: &Cancellation,
    ) -> Result<Self, Error> {
        let mut last_error = Error::MissingGit;
        for path in candidates {
            if !path.is_absolute()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                || !path.is_file()
            {
                continue;
            }
            match Self::probe_executable(path, cancel) {
                Ok(git) => return Ok(git),
                Err(error) if cancel.is_cancelled() => return Err(error),
                Err(error) => last_error = error,
            }
        }
        Err(last_error)
    }

    fn probe_executable(executable: PathBuf, cancel: &Cancellation) -> Result<Self, Error> {
        let mut git = Self {
            executable,
            version: String::new(),
            environment: BTreeMap::new(),
            foreground_reads: false,
            command_environment: CommandEnvironment::default(),
        };
        let directory = git.executable.parent().ok_or(Error::MissingGit)?;
        let output = git.read(directory, ["--version"], cancel, 4096)?;
        let version = text(&output.stdout)
            .trim()
            .strip_prefix("git version ")
            .ok_or(Error::MissingGit)?
            .to_owned();
        let parts = version
            .split('.')
            .take(3)
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Error::MissingGit)?;
        if parts.len() != 3 || parts.as_slice() < [2, 47, 0].as_slice() {
            return Err(Error::MissingGit);
        }
        git.version = version;
        Ok(git)
    }

    /// Give reads for the current interaction first access to free read slots.
    pub fn with_foreground_reads(mut self, foreground: bool) -> Self {
        self.foreground_reads = foreground;
        self
    }

    /// This Git with `environment` added to every accepted command it builds; reads keep
    /// Shovel's non-interactive environment.
    pub(crate) fn with_command_environment(
        mut self,
        environment: BTreeMap<OsString, Option<OsString>>,
    ) -> Self {
        self.command_environment.0.extend(environment);
        self
    }

    pub fn request(
        &self,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        lifetime: Lifetime,
        max: usize,
    ) -> Request {
        let lazy_fetch = lazy_fetch_allowed(root);
        let mut request = Request::new(
            self.executable.clone(),
            root.to_path_buf(),
            ["--no-pager"],
        );
        if !lazy_fetch {
            request.arguments.push("--no-lazy-fetch".into());
        }
        request
            .arguments
            .extend(["-c", "gc.auto=0", "-c", "maintenance.auto=false"].map(OsString::from));
        if lifetime == Lifetime::Read {
            request
                .arguments
                .extend(["--no-optional-locks", "-c", "core.fsmonitor=false"].map(OsString::from));
        }
        request.arguments.extend(args.into_iter().map(Into::into));
        request.capture_limit = max;
        request.lifetime = lifetime;
        request.foreground_read = self.foreground_reads;
        for (name, _) in std::env::vars_os() {
            let key = name.to_string_lossy().to_uppercase();
            if (key.starts_with("GIT_")
                && !matches!(
                    key.as_str(),
                    "GIT_CONFIG_GLOBAL"
                        | "GIT_CONFIG_SYSTEM"
                        | "GIT_CONFIG_NOSYSTEM"
                        | "GIT_SSH"
                        | "GIT_SSH_COMMAND"
                        | "GIT_SSH_VARIANT"
                ))
                || key.starts_with("GCM_TRACE")
                || key.starts_with("SHOVEL_ASKPASS_")
                || key.starts_with("SHOVEL_RUST_ASKPASS_")
            {
                request.environment.insert(name, None);
            }
        }
        if !lazy_fetch {
            request
                .environment
                .insert("GIT_NO_LAZY_FETCH".into(), Some("1".into()));
        }
        for key in ["GIT_ASKPASS", "SSH_ASKPASS"] {
            request.environment.insert(key.into(), Some("".into()));
        }
        request
            .environment
            .insert("SSH_ASKPASS_REQUIRE".into(), Some("never".into()));
        request
            .environment
            .insert("SSH_ASKPASS_PROMPT".into(), None);
        for key in [
            "GCM_DEBUG",
            "GCM_TRACE",
            "GCM_TRACE_SECRETS",
            "GCM_TRACE_MSAUTH",
        ] {
            request.environment.insert(key.into(), Some("0".into()));
        }
        {
            request
                .environment
                .insert("GIT_TERMINAL_PROMPT".into(), Some("0".into()));
            request
                .environment
                .insert("GCM_INTERACTIVE".into(), Some("never".into()));
        }
        if lifetime == Lifetime::Read {
            request
                .environment
                .insert("GIT_OPTIONAL_LOCKS".into(), Some("0".into()));
        }
        request.environment.extend(self.environment.iter().map(|(name, value)| {
            let name = if name.eq_ignore_ascii_case(OsStr::new("GCM_INTERACTIVE")) {
                "GCM_INTERACTIVE".into()
            } else {
                name.clone()
            };
            (name, value.clone())
        }));
        if lifetime == Lifetime::AcceptedCommand {
            request.environment.extend(self.command_environment.0.clone());
        }
        request
    }
    pub fn read(
        &self,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        cancel: &Cancellation,
        max: usize,
    ) -> Result<process::Result, Error> {
        let result = process::run(&self.request(root, args, Lifetime::Read, max), cancel, None)?;
        require(result)
    }
    /// [`Self::read`] whose cost grows with the working tree: `status` hashes every changed file,
    /// about 1 s per 500 MiB of changed LFS content. Its deadline is a hang guard that counts
    /// from Git's last sign of work ([`process::Request::idle_deadline`]), not from its start.
    pub(crate) fn read_while_working(
        &self,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        cancel: &Cancellation,
        max: usize,
    ) -> Result<process::Result, Error> {
        let mut request = self.request(root, args, Lifetime::Read, max);
        request.idle_deadline = true;
        require(process::run(&request, cancel, None)?)
    }
    /// A read whose standard output has no size limit: `consume` folds each piece into
    /// `state` as Git writes it, and nothing is captured. Like History's stream it holds
    /// its read slot only until the first output, and its deadline counts from Git's last
    /// sign of work.
    pub(crate) fn read_streamed<S: Send + 'static>(
        &self,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        cancel: &Cancellation,
        state: S,
        consume: impl Fn(&mut S, &[u8]) + Send + Sync + 'static,
    ) -> Result<S, Error> {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Some(state)));
        let sink = shared.clone();
        let callback: process::OutputCallback = std::sync::Arc::new(move |error, bytes| {
            if !error && let Some(state) = sink.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                consume(state, bytes);
            }
        });
        // Only standard error is captured.
        let mut request = self.request(root, args, Lifetime::Read, 1024 * 1024);
        request.stream = true;
        request.idle_deadline = true;
        require(process::run(&request, cancel, Some(callback))?)?;
        // The output has ended, so no piece can arrive after the state is taken.
        let state = shared.lock().unwrap_or_else(|e| e.into_inner()).take();
        state.ok_or(Error::Invalid)
    }
    pub(crate) fn inspect_directories(
        &self,
        root: &Path,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        self.inspect_directories_with(root, false, cancel)
    }
    /// With `superproject`, the same `rev-parse` also reports the superproject's
    /// worktree (Git asks the parent directory with one `ls-files` of its own), so
    /// the sidebar needs no separate Git start. Only the history read asks for it,
    /// and Git is asked only inside a parent repository ([`nested_in_repository`]).
    /// First rows wait for this answer; asking separately after the rows was measured
    /// (2026-11-30) and rejected: one more Git start made contended loads slower.
    fn inspect_directories_with(
        &self,
        root: &Path,
        superproject: bool,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        let identity = crate::identity::read(root)?;
        let report = superproject;
        // Outside any parent repository the answer is known: no second Git start.
        let superproject = superproject && nested_in_repository(&identity.root);
        let mut args = vec![
            "rev-parse",
            "--path-format=absolute",
            "--is-inside-work-tree",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
        ];
        if superproject {
            // Last, because it prints nothing outside a submodule.
            args.push("--show-superproject-working-tree");
        }
        let output = self.read(root, args, cancel, 32768)?;
        let mut dirs = lines(&output.stdout);
        let parent = if superproject && dirs.len() == 5 {
            dirs.pop().map(PathBuf::from)
        } else {
            None
        };
        if dirs.len() != 4
            || dirs[0] != "true"
            || dirs[1..].iter().any(|p| !Path::new(p).is_absolute())
            || parent.as_ref().is_some_and(|p| !p.is_absolute())
        {
            return Err(Error::NotWorktree);
        }
        let normalize = |p: &Path| crate::case::path_key(p).trim_end_matches('\\').to_owned();
        if normalize(&identity.root) != normalize(Path::new(&dirs[1]))
            || normalize(&identity.git) != normalize(Path::new(&dirs[2]))
            || normalize(&identity.common) != normalize(Path::new(&dirs[3]))
        {
            return Err(Error::NotWorktree);
        }
        let mut snapshot = Snapshot::with_directories(
            identity,
            dirs[1].clone().into(),
            dirs[2].clone().into(),
            dirs[3].clone().into(),
        );
        if report {
            snapshot.superproject = Some(parent);
        }
        Ok(snapshot)
    }
    pub fn inspect(&self, root: &Path, cancel: &Cancellation) -> Result<Snapshot, Error> {
        self.inspect_metadata(root, self.inspect_directories(root, cancel)?, cancel)
    }
    pub(crate) fn inspect_metadata(
        &self,
        root: &Path,
        snapshot: Snapshot,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        let snapshot = self.inspect_refs(snapshot, cancel)?;
        self.inspect_remotes(root, snapshot, cancel)
    }
    /// The refs half of [`Self::inspect_metadata`], for a caller that takes the
    /// remote names from a config listing it reads anyway.
    pub(crate) fn inspect_refs(&self, mut snapshot: Snapshot, cancel: &Cancellation) -> Result<Snapshot, Error> {
        self.refresh_refs(&mut snapshot, cancel)?;
        Ok(snapshot)
    }

    fn inspect_remotes(
        &self,
        root: &Path,
        mut snapshot: Snapshot,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        snapshot.remotes = lines(&self.read(root, ["remote"], cancel, 256 * 1024)?.stdout);
        if crate::identity::read(root)? != snapshot.identity {
            return Err(Error::Changed);
        }
        Ok(snapshot)
    }

    /// `config --null --list --show-origin --show-scope`: every effective value
    /// with its scope and file, the source of remote names and remote configuration.
    pub(crate) fn config_listing(&self, root: &Path, cancel: &Cancellation) -> Result<Vec<u8>, Error> {
        Ok(self
            .read(
                root,
                ["config", "--null", "--list", "--show-origin", "--show-scope"],
                cancel,
                4 * 1024 * 1024,
            )?
            .stdout)
    }

    /// Confirm the worktree and expose optional first rows for reading while
    /// the refs and remotes are still being checked. Only the returned history
    /// includes a validated snapshot for repository actions.
    pub fn read_history(
        &self,
        root: &Path,
        identity: &crate::identity::Identity,
        previous_fingerprint: Option<&str>,
        initial_page: Option<&dyn Fn(&HistoryIndex)>,
        cancel: &Cancellation,
    ) -> Result<HistoryRead, Error> {
        self.read_history_and_remotes(root, identity, previous_fingerprint, initial_page, None, cancel)
            .map(|(read, _)| read)
    }

    /// [`Self::read_history`] that also returns the remote configuration. Remote
    /// names and the configuration come from the config listing the history read
    /// runs anyway, so the sidebar's Remotes need no Git process of their own.
    /// A configuration the remotes cache cannot present is returned as its error;
    /// it does not fail the history. A nonempty `filter` lists filtered rows.
    pub fn read_history_and_remotes(
        &self,
        root: &Path,
        identity: &crate::identity::Identity,
        previous_fingerprint: Option<&str>,
        initial_page: Option<&dyn Fn(&HistoryIndex)>,
        filter: Option<&Filter>,
        cancel: &Cancellation,
    ) -> Result<(HistoryRead, Result<crate::remotes::Configuration, crate::operation::Error>), Error> {
        let mut snapshot = Snapshot::with_directories(
            identity.clone(),
            identity.root.clone(),
            identity.git.clone(),
            identity.common.clone(),
        );
        // A fresh listing (All Commits, or a filter without a reference) starts its
        // `git log --stdin` once the refs read holds a read slot and gets the
        // snapshot's tips when they arrive, so the log's start overlaps that read.
        // With both read slots taken, the `rev-parse` runs after the refs: it ends
        // about when the log shows its first rows. Interleaved A/B (2026-12-01,
        // `Measure-Performance.ps1` with and without -Load): first rows 10–125 ms
        // sooner (medians), most beside competing reads. In a nested repository
        // that `rev-parse` also runs Git's superproject check (a second Git start),
        // so it keeps its place beside the refs and the log starts after them.
        let early = previous_fingerprint.is_none()
            && filter.is_none_or(|filter| filter.reference.is_none())
            && !nested_in_repository(root);
        std::thread::scope(|scope| {
            let (confirmed, directory_ready) = std::sync::mpsc::channel();
            // The config listing is not needed for the first rows: on a first open it
            // waits until the first page's log has run, so it never takes a read slot
            // ahead of it. The sender drops when the rows end early.
            let (page_done, first_page) = std::sync::mpsc::channel::<()>();
            let (refs_done, refs_read) = std::sync::mpsc::channel::<()>();
            let show_initial = initial_page.is_some();
            let directories = std::thread::Builder::new().spawn_scoped(scope, move || {
                if early {
                    let _ = refs_read.recv();
                }
                let mut native = self.inspect_directories_with(root, true, cancel)?;
                if native.identity != *identity {
                    return Err(Error::Changed);
                }
                if show_initial {
                    let _ = confirmed.send(());
                    let _ = first_page.recv();
                }
                let listing = self.config_listing(root, cancel)?;
                native.remotes = crate::remotes::names(&listing);
                let configuration = crate::remotes::configuration(
                    crate::working::config_stamp_of(&listing),
                    &listing,
                    root,
                    &native.common_directory,
                );
                Ok((native, configuration))
            })?;
            let rows = (|| {
                let listing = std::cell::RefCell::new(None::<Listing>);
                let mut tips = Vec::new();
                let refs = self.refresh_refs_listing(
                    &mut snapshot,
                    cancel,
                    || {
                        if early {
                            // If it cannot start now, it starts after the refs.
                            *listing.borrow_mut() = Listing::start(self, root.to_path_buf(), listing_arguments(filter)).ok();
                        }
                    },
                    |revisions| {
                        // Unfed with no tips: an empty repository lists nothing.
                        if let Some(listing) = listing.borrow_mut().as_mut()
                            && !revisions.is_empty()
                        {
                            listing.feed(revisions.clone());
                        }
                        tips = revisions;
                    },
                );
                drop(refs_done);
                refs?;
                let listing = listing.into_inner();
                if previous_fingerprint == Some(snapshot.fingerprint.as_str()) {
                    return Ok(HistoryRead::Unchanged(Box::new(snapshot)));
                }
                let history = self.history(snapshot, cancel)?;
                let verify_worktree = |page: &HistoryIndex| {
                    if let Some(publish) = initial_page
                        && !page.is_empty()
                        && directory_ready.recv().is_ok()
                        && !cancel.is_cancelled()
                        && crate::identity::read(root).ok().as_ref() == Some(identity)
                    {
                        publish(page);
                    }
                    let _ = page_done.send(());
                };
                let (rows, stream) = self.rows_from_observed_refs(
                    &history,
                    history.snapshot.clone(),
                    Some(&verify_worktree),
                    filter,
                    (listing, tips),
                    cancel,
                )?;
                Ok::<_, Error>(HistoryRead::Rows(Box::new(history), Box::new(rows), stream))
            })();
            drop(page_done);
            let (native, configuration) = directories
                .join()
                .map_err(|_| std::io::Error::other("repository directory worker stopped"))??;
            let mut read = rows?;
            if crate::identity::read(root)? != *identity {
                return Err(Error::Changed);
            }
            read.apply_directories(native);
            Ok((read, configuration))
        })
    }
    /// Check the worktree for app restart without loading refs, stashes or remotes.
    pub fn worktree_allows_restart(
        &self,
        root: &Path,
        expected: Option<&crate::identity::Identity>,
        cancel: &Cancellation,
    ) -> Result<bool, Error> {
        let snapshot = self.inspect_directories(root, cancel)?;
        if expected.is_some_and(|identity| *identity != snapshot.identity)
            || worktree_has_unfinished_operation(&snapshot.git_directory)?
        {
            return Ok(false);
        }
        let unmerged = self.read(root, ["ls-files", "--unmerged", "-z"], cancel, 256 * 1024)?;
        Ok(unmerged.stdout.is_empty()
            && crate::identity::read(root)? == snapshot.identity
            && !worktree_has_unfinished_operation(&snapshot.git_directory)?)
    }

    pub(crate) fn current_index_target(
        &self,
        expected: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<bool, Error> {
        let root = &expected.worktree;
        // The identity fingerprint pins the worktree, Git directory and common
        // directory by file ID and pointer, as `rev-parse` confirmed when
        // `expected` was read. Only configuration (core.worktree) could make Git
        // see them differently, and every caller also compares the config stamp,
        // so no second `rev-parse` runs here.
        if crate::identity::read(root)? != expected.identity
            || operation_markers(&expected.git_directory) != expected.operations
        {
            return Ok(false);
        }
        // An index action needs HEAD and its symbolic target. Enumerating tags,
        // stash history and remote refs here makes unrelated history part of a write.
        let head = self.read(
            root,
            [
                "for-each-ref",
                "--include-root-refs",
                "--format=%(objectname)%00%(symref)%00%(objecttype)",
                "HEAD",
            ],
            cancel,
            8192,
        )?;
        let bytes = std::str::from_utf8(&head.stdout)
            .map_err(|_| Error::Invalid)?
            .trim_end_matches(['\r', '\n']);
        let matches = if bytes.is_empty() {
            let branch = self.read(
                root,
                ["symbolic-ref", "--quiet", "--short", "HEAD"],
                cancel,
                4096,
            )?;
            expected.head.is_none()
                && Some(text(&branch.stdout).trim_end_matches(['\r', '\n']))
                    == expected.branch.as_deref()
        } else {
            let fields: Vec<_> = bytes.split('\0').collect();
            if fields.len() != 3 || !oid(fields[0]) || fields[2] != "commit" {
                return Err(Error::Invalid);
            }
            let branch = (!fields[1].is_empty())
                .then(|| fields[1].strip_prefix("refs/heads/").unwrap_or(fields[1]));
            Some(fields[0]) == expected.head.as_deref() && branch == expected.branch.as_deref()
        };
        Ok(matches && crate::identity::read(root)? == expected.identity)
    }
    fn refresh_refs(&self, snapshot: &mut Snapshot, cancel: &Cancellation) -> Result<(), Error> {
        self.refresh_refs_listing(snapshot, cancel, || {}, |_| {})
    }

    /// [`Self::refresh_refs`] for a History listing: `admitted` runs once the
    /// refs read holds its read slot, and `tips` gets the listing's revisions
    /// (see [`listing_tips`]) as soon as the refs arrive, before any other Git
    /// starts. They come from the very text the snapshot's fingerprint covers.
    fn refresh_refs_listing(
        &self,
        snapshot: &mut Snapshot,
        cancel: &Cancellation,
        admitted: impl FnOnce(),
        tips: impl FnOnce(Vec<u8>),
    ) -> Result<(), Error> {
        if crate::identity::read(&snapshot.worktree)? != snapshot.identity {
            return Err(Error::Changed);
        }
        let request = self.request(
            &snapshot.worktree,
            [
                "for-each-ref", "--include-root-refs", "--sort=refname",
                "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)%00%(symref)%00%(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(creatordate:unix)",
                "HEAD", "refs/heads/", "refs/remotes/", "refs/tags/", "refs/replace/", "refs/stash",
            ],
            Lifetime::Read,
            MAX_REFS,
        );
        let raw = require(process::run_admitted(&request, cancel, None, admitted)?)?;
        let mut refs = text(&raw.stdout);
        tips(listing_tips(&refs));
        if refs.lines().any(|l| l.starts_with("refs/stash\0")) {
            let stashes = lines(
                &self
                    .read(
                        &snapshot.worktree,
                        [
                            "reflog",
                            "show",
                            "--format=%H",
                            format!("--max-count={STASHES_SHOWN}").as_str(),
                            "refs/stash",
                            "--",
                        ],
                        cancel,
                        MAX_HISTORY,
                    )?
                    .stdout,
            );
            for (i, hash) in stashes.iter().enumerate() {
                if !oid(hash) {
                    return Err(Error::Invalid);
                }
                refs.push_str(&format!("stash@{{{i}}}\0{hash}\0commit\0\0\0\0\0\0\0\n"));
            }
        }
        let mut references = Vec::new();
        let mut branch = None;
        let mut head = None;
        let mut target = None;
        let mut upstream_target = None;
        let mut remote_defaults = Vec::new();
        for line in refs.lines() {
            let fields = line.split('\0').collect::<Vec<_>>();
            if fields.len() != 10 || !oid(fields[1]) {
                return Err(Error::Invalid);
            }
            if fields[0] == "HEAD" {
                if head.is_some() || fields[2] != "commit" {
                    return Err(Error::Invalid);
                }
                head = Some(fields[1].to_owned());
                target = (!fields[5].is_empty()).then(|| fields[5].to_owned());
                branch = target
                    .as_ref()
                    .map(|t| t.strip_prefix("refs/heads/").unwrap_or(t).to_owned());
                references.push(Reference {
                    name: "HEAD".into(),
                    hash: fields[1].into(),
                    upstream: None,
                    date: fields[9].parse().unwrap_or(0),
                });
                continue;
            }
            if target.as_deref() == Some(fields[0])
                && !matches!(fields[7], "" | ".")
                && let Some(branch) = fields[8].strip_prefix("refs/heads/")
            {
                upstream_target = Some(crate::network::Target {
                    remote: fields[7].into(),
                    branch: branch.into(),
                });
            }
            // A remote symbolic ref is an alias (for example origin/HEAD), not a branch tip.
            if fields[0].starts_with("refs/remotes/") && !fields[5].is_empty() {
                if fields[0].ends_with("/HEAD") && fields[5].starts_with("refs/remotes/") {
                    remote_defaults.push(fields[5].to_owned());
                }
                continue;
            }
            if !(fields[0].starts_with("refs/heads/")
                || fields[0].starts_with("refs/remotes/")
                || fields[0].starts_with("refs/tags/")
                || fields[0].starts_with("stash@{"))
            {
                continue;
            }
            let hash = if fields[2] == "commit" {
                Some(fields[1].to_owned())
            } else if fields[4] == "commit" {
                Some(fields[3].to_owned())
            } else if fields[4] == "tag" {
                let result = process::run(
                    &self.request(
                        &snapshot.worktree,
                        [
                            "rev-parse",
                            "--verify",
                            "--quiet",
                            &format!("{}^{{commit}}", fields[1]),
                        ],
                        Lifetime::Read,
                        4096,
                    ),
                    cancel,
                    None,
                )?;
                if result.success() {
                    Some(text(&result.stdout).trim().to_owned())
                } else if result.outcome == process::Outcome::Exited && result.exit_code == 1 {
                    None
                } else {
                    require(result)?;
                    None
                }
            } else {
                None
            };
            if let Some(hash) = hash {
                if !oid(&hash) {
                    return Err(Error::Invalid);
                }
                references.push(Reference {
                    name: fields[0].into(),
                    hash,
                    upstream: (!fields[6].is_empty()).then(|| fields[6].into()),
                    date: fields[9].parse().unwrap_or(0),
                });
            }
        }
        // Git derives no upstream for a branch its remote's fetch refspecs leave out; the
        // branch's own configuration still names one.
        let mut by_name = None;
        if let Some(name) = target.as_deref().and_then(|t| t.strip_prefix("refs/heads/"))
            && let Some(index) = references.iter().position(|r| Some(&r.name) == target.as_ref() && r.upstream.is_none())
            && let Some(configured) = self.configured_upstream(snapshot, name, cancel)?
        {
            references[index].upstream =
                Some(format!("refs/remotes/{}/{}", configured.remote, configured.branch));
            by_name = Some(configured);
        }
        if head.is_none() {
            branch = Some(
                text(
                    &self
                        .read(
                            &snapshot.worktree,
                            ["symbolic-ref", "--quiet", "--short", "HEAD"],
                            cancel,
                            4096,
                        )?
                        .stdout,
                )
                .trim()
                .to_owned(),
            );
        }
        let operations = operation_markers(&snapshot.git_directory);
        let shallow = bounded_file(&snapshot.common_directory.join("shallow"), MAX_HISTORY)?;
        let grafts = bounded_file(&snapshot.common_directory.join("info/grafts"), MAX_HISTORY)?;
        let configured = by_name
            .as_ref()
            .map(|t| format!("{}\0{}", t.remote, t.branch))
            .unwrap_or_default();
        let mut digest = Sha256::new();
        for part in [
            refs.as_bytes(),
            shallow.as_slice(),
            grafts.as_slice(),
            branch.as_deref().unwrap_or("").as_bytes(),
            operations.join("\n").as_bytes(),
        ] {
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part);
        }
        // Only then, so every other repository keeps the fingerprints saved caches hold.
        if !configured.is_empty() {
            digest.update((configured.len() as u64).to_le_bytes());
            digest.update(configured.as_bytes());
        }
        snapshot.fingerprint = format!("{:x}", digest.finalize());
        snapshot.shallow = !shallow.is_empty();
        remember_partial_clone(&snapshot.worktree, partial_clone(&snapshot.common_directory));
        snapshot.head = head;
        snapshot.branch = branch;
        snapshot.upstream_by_name = by_name.is_some();
        snapshot.upstream_target = upstream_target.or(by_name);
        snapshot.remote_defaults = remote_defaults;
        snapshot.upstream = references
            .iter()
            .find(|r| Some(&r.name) == target.as_ref())
            .and_then(|r| r.upstream.clone());
        snapshot.references = references;
        snapshot.recovery = crate::recovery::read(&snapshot.git_directory, &operations)?;
        snapshot.operations = operations;
        Ok(())
    }
    /// The upstream `branch.<branch>.remote` and `branch.<branch>.merge` name when Git
    /// derives none from them: a remote other than `.` that has a URL, and a merge ref under
    /// `refs/heads/` whose tracking ref `refs/remotes/<remote>/<name>` is a valid ref.
    /// Branch configuration lives in the repository's own files (Git and Shovel write it
    /// there), so a repository whose files neither name the branch nor include others
    /// starts no Git for it.
    fn configured_upstream(
        &self,
        snapshot: &Snapshot,
        branch: &str,
        cancel: &Cancellation,
    ) -> Result<Option<crate::network::Target>, Error> {
        let mentions = |path: PathBuf| -> Result<bool, Error> {
            let bytes = bounded_file(&path, MAX_HISTORY)?;
            let text = String::from_utf8_lossy(&bytes);
            Ok(text.contains(branch) || text.to_ascii_lowercase().contains("[include"))
        };
        if !mentions(snapshot.common_directory.join("config"))?
            && !mentions(snapshot.git_directory.join("config.worktree"))?
        {
            return Ok(None);
        }
        let result = process::run(
            &self.request(
                &snapshot.worktree,
                [
                    "config",
                    "--null",
                    "--get-regexp",
                    r"^(branch\..*\.(remote|merge)|remote\..*\.url)$",
                ],
                Lifetime::Read,
                MAX_HISTORY,
            ),
            cancel,
            None,
        )?;
        // Nothing matched (exit 1), or an unreadable configuration: Git's own answer, none,
        // stands rather than failing the whole read.
        if !result.success() {
            return Ok(None);
        }
        let output = result.stdout;
        let (remote_key, merge_key) = (format!("branch.{branch}.remote"), format!("branch.{branch}.merge"));
        let (mut remote, mut merge, mut urls) = (None, None, HashSet::new());
        for record in output.split(|byte| *byte == 0).filter(|record| !record.is_empty()) {
            let record = String::from_utf8_lossy(record);
            let (key, value) = record.split_once('\n').unwrap_or((&record, ""));
            if key == remote_key {
                // The last value wins, as for Git.
                remote = Some(value.to_owned());
            } else if key == merge_key {
                // Git's upstream is the first merge ref.
                merge.get_or_insert_with(|| value.to_owned());
            } else if let Some(name) = key.strip_prefix("remote.").and_then(|k| k.strip_suffix(".url")) {
                urls.insert(name.to_owned());
            }
        }
        let (Some(remote), Some(merge)) = (remote, merge) else {
            return Ok(None);
        };
        let Some(name) = merge.strip_prefix("refs/heads/") else {
            return Ok(None);
        };
        let valid = remote != "."
            && urls.contains(&remote)
            && !remote.starts_with('-')
            && crate::network::ref_format(&format!("refs/remotes/{remote}/check"))
            && crate::network::branch_name(name).is_ok()
            && crate::network::ref_format(&format!("refs/remotes/{remote}/{name}"));
        Ok(valid.then(|| crate::network::Target { remote, branch: name.to_owned() }))
    }
    pub fn history(&self, snapshot: Snapshot, cancel: &Cancellation) -> Result<History, Error> {
        let tips = snapshot
            .references
            .iter()
            .filter(|r| r.name.starts_with("stash@{"))
            .map(|r| r.hash.clone())
            .collect::<HashSet<_>>();
        let mut stashes = Vec::new();
        let tips = tips.into_iter().collect::<Vec<_>>();
        for chunk in tips.chunks(64) {
            let mut args = vec!["log".into(), "--no-walk=unsorted".into()];
            args.extend(log_options());
            args.extend(chunk.iter().cloned());
            args.push("--".into());
            stashes.extend(
                parse_commits(
                    &self
                        .read(&snapshot.worktree, args, cancel, MAX_HISTORY)?
                        .stdout,
                    chunk.len(),
                )?,
            );
        }
        // Preserve stash order from reflog, not hash-set iteration order.
        stashes.sort_by_key(|c| {
            snapshot
                .references
                .iter()
                .position(|r| r.name.starts_with("stash@{") && r.hash == c.hash)
                .unwrap_or(usize::MAX)
        });
        Ok(History { snapshot, stashes })
    }
    /// Every row of `history` (narrowed by `filter`), read to the end. For
    /// callers that need the whole listing at once; History streams instead.
    pub fn rows(&self, history: &History, filter: Option<&Filter>, cancel: &Cancellation) -> Result<HistoryIndex, Error> {
        let (mut rows, stream) = self.stream_rows(history, filter, cancel)?;
        if let Some(mut stream) = stream {
            while let Some(segment) = stream.next(cancel)? {
                rows.append(segment);
            }
        }
        rows.set_complete();
        Ok(rows)
    }

    /// The first screen of `history` (narrowed by `filter`) and the stream of
    /// the rest. The refs must still match the history's snapshot.
    pub fn stream_rows(
        &self,
        history: &History,
        filter: Option<&Filter>,
        cancel: &Cancellation,
    ) -> Result<(HistoryIndex, Option<Stream>), Error> {
        let mut current = history.snapshot.clone();
        let mut tips = Vec::new();
        self.refresh_refs_listing(&mut current, cancel, || {}, |revisions| tips = revisions)?;
        if current.fingerprint != history.snapshot.fingerprint {
            return Err(Error::Changed);
        }
        self.rows_from_observed_refs(history, current, None, filter, (None, tips), cancel)
    }

    /// Commits in All Commits, plus the stashes listed beside them: the rows a
    /// whole listing will have, to size the list before the stream ends. Git
    /// counts without formatting commits, much faster than the listing itself.
    pub fn count_history(&self, history: &History, cancel: &Cancellation) -> Result<usize, Error> {
        let tips = snapshot_tips(&history.snapshot);
        if tips.is_empty() {
            return Ok(0);
        }
        let mut request = self.request(&history.snapshot.worktree, ["rev-list", "--count", "--stdin", "--"], Lifetime::Read, 4096);
        request.input = tips;
        let output = require(process::run(&request, cancel, None)?)?;
        let count = text(&output.stdout).trim().parse::<usize>().map_err(|_| Error::Invalid)?;
        Ok(count + history.stashes.iter().filter(|stash| (2..=3).contains(&stash.parents.len())).count())
    }

    /// Start the listing, or take over `listing` started early, and feed it
    /// `tips`: [`listing_tips`] of the refs text behind `history`'s fingerprint.
    /// The first screen is published (unverified) through `initial`; then the
    /// refs are read again so that a listing of moved refs is refused. Git
    /// resolved its revisions before the first rows, so the check covers the
    /// rows still streaming.
    fn rows_from_observed_refs(
        &self,
        history: &History,
        mut current: Snapshot,
        initial: Option<&dyn Fn(&HistoryIndex)>,
        filter: Option<&Filter>,
        (listing, tips): (Option<Listing>, Vec<u8>),
        cancel: &Cancellation,
    ) -> Result<(HistoryIndex, Option<Stream>), Error> {
        let filter = filter.filter(|filter| !filter.is_empty());
        let layout = match filter.map(Filter::graph) {
            None | Some(Graph::Full) => Layout::Lanes,
            Some(Graph::Rewritten) => Layout::Rewritten,
            Some(Graph::Simplified) => Layout::Dots,
        };
        let stashes = if filter.is_none() { history.stashes.as_slice() } else { &[] };
        let mut builder = Builder::new(layout, &history.snapshot.references, stashes);
        let reference = filter.is_some_and(|filter| filter.reference.is_some());
        // Unused, an early listing is dropped here, which stops its Git.
        let listing = listing.filter(|_| !reference && !tips.is_empty());
        let (mut rows, stream) = if reference || !tips.is_empty() {
            let mut listing = match listing {
                Some(listing) => listing,
                None => Listing::start(self, history.snapshot.worktree.clone(), listing_arguments(filter))?,
            };
            if !reference {
                listing.feed(tips);
            }
            let mut stream = listing.stream(builder, layout);
            let rows = stream.first(cancel)?;
            (rows, Some(stream).filter(|stream| !stream.is_done()))
        } else {
            (builder.take(), None)
        };
        if stream.is_none() {
            rows.set_complete();
        }
        if let Some(publish) = initial {
            publish(&rows);
        }
        self.refresh_refs(&mut current, cancel)?;
        if current.fingerprint != history.snapshot.fingerprint {
            return Err(Error::Changed);
        }
        Ok((rows, stream))
    }
}

/// The revisions of an All Commits listing, one per line, from a refs read's
/// text: branches, remote branches and tags in name order, then HEAD, as
/// `--branches --remotes --tags HEAD` would walk them. Remote aliases such as
/// origin/HEAD are left out like in the snapshot's references; a tag of a tag
/// is passed as itself, and Git peels it to the commit the snapshot names.
pub(crate) fn listing_tips(refs: &str) -> Vec<u8> {
    let mut tips = Vec::new();
    let mut head = None;
    for line in refs.lines() {
        let fields = line.split('\0').collect::<Vec<_>>();
        if fields.len() != 10 {
            continue;
        }
        let hash = match (fields[2], fields[4]) {
            ("commit", _) => fields[1],
            (_, "commit") => fields[3],
            (_, "tag") => fields[1],
            _ => continue,
        };
        let listed = fields[0].starts_with("refs/heads/")
            || fields[0].starts_with("refs/tags/")
            || (fields[0].starts_with("refs/remotes/") && fields[5].is_empty());
        if fields[0] == "HEAD" && fields[2] == "commit" {
            head = Some(hash);
        } else if listed && oid(hash) {
            tips.extend_from_slice(hash.as_bytes());
            tips.push(b'\n');
        }
    }
    if let Some(head) = head.filter(|head| oid(head)) {
        tips.extend_from_slice(head.as_bytes());
        tips.push(b'\n');
    }
    tips
}

/// [`listing_tips`] from a snapshot's references, for reads that start after it
/// (read-ahead rows, the commit count); the same commits, with a tag of a tag
/// already peeled.
pub(crate) fn snapshot_tips(snapshot: &Snapshot) -> Vec<u8> {
    let mut tips = Vec::new();
    for prefix in ["refs/heads/", "refs/remotes/", "refs/tags/"] {
        for reference in snapshot.references.iter().filter(|reference| reference.name.starts_with(prefix)) {
            tips.extend_from_slice(reference.hash.as_bytes());
            tips.push(b'\n');
        }
    }
    if let Some(head) = &snapshot.head {
        tips.extend_from_slice(head.as_bytes());
        tips.push(b'\n');
    }
    tips
}

/// `git log` arguments for History. Without a filter's reference the listing
/// reads its revisions from standard input: the snapshot's [`listing_tips`].
fn listing_arguments(filter: Option<&Filter>) -> Vec<String> {
    let filter = filter.filter(|filter| !filter.is_empty());
    let mut args = vec!["log".into(), "--topo-order".into()];
    args.extend(log_options());
    args.extend(filter.map(Filter::options).unwrap_or_default());
    args.push(filter.and_then(|filter| filter.reference.clone()).unwrap_or_else(|| "--stdin".into()));
    args.push("--".into());
    args.extend(filter.map(Filter::pathspecs).unwrap_or_default());
    args
}

/// Whether a folder above `root` could hold a superproject: Git's own check
/// (`rev-parse --show-superproject-working-tree`) starts a second Git process
/// (`ls-files` in the parent folder), which finds nothing unless some parent
/// folder has a `.git` or is a Git directory itself.
fn nested_in_repository(root: &Path) -> bool {
    root.ancestors().skip(1).any(|folder| {
        fs::symlink_metadata(folder.join(".git")).is_ok()
            || (folder.join("HEAD").is_file() && folder.join("objects").is_dir())
    })
}

pub fn require(result: process::Result) -> Result<process::Result, Error> {
    if result.success() {
        Ok(result)
    } else {
        Err(command_error(&result))
    }
}

pub(crate) fn command_error(result: &process::Result) -> Error {
    Error::Command {
        outcome: result.outcome,
        code: result.exit_code,
        output: crate::network::captured_stream(&result.stderr, result.outcome)
            .chars()
            .take(32768)
            .collect(),
    }
}
pub(crate) fn log_options() -> Vec<String> {
    [
        "--no-color",
        "--no-decorate",
        "--no-show-signature",
        "--no-notes",
        "--no-use-mailmap",
        "--no-patch",
        "--no-ext-diff",
        "--no-textconv",
        "--encoding=UTF-8",
        "-z",
        FORMAT,
    ]
    .map(str::to_owned)
    .to_vec()
}
/// Worktrees (by path key) of partial clones, recorded by every ref refresh.
/// Shovel turns lazy fetching off so reads never reach the network; a partial
/// clone needs it on, or diffs, checkouts and blame fail on objects Git would
/// fetch from its promisor remote. Such fetches still run without prompts and
/// within each request's deadline, so they cannot hang.
static PARTIAL_CLONES: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn worktree_key(root: &Path) -> String {
    crate::case::path_key(root).trim_end_matches('\\').to_owned()
}
fn lazy_fetch_allowed(root: &Path) -> bool {
    let clones = PARTIAL_CLONES.lock().unwrap_or_else(|e| e.into_inner());
    !clones.is_empty() && clones.contains(&worktree_key(root))
}
fn remember_partial_clone(root: &Path, partial: bool) {
    let mut clones = PARTIAL_CLONES.lock().unwrap_or_else(|e| e.into_inner());
    if partial {
        clones.insert(worktree_key(root));
    } else if !clones.is_empty() {
        clones.remove(&worktree_key(root));
    }
}
/// A partial clone names a promisor remote (or the older `extensions.partialClone`)
/// in its config and keeps `.promisor` packs. Read from disk: no Git process.
fn partial_clone(common: &Path) -> bool {
    let config = bounded_file(&common.join("config"), 1024 * 1024).unwrap_or_default();
    let config = String::from_utf8_lossy(&config)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    config.contains("promisor=true")
        || config.contains("partialclone=")
        || fs::read_dir(common.join("objects").join("pack")).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                Path::new(&entry.file_name()).extension() == Some(OsStr::new("promisor"))
            })
        })
}
fn bounded_file(path: &Path, limit: usize) -> Result<Vec<u8>, Error> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::Limit);
    }
    Ok(bytes)
}
const OPERATION_MARKERS: [(&str, &str); 7] = [
    ("MERGE_HEAD", "merge"),
    ("rebase-merge", "rebase"),
    ("rebase-apply", "rebase-apply"),
    ("CHERRY_PICK_HEAD", "cherry-pick"),
    ("REVERT_HEAD", "revert"),
    ("sequencer", "sequencer"),
    ("BISECT_START", "bisect"),
];

fn worktree_has_unfinished_operation(root: &Path) -> std::io::Result<bool> {
    for name in OPERATION_MARKERS.map(|(path, _)| path) {
        match fs::symlink_metadata(root.join(name)) {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

pub(crate) fn operation_markers(root: &Path) -> Vec<String> {
    OPERATION_MARKERS
    .into_iter()
    .filter(|(path, _)| root.join(path).exists())
    .map(|(_, name)| name.to_owned())
    .collect()
}
/// One record of [`log_options`] output: its nine fields. Without
/// `full_message` the message is cut to its subject line.
pub(crate) fn parse_record(fields: [&[u8]; 9], full_message: bool) -> Result<Commit, Error> {
    let field = |index: usize| String::from_utf8_lossy(fields[index]);
    let hash = field(0).into_owned();
    let parents = field(1).split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    if !oid(&hash) || parents.iter().any(|p| !oid(p)) {
        return Err(Error::Invalid);
    }
    let message = field(8);
    Ok(Commit {
        hash,
        parents,
        author: field(2).into_owned(),
        email: field(3).into_owned(),
        authored: DateTime::parse_from_rfc3339(&field(4)).map_err(|_| Error::Invalid)?,
        committer: field(5).into_owned(),
        committer_email: field(6).into_owned(),
        committed: DateTime::parse_from_rfc3339(&field(7)).map_err(|_| Error::Invalid)?,
        message: if full_message { message.into_owned() } else { message.lines().next().unwrap_or("").to_owned() },
    })
}
pub fn parse_commits(bytes: &[u8], maximum: usize) -> Result<Vec<Commit>, Error> {
    if bytes.len() > MAX_HISTORY {
        return Err(Error::Limit);
    }
    if bytes.is_empty() {
        return Ok(vec![]);
    }
    let fields = bytes.split(|byte| *byte == 0).collect::<Vec<_>>();
    if fields.last() != Some(&&b""[..]) || (fields.len() - 1) % 9 != 0 || (fields.len() - 1) / 9 > maximum {
        return Err(Error::Invalid);
    }
    fields[..fields.len() - 1]
        .as_chunks::<9>()
        .0
        .iter()
        .map(|record| parse_record(*record, true))
        .collect()
}

#[cfg(test)]
mod listing_tests {
    use super::*;

    /// The early `git log --stdin` lists exactly the snapshot's tips, even when a
    /// branch moves right after the refs read, and stops unfed when that read fails.
    #[test]
    fn early_listing_walks_the_snapshot_tips_and_stops_when_the_refs_read_fails() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        let config = temp.path().join("isolated.gitconfig");
        fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |args: &[&str], input: &str| {
            let mut request = git.request(temp.path(), args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            request.input = input.as_bytes().to_vec();
            let result = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(result.success(), "{result:?}");
            text(&result.stdout)
        };
        run(&["init", "--quiet", "--initial-branch=main", root.to_str().unwrap()], "");
        let root_text = root.to_str().unwrap();
        // main: 1-2-3; side: 4 on 2; origin/main: 5 on 3 (and origin/HEAD naming it);
        // v1: an annotated tag of 1; 6 on 3 sits outside the refs History reads.
        let mut stream = String::new();
        let commit = |stream: &mut String, mark: u32, reference: &str, parent: Option<u32>| {
            let message = format!("Commit {mark}");
            stream.push_str(&format!(
                "commit {reference}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\n",
                1_600_000_000 + mark,
                message.len()
            ));
            if let Some(parent) = parent {
                stream.push_str(&format!("from :{parent}\n"));
            }
        };
        commit(&mut stream, 1, "refs/heads/main", None);
        commit(&mut stream, 2, "refs/heads/main", Some(1));
        commit(&mut stream, 3, "refs/heads/main", Some(2));
        commit(&mut stream, 4, "refs/heads/side", Some(2));
        commit(&mut stream, 5, "refs/remotes/origin/main", Some(3));
        commit(&mut stream, 6, "refs/later/moved", Some(3));
        stream.push_str("tag v1\nfrom :1\ntagger Fixture <fixture@example.invalid> 1600000000 +0000\ndata 2\nv1\ndone\n");
        run(&["-C", root_text, "fast-import", "--quiet", "--done"], &stream);
        run(&["-C", root_text, "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"], "");
        let moved = run(&["-C", root_text, "rev-parse", "refs/later/moved"], "").trim().to_owned();

        let identity = crate::identity::read(&root).unwrap();
        let fresh = || Snapshot::with_directories(identity.clone(), identity.root.clone(), identity.git.clone(), identity.common.clone());
        let mut snapshot = fresh();
        let listing = std::cell::RefCell::new(None::<Listing>);
        let fed = std::cell::RefCell::new(Vec::new());
        let cancel = Cancellation::default();
        git.refresh_refs_listing(
            &mut snapshot,
            &cancel,
            || *listing.borrow_mut() = Some(Listing::start(&git, root.clone(), listing_arguments(None)).unwrap()),
            |tips| {
                listing.borrow_mut().as_mut().unwrap().feed(tips.clone());
                *fed.borrow_mut() = tips;
            },
        )
        .unwrap();
        run(&["-C", root_text, "update-ref", "refs/heads/side", &moved], "");
        let expected = text(&snapshot_tips(&snapshot));
        assert_eq!(text(&fed.borrow()), expected);
        assert_eq!(expected.lines().count(), 5, "main, side, origin/main, v1 and HEAD; origin/HEAD is an alias");

        let builder = Builder::new(Layout::Lanes, &snapshot.references, &[]);
        let mut stream = listing.into_inner().unwrap().stream(builder, Layout::Lanes);
        let mut rows = stream.first(&cancel).unwrap();
        while let Some(segment) = stream.next(&cancel).unwrap() {
            rows.append(segment);
        }
        // Commit 6, which side moved to after the refs read, is not listed.
        let mut listed = rows.entries(0..usize::MAX).iter().map(|row| row.commit.subject().to_owned()).collect::<Vec<_>>();
        listed.sort();
        assert_eq!(listed, ["Commit 1", "Commit 2", "Commit 3", "Commit 4", "Commit 5"]);

        // A refs read that fails once it holds its slot: the listing started beside it stops unfed.
        let failing = Cancellation::default();
        let listing = std::cell::RefCell::new(None::<Listing>);
        let result = git.refresh_refs_listing(
            &mut fresh(),
            &failing,
            || {
                *listing.borrow_mut() = Some(Listing::start(&git, root.clone(), listing_arguments(None)).unwrap());
                failing.cancel();
            },
            |_| panic!("a failed refs read feeds no tips"),
        );
        assert!(result.is_err());
        assert_eq!(listing.into_inner().unwrap().stop(), Some(process::Outcome::Cancelled));
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;

    #[test]
    fn damaged_preferred_git_does_not_hide_a_usable_install_but_explicit_choice_is_exact() {
        let cancel = Cancellation::default();
        let installed = Git::discover(None, &cancel).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let damaged = temp.path().join("git.exe");
        fs::write(&damaged, b"incomplete installation fixture").unwrap();
        let wrong_type = temp.path().join("git.cmd");
        fs::write(&wrong_type, b"fixture").unwrap();
        let fallback = Git::discover_candidates(
            [
                PathBuf::from("git.exe"),
                wrong_type,
                damaged.clone(),
                installed.executable.clone(),
            ],
            &cancel,
        )
        .unwrap();
        assert_eq!(fallback.executable, installed.executable);
        assert_eq!(fallback.version, installed.version);
        assert!(Git::discover(Some(&damaged), &cancel).is_err());
        assert!(Git::discover(Some(Path::new("git.exe")), &cancel).is_err());
        let cancelled = Cancellation::default();
        cancelled.cancel();
        assert!(Git::discover_candidates([installed.executable], &cancelled).is_err());
    }
}
