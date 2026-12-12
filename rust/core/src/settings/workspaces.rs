//! Workspaces: named sets of open repository tabs, switched from the toolbar. The active
//! workspace's tabs stay in `RepositoryPaths` and `SelectedRepositoryPath`, so everything
//! else that reads the open tabs is unchanged; the others wait in [`WORKSPACE_TABS`].
//! A `/` in a name puts the workspace in a folder ("Clients/Acme").
use super::Settings;
use crate::case::path_key;
use serde_json::{Map, Value, json};
use std::path::Path;

/// `[{"Id": id, "Name": name}]` in the user's order. A profile without the key gets
/// [`WORK`] and [`HOME`] once; after that the list is the user's, never fewer than one.
pub const WORKSPACES: &str = "Workspaces";
/// The id of the active workspace; [`WORK`] in a new profile.
pub const ACTIVE_WORKSPACE: &str = "ActiveWorkspace";
/// `{id: {"RepositoryPaths": [...], "SelectedRepositoryPath": path}}` for the workspaces
/// that are not active.
pub const WORKSPACE_TABS: &str = "WorkspaceTabs";
/// Whether the title bar shows the active workspace's name; off by default.
pub const WORKSPACE_IN_TITLE: &str = "WorkspaceInTitleBar";
/// The ids of the two workspaces a new profile starts with. They are ordinary workspaces:
/// renamed, moved and removed like any other.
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
    /// Every workspace, in the user's order.
    pub fn workspaces(&self) -> Vec<WorkspaceEntry> {
        self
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
            .collect()
    }

    pub fn active_workspace(&self) -> String {
        self.get(ACTIVE_WORKSPACE).and_then(Value::as_str).unwrap_or(WORK).to_owned()
    }

    /// How many repository tabs workspace `id` keeps (its open tabs when it is active).
    pub fn workspace_tab_count(&self, id: &str) -> usize {
        let tabs = if self.active_workspace() == id {
            self.get("RepositoryPaths")
        } else {
            self.get(WORKSPACE_TABS).and_then(|tabs| tabs.get(id)).and_then(|tabs| tabs.get("RepositoryPaths"))
        };
        tabs.and_then(Value::as_array).map_or(0, Vec::len)
    }

    /// The workspace that takes over when `id` is removed: the next one in the list, else
    /// the previous. `None` when `id` is the only one (or unknown), so it cannot be removed.
    pub fn workspace_after_removal(&self, id: &str) -> Option<String> {
        let entries = self.workspaces();
        let index = entries.iter().position(|e| e.id == id)?;
        entries.get(index + 1).or_else(|| index.checked_sub(1).and_then(|i| entries.get(i))).map(|e| e.id.clone())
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

    /// Moves workspace `id` so it sits at `index` of the list (clamped). Returns whether
    /// the order changed.
    pub fn move_workspace(&mut self, id: &str, index: usize) -> bool {
        let mut entries = self.workspaces();
        let Some(from) = entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let to = index.min(entries.len() - 1);
        if from == to {
            return false;
        }
        let entry = entries.remove(from);
        entries.insert(to, entry);
        self.store_workspaces(&entries);
        true
    }

    /// Removes a workspace with its saved tabs. The last workspace and the active one are
    /// refused: switch away first (to [`Settings::workspace_after_removal`]). Returns whether
    /// it was removed.
    pub fn remove_workspace(&mut self, id: &str) -> bool {
        let mut entries = self.workspaces();
        let Some(index) = entries.iter().position(|e| e.id == id) else {
            return false;
        };
        if entries.len() < 2 || self.active_workspace() == id {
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

    /// Keeps the list valid: unique ids and names, at most [`LIMIT`] workspaces in the
    /// user's order, an existing active one, and bounded saved tabs. [`WORK`] and [`HOME`]
    /// are added only to a profile that has no workspace yet (first run, or a list with
    /// nothing usable left), never to the user's own list.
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
        entries.truncate(LIMIT);
        if entries.is_empty() {
            entries = [(WORK, "Work"), (HOME, "Home")]
                .map(|(id, name)| WorkspaceEntry { id: id.to_owned(), name: name.to_owned() })
                .into();
        }
        self.store_workspaces(&entries);
        let active = self.active_workspace();
        if !entries.iter().any(|e| e.id == active) {
            self.set(ACTIVE_WORKSPACE, json!(entries[0].id));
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
    fn a_new_profile_has_work_then_home_with_work_active() {
        let settings = Settings::default();
        assert_eq!(names(&settings), ["Work", "Home"]);
        assert_eq!(settings.active_workspace(), WORK);
        assert_eq!(settings.active_workspace_name(), "Work");
        assert!(!settings.workspace_in_title());
    }

    #[test]
    fn any_workspace_can_go_but_the_last_one_stays_and_defaults_never_come_back() {
        let mut settings = Settings::default();
        let side = settings.add_workspace("Side").unwrap();
        assert!(settings.remove_workspace(HOME));
        assert!(!settings.remove_workspace(WORK), "the active one needs a switch first");
        assert_eq!(settings.workspace_after_removal(WORK).as_deref(), Some(side.as_str()));
        assert!(settings.switch_workspace(&side));
        assert!(settings.remove_workspace(WORK));
        assert_eq!(names(&settings), ["Side"]);
        assert_eq!(settings.workspace_after_removal(&side), None);
        assert!(!settings.remove_workspace(&side), "one workspace always stays");
        // A restart (or an update) keeps the user's list as it is.
        settings.normalize();
        assert_eq!(names(&settings), ["Side"]);
        assert_eq!(settings.active_workspace(), side);
        settings.rename_workspace(&side, "Work").unwrap();
        settings.add_workspace("Home").unwrap();
        settings.normalize();
        assert_eq!(names(&settings), ["Work", "Home"]);
        assert_eq!(settings.active_workspace(), side);
    }

    #[test]
    fn the_list_keeps_the_users_order() {
        let mut settings = Settings::default();
        let a = settings.add_workspace("Clients/Acme").unwrap();
        settings.add_workspace("Alpha").unwrap();
        assert_eq!(names(&settings), ["Work", "Home", "Clients/Acme", "Alpha"]);
        assert!(settings.move_workspace(&a, 0));
        assert!(!settings.move_workspace(&a, 0));
        assert!(settings.move_workspace(WORK, 99));
        assert_eq!(names(&settings), ["Clients/Acme", "Home", "Alpha", "Work"]);
        settings.normalize();
        assert_eq!(names(&settings), ["Clients/Acme", "Home", "Alpha", "Work"]);
        assert_eq!(settings.workspace_after_removal(WORK).as_deref(), Some("w2"));
    }

    #[test]
    fn names_are_unique_and_folder_parts_are_never_empty() {
        let mut settings = Settings::default();
        let id = settings.add_workspace("New workspace").unwrap();
        let second = settings.add_workspace("New workspace").unwrap();
        assert_eq!(names(&settings), ["Work", "Home", "New workspace", "New workspace 2"]);
        assert_eq!(settings.rename_workspace(&id, "work"), Err(NameError::Taken));
        assert_eq!(settings.rename_workspace(&id, "Clients//Acme"), Err(NameError::Empty));
        assert_eq!(settings.rename_workspace(&id, "/Acme"), Err(NameError::Empty));
        assert_eq!(settings.rename_workspace(&id, "  "), Err(NameError::Empty));
        assert_eq!(settings.rename_workspace(&id, &"a".repeat(101)), Err(NameError::TooLong));
        settings.rename_workspace(&id, " Clients / Acme ").unwrap();
        assert!(settings.remove_workspace(&second));
        assert_eq!(names(&settings), ["Work", "Home", "Clients/Acme"]);
    }

    #[test]
    fn switching_keeps_each_workspace_tabs_and_the_active_one_cannot_be_removed() {
        let mut settings = Settings::default();
        settings.set("RepositoryPaths", json!([r"C:\work\a", r"C:\work\b"]));
        settings.set("SelectedRepositoryPath", json!(r"C:\work\b"));
        assert!(settings.switch_workspace(HOME));
        assert_eq!(settings.repositories(), Vec::<std::path::PathBuf>::new());
        assert_eq!(settings.workspace_tab_count(WORK), 2);
        assert_eq!(settings.workspace_tab_count(HOME), 0);
        assert!(!settings.switch_workspace(HOME));
        settings.set("RepositoryPaths", json!([r"C:\home\c"]));
        settings.set("SelectedRepositoryPath", json!(r"C:\home\c"));
        assert_eq!(settings.workspace_tab_count(HOME), 1);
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
    fn broken_lists_are_repaired_without_adding_defaults() {
        let mut settings = Settings::default();
        settings.set(
            WORKSPACES,
            json!([{"Id": "w1", "Name": "Zed"}, {"Id": "w1", "Name": "Other"}, {"Id": "w2", "Name": "a//b"}, {"Id": "w3", "Name": "zed"}, 7]),
        );
        settings.set(ACTIVE_WORKSPACE, json!("missing"));
        settings.set(WORKSPACE_TABS, json!({"w1": {"RepositoryPaths": ["relative", r"C:\x", r"c:\X"]}, "gone": {}}));
        settings.normalize();
        assert_eq!(names(&settings), ["Zed"]);
        assert_eq!(settings.active_workspace(), "w1");
        assert_eq!(settings.get(WORKSPACE_TABS), Some(&json!({})));
        // Nothing usable left: the first-run pair comes back so there is always one.
        settings.set(WORKSPACES, json!([{"Id": "", "Name": "x"}]));
        settings.normalize();
        assert_eq!(names(&settings), ["Work", "Home"]);
        assert_eq!(settings.active_workspace(), WORK);
    }

    #[test]
    fn saved_tabs_are_bounded() {
        let mut settings = Settings::default();
        settings.set(WORKSPACE_TABS, json!({"home": {"RepositoryPaths": ["relative", r"C:\x", r"c:\X"], "SelectedRepositoryPath": r"C:\y"}, "gone": {}}));
        settings.normalize();
        assert_eq!(settings.get(WORKSPACE_TABS), Some(&json!({"home": {"RepositoryPaths": [r"C:\x"], "SelectedRepositoryPath": null}})));
    }
}
