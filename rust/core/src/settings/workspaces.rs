//! Workspaces: named sets of open repository tabs, switched from the toolbar. The active
//! workspace's tabs stay in `RepositoryPaths` and `SelectedRepositoryPath`, so everything
//! else that reads the open tabs is unchanged; the others wait in [`WORKSPACE_TABS`].
//! A `/` in a name puts the workspace in a folder ("Clients/Acme").
use super::Settings;
use crate::case::path_key;
use serde_json::{Map, Value, json};
use std::path::Path;

/// `[{"Id": id, "Name": name}]`. [`WORK`] and [`HOME`] are always there.
pub const WORKSPACES: &str = "Workspaces";
/// The id of the active workspace; [`WORK`] by default.
pub const ACTIVE_WORKSPACE: &str = "ActiveWorkspace";
/// `{id: {"RepositoryPaths": [...], "SelectedRepositoryPath": path}}` for the workspaces
/// that are not active.
pub const WORKSPACE_TABS: &str = "WorkspaceTabs";
/// Whether the title bar shows the active workspace's name; off by default.
pub const WORKSPACE_IN_TITLE: &str = "WorkspaceInTitleBar";
/// The two workspaces every profile has. They can be renamed but not removed.
pub const WORK: &str = "work";
pub const HOME: &str = "home";
const LIMIT: usize = 50;
const NAME_LIMIT: usize = 100;
const TABS_LIMIT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: String,
    pub name: String,
}

impl WorkspaceEntry {
    pub fn removable(&self) -> bool {
        self.id != WORK && self.id != HOME
    }
}

/// Why a name was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// Empty, or an empty folder part ("a//b", "/a", "a/").
    Empty,
    Taken,
    TooLong,
}

/// The name as saved: each folder part trimmed.
pub fn clean_name(name: &str) -> Result<String, NameError> {
    let parts: Vec<&str> = name.split('/').map(str::trim).collect();
    if parts.iter().any(|part| part.is_empty()) {
        return Err(NameError::Empty);
    }
    let name = parts.join("/");
    if name.chars().count() > NAME_LIMIT {
        return Err(NameError::TooLong);
    }
    Ok(name)
}

fn name_key(name: &str) -> String {
    name.to_lowercase()
}

