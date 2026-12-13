//! Shared outcomes for native repository operations. Command exit and refresh
//! failure remain distinct; accepted process output stays bounded in memory.
use crate::{
    authentication,
    git::{self, Git, Snapshot},
    network::captured_parts,
    process::{self, Cancellation, Lifetime},
    working,
};
use std::{ffi::OsString, ops::Range, path::Path, time::Duration};
const LIMIT: usize = 1024 * 1024;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Code(&'static str),
    #[error("ActionReadFailed")]
    Git(#[from] git::Error),
    #[error("{0}")]
    Working(#[from] working::Error),
    #[error("ActionReadFailed")]
    Io(#[from] std::io::Error),
}
impl Error {
    pub fn code(&self) -> String {
        self.to_string()
    }
}
#[derive(Debug)]
pub struct Command {
    pub verb: Option<&'static str>,
    /// What ran, for Activity: `git`, the command and its arguments, without Shovel's own
    /// leading `-c` settings. Credentials are redacted and the line is bounded.
    pub line: String,
    /// This command's part of the `Completed::output` it belongs to.
    pub output: Range<usize>,
    /// How much of that part is standard output; standard error follows it.
    pub stdout: usize,
    pub outcome: process::Outcome,
    pub exit_code: u32,
    pub elapsed: Duration,
}
impl Command {
    pub(crate) fn from_git(request: &process::Request, result: &process::Result) -> Self {
        Self {
            verb: git_verb(&request.arguments),
            line: command_line(&request.arguments),
            output: 0..0,
            stdout: 0,
            outcome: result.outcome,
            exit_code: result.exit_code,
            elapsed: result.elapsed,
        }
    }
    pub fn succeeded(&self) -> bool {
        self.outcome.accepted_succeeded(self.exit_code)
    }
}
// Only retain a known Git command name. Configuration, paths, remotes, message
// arguments and the environment are not needed to identify which command exited.
fn git_verb(arguments: &[OsString]) -> Option<&'static str> {
    const VERBS: &[&str] = &[
        "add",
        "am",
        "apply",
        "bisect",
        "branch",
        "checkout",
        "cherry-pick",
        "clean",
        "clone",
        "commit",
        "config",
        "fetch",
        "flow",
        "init",
        "lfs",
        "merge",
        "mv",
        "pull",
        "push",
        "rebase",
        "remote",
        "reset",
        "restore",
        "revert",
        "rm",
        "stash",
        "submodule",
        "switch",
        "tag",
        "update-index",
        "update-ref",
        "worktree",
    ];
    let word = command_word(arguments)?;
    VERBS.iter().copied().find(|item| *item == word)
}

/// Git's command in `arguments`, after the global options Shovel puts first.
pub(crate) fn command_word(arguments: &[OsString]) -> Option<&str> {
    let mut args = arguments.iter();
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "-c" | "-C" | "--git-dir" | "--work-tree" => {
                args.next()?;
            }
            "--no-pager" | "--no-lazy-fetch" | "--no-optional-locks" | "--literal-pathspecs" => {}
            word => return Some(word),
        }
    }
    None
}

/// The command as Activity shows it ("git fetch --progress -- origin"): global options
/// before the command are Shovel's own settings and are left out. Each argument is redacted
/// on its own, so a header or URL credential never shows, and quoted when it has spaces.
fn command_line(arguments: &[OsString]) -> String {
    const LIMIT: usize = 2048;
    let mut args = arguments.iter().map(|arg| arg.to_string_lossy());
    let mut line = String::from("git");
    while let Some(arg) = args.next() {
        match arg.as_ref() {
            "-c" | "-C" | "--git-dir" | "--work-tree" => {
                args.next();
            }
            "--no-pager" | "--no-lazy-fetch" | "--no-optional-locks" | "--literal-pathspecs" => {}
            _ => {
                for arg in std::iter::once(arg).chain(args.by_ref()) {
                    let arg = crate::network::redact(&arg).replace(['\r', '\n'], " ");
                    line.push(' ');
                    if arg.is_empty() || arg.contains([' ', '\t', '"']) {
                        line.push('"');
                        line.push_str(&arg.replace('"', "\\\""));
                        line.push('"');
                    } else {
                        line.push_str(&arg);
                    }
                    if line.len() > LIMIT {
                        line.truncate(line.floor_char_boundary(LIMIT));
                        line.push('…');
                        return line;
                    }
                }
                break;
            }
        }
    }
    line
}

