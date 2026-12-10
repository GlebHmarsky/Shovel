//! Update discovery: fetch and verify the signed channel feed, then see whether
//! the offered package is already cached and verified.
use crate::strings::text;
use crate::update_transfer::{ResponseSize, transfer};
use shovel_core::{
    process::Cancellation,
    updates::{self, Channel, VerifiedRelease},
};
use std::{
    fs::{File, OpenOptions},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use velopack::{VelopackAsset, VelopackAssetFeed};
pub(super) const CHECK_HTTP_TIMEOUT: Duration = Duration::from_secs(15);
#[derive(Clone)]
pub(super) struct Offer {
    pub(super) release: VerifiedRelease,
    pub(super) asset: VelopackAsset,
}
pub(super) fn failure(_: impl std::fmt::Display) -> String {
    text("RustUpdateFailed")
}
fn bytes(url: &str, max: u64, cancel: &Cancellation) -> Result<Vec<u8>, CheckError> {
    let mut output = Vec::new();
    transfer(
        url,
        &mut output,
        ResponseSize::AtMost(max),
        CHECK_HTTP_TIMEOUT,
        cancel,
        None,
    )
    .map_err(|key| match key {
        "RustUpdateInvalid" => CheckError::Rejected(key),
        _ => CheckError::Unavailable(text(key)),
    })?;
    Ok(output)
}
fn trusted_directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ShovelRust/TrustedUpdates")
}
#[derive(Debug)]
pub(super) enum CheckError {
    Unavailable(String),
    Rejected(&'static str),
}
impl From<String> for CheckError {
    fn from(error: String) -> Self {
        Self::Unavailable(error)
    }
}
impl From<updates::UpdateError> for CheckError {
    fn from(error: updates::UpdateError) -> Self {
        use std::io::ErrorKind;
        use updates::UpdateError;
        match error {
            UpdateError::Replay => Self::Rejected("RustUpdateReplay"),
            UpdateError::Io(e) => Self::Unavailable(text(match e.kind() {
                ErrorKind::Interrupted => "ActionResultCancelled",
                ErrorKind::WouldBlock => "RustUpdateCheckingElsewhere",
                _ => "RustUpdateFloorUnavailable",
            })),
            _ => Self::Rejected("RustUpdateInvalid"),
        }
    }
}
/// Activity status and lines when this build embeds an update key that
/// verification ignores (empty, unreadable, too short or repeated). The
/// remaining keys still verify every feed.
pub(super) fn ignored_keys_report(keys: &updates::keys::TrustedKeys) -> Option<(String, String)> {
    let lines = keys
        .ignored()
        .iter()
        .map(|key| format!("{}: {}", key.name, key.reason))
        .collect::<Vec<_>>();
    (!lines.is_empty()).then(|| (text("RustUpdateKeyIgnored"), lines.join("\n")))
}
pub(super) fn recheck_offer(offer: &Offer, cancel: &Cancellation) -> Result<(), String> {
    updates::floor::recheck(&trusted_directory(), &offer.release, cancel).map_err(|error| {
        match CheckError::from(error) {
            CheckError::Unavailable(message) => message,
            CheckError::Rejected(key) => text(key),
        }
    })
}
pub(super) fn check(channel: Channel, cancel: &Cancellation) -> Result<Option<Offer>, CheckError> {
    check_for_installation(
        channel,
        &semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap(),
        &trusted_directory(),
        cancel,
    )
}
pub(super) fn check_for_installation(
    channel: Channel,
    installed: &semver::Version,
    trusted: &Path,
    cancel: &Cancellation,
) -> Result<Option<Offer>, CheckError> {
    let feed = bytes(&channel.feed_url(), updates::MAX_FEED_BYTES as u64, cancel)?;
    let signature = bytes(&format!("{}.sig", channel.feed_url()), 2048, cancel)?;
    let release = updates::floor::verify_and_record(trusted, channel, &feed, &signature, cancel)?;
    if !release.is_newer_than(installed) {
        return Ok(None);
    }
    let feed: VelopackAssetFeed = serde_json::from_slice(&feed).map_err(failure)?;
    let asset = feed
        .Assets
        .into_iter()
        .next()
        .ok_or(CheckError::Rejected("RustUpdateInvalid"))?;
    Ok(Some(Offer { release, asset }))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CachedPackage {
    Verified,
    MissingOrDamaged,
    Unavailable,
}

pub(super) struct Discovered {
    pub(super) offer: Offer,
    pub(super) cached: CachedPackage,
}

pub(super) fn discover(
    channel: Channel,
    cancel: Cancellation,
) -> Result<Option<Discovered>, CheckError> {
    check(channel, &cancel).map(|offer| {
        offer.map(|offer| {
            let cached = std::env::current_exe()
                .ok()
                .and_then(|executable| installed_cache_for_check(&executable))
                .map_or(CachedPackage::Unavailable, |directory| {
                    let package = directory.join(offer.release.file_name());
                    inspect_cached_package(&package, &offer.release, &cancel)
                });
            Discovered { offer, cached }
        })
    })
}

/// The Shovel package `executable` was installed from: its Velopack root, locations and
/// manifest. Only reads existing files; a portable or foreign build gives `None`.
fn installed_package(executable: &Path) -> Option<(PathBuf, velopack::locator::VelopackLocatorConfig, velopack::bundle::Manifest)> {
    let directory = executable.parent()?;
    let root = if directory.join("Update.exe").is_file() {
        directory
    } else {
        directory
            .ancestors()
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("current"))
            })?
            .parent()?
    };
    let config = velopack::locator::create_config_from_root_dir(root);
    if !config.UpdateExePath.is_file() {
        return None;
    }
    let mut manifest = String::new();
    const MAX_MANIFEST: u64 = 64 * 1024;
    File::open(&config.ManifestPath)
        .ok()?
        .take(MAX_MANIFEST + 1)
        .read_to_string(&mut manifest)
        .ok()?;
    if manifest.len() as u64 > MAX_MANIFEST {
        return None;
    }
    let manifest = velopack::bundle::read_manifest_from_string(&manifest).ok()?;
    (manifest.id == updates::PRODUCT).then(|| (root.to_path_buf(), config, manifest))
}