impl Settings {
    /// Every workspace, sorted by name so folders group together.
    pub fn workspaces(&self) -> Vec<WorkspaceEntry> {
        let mut entries: Vec<WorkspaceEntry> = self
            .get(WORKSPACES)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|value| {
                Some(WorkspaceEntry {
                    id: value.get("Id")?.as_str()?.to_owned(),
                    name: value.get("Name")?.as_str()?.to_owned(),
                })
            })
            .collect();
        entries.sort_by(|a, b| name_key(&a.name).cmp(&name_key(&b.name)).then_with(|| a.name.cmp(&b.name)));
        entries
    }

    pub fn active_workspace(&self) -> String {
        self.get(ACTIVE_WORKSPACE).and_then(Value::as_str).unwrap_or(WORK).to_owned()
    }

    pub fn active_workspace_name(&self) -> String {
        let active = self.active_workspace();
        self.workspaces().into_iter().find(|entry| entry.id == active).map(|entry| entry.name).unwrap_or_default()
    }

    pub fn workspace_in_title(&self) -> bool {
        self.get(WORKSPACE_IN_TITLE).and_then(Value::as_bool) == Some(true)
    }

    fn store_workspaces(&mut self, entries: &[WorkspaceEntry]) {
        let values: Vec<Value> = entries.iter().map(|e| json!({"Id": e.id, "Name": e.name})).collect();
        self.set(WORKSPACES, json!(values));
    }

    /// Adds a workspace named "`base`", "`base` 2", … whichever is free, and returns its id.
    /// `None` when the list is full.
    pub fn add_workspace(&mut self, base: &str) -> Option<String> {
        let mut entries = self.workspaces();
        if entries.len() >= LIMIT {
            return None;
        }
        let taken = |name: &str| entries.iter().any(|e| name_key(&e.name) == name_key(name));
        let name = std::iter::once(base.to_owned())
            .chain((2..).map(|n| format!("{base} {n}")))
            .find(|name| !taken(name))?;
        let id = (1..).map(|n| format!("w{n}")).find(|id| entries.iter().all(|e| &e.id != id))?;
        entries.push(WorkspaceEntry { id: id.clone(), name });
        self.store_workspaces(&entries);
        Some(id)
    }

    pub fn rename_workspace(&mut self, id: &str, name: &str) -> Result<(), NameError> {
        let name = clean_name(name)?;
        let mut entries = self.workspaces();
        if entries.iter().any(|e| e.id != id && name_key(&e.name) == name_key(&name)) {
            return Err(NameError::Taken);
        }
        if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
            entry.name = name;
        }
        self.store_workspaces(&entries);
        Ok(())
    }

    /// Removes a workspace that is neither [`WORK`], [`HOME`] nor the active one, with its
    /// saved tabs. Returns whether it was removed.
    pub fn remove_workspace(&mut self, id: &str) -> bool {
        let mut entries = self.workspaces();
        let Some(index) = entries.iter().position(|e| e.id == id && e.removable()) else {
            return false;
        };
        if self.active_workspace() == id {
            return false;
        }
        entries.remove(index);
        self.store_workspaces(&entries);
        if let Some(tabs) = self.values.get_mut(WORKSPACE_TABS).and_then(Value::as_object_mut) {
            tabs.remove(id);
        }
        true
    }

    /// Makes `id` the active workspace: the open tabs (`RepositoryPaths`,
    /// `SelectedRepositoryPath`, which the caller has saved) go to the old workspace's
    /// entry, and `id`'s saved tabs become the open ones. Returns whether it switched.
    pub fn switch_workspace(&mut self, id: &str) -> bool {
        let active = self.active_workspace();
        if active == id || !self.workspaces().iter().any(|e| e.id == id) {
            return false;
        }
        let current = json!({
            "RepositoryPaths": self.get("RepositoryPaths").cloned().unwrap_or(json!([])),
            "SelectedRepositoryPath": self.get("SelectedRepositoryPath").cloned().unwrap_or(Value::Null),
        });
        let mut tabs = self.get(WORKSPACE_TABS).and_then(Value::as_object).cloned().unwrap_or_default();
        tabs.insert(active, current);
        let next = tabs.remove(id);
        self.set(WORKSPACE_TABS, Value::Object(tabs));
        let paths = next.as_ref().and_then(|n| n.get("RepositoryPaths")).cloned().unwrap_or(json!([]));
        let selected = next.as_ref().and_then(|n| n.get("SelectedRepositoryPath")).cloned().unwrap_or(Value::Null);
        self.set("RepositoryPaths", paths);
        self.set("SelectedRepositoryPath", selected);
        self.set(ACTIVE_WORKSPACE, json!(id));
        true
    }

    /// Keeps the list valid: [`WORK`] and [`HOME`] present, unique ids and names, at most
    /// [`LIMIT`] workspaces, an existing active one, and bounded saved tabs.
    pub(super) fn normalize_workspaces(&mut self) {
        let mut entries: Vec<WorkspaceEntry> = Vec::new();
        for entry in self.workspaces() {
            let Ok(name) = clean_name(&entry.name) else { continue };
            if entry.id.is_empty()
                || entries.iter().any(|e| e.id == entry.id || name_key(&e.name) == name_key(&name))
            {
                continue;
            }
            entries.push(WorkspaceEntry { id: entry.id, name });
        }
        for (id, name) in [(WORK, "Work"), (HOME, "Home")] {
            if entries.iter().any(|e| e.id == id) {
                continue;
            }
            // A user workspace already called "Work" keeps its name; the default gets a free one.
            let free = std::iter::once(name.to_owned())
                .chain((2..).map(|n| format!("{name} {n}")))
                .find(|candidate| entries.iter().all(|e| name_key(&e.name) != name_key(candidate)))
                .unwrap_or_default();
            entries.push(WorkspaceEntry { id: id.to_owned(), name: free });
        }
        // The defaults are never dropped by the limit.
        let mut kept = 0;
        entries.retain(|e| {
            let keep = !e.removable() || kept < LIMIT - 2;
            kept += usize::from(e.removable());
            keep
        });
        self.store_workspaces(&entries);
        let active = self.active_workspace();
        if !entries.iter().any(|e| e.id == active) {
            self.set(ACTIVE_WORKSPACE, json!(WORK));
        }
        let active = self.active_workspace();
        let saved = self.get(WORKSPACE_TABS).and_then(Value::as_object).cloned().unwrap_or_default();
        let mut tabs = Map::new();
        for (id, value) in saved {
            if id == active || !entries.iter().any(|e| e.id == id) {
                continue;
            }
            let mut seen = std::collections::HashSet::new();
            let paths: Vec<&str> = value
                .get("RepositoryPaths")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|p| Path::new(p).is_absolute() && !p.contains('\0') && seen.insert(path_key(Path::new(p))))
                .take(TABS_LIMIT)
                .collect();
            let selected = value
                .get("SelectedRepositoryPath")
                .and_then(Value::as_str)
                .filter(|s| paths.iter().any(|p| path_key(Path::new(p)) == path_key(Path::new(s))));
            tabs.insert(id, json!({"RepositoryPaths": paths, "SelectedRepositoryPath": selected}));
        }
        self.set(WORKSPACE_TABS, Value::Object(tabs));
        let title = self.workspace_in_title();
        self.set(WORKSPACE_IN_TITLE, json!(title));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(settings: &Settings) -> Vec<String> {
        settings.workspaces().into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn a_new_profile_has_home_and_work_with_work_active() {
        let settings = Settings::default();
        assert_eq!(names(&settings), ["Home", "Work"]);
        assert_eq!(settings.active_workspace(), WORK);
        assert_eq!(settings.active_workspace_name(), "Work");
        assert!(!settings.workspace_in_title());
    }

    #[test]
    fn defaults_cannot_be_removed_but_can_be_renamed() {
        let mut settings = Settings::default();
        assert!(!settings.remove_workspace(WORK));
        assert!(!settings.remove_workspace(HOME));
        settings.rename_workspace(HOME, " Private / Evenings ").unwrap();
        assert_eq!(names(&settings), ["Private/Evenings", "Work"]);
        settings.normalize();
        assert_eq!(names(&settings), ["Private/Evenings", "Work"]);
        assert!(!settings.remove_workspace(HOME));
    }

    #[test]
    fn names_are_unique_and_folder_parts_are_never_empty() {
        let mut settings = Settings::default();
        let id = settings.add_workspace("New workspace").unwrap();
        let second = settings.add_workspace("New workspace").unwrap();
        assert_eq!(names(&settings), ["Home", "New workspace", "New workspace 2", "Work"]);
        assert_eq!(settings.rename_workspace(&id, "work"), Err(NameError::Taken));
        assert_eq!(settings.rename_workspace(&id, "Clients//Acme"), Err(NameError::Empty));
        assert_eq!(settings.rename_workspace(&id, "/Acme"), Err(NameError::Empty));
        assert_eq!(settings.rename_workspace(&id, "  "), Err(NameError::Empty));
        assert_eq!(settings.rename_workspace(&id, &"a".repeat(101)), Err(NameError::TooLong));
        settings.rename_workspace(&id, "Clients/Acme").unwrap();
        assert!(settings.remove_workspace(&second));
        assert_eq!(names(&settings), ["Clients/Acme", "Home", "Work"]);
    }

    #[test]
    fn switching_keeps_each_workspace_tabs_and_the_active_one_cannot_be_removed() {
        let mut settings = Settings::default();
        settings.set("RepositoryPaths", json!([r"C:\work\a", r"C:\work\b"]));
        settings.set("SelectedRepositoryPath", json!(r"C:\work\b"));
        assert!(settings.switch_workspace(HOME));
        assert_eq!(settings.repositories(), Vec::<std::path::PathBuf>::new());
        assert!(!settings.switch_workspace(HOME));
        settings.set("RepositoryPaths", json!([r"C:\home\c"]));
        settings.set("SelectedRepositoryPath", json!(r"C:\home\c"));
        let extra = settings.add_workspace("Side").unwrap();
        assert!(settings.switch_workspace(&extra));
        assert!(!settings.remove_workspace(&extra));
        assert!(settings.switch_workspace(WORK));
        assert_eq!(settings.repositories().len(), 2);
        assert_eq!(settings.get("SelectedRepositoryPath"), Some(&json!(r"C:\work\b")));
        assert!(settings.remove_workspace(&extra));
        assert!(settings.get(WORKSPACE_TABS).unwrap().get(&extra).is_none());
        // The saved tabs survive a reload.
        settings.normalize();
        assert!(settings.switch_workspace(HOME));
        assert_eq!(settings.repositories(), [std::path::PathBuf::from(r"C:\home\c")]);
    }

    #[test]
    fn broken_lists_are_repaired() {
        let mut settings = Settings::default();
        settings.set(
            WORKSPACES,
            json!([{"Id": "w1", "Name": "Work"}, {"Id": "w1", "Name": "Zed"}, {"Id": "w2", "Name": "a//b"}, 7]),
        );
        settings.set(ACTIVE_WORKSPACE, json!("missing"));
        settings.set(WORKSPACE_TABS, json!({"w1": {"RepositoryPaths": ["relative", r"C:\x", r"c:\X"]}, "gone": {}}));
        settings.normalize();
        assert_eq!(names(&settings), ["Home", "Work", "Work 2"]);
        assert_eq!(settings.active_workspace(), WORK);
        assert_eq!(settings.get(WORKSPACE_TABS), Some(&json!({"w1": {"RepositoryPaths": [r"C:\x"], "SelectedRepositoryPath": null}})));
    }
}