pub struct Completed {
    pub commands: Vec<Command>,
    pub output: String,
    pub output_truncated: bool,
    pub message: Option<String>,
    pub warning: Option<String>,
    pub has_conflicts: bool,
    pub(crate) preserves_worktree: bool,
    pub(crate) unchanged: bool,
    pub updated: Result<Snapshot, Error>,
    pub related: Vec<std::path::PathBuf>,
    pub authentication_failure: Option<authentication::Failure>,
    /// The file another program held open when the user chose not to retry; `message` then
    /// names what Shovel did about it ([`crate::in_use::Stopped`]).
    pub file_in_use: Option<String>,
}
impl Completed {
    pub fn succeeded(&self) -> bool {
        (!self.commands.is_empty() || self.unchanged)
            && self.commands.iter().all(Command::succeeded)
            && self.message.is_none()
            && (!self.has_conflicts || self.preserves_worktree)
            && self
                .updated
                .as_ref()
                .is_ok_and(|s| self.preserves_worktree || s.operations.is_empty()
                    || (s.operations == ["bisect"] && self.commands.last().is_some_and(|command| command.verb == Some("bisect"))))
    }
}

#[derive(Default)]
pub(crate) struct Transcript {
    commands: Vec<Command>,
    output: String,
    truncated: bool,
}
impl Transcript {
    pub(crate) fn into_parts(self) -> (Vec<Command>, String, bool) {
        (self.commands, self.output, self.truncated)
    }
    pub(crate) fn write(
        &mut self,
        git: &Git,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Result<bool, Error> {
        self.write_with_editor(git, root, args, "false")
    }
    pub(crate) fn write_with_editor(
        &mut self,
        git: &Git,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        editor: &str,
    ) -> Result<bool, Error> {
        let request = Self::editor_request(git, root, args, editor);
        self.run(&request)
    }
    /// The accepted request `write_with_editor` runs, for callers that add to its environment.
    pub(crate) fn editor_request(
        git: &Git,
        root: &Path,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        editor: &str,
    ) -> process::Request {
        let mut request = git.request(
            root,
            ["-c", "core.fsmonitor=false"],
            Lifetime::AcceptedCommand,
            LIMIT,
        );
        request.arguments.extend(args.into_iter().map(Into::into));
        request
            .environment
            .insert("GIT_EDITOR".into(), Some(editor.into()));
        if editor == "true" {
            request
                .environment
                .insert("GIT_SEQUENCE_EDITOR".into(), Some("false".into()));
        }
        request
            .environment
            .insert("GIT_MERGE_AUTOEDIT".into(), Some("no".into()));
        request
    }
    pub(crate) fn run(&mut self, request: &process::Request) -> Result<bool, Error> {
        self.run_observed(request, None)
    }
    /// [`Self::run`], handing Git's output to `observer` as it arrives (for progress).
    pub(crate) fn run_observed(
        &mut self,
        request: &process::Request,
        observer: Option<process::OutputCallback>,
    ) -> Result<bool, Error> {
        self.capture(request, observer)?;
        Ok(self.commands.last().is_some_and(Command::succeeded))
    }
    pub(crate) fn run_capture(
        &mut self,
        request: &process::Request,
    ) -> Result<process::Result, Error> {
        self.capture(request, None)
    }
    fn capture(
        &mut self,
        request: &process::Request,
        observer: Option<process::OutputCallback>,
    ) -> Result<process::Result, Error> {
        // Another program's brief `index.lock` is waited out for a command that is safe to
        // start again; only the last run is recorded.
        let result = if crate::index_lock::restartable(&request.arguments) {
            crate::index_lock::run(request, &Cancellation::default(), observer)?
        } else {
            process::run(request, &Cancellation::default(), observer)?
        };
        let (output, stdout) = captured_parts(&result);
        let mut available = LIMIT.saturating_sub(self.output.len()).min(output.len());
        while !output.is_char_boundary(available) {
            available -= 1;
        }
        let start = self.output.len();
        self.output.push_str(&output[..available]);
        self.truncated |=
            available != output.len() || result.outcome == process::Outcome::OutputLimit;
        let mut command = Command::from_git(request, &result);
        command.output = start..self.output.len();
        command.stdout = stdout;
        self.commands.push(command);
        Ok(result)
    }
    /// The outcome with the repository as the action left it ([`reconcile`]). `verified`
    /// is a snapshot of `root` read for this action, before it ran.
    pub(crate) fn finish(
        self,
        git: &Git,
        root: &Path,
        verified: Option<&Snapshot>,
        result: Result<Option<&'static str>, Error>,
    ) -> Result<Completed, Error> {
        let cancel = Cancellation::default();
        let (message, warning) = match result {
            Err(error) if self.commands.is_empty() => return Err(error),
            Err(error) => (Some(error.code()), None),
            Ok(warning) => (None, warning.map(str::to_owned)),
        };
        let (updated, unmerged) = reconcile(git, root, verified, &self.commands, &cancel);
        let message = message.or_else(|| unmerged.as_ref().err().map(Error::code));
        let has_conflicts = unmerged.is_ok_and(|unmerged| unmerged);
        Ok(Completed {
            commands: self.commands,
            output: self.output,
            output_truncated: self.truncated,
            message,
            warning,
            has_conflicts,
            preserves_worktree: false,
            unchanged: false,
            updated,
            related: Vec::new(),
            authentication_failure: None,
            file_in_use: None,
        })
    }
}

/// Commands that never change remote names or `core.worktree` (hooks aside). After only
/// these, the action's verified snapshot stands in for `rev-parse` and `git remote`.
const KEEPS_DIRECTORIES_AND_REMOTES: &[&str] = &[
    "add",
    "am",
    "apply",
    "bisect",
    "branch",
    "checkout",
    "cherry-pick",
    "clean",
    "commit",
    "fetch",
    "merge",
    "mv",
    "pull",
    "push",
    "rebase",
    "reset",
    "restore",
    "revert",
    "rm",
    "stash",
    "switch",
    "tag",
    "update-index",
    "update-ref",
];

/// The snapshot after an action's `commands`, and whether the index holds unmerged entries.
///
/// One Git start (`for-each-ref`, plus `reflog` with stashes) in the usual case. `verified`
/// supplies the directories `rev-parse` confirmed and the remote names while the on-disk
/// identity still matches and no command could have changed them; the desktop's follow-up
/// refresh reads both again anyway. Unmerged entries come from the index file itself
/// ([`index_has_unmerged`]); `ls-files --unmerged` runs only when that reader cannot tell.
pub(crate) fn reconcile(
    git: &Git,
    root: &Path,
    verified: Option<&Snapshot>,
    commands: &[Command],
    cancel: &Cancellation,
) -> (Result<Snapshot, Error>, Result<bool, Error>) {
    let reusable = verified.filter(|verified| {
        commands.iter().all(|command| {
            command.verb.is_some_and(|verb| KEEPS_DIRECTORIES_AND_REMOTES.contains(&verb))
        }) && crate::identity::read(root).is_ok_and(|identity| identity == verified.identity)
    });
    let updated = match reusable {
        Some(verified) => git.inspect_refs(verified.directories(), cancel).and_then(|mut snapshot| {
            if crate::identity::read(root)? != snapshot.identity {
                return Err(git::Error::Changed);
            }
            snapshot.remotes.clone_from(&verified.remotes);
            Ok(snapshot)
        }),
        None => git.inspect(root, cancel),
    }
    .map_err(Error::from);
    let known = updated.as_ref().ok().and_then(|snapshot| git.index_has_unmerged(snapshot));
    let unmerged = match known {
        Some(unmerged) => Ok(unmerged),
        None => git
            .local_read(root, &["ls-files", "--unmerged", "-z"], cancel)
            .map(|listing| !listing.is_empty()),
    };
    (updated, unmerged)
}

impl Git {
    /// Whether `snapshot`'s index file holds an unmerged entry, read without starting Git,
    /// or `None` when only Git can tell (see [`index_has_unmerged`]).
    pub(crate) fn index_has_unmerged(&self, snapshot: &Snapshot) -> Option<bool> {
        const LIMIT: u64 = 256 * 1024 * 1024;
        if self
            .environment
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("GIT_INDEX_FILE") && value.is_some())
        {
            return None;
        }
        // The object ID length; an unborn HEAD does not say, so Git answers then.
        let hash = snapshot.head.as_ref()?.len() / 2;
        let path = snapshot.git_directory.join("index");
        match std::fs::metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(false),
            Ok(metadata) if metadata.is_file() && metadata.len() <= LIMIT => {}
            _ => return None,
        }
        index_has_unmerged(&std::fs::read(path).ok()?, hash)
    }
}

