//! The last Git LFS store check of each repository, so the check runs about once a day and
//! the toolbar shows its result at once on the next start. Sizes only: no paths of objects.
use super::Settings;
use crate::case::path_key;
use serde_json::{Value, json};
use std::path::Path;

/// `[{"Repository": path, "Checked": unix seconds, "OnDisk": bytes, "Reclaimable": bytes,
/// "Objects": count}]`, the most recently checked last. `OnDisk` 0: no local LFS objects.
pub const REPOSITORY_LFS_CHECKS: &str = "RepositoryLfsChecks";
/// Settings → Git → "Always show LFS status"; off by default.
pub const LFS_ALWAYS_SHOW: &str = "LfsAlwaysShowStatus";
const REPOSITORIES: usize = 20;

/// One repository's last check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LfsCheckRecord {
    /// When it ran, in seconds since 1970.
    pub checked: i64,
    pub on_disk: u64,
    pub reclaimable: u64,
    pub objects: u64,
}

fn entry(value: &Value) -> Option<(&str, LfsCheckRecord)> {
    let record = LfsCheckRecord {
        checked: value.get("Checked")?.as_i64()?,
        on_disk: value.get("OnDisk")?.as_u64()?,
        reclaimable: value.get("Reclaimable")?.as_u64()?,
        objects: value.get("Objects")?.as_u64()?,
    };
    Some((value.get("Repository")?.as_str()?, record))
}

impl Settings {
    pub fn lfs_always_show(&self) -> bool {
        self.get(LFS_ALWAYS_SHOW).and_then(Value::as_bool) == Some(true)
    }

    pub fn repository_lfs_check(&self, repository: &Path) -> Option<LfsCheckRecord> {
        let key = path_key(repository);
        self.get(REPOSITORY_LFS_CHECKS)?
            .as_array()?
            .iter()
            .filter_map(entry)
            .find(|(path, _)| path_key(Path::new(path)) == key)
            .map(|(_, record)| record)
    }

    /// Records `repository`'s check, dropping the oldest past [`REPOSITORIES`].
    pub fn set_repository_lfs_check(&mut self, repository: &Path, record: LfsCheckRecord) {
        let key = path_key(repository);
        let mut entries = self
            .get(REPOSITORY_LFS_CHECKS)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        entries.retain(|value| entry(value).is_none_or(|(path, _)| path_key(Path::new(path)) != key));
        entries.push(json!({
            "Repository": repository.to_string_lossy(),
            "Checked": record.checked,
            "OnDisk": record.on_disk,
            "Reclaimable": record.reclaimable,
            "Objects": record.objects,
        }));
        let excess = entries.len().saturating_sub(REPOSITORIES);
        entries.drain(..excess);
        self.set(REPOSITORY_LFS_CHECKS, json!(entries));
    }

    /// Keeps well-formed entries, the most recent [`REPOSITORIES`], and a boolean option.
    pub(super) fn normalize_lfs_checks(&mut self) {
        let always = self.lfs_always_show();
        self.set(LFS_ALWAYS_SHOW, json!(always));
        let entries: Vec<Value> = self
            .get(REPOSITORY_LFS_CHECKS)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|value| entry(value).is_some())
            .cloned()
            .collect();
        let excess = entries.len().saturating_sub(REPOSITORIES);
        self.set(REPOSITORY_LFS_CHECKS, json!(entries[excess..]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_are_kept_per_repository_and_bounded() {
        let mut settings = Settings::default();
        assert!(!settings.lfs_always_show());
        let record = |n: u64| LfsCheckRecord { checked: n as i64, on_disk: n * 10, reclaimable: n, objects: 1 };
        for n in 0..25 {
            settings.set_repository_lfs_check(Path::new(&format!("C:\\repo{n}")), record(n));
        }
        settings.set_repository_lfs_check(Path::new("c:\\REPO24"), record(99));
        settings.normalize();
        assert_eq!(settings.repository_lfs_check(Path::new("C:\\repo24")), Some(record(99)));
        assert_eq!(settings.repository_lfs_check(Path::new("C:\\repo4")), None);
        assert_eq!(settings.get(REPOSITORY_LFS_CHECKS).and_then(Value::as_array).map(Vec::len), Some(REPOSITORIES));
    }
}
