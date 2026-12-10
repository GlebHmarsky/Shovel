//! Settings one repository overrides (Repository settings), keyed by its path. A key a
//! repository does not set follows the app's own setting of the same name. Choices that
//! already had a per-repository home keep it: the tab marker and counts, the toolbar
//! buttons ([`super::network_buttons`]) and the Fetch/Pull/Push forms' remembered choices.
use super::{AUTO_FETCH_DEFAULT_SECONDS, LFS_ALWAYS_SHOW, Settings};
use crate::case::path_key;
use serde_json::{Map, Value};
use std::path::Path;

/// `{"<path key>": {"<setting>": value, …}, …}`.
pub const REPOSITORY_SETTINGS: &str = "RepositorySettings";
/// The author-picture server address a repository uses instead of the app's.
pub const AVATAR_SITE: &str = "AvatarSite";
/// The app settings a repository may override, by the same key.
pub const OVERRIDABLE: [&str; 5] = [
    "AutoFetchEnabled",
    "AutoFetchIntervalSeconds",
    LFS_ALWAYS_SHOW,
    "ExternalMergeTool",
    AVATAR_SITE,
];

impl Settings {
    fn repository_overrides(&self, repository: &Path) -> Option<&Map<String, Value>> {
        self.get(REPOSITORY_SETTINGS)?.get(path_key(repository))?.as_object()
    }

    /// `repository`'s own value for `key`, if it has one.
    pub fn repository_override(&self, repository: &Path, key: &str) -> Option<&Value> {
        self.repository_overrides(repository)?.get(key)
    }

    /// Sets or, with `None`, removes `repository`'s own value for `key`.
    pub fn set_repository_override(&mut self, repository: &Path, key: &str, value: Option<Value>) {
        let mut all = self.get(REPOSITORY_SETTINGS).and_then(Value::as_object).cloned().unwrap_or_default();
        let id = path_key(repository);
        let mut own = all.get(&id).and_then(Value::as_object).cloned().unwrap_or_default();
        match value {
            Some(value) => {
                own.insert(key.to_owned(), value);
            }
            None => {
                own.remove(key);
            }
        }
        if own.is_empty() {
            all.remove(&id);
        } else {
            all.insert(id, Value::Object(own));
        }
        self.set(REPOSITORY_SETTINGS, Value::Object(all));
    }

    /// `key` for `repository`: its own value, else the app's.
    pub fn effective(&self, repository: Option<&Path>, key: &str) -> Option<&Value> {
        repository.and_then(|r| self.repository_override(r, key)).or_else(|| self.get(key))
    }

    /// Whether automatic fetch runs for `repository`, and every how many seconds.
    pub fn auto_fetch_for(&self, repository: &Path) -> (bool, u64) {
        let enabled = self.effective(Some(repository), "AutoFetchEnabled").and_then(Value::as_bool).unwrap_or(true);
        let seconds = self
            .effective(Some(repository), "AutoFetchIntervalSeconds")
            .and_then(Value::as_u64)
            .unwrap_or(AUTO_FETCH_DEFAULT_SECONDS)
            .clamp(10, 3600);
        (enabled, seconds)
    }

    /// Whether any open repository could fetch automatically: the app setting, or a
    /// repository that turns it on for itself.
    pub fn auto_fetch_anywhere(&self) -> bool {
        self.get("AutoFetchEnabled").and_then(Value::as_bool).unwrap_or(true)
            || self.repositories_overriding("AutoFetchEnabled", |value| value.as_bool() == Some(true)) > 0
    }

    pub fn lfs_always_show_for(&self, repository: &Path) -> bool {
        self.effective(Some(repository), LFS_ALWAYS_SHOW).and_then(Value::as_bool) == Some(true)
    }

    /// How many repositories set `key` to a value `matches` accepts.
    pub fn repositories_overriding(&self, key: &str, matches: impl Fn(&Value) -> bool) -> usize {
        self.get(REPOSITORY_SETTINGS)
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|all| all.values())
            .filter_map(|own| own.get(key))
            .filter(|value| matches(value))
            .count()
    }

    /// Keeps only repositories' objects of known keys.
    pub(super) fn normalize_repository_settings(&mut self) {
        let all: Map<String, Value> = self
            .get(REPOSITORY_SETTINGS)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(id, own)| {
                let own: Map<String, Value> = own
                    .as_object()?
                    .iter()
                    .filter(|(key, _)| OVERRIDABLE.contains(&key.as_str()))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                (!own.is_empty()).then(|| (id.clone(), Value::Object(own)))
            })
            .collect();
        self.set(REPOSITORY_SETTINGS, Value::Object(all));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_repository_value_wins_until_it_is_reset_and_unknown_keys_are_dropped() {
        let mut settings = Settings::default();
        let repo = Path::new(r"C:\Work\Harbor");
        let other = Path::new(r"C:\Work\Compass");
        settings.set("AutoFetchEnabled", json!(false));
        assert_eq!(settings.auto_fetch_for(repo), (false, 300));
        assert!(!settings.auto_fetch_anywhere());
        settings.set_repository_override(repo, "AutoFetchEnabled", Some(json!(true)));
        settings.set_repository_override(repo, "AutoFetchIntervalSeconds", Some(json!(60)));
        // Paths match the way Windows compares them.
        assert_eq!(settings.auto_fetch_for(Path::new(r"c:\work\harbor")), (true, 60));
        assert_eq!(settings.auto_fetch_for(other), (false, 300));
        assert!(settings.auto_fetch_anywhere());
        assert_eq!(settings.repositories_overriding("AutoFetchEnabled", |_| true), 1);
        settings.set(REPOSITORY_SETTINGS, json!({ path_key(other): { "Unknown": 1 } , path_key(repo): settings.get(REPOSITORY_SETTINGS).unwrap()[path_key(repo)].clone() }));
        settings.normalize();
        assert!(settings.get(REPOSITORY_SETTINGS).unwrap().get(path_key(other)).is_none());
        settings.set_repository_override(repo, "AutoFetchEnabled", None);
        settings.set_repository_override(repo, "AutoFetchIntervalSeconds", None);
        assert_eq!(settings.get(REPOSITORY_SETTINGS), Some(&json!({})));
        assert_eq!(settings.auto_fetch_for(repo), (false, 300));
    }
}