/// The update channel of the package this copy of Shovel was installed from, for a profile
/// that has never chosen one.
pub(crate) fn installed_channel() -> Option<Channel> {
    let (_, _, manifest) = installed_package(&std::env::current_exe().ok()?)?;
    [Channel::Beta, Channel::Stable].into_iter().find(|channel| channel.id() == manifest.channel)
}

fn installed_cache_for_check(executable: &Path) -> Option<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS};
    let (root, config, _) = installed_package(executable)?;
    let root = root.as_path();

    // Velopack's locator can create a probe file and copy an updater to
    // LocalAppData. Discovery only opens existing paths.
    if OpenOptions::new()
        .access_mode(FILE_ADD_FILE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(root)
        .is_ok()
    {
        return Some(config.PackagesDir);
    }
    let fallback = velopack::known_path::get_local_app_data()
        .ok()?
        .join(updates::PRODUCT);
    fallback
        .join("Update.exe")
        .is_file()
        .then(|| fallback.join("packages"))
}

pub(super) fn open_package_read_only(package: &Path) -> std::io::Result<File> {
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(package)
}

pub(super) fn inspect_cached_package(
    package: &Path,
    release: &VerifiedRelease,
    cancel: &Cancellation,
) -> CachedPackage {
    let file = match open_package_read_only(package) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return CachedPackage::MissingOrDamaged;
        }
        Err(_) => return CachedPackage::Unavailable,
    };
    match release.verify_package_cancellable(file, || cancel.is_cancelled()) {
        Ok(()) => CachedPackage::Verified,
        Err(updates::UpdateError::PackageMismatch) => CachedPackage::MissingOrDamaged,
        Err(_) => CachedPackage::Unavailable,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn published_offer(feed: &[u8], signature: &[u8]) -> Offer {
        Offer {
            release: updates::verify_feed(Channel::Beta, feed, signature).unwrap(),
            asset: serde_json::from_slice::<VelopackAssetFeed>(feed)
                .unwrap()
                .Assets
                .remove(0),
        }
    }

    #[test]
    fn an_ignored_update_key_is_reported_and_the_shipped_keys_report_nothing() {
        use updates::keys::{KeyRole::Feeds, TrustedKeys};
        assert_eq!(ignored_keys_report(updates::keys::built_in()), None);
        let shipped = include_str!("../../../distribution/update-public.pem");
        let keys = TrustedKeys::parse(&[
            ("update-public.pem", Feeds, shipped),
            ("update-public-next.pem", Feeds, ""),
        ]);
        let (status, output) = ignored_keys_report(&keys).unwrap();
        assert_eq!(status, text("RustUpdateKeyIgnored"));
        assert_eq!(output, "update-public-next.pem: the key file is empty");
    }

    #[test]
    fn install_cache_discovery_reads_the_manifest_without_touching_installation_files() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let current = root.join("current");
        std::fs::create_dir(&current).unwrap();
        let app = current.join("Shovel.exe");
        let updater = root.join("Update.exe");
        std::fs::write(&updater, b"fixture placeholder").unwrap();
        let marker = root.join(".velopack_dir_test");
        std::fs::write(&marker, b"keep these bytes").unwrap();
        let manifest = current.join("sq.version");
        let set_product = |product| {
            std::fs::write(
                &manifest,
                format!(
                    "<package><metadata><id>{product}</id><version>0.50.17</version>+                     <mainExe>Shovel.exe</mainExe></metadata></package>"
                ),
            )
            .unwrap();
        };
        set_product("Shovel");
        assert_eq!(installed_cache_for_check(&app), None);
        set_product(updates::PRODUCT);
        assert_eq!(installed_cache_for_check(&app), Some(root.join("packages")));
        assert_eq!(std::fs::read(&marker).unwrap(), b"keep these bytes");
        assert_eq!(std::fs::read(&updater).unwrap(), b"fixture placeholder");
        assert!(!root.join("packages").exists());
    }
}
