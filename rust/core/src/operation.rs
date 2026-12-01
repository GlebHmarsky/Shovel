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
    let mut args = arguments.iter();
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "-c" | "-C" | "--git-dir" | "--work-tree" => {
                args.next()?;
            }
            "--no-pager" | "--no-lazy-fetch" | "--no-optional-locks" | "--literal-pathspecs" => {}
            verb => return VERBS.iter().copied().find(|item| *item == verb),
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
        let result = process::run(request, &Cancellation::default(), observer)?;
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
    pub(crate) fn finish(
        self,
        git: &Git,
        root: &Path,
        result: Result<Option<&'static str>, Error>,
    ) -> Result<Completed, Error> {
        let cancel = Cancellation::default();
        let (message, warning) = match result {
            Err(error) if self.commands.is_empty() => return Err(error),
            Err(error) => (Some(error.code()), None),
            Ok(warning) => (None, warning.map(str::to_owned)),
        };
        let updated = git.inspect(root, &cancel).map_err(Error::from);
        let unmerged = git.local_read(root, &["ls-files", "--unmerged", "-z"], &cancel);
        let message = message.or_else(|| unmerged.as_ref().err().map(Error::code));
        let has_conflicts = unmerged.is_ok_and(|s| !s.is_empty());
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
        })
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
