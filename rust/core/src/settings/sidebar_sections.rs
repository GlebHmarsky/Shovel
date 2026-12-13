//! Sidebar sections the user opened or closed, remembered per repository.
use super::Settings;
use crate::case::path_key;
use serde_json::{Map, Value, json};
use std::path::Path;

/// `[{"Repository": path, "Sections": {"Tags": true, "Remotes/origin": false}}]`, the most
/// recently changed repository last.
pub const SIDEBAR_SECTIONS: &str = "SidebarSections";
/// The list of collapsed `"<path>|<section>"` ids before sections were kept per repository.
const LEGACY: &str = "CollapsedSidebarGroups";
const REPOSITORIES: usize = 20;
const SECTIONS: usize = 16;

/// Whether `section` is open given a repository's [`Settings::sidebar_section_choices`].
pub fn sidebar_section_open_in(choices: Option<&Map<String, Value>>, section: &str) -> bool {
    choices
        .and_then(|sections| sections.get(section)?.as_bool())
        .unwrap_or(matches!(section, "Branches" | "Stashes") || section.starts_with("Remotes/"))
}

fn entry(value: &Value) -> Option<(&str, &Map<String, Value>)> {
    Some((value.get("Repository")?.as_str()?, value.get("Sections")?.as_object()?))
}

impl Settings {
    /// Whether `section` of `repository`'s sidebar is open: the user's last choice there, else
    /// open only for Branches, Stashes and each remote's group (`Remotes/<name>`).
    pub fn sidebar_section_open(&self, repository: &Path, section: &str) -> bool {
        sidebar_section_open_in(self.sidebar_section_choices(repository), section)
    }

    /// The sections the user opened or closed in `repository`'s sidebar, by name.
    pub fn sidebar_section_choices(&self, repository: &Path) -> Option<&Map<String, Value>> {
        let key = path_key(repository);
        self.get(SIDEBAR_SECTIONS)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(entry)
            .find(|(path, _)| path_key(Path::new(path)) == key)
            .map(|(_, sections)| sections)
    }

    pub fn set_sidebar_section_open(&mut self, repository: &Path, section: &str, open: bool) {
        let key = path_key(repository);
        let mut entries = self
            .get(SIDEBAR_SECTIONS)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut sections = Map::new();
        entries.retain(|value| match entry(value) {
            Some((path, found)) if path_key(Path::new(path)) == key => {
                sections.clone_from(found);
                false
            }
            _ => true,
        });
        sections.remove(section);
        while sections.len() >= SECTIONS
            && let Some(first) = sections.keys().next().cloned()
        {
            sections.remove(&first);
        }
        sections.insert(section.to_owned(), json!(open));
        entries.push(json!({"Repository": repository.to_string_lossy(), "Sections": sections}));
        let excess = entries.len().saturating_sub(REPOSITORIES);
        entries.drain(..excess);
        self.set(SIDEBAR_SECTIONS, json!(entries));
    }

    /// Keeps well-formed, bounded entries and moves the older collapsed list into them once.
    pub(super) fn normalize_sidebar_sections(&mut self) {
        let entries: Vec<Value> = self
            .get(SIDEBAR_SECTIONS)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|value| {
                let (path, sections) = entry(value)?;
                let sections: Map<_, _> = sections
                    .iter()
                    .filter(|(_, open)| open.is_boolean())
                    .take(SECTIONS)
                    .map(|(name, open)| (name.clone(), open.clone()))
                    .collect();
                Some(json!({"Repository": path, "Sections": sections}))
            })
            .collect();
        let excess = entries.len().saturating_sub(REPOSITORIES);
        self.set(SIDEBAR_SECTIONS, json!(entries[excess..]));
        if let Some(Value::Array(legacy)) = self.values.remove(LEGACY) {
            for id in legacy.iter().filter_map(Value::as_str) {
                if let Some((path, section)) = id.rsplit_once('|') {
                    self.set_sidebar_section_open(Path::new(path), section, false);
                }
            }
        }
    }
}
