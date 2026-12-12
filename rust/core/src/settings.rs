//! Compatible settings with independent Rust storage. Unknown baseline fields
//! are retained so importing settings cannot silently discard existing choices.
mod avatars;
mod lfs_checks;
mod network_buttons;
mod repository;
mod sidebar_sections;
mod workspaces;
pub use avatars::{AvatarPreferences, AvatarProvider, avatar_website};
pub use lfs_checks::{LFS_ALWAYS_SHOW, LfsCheckRecord, REPOSITORY_LFS_CHECKS};
pub use network_buttons::REPOSITORY_NETWORK_BUTTONS;
pub use repository::{AVATAR_SITE, OVERRIDABLE, REPOSITORY_SETTINGS};
pub use sidebar_sections::SIDEBAR_SECTIONS;
pub use workspaces::{NameError as WorkspaceNameError, WorkspaceEntry, clean_name as clean_workspace_name, HOME as HOME_WORKSPACE, WORK as WORK_WORKSPACE, WORKSPACE_IN_TITLE, WORKSPACES, ACTIVE_WORKSPACE};
use crate::updates::{Channel, PRODUCT};
use serde_json::{Map, Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use thiserror::Error;

/// Room for [`NETWORK_ACTIONS_LIMIT`] saved network forms with long paths and the rest.
const MAX_BYTES: u64 = 512 * 1024;
/// Saved Fetch, Pull and Push options kept, newest first: four actions for 100 repositories.
pub const NETWORK_ACTIONS_LIMIT: usize = 400;
/// The most repository tabs open at once; the saved tab list keeps no more.
pub const MAX_TABS: usize = 20;
pub const NETWORK_BUTTONS: &str = "NetworkButtons";
pub const SYNC_BUTTON: &str = "Sync";
pub const SEPARATE_BUTTONS: &str = "Separate";
/// Set once the one-time switch to the Sync button has happened.
pub const SYNC_MIGRATION: &str = "SyncButtonMigration";
/// How Local Changes lays out its file panes: one of [`COMMIT_FILE_VIEWS`], the first by default.
pub const COMMIT_FILE_VIEW: &str = "CommitFileView";
pub const COMMIT_FILE_VIEWS: [&str; 3] = ["List", "Tree", "Combined"];
/// The recent-messages list's "Show from all repositories" checkbox; off by default.
pub const COMMIT_RECENT_ALL_REPOSITORIES: &str = "CommitRecentAllRepositories";
/// Settings → Local Changes: keep text typed and then cleared as a "Not committed" recent
/// message; off by default.
pub const COMMIT_KEEP_TYPED: &str = "CommitKeepTypedMessages";
/// Settings → Network: what a Pull form starts with in a repository with no saved choice.
/// [`PULL_MERGE`] or rebase (the default).
pub const PULL_STRATEGY: &str = "PullStrategy";
pub const PULL_MERGE: &str = "Merge";
/// Settings → Network: whether Pull stashes local changes automatically by default; on.
pub const PULL_AUTO_STASH: &str = "PullAutoStash";
/// Settings → Network: whether Push sends all tags by default; off.
pub const PUSH_ALL_TAGS: &str = "PushAllTags";
/// Automatic fetch interval for new profiles, in seconds.
pub const AUTO_FETCH_DEFAULT_SECONDS: u64 = 300;
/// Bumped when the default cadence changes. Revision 2 moved the untouched 60 s default to
/// 300 s once; the Settings page writes the current revision with every chosen interval.
pub const AUTO_FETCH_CADENCE_REVISION: i64 = 2;

#[derive(Clone, Debug)]
pub struct Settings {
    values: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut result = Self { values: Map::new() };
        result.normalize();
        result
    }
}

