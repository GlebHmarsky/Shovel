//! Shovel's own spelling dictionary: words added from the commit message's right-click
//! menu ("Add to dictionary"). One list for the profile, shared by every repository,
//! kept next to the drafts. Only the words are stored.
use super::{Error, Store, acquire, retry};
use crate::process::Cancellation;
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};

/// Words kept; adding one more drops the oldest.
pub const LIMIT: usize = 2000;
/// A word's longest length, in characters.
const MAX_WORD: usize = 64;
const MAX_BYTES: usize = 256 * 1024;
const FILE: &str = "spelling-words.json";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Document {
    schema_version: u32,
    words: Vec<String>,
}

/// A word that can be kept: one line of up to 64 characters, no spaces.
pub fn spelling_word_valid(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= MAX_WORD && !word.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl Store {
    fn words_path(&self) -> std::path::PathBuf {
        self.directory.join(FILE)
    }

    /// The words the user added, oldest first.
    pub fn spelling_words(&self, cancel: &Cancellation) -> Result<Vec<String>, Error> {
        retry(cancel, || read(&self.words_path()))
    }

    /// Adds `word` to the list (a word already there, in any case, is kept as it is); only
    /// the newest [`LIMIT`] stay.
    pub fn add_spelling_word(&self, word: &str, cancel: &Cancellation) -> Result<(), Error> {
        if !spelling_word_valid(word) {
            return Err(Error::Invalid);
        }
        retry(cancel, || {
            fs::create_dir_all(&self.directory)?;
            let _gate = acquire(&self.directory, "spelling-words", cancel)?;
            let path = self.words_path();
            let mut words = read(&path)?;
            let lower = word.to_lowercase();
            if words.iter().any(|kept| kept.to_lowercase() == lower) {
                return Ok(());
            }
            words.push(word.to_owned());
            let excess = words.len().saturating_sub(LIMIT);
            words.drain(..excess);
            let bytes = serde_json::to_vec(&Document { schema_version: 1, words }).map_err(|_| Error::Invalid)?;
            self.replace_checked(&path, &bytes, || {
                if cancel.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
            })
        })
    }
}

fn read(path: &Path) -> Result<Vec<String>, Error> {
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
    let mut words: Vec<String> = document.words.into_iter().filter(|word| spelling_word_valid(word)).collect();
    let excess = words.len().saturating_sub(LIMIT);
    words.drain(..excess);
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn added_words_are_kept_once_and_the_oldest_go_past_the_limit() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store { directory: directory.path().join("CommitDrafts") };
        let cancel = Cancellation::default();
        assert!(store.spelling_words(&cancel).unwrap().is_empty());
        store.add_spelling_word("Shovel", &cancel).unwrap();
        store.add_spelling_word("shovel", &cancel).unwrap();
        assert_eq!(store.spelling_words(&cancel).unwrap(), ["Shovel"]);
        assert!(store.add_spelling_word("two words", &cancel).is_err());
        let full: Vec<String> = (0..LIMIT).map(|n| format!("w{n}")).collect();
        let document = Document { schema_version: 1, words: full };
        fs::write(store.words_path(), serde_json::to_vec(&document).unwrap()).unwrap();
        store.add_spelling_word("newest", &cancel).unwrap();
        let words = store.spelling_words(&cancel).unwrap();
        assert_eq!((words.len(), words[0].as_str(), words[LIMIT - 1].as_str()), (LIMIT, "w1", "newest"));
    }
}