/// Whether the index file `bytes` (Git's `index-format`, versions 2 to 4, with `hash`-byte
/// object IDs) holds an entry at stage 1 to 3, as `ls-files --unmerged` lists. `None` for a
/// split index (its `link` extension needs Git's reader) or anything that does not parse
/// exactly to the checksum.
fn index_has_unmerged(bytes: &[u8], hash: usize) -> Option<bool> {
    let word = |at: usize| {
        let end = at.checked_add(4)?;
        Some(u32::from_be_bytes(bytes.get(at..end)?.try_into().ok()?))
    };
    if bytes.get(..4)? != b"DIRC" || !matches!(hash, 20 | 32) {
        return None;
    }
    let version = word(4)?;
    if !(2..=4).contains(&version) {
        return None;
    }
    let mut at = 12usize;
    let mut unmerged = false;
    for _ in 0..word(8)? {
        // 40 bytes of stat data and the object ID, then 16 bits of flags.
        let flags_at = at.checked_add(40 + hash)?;
        let flags = u16::from_be_bytes(bytes.get(flags_at..flags_at.checked_add(2)?)?.try_into().ok()?);
        unmerged |= flags & 0x3000 != 0;
        let mut name = flags_at + 2;
        if flags & 0x4000 != 0 {
            if version < 3 {
                return None;
            }
            name += 2;
        }
        if version == 4 {
            // A varint (how much of the previous path to keep), then the NUL-ended rest.
            while *bytes.get(name)? & 0x80 != 0 {
                name += 1;
            }
            name += 1;
            at = name + bytes.get(name..)?.iter().position(|byte| *byte == 0)? + 1;
        } else {
            let length = match usize::from(flags & 0x0FFF) {
                0x0FFF => bytes.get(name..)?.iter().position(|byte| *byte == 0)?,
                length => length,
            };
            // NUL padding (one to eight bytes) to a multiple of eight from the entry's start.
            let end = at + ((name - at + length + 8) & !7);
            if bytes.get(name + length..end)?.iter().any(|byte| *byte != 0) {
                return None;
            }
            at = end;
        }
    }
    // Extensions, each a signature and a size, then the checksum.
    while bytes.len().checked_sub(at)? > hash {
        if bytes.get(at..at + 4)? == b"link" {
            return None;
        }
        at = at.checked_add(8)?.checked_add(word(at + 4)? as usize)?;
    }
    (bytes.len() == at + hash).then_some(unmerged)
}