impl Settings {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }
    pub fn set(&mut self, name: impl Into<String>, value: Value) {
        self.values.insert(name.into(), value);
    }
    pub fn channel(&self) -> Channel {
        if self.get("UpdateChannel").and_then(Value::as_str) == Some("win-rust-stable") {
            Channel::Stable
        } else {
            Channel::Beta
        }
    }
    pub fn set_channel(&mut self, channel: Channel) {
        self.set("UpdateChannel", json!(channel.id()));
    }
    /// A new profile (no settings file yet) starts on the channel of the package that
    /// installed Shovel (`installed`), so the Stable installer starts on Stable. An existing
    /// profile keeps its saved channel, or Beta ([`Self::normalize`]) if it never chose one.
    pub fn settle_channel(&mut self, new_profile: bool, installed: Option<Channel>) {
        if new_profile && let Some(channel) = installed {
            self.set_channel(channel);
        }
    }
    pub fn ui_scale(&self) -> f64 {
        self.get("UiScale").and_then(Value::as_f64).unwrap_or(1.0)
    }
    pub fn commit_in_workspace(&self) -> bool {
        self.get("CommitInWorkspace").and_then(Value::as_bool) == Some(true)
    }
    /// Settings → Git → Network buttons: one Sync button (the default) or separate Pull and Push.
    pub fn sync_button(&self) -> bool {
        self.get(NETWORK_BUTTONS).and_then(Value::as_str) != Some(SEPARATE_BUTTONS)
    }
    pub fn commit_file_view(&self) -> &str {
        self.get(COMMIT_FILE_VIEW).and_then(Value::as_str).unwrap_or(COMMIT_FILE_VIEWS[0])
    }
    pub fn commit_recent_all_repositories(&self) -> bool {
        self.get(COMMIT_RECENT_ALL_REPOSITORIES).and_then(Value::as_bool) == Some(true)
    }
    pub fn commit_keep_typed(&self) -> bool {
        self.get(COMMIT_KEEP_TYPED).and_then(Value::as_bool) == Some(true)
    }
    /// The app-wide Pull default: merge instead of rebase.
    pub fn pull_merge(&self) -> bool {
        self.get(PULL_STRATEGY).and_then(Value::as_str) == Some(PULL_MERGE)
    }
    pub fn pull_auto_stash(&self) -> bool {
        self.get(PULL_AUTO_STASH).and_then(Value::as_bool) != Some(false)
    }
    pub fn push_all_tags(&self) -> bool {
        self.get(PUSH_ALL_TAGS).and_then(Value::as_bool) == Some(true)
    }
    pub fn repositories(&self) -> Vec<PathBuf> {
        self.get("RepositoryPaths")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(PathBuf::from)
            .collect()
    }

    pub fn normalize(&mut self) {
        AvatarPreferences::normalize(self);
        self.set("SchemaVersion", json!(6));
        self.set("RustProfileVersion", json!(1));
        self.set("Product", json!(PRODUCT));
        let channel = self.channel();
        self.set_channel(channel);
        for (name, fallback, min, max) in [
            ("UiScale", 1., 0.7, 2.),
            ("DiffFontSize", 12., 9., 24.),
            ("WindowWidth", 1200., 900., 3840.),
            ("WindowHeight", 800., 620., 2160.),
            ("SidebarWidth", 210., 160., f64::MAX),
            ("DetailsHeight", 260., 80., 3000.),
            ("HistoryFilesWidth", 340., 160., 3000.),
        ] {
            let mut value = self
                .get(name)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(fallback)
                .clamp(min, max);
            if name == "UiScale" {
                // Scale is chosen in 1% steps.
                value = (value * 100.).round() / 100.;
            }
            self.set(name, json!(value));
        }
        for (name, fallback) in [
            ("HistoryRefsOnRight", false),
            ("CommitInWorkspace", false),
            ("DiffSideBySide", false),
            ("CheckUpdatesPeriodically", true),
            ("AutoFetchEnabled", true),
            ("IsMaximized", false),
        ] {
            let value = self.get(name).and_then(Value::as_bool).unwrap_or(fallback);
            self.set(name, json!(value));
        }
        let revision = self
            .get("AutoFetchCadenceRevision")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let default = AUTO_FETCH_DEFAULT_SECONDS as i64;
        let seconds = self
            .get("AutoFetchIntervalSeconds")
            .and_then(Value::as_i64)
            .unwrap_or(default);
        // Older defaults (10 s before revision 1, 60 s before revision 2) were never a choice
        // the profile could record apart from the default, so they move to the new one once.
        let seconds = match (revision, seconds) {
            (0, 10) | (0 | 1, 60) => default,
            _ => seconds.clamp(10, 3600),
        };
        self.set("AutoFetchIntervalSeconds", json!(seconds));
        self.set("AutoFetchCadenceRevision", json!(AUTO_FETCH_CADENCE_REVISION));
        // The release that added Sync switched every profile to it once. The marker keeps a
        // later "Separate Pull and Push" choice from ever being reset.
        if self.get(SYNC_MIGRATION).and_then(Value::as_u64) != Some(1) {
            self.set(NETWORK_BUTTONS, json!(SYNC_BUTTON));
            self.set(SYNC_MIGRATION, json!(1));
        }
        if !matches!(
            self.get(NETWORK_BUTTONS).and_then(Value::as_str),
            Some(SYNC_BUTTON | SEPARATE_BUTTONS)
        ) {
            self.set(NETWORK_BUTTONS, json!(SYNC_BUTTON));
        }
        if !COMMIT_FILE_VIEWS.contains(&self.commit_file_view()) {
            self.set(COMMIT_FILE_VIEW, json!(COMMIT_FILE_VIEWS[0]));
        }
        let appearance = self
            .get("Appearance")
            .and_then(Value::as_u64)
            .filter(|n| *n <= 1)
            .unwrap_or(0);
        self.set("Appearance", json!(appearance));
        let selected = self
            .get("SelectedRepositoryPath")
            .and_then(Value::as_str)
            .map(|p| crate::case::path_key(Path::new(p)));
        let mut selected_path = None;
        let mut paths = Vec::<String>::new();
        let mut retained = std::collections::HashSet::new();
        for path in self
            .get("RepositoryPaths")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !Path::new(path).is_absolute() || path.contains('\0') {
                continue;
            }
            let key = crate::case::path_key(Path::new(path));
            let active = selected.as_ref() == Some(&key);
            if (paths.len() == MAX_TABS && !active) || !retained.insert(key) {
                continue;
            }
            if active {
                selected_path = Some(path.to_owned());
                if paths.len() == MAX_TABS {
                    paths.pop();
                }
            }
            paths.push(path.to_owned());
            if paths.len() == MAX_TABS && (selected.is_none() || selected_path.is_some()) {
                break;
            }
        }
        self.set("RepositoryPaths", json!(paths));
        if let Some(path) = selected_path {
            self.set("SelectedRepositoryPath", json!(path));
        }
        for (name, max) in [
            ("NetworkActions", NETWORK_ACTIONS_LIMIT),
            ("WindowLayouts", 32),
            ("RepositoryIdentities", 20),
            ("RepositoryPreferences", 20),
        ] {
            let items = self
                .get(name)
                .and_then(Value::as_array)
                .map(|v| v.iter().take(max).cloned().collect::<Vec<_>>())
                .unwrap_or_default();
            self.set(name, json!(items));
        }
        self.normalize_sidebar_sections();
        self.normalize_repository_network_buttons();
        self.normalize_repository_settings();
        self.normalize_lfs_checks();
        self.normalize_workspaces();
    }

    fn decode(bytes: &[u8]) -> Result<Self, SettingsError> {
        let value: Value = serde_json::from_slice(bytes).map_err(|_| SettingsError::Invalid)?;
        let values = value.as_object().cloned().ok_or(SettingsError::Invalid)?;
        let schema = values
            .get("SchemaVersion")
            .and_then(Value::as_u64)
            .ok_or(SettingsError::Invalid)?;
        if schema > 6 {
            return Err(SettingsError::NewerSchema);
        }
        if schema == 0 {
            return Err(SettingsError::Invalid);
        }
        if values.get("Product").and_then(Value::as_str) != Some(PRODUCT)
            || values.get("RustProfileVersion").and_then(Value::as_u64) != Some(1)
        {
            return Err(SettingsError::Invalid);
        }
        let mut settings = Self { values };
        settings.normalize();
        Ok(settings)
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("settings are invalid or unsupported; the original file was preserved")]
    Invalid,
    #[error("settings were written by a newer application; the original file was preserved")]
    NewerSchema,
    #[error("settings changed in another process; current bytes were preserved")]
    Changed,
    #[error("settings exceed the supported size")]
    TooLarge,
    #[error("settings cannot be saved until a valid profile has been loaded")]
    ReadOnly,
    #[error("settings could not be read or written")]
    Io(#[from] std::io::Error),
}

