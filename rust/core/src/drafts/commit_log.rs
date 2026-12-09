//! Shovel's own log of the commits made through it: message, repository and time, one list
//! for the profile, kept next to the drafts. The recent-messages list reads it for "Show
//! from all repositories", so no other repository's history is ever read with Git. Only
//! message text, a worktree path and a time are stored.
use super::{Error, Store, Text, acquire, recent::now, retry, validate_text};
use crate::{
    case::path_key,
    drafts::{Message, Origin},
    process::Cancellation,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// Commits kept; logging one more drops the oldest.
pub const LIMIT: usize = 200;
/// The file's size limit; the oldest go first when long messages fill it.
const MAX_BYTES: usize = 4 * 1024 * 1024;
const FILE: &str = "shovel-commits.json";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Document {
    schema_version: u32,
    commits: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    subject: String,
    description: String,
    repository: String,
    time: i64,
}

impl Store {
    fn log_path(&self) -> PathBuf {
        self.directory.join(FILE)
    }

    /// Logs `text` as committed in `repository` just now: the same message logged there
    /// before moves to the top, and only the newest [`LIMIT`] stay. Empty text is not kept.
    pub fn log_commit(&self, repository: &Path, text: &Text, cancel: &Cancellation) -> Result<(), Error> {
        let text = Text {
            subject: text.subject.trim().to_owned(),
            description: text.description.trim_end().to_owned(),
        };
        if text.subject.is_empty() {
            return Ok(());
        }
        validate_text(&text)?;
        let time = now();
        let key = path_key(repository);
        retry(cancel, || {
            fs::create_dir_all(&self.directory)?;
            let _gate = acquire(&self.directory, "shovel-commits", cancel)?;
            let path = self.log_path();
            let mut commits = read(&path)?;
            commits.retain(|entry| {
                !(entry.subject == text.subject
                    && entry.description == text.description
                    && path_key(Path::new(&entry.repository)) == key)
            });
            commits.insert(
                0,
                Entry {
                    subject: text.subject.clone(),
                    description: text.description.clone(),
                    repository: repository.to_string_lossy().into_owned(),
                    time,
                },
            );
            commits.truncate(LIMIT);
            let bytes = loop {
                let document = Document { schema_version: 1, commits };
                let bytes = serde_json::to_vec(&document).map_err(|_| Error::Invalid)?;
                commits = document.commits;
                if bytes.len() <= MAX_BYTES || commits.len() <= 1 {
                    break bytes;
                }
                commits.pop();
            };
            self.replace_checked(&path, &bytes, || {
                if cancel.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
            })
        })
    }

    /// The logged commits of every repository, newest first. Reads one file; runs no Git.
    pub fn logged_commits(&self, cancel: &Cancellation) -> Result<Vec<Message>, Error> {
        let commits = retry(cancel, || read(&self.log_path()))?;
        Ok(commits
            .into_iter()
            .map(|entry| Message {
                text: Text { subject: entry.subject, description: entry.description },
                time: entry.time,
                origin: Origin::Repository(PathBuf::from(entry.repository)),
            })
            .collect())
    }
}

/// The logged entries, newest first; entries that could not have been written are dropped.
fn read(path: &Path) -> Result<Vec<Entry>, Error> {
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
    if document.schema_version != 1 {
        return Err(Error::Invalid);
    }
    let mut commits: Vec<Entry> = document
        .commits
        .into_iter()
        .filter(|entry| {
            let text = Text { subject: entry.subject.clone(), description: entry.description.clone() };
            !entry.subject.trim().is_empty() && !entry.repository.is_empty() && validate_text(&text).is_ok()
        })
        .collect();
    commits.sort_by_key(|entry| std::cmp::Reverse(entry.time));
    commits.truncate(LIMIT);
    Ok(commits)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logged_commits_come_back_newest_first_once_per_repository_and_within_the_limit() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store { directory: directory.path().join("CommitDrafts") };
        let cancel = Cancellation::default();
        assert!(store.logged_commits(&cancel).unwrap().is_empty());
        let (one, two) = (Path::new(r"C:\repos\one"), Path::new(r"C:\repos\two"));
        let message = |subject: &str| Text { subject: subject.into(), description: String::new() };
        store.log_commit(one, &message("Bump the submodule"), &cancel).unwrap();
        store.log_commit(two, &message("Bump the submodule"), &cancel).unwrap();
        // The same message in the same repository (any case of its path) is kept once.
        store.log_commit(Path::new(r"c:\REPOS\ONE"), &message("Bump the submodule"), &cancel).unwrap();
        store.log_commit(one, &message("  "), &cancel).unwrap();
        let logged = store.logged_commits(&cancel).unwrap();
        assert_eq!(logged.len(), 2);
        assert!(logged.iter().all(|m| m.text.subject == "Bump the submodule"));
        // Past the limit the oldest go.
        let full = (0..LIMIT as i64)
            .map(|n| Entry { subject: format!("m{n}"), description: String::new(), repository: r"C:\r".into(), time: n })
            .collect();
        fs::write(store.log_path(), serde_json::to_vec(&Document { schema_version: 1, commits: full }).unwrap()).unwrap();
        store.log_commit(one, &message("newest"), &cancel).unwrap();
        let logged = store.logged_commits(&cancel).unwrap();
        assert_eq!(logged.len(), LIMIT);
        assert_eq!(logged[0].text.subject, "newest");
        assert_eq!(logged[0].origin, Origin::Repository(one.into()));
        assert_eq!(logged[LIMIT - 1].text.subject, "m1");
    }
}