#[cfg(test)]
mod finish_tests {
    use super::*;
    use crate::process::started_on_this_thread;

    /// A plain commit's finish starts only `for-each-ref` (it took four: `rev-parse`,
    /// `for-each-ref`, `remote`, `ls-files --unmerged`). Conflicts come from the index
    /// file in versions 2 to 4; a split index is left to Git.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn plain_commit_finish_starts_one_git_and_the_index_file_shows_conflicts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        let config = temp.path().join("isolated.gitconfig");
        std::fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |directory: &Path, args: &[&str], input: &str| {
            let mut request = git.request(directory, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            request.input = input.as_bytes().to_vec();
            let result = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(result.success(), "{result:?}");
        };
        run(temp.path(), &["init", "--quiet", "--initial-branch=main", root.to_str().unwrap()], "");
        let commit = |branch: &str, mark: u32, parent: Option<u32>, contents: &str| {
            let from = parent.map(|parent| format!("from :{parent}\n")).unwrap_or_default();
            format!(
                "commit refs/heads/{branch}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata 1\n.\n{from}M 100644 inline file\ndata {}\n{contents}\n",
                1_600_000_000 + mark,
                contents.len()
            )
        };
        let stream = commit("main", 1, None, "base\n") + &commit("main", 2, Some(1), "main\n") + &commit("side", 3, Some(1), "side\n") + "done\n";
        run(&root, &["fast-import", "--quiet", "--done"], &stream);
        run(&root, &["reset", "--hard", "--quiet"], "");
        let mut repository_config = std::fs::OpenOptions::new().append(true).open(root.join(".git/config")).unwrap();
        std::io::Write::write_all(&mut repository_config, b"[remote \"origin\"]\n\turl = https://example.invalid/repository.git\n").unwrap();
        let verified = git.inspect(&root, &Cancellation::default()).unwrap();
        assert_eq!(verified.remotes, ["origin"]);

        let mut log = Transcript::default();
        assert!(log.write(&git, &root, ["commit", "--allow-empty", "--message=plain"]).unwrap());
        let before = started_on_this_thread();
        let committed = log.finish(&git, &root, Some(&verified), Ok(None)).unwrap();
        assert_eq!(started_on_this_thread() - before, 1);
        assert!(committed.succeeded() && !committed.has_conflicts);
        let updated = committed.updated.unwrap();
        assert_ne!(updated.head, verified.head);
        assert_eq!((updated.remotes, updated.worktree), (verified.remotes.clone(), verified.worktree.clone()));

        let mut log = Transcript::default();
        assert!(!log.write(&git, &root, ["merge", "--no-edit", "side"]).unwrap());
        std::fs::write(root.join("new"), "new\n").unwrap();
        run(&root, &["add", "--intent-to-add", "new"], "");
        let merged = log.finish(&git, &root, Some(&verified), Ok(None)).unwrap();
        assert!(merged.has_conflicts && merged.message.is_none());
        let updated = merged.updated.unwrap();
        assert_eq!(updated.operations, ["merge"]);
        // `--intent-to-add` sets an extended flag, so version 2 is written as 3.
        for version in ["4", "2", "3"] {
            run(&root, &["update-index", "--index-version", version], "");
            assert_eq!(git.index_has_unmerged(&updated), Some(true), "index version {version}");
        }
        run(&root, &["update-index", "--split-index"], "");
        assert_eq!(git.index_has_unmerged(&updated), None);
        run(&root, &["update-index", "--no-split-index"], "");
        run(&root, &["reset", "--hard", "--quiet"], "");
        assert_eq!(git.index_has_unmerged(&updated), Some(false));
    }
}

#[cfg(test)]
mod command_name_tests {
    use super::*;
    #[test]
    fn activity_commands_exclude_global_values_aliases_and_arguments() {
        let name = |args: &[&str]| git_verb(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(
            name(&[
                "--no-pager",
                "-c",
                "credential.helper=sensitive",
                "-C",
                "push",
                "--literal-pathspecs",
                "checkout",
                "--",
                "private path"
            ]),
            Some("checkout")
        );
        assert_eq!(name(&["-c", "fetch"]), None);
        let line = |args: &[&str]| command_line(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(
            line(&["--no-pager", "-c", "http.extraHeader=Authorization: Bearer secret", "push", "--", "https://ada:secret@host/r.git", "a b"]),
            "git push -- https://[redacted]@host/r.git \"a b\""
        );
        assert_eq!(line(&["stash", "push", "--message=two\nlines"]), "git stash push \"--message=two lines\"");
        assert_eq!(name(&["external-alias", "push"]), None);
        assert_eq!(name(&["--unknown", "push"]), None);
    }
}
