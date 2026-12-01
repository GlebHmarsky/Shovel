//! The toolbar's network buttons chosen for one repository, overriding Settings → Git →
//! Network buttons there.
use super::{SEPARATE_BUTTONS, SYNC_BUTTON, Settings};
use crate::case::path_key;
use serde_json::{Value, json};
use std::path::Path;

/// `[{"Repository": path, "Buttons": "Sync" | "Separate"}]`, the most recently changed last.
/// A repository without an entry follows [`super::NETWORK_BUTTONS`].
pub const REPOSITORY_NETWORK_BUTTONS: &str = "RepositoryNetworkButtons";
const REPOSITORIES: usize = 20;

fn entry(value: &Value) -> Option<(&str, bool)> {
    let path = value.get("Repository")?.as_str()?;
    match value.get("Buttons")?.as_str()? {
        SYNC_BUTTON => Some((path, true)),
        SEPARATE_BUTTONS => Some((path, false)),
        _ => None,
    }
}

impl Settings {
    /// `repository`'s own choice: `Some(true)` for the Sync button, `Some(false)` for Pull
    /// and Push, `None` to follow the Settings default.
    pub fn repository_sync_button(&self, repository: &Path) -> Option<bool> {
        let entries = self.get(REPOSITORY_NETWORK_BUTTONS)?.as_array()?;
        if entries.is_empty() {
            return None;
        }
        let key = path_key(repository);
        entries
            .iter()
            .filter_map(entry)
            .find(|(path, _)| path_key(Path::new(path)) == key)
            .map(|(_, sync)| sync)
    }

    /// Whether the toolbar shows the Sync button for `repository`: its own choice, else the
    /// Settings default.
    pub fn sync_button_for(&self, repository: Option<&Path>) -> bool {
        repository
            .and_then(|repository| self.repository_sync_button(repository))
            .unwrap_or_else(|| self.sync_button())
    }

    /// Records `repository`'s choice; `None` returns it to the Settings default.
    pub fn set_repository_sync_button(&mut self, repository: &Path, sync: Option<bool>) {
        let key = path_key(repository);
        let mut entries = self
            .get(REPOSITORY_NETWORK_BUTTONS)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        entries.retain(|value| entry(value).is_none_or(|(path, _)| path_key(Path::new(path)) != key));
        if let Some(sync) = sync {
            let buttons = if sync { SYNC_BUTTON } else { SEPARATE_BUTTONS };
            entries.push(json!({"Repository": repository.to_string_lossy(), "Buttons": buttons}));
        }
        let excess = entries.len().saturating_sub(REPOSITORIES);
        entries.drain(..excess);
        self.set(REPOSITORY_NETWORK_BUTTONS, json!(entries));
    }

    /// Keeps well-formed entries, the most recent [`REPOSITORIES`].
    pub(super) fn normalize_repository_network_buttons(&mut self) {
        let entries: Vec<Value> = self
            .get(REPOSITORY_NETWORK_BUTTONS)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|value| entry(value).is_some())
            .map(|value| json!({"Repository": value["Repository"], "Buttons": value["Buttons"]}))
            .collect();
        let excess = entries.len().saturating_sub(REPOSITORIES);
        self.set(REPOSITORY_NETWORK_BUTTONS, json!(entries[excess..]));
    }
}
