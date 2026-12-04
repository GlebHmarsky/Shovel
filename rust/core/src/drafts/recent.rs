//! Recent commit messages for the subject field's list: the user's own commits, read
//! from `git log`, and messages typed but never committed (a failed commit, text the
//! user replaced or cleared), kept next to the drafts. Only message text and a time are
//! stored: never Git output, credentials or diffs.
use super::{Error, Store, Text, acquire, retry, validate, validate_text};
use crate::{
    git::{self, Git},
    identity::Identity,
    process::{self, Cancellation, Lifetime},
};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};

/// How many messages each source keeps, and the list shows.
pub const KEEP: usize = 20;
/// The stored list's size limit: 20 full drafts fit.
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: Text,
    /// Seconds since 1970: the commit time, or when the message was kept.
    pub time: i64,
    /// From the user's commits; otherwise typed but not committed.
    pub committed: bool,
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
}

impl Store {
    fn recent_path(&self, key: &str) -> std::path::PathBuf {
        self.directory.join(format!("{key}.recent.json"))
    }

    /// The messages kept for this worktree, newest first.
    pub fn uncommitted(&self, identity: &Identity, cancel: &Cancellation) -> Result<Vec<Message>, Error> {
        retry(cancel, || {
            validate(identity, cancel)?;
            let key = Self::key(identity);
            read(&self.recent_path(&key), &key)
        })
    }

    /// Keeps `text` as the newest uncommitted message: an equal one moves to the top, and
    /// only the newest [`KEEP`] stay. Empty text is not kept.
    pub fn remember(&self, identity: &Identity, text: &Text, cancel: &Cancellation) -> Result<(), Error> {
        let text = Text {
            subject: text.subject.trim().to_owned(),
            description: text.description.trim_end().to_owned(),
        };
        if text.is_empty() {
            return Ok(());
        }
        validate_text(&text)?;
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() as i64);
        retry(cancel, || {
            validate(identity, cancel)?;
            let key = Self::key(identity);
            fs::create_dir_all(&self.directory)?;
            let _gate = acquire(&self.directory, &format!("{key}.recent"), cancel)?;
            let destination = self.recent_path(&key);
            let mut messages = read(&destination, &key)?;
            messages.retain(|message| message.text != text);
            messages.insert(0, Message { text: text.clone(), time, committed: false });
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
        messages.push(Message { text, time: entry.time, committed: false });
    }
    Ok(messages)
}

/// The newest [`KEEP`] commits on any local or remote-tracking branch whose author email
/// is the repository's `user.email`, newest first. No email configured: none.
pub fn own_commits(git: &Git, root: &Path, cancel: &Cancellation) -> Result<Vec<Message>, git::Error> {
    let config = process::run(
        &git.request(root, ["config", "--get", "user.email"], Lifetime::Read, 4096),
        cancel,
        None,
    )?;
    // `git config --get` exits 1 when the key is not set.
    if config.outcome == process::Outcome::Exited && config.exit_code == 1 {
        return Ok(Vec::new());
    }
    let config = git::require(config)?;
    let email = String::from_utf8_lossy(&config.stdout).trim().to_owned();
    if email.is_empty() {
        return Ok(Vec::new());
    }
    let result = git.read(
        root,
        [
            "log".to_owned(),
            "--no-color".into(),
            "--branches".into(),
            "--remotes".into(),
            "--fixed-strings".into(),
            "--regexp-ignore-case".into(),
            // The brackets match the whole address, not a longer one that ends with it.
            format!("--author=<{email}>"),
            format!("--max-count={KEEP}"),
            "-z".into(),
            "--format=%ct%n%B".into(),
            "--".into(),
        ],
        cancel,
        1 << 20,
    )?;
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
    (!text.subject.is_empty()).then_some(Message { text, time, committed: true })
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
}
