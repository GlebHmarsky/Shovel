//! Another program's `index.lock`. Shovel's own Git processes never meet one: the scheduler
//! runs one Working copy or Exclusive job per repository at a time, and every read passes
//! `--no-optional-locks`, so `status` and `diff` never take the lock to refresh the index.
//! An editor, a shell prompt or another Git client can still hold it for a moment while it
//! refreshes the index. Git then refuses at once, before it changes anything, so an index
//! write that is safe to start again waits for the lock to go and runs again, for at most
//! [`PATIENCE`]. Shovel never deletes a lock file.
use crate::process::{self, Cancellation, OutputCallback};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// How long an index write waits for another program's lock before it reports it.
pub const PATIENCE: Duration = Duration::from_secs(3);

/// Commands that take the index lock before they change anything (HEAD, refs or files), so a
/// refused one left everything as it was and can simply run again. `stash`, `merge`,
/// `rebase` and the like lock the index again midway and are left to the user.
const RESTARTABLE: &[&str] = &[
    "add",
    "apply",
    "checkout",
    "checkout-index",
    "commit",
    "mv",
    "reset",
    "restore",
    "rm",
    "switch",
    "update-index",
];

/// Whether `arguments` (Shovel's global options, then Git's command) run a command
/// from [`RESTARTABLE`].
pub(crate) fn restartable(arguments: &[OsString]) -> bool {
    crate::operation::command_word(arguments).is_some_and(|word| RESTARTABLE.contains(&word))
}

/// The lock file Git named when it refused to start because another process held the index
/// lock: Git dies with 128 and quotes the lock's path. `Some` of an empty path when the
/// message names `index.lock` without a quoted path (a translation with other quotes).
pub fn refused(result: &process::Result) -> Option<PathBuf> {
    refusal(result.outcome, result.exit_code, &String::from_utf8_lossy(&result.stderr))
}

/// [`refused`] for a command a [`Transcript`](crate::operation::Transcript) recorded in `output`.
pub(crate) fn refused_command(command: &crate::operation::Command, output: &str) -> Option<PathBuf> {
    let stderr = output.get(command.output.start + command.stdout..command.output.end)?;
    refusal(command.outcome, command.exit_code, stderr)
}

fn refusal(outcome: process::Outcome, exit_code: u32, stderr: &str) -> Option<PathBuf> {
    if outcome != process::Outcome::Exited || exit_code != 128 {
        return None;
    }
    let line = stderr.lines().find(|line| line.contains("index.lock"))?;
    let end = line.find("index.lock")? + "index.lock".len();
    let start = line[..end]
        .rfind(['\'', '"', '‘', '’', '“', '”', '«', '„', '「'])
        .map_or(end, |quote| quote + line[quote..].chars().next().map_or(1, char::len_utf8));
    Some(PathBuf::from(line[start..end].trim_start().replace('/', "\\")))
}

/// Waits until `lock` is gone; `false` when it is still there at `deadline`. An unnamed lock
/// (empty path) is given a short pause instead.
fn gone(lock: &Path, deadline: Instant) -> bool {
    if lock.as_os_str().is_empty() {
        std::thread::sleep(Duration::from_millis(100));
        return Instant::now() < deadline;
    }
    loop {
        if std::fs::symlink_metadata(lock).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Runs an accepted command from [`RESTARTABLE`]; when another program holds the index lock,
/// waits for it to go and runs the command again, for at most [`PATIENCE`]. The result is
/// the last run's: still [`refused`] when the lock outlasted the wait.
pub(crate) fn run(
    request: &process::Request,
    cancel: &Cancellation,
    output: Option<OutputCallback>,
) -> std::io::Result<process::Result> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let result = process::run(request, cancel, output.clone())?;
        let Some(lock) = refused(&result) else {
            return Ok(result);
        };
        REFUSALS.fetch_add(1, Ordering::Relaxed);
        if Instant::now() >= deadline || !gone(&lock, deadline) {
            return Ok(result);
        }
    }
}

static REFUSALS: AtomicU64 = AtomicU64::new(0);

/// How many times this process's index writes found the index lock held, for tests: Shovel's
/// own work never holds it while another of its writes starts.
pub fn refusals() -> u64 {
    REFUSALS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result(code: u32, stderr: &str) -> process::Result {
        process::Result {
            outcome: process::Outcome::Exited,
            exit_code: code,
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
            elapsed: Duration::ZERO,
        }
    }
    #[test]
    fn a_refusal_names_the_lock_git_quoted() {
        let message = "fatal: Unable to create 'C:/Work/my repo/.git/index.lock': File exists.\n\nAnother git process seems to be running in this repository";
        assert_eq!(refused(&result(128, message)), Some(PathBuf::from(r"C:\Work\my repo\.git\index.lock")));
        let translated = "fatal: Impossible de créer « C:/r/.git/index.lock » : le fichier existe.";
        assert_eq!(refused(&result(128, translated)), Some(PathBuf::from(r"C:\r\.git\index.lock")));
        assert_eq!(refused(&result(128, "fatal: index.lock exists")), Some(PathBuf::new()));
        assert_eq!(refused(&result(1, message)), None, "a hook's failure is not a refusal");
        assert_eq!(refused(&result(128, "fatal: pathspec 'x' did not match any files")), None);
        let arguments = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(restartable(&arguments(&["--no-pager", "-c", "gc.auto=0", "checkout-index", "--index"])));
        assert!(!restartable(&arguments(&["--no-pager", "-c", "commit=x", "stash", "push"])));
    }
}
