//! Recent commit messages for the subject field's list: the user's own commits in this
//! repository, read from `git log`; messages of commits that failed, kept next to the
//! drafts; and, when asked, commits made through Shovel in other repositories, from
//! Shovel's own log (`commit_log`). Only message text and a time are stored: never Git
//! output, credentials or diffs.
use super::{Error, Store, Text, acquire, retry, validate, validate_text};
use crate::{
    case::path_key,
    git::{self, Git},
    identity::Identity,
    process::{self, Cancellation, Lifetime},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// How many messages each source keeps, and the list shows.
pub const KEEP: usize = 20;
/// The stored list's size limit: 20 full drafts fit.
const MAX_BYTES: usize = 4 * 1024 * 1024;


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: Text,
    /// Seconds since 1970: the commit time, or when the message was kept.
    pub time: i64,
    pub origin: Origin,
}

/// Where a listed message comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// One of the user's commits in this repository, from `git log`.
    Commit,
    /// A commit made through Shovel in the repository at this worktree path, from
    /// Shovel's own log.
    Repository(PathBuf),
    /// A commit that failed or never ran.
    Failed,
    /// Text the user cleared or replaced; listed only when typed messages are kept.
    Typed,
}

/// Why a message is kept as not committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A commit failed or never ran: always kept.
    Failed,
    /// Text the user cleared or replaced: kept only when `typed` is on (Settings → Local
    /// Changes, [`crate::settings::COMMIT_KEEP_TYPED`], off by default: accidental typing
    /// filled the list with single letters and abandoned text).
    Typed,
}
impl Kept {
    pub fn recorded(self, typed: bool) -> bool {
        self == Self::Failed || typed
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Document {
    schema_version: u32,
    key: String,
    messages: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    subject: String,
    description: String,
    time: i64,
    /// A failed commit's message; entries without it were typed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    failed: bool,
}

/// Seconds since 1970, now.
pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

impl Store {
    fn recent_path(&self, key: &str) -> std::path::PathBuf {
        self.directory.join(format!("{key}.recent.json"))
    }

    /// The messages kept for this worktree and listed, newest first: failed commits', and
    /// typed ones only with `typed`.
    pub fn uncommitted(&self, identity: &Identity, typed: bool, cancel: &Cancellation) -> Result<Vec<Message>, Error> {
        let mut messages = retry(cancel, || {
            validate(identity, cancel)?;
            let key = Self::key(identity);
            read(&self.recent_path(&key), &key)
        })?;
        messages.retain(|message| message.origin == Origin::Failed || typed);
        Ok(messages)
    }

    /// Keeps `text` as the newest uncommitted message: an equal one moves to the top, and
    /// only the newest [`KEEP`] stay. Empty text, and typed text without `typed`, is not kept.
    pub fn remember(&self, identity: &Identity, text: &Text, kept: Kept, typed: bool, cancel: &Cancellation) -> Result<(), Error> {
        let text = Text {
            subject: text.subject.trim().to_owned(),
            description: text.description.trim_end().to_owned(),
        };
        if text.is_empty() || !kept.recorded(typed) {
            return Ok(());
        }
        validate_text(&text)?;
        let time = now();
        let origin = if kept == Kept::Failed { Origin::Failed } else { Origin::Typed };
        retry(cancel, || {
            validate(identity, cancel)?;
            let key = Self::key(identity);
            fs::create_dir_all(&self.directory)?;
            let _gate = acquire(&self.directory, &format!("{key}.recent"), cancel)?;
            let destination = self.recent_path(&key);
            let mut messages = read(&destination, &key)?;
            messages.retain(|message| message.text != text);
            messages.insert(0, Message { text: text.clone(), time, origin: origin.clone() });
            messages.truncate(KEEP);
            let bytes = loop {
                let document = Document {
                    schema_version: 1,
                    key: key.clone(),
                    messages: messages
                        .iter()
                        .map(|m| Entry {
                            subject: m.text.subject.clone(),
                            description: m.text.description.clone(),
                            time: m.time,
                            failed: m.origin == Origin::Failed,
                        })
                        .collect(),
                };
                let bytes = serde_json::to_vec(&document).map_err(|_| Error::Invalid)?;
                // The oldest go first when long messages fill the file.
                if bytes.len() <= MAX_BYTES || messages.len() <= 1 {
                    break bytes;
                }
                messages.pop();
            };
            self.replace(identity, &destination, &bytes, cancel)
        })
    }
}

/// Every kept message, listed or not.
fn read(path: &Path, key: &str) -> Result<Vec<Message>, Error> {
    let file = match fs::OpenOptions::new().read(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    if value.get("SchemaVersion").and_then(serde_json::Value::as_u64).is_some_and(|v| v > 1) {
        return Err(Error::Newer);
    }
    let document: Document = serde_json::from_value(value).map_err(|_| Error::Invalid)?;
    if document.schema_version != 1 || document.key != key {
        return Err(Error::Invalid);
    }
    let mut messages = Vec::new();
    for entry in document.messages.into_iter().take(KEEP) {
        let text = Text { subject: entry.subject, description: entry.description };
        validate_text(&text)?;
        let origin = if entry.failed { Origin::Failed } else { Origin::Typed };
        messages.push(Message { text, time: entry.time, origin });
    }
    Ok(messages)
}

/// The recent-messages list for the worktree at `root`, newest first and each message
/// once: the user's own commits there and the commits that failed in it; with
/// `all_repositories` also the commits made through Shovel in other repositories, read
/// from Shovel's own log, so no Git runs for them; with `typed`, also text the user typed
/// and cleared. True beside the list when a source could not be read; the others are
/// still listed.
pub fn list(
    git: &Git,
    root: &Path,
    store: &Store,
    identity: Option<&Identity>,
    (all_repositories, typed): (bool, bool),
    cancel: &Cancellation,
) -> (Vec<Message>, bool) {
    let commits = own_commits(git, root, cancel);
    let kept = identity.map_or(Ok(Vec::new()), |identity| store.uncommitted(identity, typed, cancel));
    let here = path_key(root);
    let logged = if all_repositories {
        store.logged_commits(cancel).map(|logged| {
            logged
                .into_iter()
                .filter(|m| !matches!(&m.origin, Origin::Repository(path) if path_key(path) == here))
                .collect()
        })
    } else {
        Ok(Vec::new())
    };
    let failed = commits.is_err() || kept.is_err() || logged.is_err();
    // A message committed here is listed as that commit, not as failed or from elsewhere.
    let mut seen = std::collections::HashSet::new();
    let mut messages: Vec<Message> = [commits.unwrap_or_default(), kept.unwrap_or_default(), logged.unwrap_or_default()]
        .into_iter()
        .flatten()
        .filter(|m| seen.insert(m.text.clone()))
        .collect();
    messages.sort_by_key(|message| std::cmp::Reverse(message.time));
    messages.truncate(KEEP);
    (messages, failed)
}

/// How many of the newest commits on all branches [`own_commits`] looks through. Git applies
/// `--max-count` after `--author`, so with fewer than [`KEEP`] commits of your own a plain
/// `git log` walked the whole history, which on a large repository outlasted the read.
const WINDOW: usize = 5000;

/// The newest [`KEEP`] commits whose author email is the repository's `user.email`, newest
/// first, among the newest [`WINDOW`] commits on any local or remote-tracking branch. No
/// email configured: none.
pub fn own_commits(git: &Git, root: &Path, cancel: &Cancellation) -> Result<Vec<Message>, git::Error> {
    own_commits_within(git, root, WINDOW, cancel)
}

fn own_commits_within(git: &Git, root: &Path, window: usize, cancel: &Cancellation) -> Result<Vec<Message>, git::Error> {
    // The window is listed while the email is read: neither waits for the other.
    let (config, newest) = process::side_by_side(
        || process::run(&git.request(root, ["config", "--get", "user.email"], Lifetime::Read, 4096), cancel, None),
        || {
            let args = ["rev-list".to_owned(), "--branches".into(), "--remotes".into(), format!("--max-count={window}"), "--".into()];
            // One SHA-256 name and its newline per commit at most.
            git.read(root, args, cancel, window * 65)
        },
    );
    let config = config.map_err(|_| std::io::Error::other("Git configuration read stopped"))??;
    // `git config --get` exits 1 when the key is not set.
    if config.outcome == process::Outcome::Exited && config.exit_code == 1 {
        return Ok(Vec::new());
    }
    let config = git::require(config)?;
    let email = String::from_utf8_lossy(&config.stdout).trim().to_owned();
    let newest = newest?.stdout;
    if email.is_empty() || newest.is_empty() {
        return Ok(Vec::new());
    }
    // Exactly the window's commits, in the order `git log --branches --remotes` walks them.
    let args = [
        "log".to_owned(),
        "--no-color".into(),
        "--fixed-strings".into(),
        "--regexp-ignore-case".into(),
        // The brackets match the whole address, not a longer one that ends with it.
        format!("--author=<{email}>"),
        format!("--max-count={KEEP}"),
        // After `--max-count`, which turns an earlier `--no-walk` off.
        "--no-walk=unsorted".into(),
        "--stdin".into(),
        "-z".into(),
        "--format=%ct%n%B".into(),
        "--".into(),
    ];
    let mut request = git.request(root, args, Lifetime::Read, 1 << 20);
    request.input = newest;
    let result = git::require(process::run(&request, cancel, None)?)?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    Ok(stdout.split('\0').filter_map(parse_commit).collect())
}

/// One `%ct%n%B` record: the commit time, then the message.
fn parse_commit(record: &str) -> Option<Message> {
    let record = record.trim_start_matches(['\r', '\n']);
    let (time, message) = record.split_once('\n')?;
    let time = time.trim().parse().ok()?;
    let message = message.replace("\r\n", "\n");
    let (subject, description) = message.split_once('\n').unwrap_or((&message, ""));
    let text = Text {
        subject: subject.trim().to_owned(),
        description: description.trim_start_matches('\n').trim_end().to_owned(),
    };
    (!text.subject.is_empty()).then_some(Message { text, time, origin: Origin::Commit })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_log_record_splits_into_subject_and_description() {
        let parsed = parse_commit("\n1767225600\nFix the beacon\n\nIt pulses twice.\nThen waits.\n\n").unwrap();
        assert_eq!(parsed.time, 1767225600);
        assert_eq!(parsed.text.subject, "Fix the beacon");
        assert_eq!(parsed.text.description, "It pulses twice.\nThen waits.");
        assert!(parse_commit("").is_none());
    }

    /// Typed drafts and other people's commits are never listed; a failed commit's message
    /// is; another repository's commits made through Shovel only with `all_repositories`,
    /// and reading them starts no Git process.
    #[test]
    fn the_list_holds_own_commits_and_failed_ones_and_other_repositories_only_when_asked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        let config = temp.path().join("isolated.gitconfig");
        fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n").unwrap();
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
        let commit = |mark: u32, author: &str, subject: &str| {
            let from = if mark > 1 { format!("from :{}\n", mark - 1) } else { String::new() };
            let time = 1_600_000_000 + mark;
            format!(
                "commit refs/heads/main\nmark :{mark}\nauthor {author} {time} +0000\ncommitter {author} {time} +0000\ndata {}\n{subject}\n{from}",
                subject.len() + 1
            )
        };
        let stream = commit(1, "Fixture <fixture@example.invalid>", "Own subject")
            + &commit(2, "Other <other@example.invalid>", "Not mine")
            + "done\n";
        run(&root, &["fast-import", "--quiet", "--done"], &stream);

        let cancel = Cancellation::default();
        let store = Store { directory: temp.path().join("CommitDrafts") };
        let identity = crate::identity::read(&root).unwrap();
        // A list kept by an older Shovel: its typed entry stays hidden.
        let key = Store::key(&identity);
        let typed = Entry { subject: "Old typed".into(), description: String::new(), time: 1, failed: false };
        let document = Document { schema_version: 1, key: key.clone(), messages: vec![typed] };
        fs::create_dir_all(&store.directory).unwrap();
        fs::write(store.recent_path(&key), serde_json::to_vec(&document).unwrap()).unwrap();
        let text = |subject: &str| Text { subject: subject.into(), description: String::new() };
        store.remember(&identity, &text("a"), Kept::Typed, false, &cancel).unwrap();
        store.remember(&identity, &text("Failed attempt"), Kept::Failed, false, &cancel).unwrap();
        // Shovel's log: a commit in another repository (gone since), and this one's own.
        store.log_commit(&temp.path().join("gone"), &text("Bump the submodule"), &cancel).unwrap();
        store.log_commit(&root, &text("Own subject"), &cancel).unwrap();

        let subjects = |all: bool| {
            let before = process::started_on_this_thread();
            let (messages, failed) = list(&git, &root, &store, Some(&identity), (all, false), &cancel);
            assert!(!failed);
            let subjects: Vec<_> = messages.iter().map(|m| (m.text.subject.clone(), m.origin.clone())).collect();
            (subjects, process::started_on_this_thread() - before)
        };
        let (narrow, narrow_processes) = subjects(false);
        assert_eq!(narrow, [("Failed attempt".to_owned(), Origin::Failed), ("Own subject".to_owned(), Origin::Commit)]);
        let (wide, wide_processes) = subjects(true);
        assert!(wide.contains(&("Bump the submodule".to_owned(), Origin::Repository(temp.path().join("gone")))), "{wide:?}");
        assert!(wide.contains(&("Own subject".to_owned(), Origin::Commit)), "{wide:?}");
        assert_eq!(wide.len(), 3, "{wide:?}");
        assert!(narrow_processes > 0);
        assert_eq!(wide_processes, narrow_processes, "the other repositories cost no Git process");
        // Only the newest commits are looked through: the own one is the second newest.
        assert!(own_commits_within(&git, &root, 1, &cancel).unwrap().is_empty());
    }
}