pub struct SettingsStore {
    directory: PathBuf,
    expected: Option<Vec<u8>>,
    writable: bool,
}

impl SettingsStore {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            expected: None,
            writable: false,
        }
    }
    pub fn path(&self) -> PathBuf {
        self.directory.join("settings.json")
    }
    /// Whether the last [`Self::load`] found a settings file, so the profile is not new.
    pub fn existed(&self) -> bool {
        self.expected.is_some()
    }
    pub fn load(&mut self) -> Result<Settings, SettingsError> {
        self.writable = false;
        self.expected = read_bounded(&self.path())?;
        let settings = match self.expected.as_deref() {
            Some(bytes) => Settings::decode(bytes)?,
            None => Settings::default(),
        };
        self.writable = true;
        Ok(settings)
    }
    pub fn save(&mut self, settings: &Settings) -> Result<(), SettingsError> {
        if !self.writable {
            return Err(SettingsError::ReadOnly);
        }
        let mut normalized = settings.clone();
        normalized.normalize();
        let bytes =
            serde_json::to_vec_pretty(&normalized.values).map_err(|_| SettingsError::Invalid)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(SettingsError::TooLarge);
        }
        fs::create_dir_all(&self.directory)?;
        // Serialize cooperating writers. A failed lock never overwrites data.
        let mut lock_options = OpenOptions::new();
        lock_options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            lock_options.share_mode(0);
        }
        let _lock = lock_options.open(self.directory.join("settings-writer.lock"))?;
        if read_bounded(&self.path())? != self.expected {
            return Err(SettingsError::Changed);
        }
        let mut temporary = tempfile::NamedTempFile::new_in(&self.directory)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        if read_bounded(&self.path())? != self.expected {
            return Err(SettingsError::Changed);
        }
        if self.expected.is_none() {
            temporary
                .persist_noclobber(self.path())
                .map_err(|e| SettingsError::Io(e.error))?;
        } else {
            // Close the temporary file handle before ReplaceFileW; its open
            // sharing flags need not grant Windows rename/delete permission.
            let temporary = temporary.into_temp_path();
            replace_with_backup(&temporary, &self.path())?;
        }
        self.expected = Some(bytes);
        Ok(())
    }
}

fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>, SettingsError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if file.metadata()?.len() > MAX_BYTES {
        return Err(SettingsError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SettingsError::TooLarge);
    }
    Ok(Some(bytes))
}

#[cfg(windows)]
fn replace_with_backup(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<u16>>()
    };
    let source = wide(source);
    let backup = wide(&destination.with_extension("json.bak"));
    let destination = wide(destination);
    // SAFETY: each immutable UTF-16 input is NUL-terminated and lives through
    // the call; no optional exclusion or reserved data pointers are supplied.
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::ReplaceFileW(
            destination.as_ptr(),
            source.as_ptr(),
            backup.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_with_backup(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::copy(destination, destination.with_extension("json.bak"))?;
    fs::rename(source, destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_profile_roundtrips_known_and_unknown_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().into());
        let mut settings = store.load().unwrap();
        settings.set("UiScale", json!(1.25));
        settings.set("ExternalMergeTool", json!({"Mode": 2, "CustomCommand": "tool $MERGED"}));
        settings.set("UnknownFuturePreference", json!("retained"));
        store.save(&settings).unwrap();
        let actual = SettingsStore::new(temp.path().into()).load().unwrap();
        assert_eq!(actual.ui_scale(), 1.25);
        assert_eq!(actual.get("ExternalMergeTool"), settings.get("ExternalMergeTool"));
        assert_eq!(actual.get("UnknownFuturePreference"), Some(&json!("retained")));
    }
    #[test]
    fn preserves_bad_or_newer_profiles_and_refuses_saves() {
        for bytes in [
            &b"broken"[..],
            &br#"{"SchemaVersion":7}"#[..],
            &br#"{"SchemaVersion":6,"Product":"Shovel"}"#[..],
        ] {
            let temp = tempfile::tempdir().unwrap();
            let mut store = SettingsStore::new(temp.path().into());
            fs::write(store.path(), bytes).unwrap();
            assert!(store.load().is_err());
            assert!(matches!(
                store.save(&Settings::default()),
                Err(SettingsError::ReadOnly)
            ));
            assert_eq!(fs::read(store.path()).unwrap(), bytes);
        }
    }
    #[test]
    fn competing_writer_preserved_and_successful_save_keeps_backup() {
        let temp = tempfile::tempdir().unwrap();
        let mut first = SettingsStore::new(temp.path().into());
        let mut settings = first.load().unwrap();
        first.save(&settings).unwrap();
        let original = fs::read(first.path()).unwrap();
        let mut second = SettingsStore::new(temp.path().into());
        let other = second.load().unwrap();
        settings.set("UiScale", json!(1.4));
        first.save(&settings).unwrap();
        assert_eq!(
            fs::read(first.path().with_extension("json.bak")).unwrap(),
            original
        );
        assert!(matches!(second.save(&other), Err(SettingsError::Changed)));
        assert_eq!(
            SettingsStore::new(temp.path().into())
                .load()
                .unwrap()
                .ui_scale(),
            1.4
        );
    }
    #[test]
    fn explicit_fetch_interval_survives_and_unknown_channels_fall_back_to_beta() {
        let mut settings = Settings::default();
        settings.set("AutoFetchIntervalSeconds", json!(10));
        settings.normalize();
        assert_eq!(settings.get("AutoFetchIntervalSeconds"), Some(&json!(10)));
        // An explicit 60 s saved at the current revision is kept.
        settings.set("AutoFetchIntervalSeconds", json!(60));
        settings.normalize();
        assert_eq!(settings.get("AutoFetchIntervalSeconds"), Some(&json!(60)));
        settings.set("UpdateChannel", json!("win-stable"));
        settings.normalize();
        assert_eq!(settings.channel(), Channel::Beta);
        settings.set_channel(Channel::Stable);
        settings.normalize();
        assert_eq!(settings.channel(), Channel::Stable);
    }
    #[test]
    fn a_new_profile_takes_the_installed_channel_and_an_existing_one_keeps_its_own() {
        let settle = |saved: &[u8], new_profile, installed| {
            let mut settings = Settings::decode(saved).unwrap();
            settings.settle_channel(new_profile, installed);
            settings.channel()
        };
        let fresh = serde_json::to_vec(&Settings::default().values).unwrap();
        assert_eq!(settle(&fresh, true, Some(Channel::Stable)), Channel::Stable);
        assert_eq!(settle(&fresh, true, None), Channel::Beta);
        // An existing profile that never chose stays on Beta, whichever package runs it.
        let mut old = Settings::default().values;
        old.remove("UpdateChannel");
        let old = serde_json::to_vec(&old).unwrap();
        assert_eq!(settle(&old, false, Some(Channel::Stable)), Channel::Beta);
        let mut stable = Settings::default();
        stable.set_channel(Channel::Stable);
        let stable = serde_json::to_vec(&stable.values).unwrap();
        assert_eq!(settle(&stable, false, Some(Channel::Beta)), Channel::Stable);
    }
    #[test]
    fn untouched_fetch_interval_moves_to_five_minutes_once() {
        assert_eq!(Settings::default().get("AutoFetchIntervalSeconds"), Some(&json!(300)));
        for (revision, before, after) in [(1, 60, 300), (0, 10, 300), (0, 60, 300), (1, 120, 120)] {
            let mut settings = Settings::default();
            settings.set("AutoFetchCadenceRevision", json!(revision));
            settings.set("AutoFetchIntervalSeconds", json!(before));
            settings.normalize();
            assert_eq!(settings.get("AutoFetchIntervalSeconds"), Some(&json!(after)));
            // The marker makes the move one-time: a later 60 s choice stays.
            settings.set("AutoFetchIntervalSeconds", json!(60));
            settings.normalize();
            assert_eq!(settings.get("AutoFetchIntervalSeconds"), Some(&json!(60)));
        }
    }
    #[test]
    fn sync_button_is_the_default_and_the_one_time_switch_never_repeats() {
        assert!(Settings::default().sync_button());
        // A Beta profile from before Sync, with Separate saved by any earlier means, switches once.
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().into());
        fs::write(
            store.path(),
            format!(
                r#"{{"SchemaVersion":6,"Product":"{PRODUCT}","RustProfileVersion":1,"NetworkButtons":"Separate"}}"#
            ),
        )
        .unwrap();
        let mut settings = store.load().unwrap();
        assert!(settings.sync_button());
        assert_eq!(settings.get(SYNC_MIGRATION), Some(&json!(1)));
        // The user then picks Separate; no later load or save brings Sync back.
        settings.set(NETWORK_BUTTONS, json!(SEPARATE_BUTTONS));
        store.save(&settings).unwrap();
        for _ in 0..2 {
            let mut store = SettingsStore::new(temp.path().into());
            let reloaded = store.load().unwrap();
            assert!(!reloaded.sync_button());
            store.save(&reloaded).unwrap();
        }
        settings.set(NETWORK_BUTTONS, json!("Unknown"));
        settings.normalize();
        assert!(settings.sync_button());
    }
    #[test]
    fn repository_network_buttons_override_the_default_survive_a_reload_and_stay_bounded() {
        let (one, two) = (Path::new(r"C:\repos\one"), Path::new(r"C:\repos\two"));
        let mut settings = Settings::default();
        assert_eq!(settings.repository_sync_button(one), None);
        assert!(settings.sync_button_for(Some(one)) && settings.sync_button_for(None));
        settings.set_repository_sync_button(one, Some(false));
        settings.set_repository_sync_button(two, Some(true));
        settings.set(NETWORK_BUTTONS, json!(SEPARATE_BUTTONS));
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().into());
        store.load().unwrap();
        store.save(&settings).unwrap();
        let mut reloaded = SettingsStore::new(temp.path().into()).load().unwrap();
        // Keyed by repository, ignoring path case; others follow the Settings default.
        assert_eq!(reloaded.repository_sync_button(Path::new(r"c:\REPOS\ONE")), Some(false));
        assert!(reloaded.sync_button_for(Some(two)));
        assert!(!reloaded.sync_button_for(Some(Path::new(r"C:\repos\three"))));
        // Back to the default: the entry goes.
        reloaded.set_repository_sync_button(two, None);
        assert_eq!(reloaded.repository_sync_button(two), None);
        assert!(!reloaded.sync_button_for(Some(two)));
        // Bounded and well-formed: the oldest repositories give way, bad entries are dropped.
        for n in 0..30 {
            reloaded.set_repository_sync_button(&PathBuf::from(format!(r"C:\r{n}")), Some(n % 2 == 0));
        }
        let mut entries = reloaded.get(REPOSITORY_NETWORK_BUTTONS).and_then(Value::as_array).cloned().unwrap();
        entries.push(json!({"Repository": r"C:\bad", "Buttons": "Sideways"}));
        reloaded.set(REPOSITORY_NETWORK_BUTTONS, json!(entries));
        reloaded.normalize();
        let entries = reloaded.get(REPOSITORY_NETWORK_BUTTONS).and_then(Value::as_array).unwrap();
        assert_eq!(entries.len(), 20);
        assert_eq!(reloaded.repository_sync_button(one), None);
        assert_eq!(reloaded.repository_sync_button(Path::new(r"C:\r28")), Some(true));
        assert_eq!(reloaded.repository_sync_button(Path::new(r"C:\bad")), None);
    }
    #[test]
    fn saved_network_options_for_many_repositories_survive_a_reload() {
        // Long paths and every field, newest first, one more than the limit.
        let entry = |n: usize| {
            json!({
                "Path": format!(r"C:\Users\someone\Documents\Source\Clients\Projects\{n:04}\repository-with-a-long-name"),
                "Action": 2 + n % 3, "Branch": "feature/long-branch-name", "SourceBranch": "feature/long-branch-name",
                "Remote": "origin", "RemoteBranch": "feature/long-branch-name", "Strategy": 0, "AutoStash": true,
                "AllRemotes": false, "AllTags": false, "SetUpstream": false, "ExplicitTarget": true,
            })
        };
        let mut settings = Settings::default();
        settings.set("NetworkActions", json!((0..=NETWORK_ACTIONS_LIMIT).map(entry).collect::<Vec<_>>()));
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().into());
        store.load().unwrap();
        store.save(&settings).unwrap();
        let reloaded = SettingsStore::new(temp.path().into()).load().unwrap();
        let entries = reloaded.get("NetworkActions").and_then(Value::as_array).unwrap();
        assert_eq!(entries.len(), NETWORK_ACTIONS_LIMIT);
        assert_eq!((&entries[0], entries.last().unwrap()), (&entry(0), &entry(NETWORK_ACTIONS_LIMIT - 1)));
    }
    #[test]
    fn commit_file_view_defaults_to_the_list_and_survives_a_reload() {
        assert_eq!(Settings::default().commit_file_view(), "List");
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().into());
        let mut settings = store.load().unwrap();
        settings.set(COMMIT_FILE_VIEW, json!("Tree"));
        store.save(&settings).unwrap();
        let mut reloaded = SettingsStore::new(temp.path().into()).load().unwrap();
        assert_eq!(reloaded.commit_file_view(), "Tree");
        reloaded.set(COMMIT_FILE_VIEW, json!("Sideways"));
        reloaded.normalize();
        assert_eq!(reloaded.commit_file_view(), "List");
    }
    #[test]
    fn sidebar_sections_start_collapsed_and_keep_each_repository_choice() {
        let (one, two) = (Path::new(r"C:\repos\one"), Path::new(r"C:\repos\two"));
        let open = |s: &Settings, repo, section| s.sidebar_section_open(repo, section);
        let mut settings = Settings::default();
        for (section, expected) in [
            ("Branches", true),
            ("Stashes", true),
            ("Remotes/origin", true),
            ("Remotes", false),
            ("Tags", false),
            ("Submodules", false),
            ("Worktrees", false),
        ] {
            assert_eq!(open(&settings, one, section), expected, "{section}");
        }
        settings.set_sidebar_section_open(one, "Tags", true);
        settings.set_sidebar_section_open(one, "Branches", false);
        // Older profiles listed collapsed sections; they move into the new entries once.
        settings.set("CollapsedSidebarGroups", json!([r"C:\repos\two|Stashes"]));
        let temp = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::new(temp.path().into());
        store.load().unwrap();
        store.save(&settings).unwrap();
        let mut reloaded = SettingsStore::new(temp.path().into()).load().unwrap();
        assert!(reloaded.get("CollapsedSidebarGroups").is_none());
        // Keyed by repository, ignoring path case.
        assert!(open(&reloaded, Path::new(r"c:\REPOS\one"), "Tags"));
        assert!(!open(&reloaded, one, "Branches"));
        assert!(!open(&reloaded, two, "Stashes"));
        assert!(!open(&reloaded, two, "Tags") && open(&reloaded, two, "Branches"));
        // Bounded: the oldest repositories and sections give way.
        for n in 0..40 {
            reloaded.set_sidebar_section_open(two, &format!("Remotes/r{n:02}"), false);
            reloaded.set_sidebar_section_open(&PathBuf::from(format!(r"C:\r{n}")), "Tags", true);
        }
        reloaded.normalize();
        let entries = reloaded.get(SIDEBAR_SECTIONS).and_then(Value::as_array).unwrap();
        assert_eq!(entries.len(), 20);
        assert!(!open(&reloaded, one, "Tags") && open(&reloaded, Path::new(r"C:\r39"), "Tags"));
        assert!(entries.iter().all(|e| e["Sections"].as_object().unwrap().len() <= 16));
    }
}
