//! Signed, product-bound update metadata. Feeds are read from fixed channel tags,
//! and a validly signed feed for another product or channel is rejected.
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use thiserror::Error;

#[cfg(windows)]
pub mod floor;
pub mod keys;
use keys::{KeyId, TrustedKeys};

pub const PRODUCT: &str = "ShovelRust";
pub const REPOSITORY: &str = "GlebHmarsky/Shovel";
pub const MAX_FEED_BYTES: usize = 1024 * 1024;
pub const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    #[default]
    #[serde(rename = "win-rust-beta")]
    Beta,
    #[serde(rename = "win-rust-stable")]
    Stable,
}

impl Channel {
    pub fn id(self) -> &'static str {
        match self {
            Self::Beta => "win-rust-beta",
            Self::Stable => "win-rust-stable",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Beta => "Shovel Beta",
            Self::Stable => "Shovel Stable",
        }
    }
    pub fn branch(self) -> &'static str {
        match self {
            Self::Beta => "codex/rust-beta",
            Self::Stable => "codex/rust-stable",
        }
    }
    pub fn feed_tag(self) -> &'static str {
        match self {
            Self::Beta => "rust-beta",
            Self::Stable => "rust-stable",
        }
    }
    pub fn feed_name(self) -> String {
        format!("releases.{}.json", self.id())
    }
    pub fn feed_url(self) -> String {
        format!(
            "https://github.com/{REPOSITORY}/releases/download/{}/{}",
            self.feed_tag(),
            self.feed_name()
        )
    }
    pub fn release_tag(self, version: &Version) -> String {
        format!("rust-v{version}-{}", self.id())
    }
    pub fn package_name(self, version: &Version) -> String {
        format!("{PRODUCT}-{version}-{}-full.nupkg", self.id())
    }
    pub fn package_url(self, version: &Version) -> String {
        format!(
            "https://github.com/{REPOSITORY}/releases/download/{}/{}",
            self.release_tag(version),
            self.package_name(version)
        )
    }
    pub fn floor_name(self) -> String {
        format!("shovel-rust-trusted-version-{}", self.id())
    }
}

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("update metadata exceeds its size limit")]
    TooLarge,
    #[error("update signature verification failed")]
    Signature,
    #[error("update metadata is invalid or belongs to another product/channel")]
    InvalidFeed,
    #[error("update version is older than the previously verified version")]
    Replay,
    #[error("downloaded package does not match the signed metadata")]
    PackageMismatch,
    #[error("update data could not be read")]
    Io(#[from] std::io::Error),
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Feed {
    schema_version: u32,
    product: String,
    channel: Channel,
    architecture: String,
    source_commit: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Asset {
    package_id: String,
    version: Version,
    #[serde(rename = "Type")]
    kind: String,
    file_name: String,
    #[serde(rename = "SHA256")]
    sha256: String,
    #[serde(rename = "SHA1", default)]
    sha1: Option<String>,
    size: u64,
    #[serde(default)]
    notes_markdown: String,
    #[serde(default, alias = "NotesHTML")]
    notes_html: String,
}

/// Only signature verification can construct an offered release. URLs are
/// derived from the pinned repository/product/channel, never read from a feed.
#[derive(Debug, Clone)]
pub struct VerifiedRelease {
    channel: Channel,
    source_commit: String,
    asset: Asset,
    digest: [u8; 32],
    verified_by: KeyId,
}

impl VerifiedRelease {
    pub fn channel(&self) -> Channel {
        self.channel
    }
    pub fn version(&self) -> &Version {
        &self.asset.version
    }
    pub fn source_commit(&self) -> &str {
        &self.source_commit
    }
    /// The trusted key whose signature admitted this feed.
    pub fn verified_by(&self) -> &KeyId {
        &self.verified_by
    }
    pub fn file_name(&self) -> &str {
        &self.asset.file_name
    }
    pub fn size(&self) -> u64 {
        self.asset.size
    }
    pub fn same_package(&self, other: &Self) -> bool {
        self.channel == other.channel
            && self.version() == other.version()
            && self.size() == other.size()
            && self.source_commit.eq_ignore_ascii_case(&other.source_commit)
            && self.digest == other.digest
    }
    pub fn notes(&self) -> &str {
        &self.asset.notes_markdown
    }
    pub fn package_url(&self) -> String {
        self.channel.package_url(self.version())
    }
    pub fn is_newer_than(&self, installed: &Version) -> bool {
        self.version() > installed
    }

    /// Check exactly the signed bytes without allocating a package-sized buffer.
    pub fn verify_package(&self, input: impl Read) -> Result<(), UpdateError> {
        self.verify_package_cancellable(input, || false)
    }

    pub fn verify_package_cancellable(
        &self,
        mut input: impl Read,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), UpdateError> {
        let mut hash = Sha256::new();
        let mut buffer = [0; 65536];
        let mut size = 0u64;
        loop {
            if cancelled() {
                return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
            }
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            size = size
                .checked_add(count as u64)
                .ok_or(UpdateError::PackageMismatch)?;
            if size > self.size() {
                return Err(UpdateError::PackageMismatch);
            }
            hash.update(&buffer[..count]);
        }
        if size != self.size() || hash.finalize().as_slice() != self.digest {
            return Err(UpdateError::PackageMismatch);
        }
        Ok(())
    }

    /// Called after download approval, under the installation's package lock.
    /// Only an exact signed target whose contents failed verification is removed.
    pub fn prepare_cached_download(
        &self,
        directory: &std::path::Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<bool, UpdateError> {
        let target = directory.join(self.file_name());
        let input = match std::fs::File::open(&target) {
            Ok(input) => input,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        match self.verify_package_cancellable(input, &cancelled) {
            Ok(()) => Ok(true),
            Err(UpdateError::PackageMismatch) => {
                if cancelled() {
                    return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
                }
                std::fs::remove_file(target)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

/// Verify a newly fetched feed against this build's feed keys.
pub fn verify_feed(
    channel: Channel,
    bytes: &[u8],
    signature: &[u8],
) -> Result<VerifiedRelease, UpdateError> {
    verify_with_keys(channel, keys::built_in(), false, bytes, signature)
}

/// `records` also tries records-only (retired) keys; only floor records,
/// which were verified as feeds when saved, are checked that way.
pub(crate) fn verify_with_keys(
    channel: Channel,
    keys: &TrustedKeys,
    records: bool,
    bytes: &[u8],
    signature: &[u8],
) -> Result<VerifiedRelease, UpdateError> {
    if bytes.len() > MAX_FEED_BYTES || signature.len() > 2048 {
        return Err(UpdateError::TooLarge);
    }
    let verified_by = keys
        .verify(records, bytes, signature)
        .ok_or(UpdateError::Signature)?
        .clone();
    let feed: Feed = serde_json::from_slice(bytes).map_err(|_| UpdateError::InvalidFeed)?;
    if feed.schema_version != 1
        || feed.product != PRODUCT
        || feed.channel != channel
        || feed.architecture != "win-x64"
        || !matches!(feed.source_commit.len(), 40 | 64)
        || !is_hex(&feed.source_commit)
        || feed.assets.len() != 1
    {
        return Err(UpdateError::InvalidFeed);
    }
    let asset = feed
        .assets
        .into_iter()
        .next()
        .ok_or(UpdateError::InvalidFeed)?;
    if asset.package_id != PRODUCT
        || asset.kind != "Full"
        || !asset.version.pre.is_empty()
        || !asset.version.build.is_empty()
        || asset.file_name != channel.package_name(&asset.version)
        || asset.size == 0
        || asset.size > MAX_PACKAGE_BYTES
        || asset.sha256.len() != 64
        || !is_hex(&asset.sha256)
        || asset
            .sha1
            .as_ref()
            .is_some_and(|s| s.len() != 40 || !is_hex(s))
        || asset.notes_markdown.len() > 65536
        || asset.notes_html.len() > 65536
    {
        return Err(UpdateError::InvalidFeed);
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&asset.sha256[index * 2..index * 2 + 2], 16)
            .map_err(|_| UpdateError::InvalidFeed)?;
    }
    Ok(VerifiedRelease {
        channel,
        source_commit: feed.source_commit,
        asset,
        digest,
        verified_by,
    })
}

fn is_hex(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use keys::KeyRole::{Feeds, RecordsOnly};
    const KEY_A: &str = include_str!("../tests/fixtures/update-public.pem");
    const KEY_B: &str = include_str!("../tests/fixtures/update-public-b.pem");
    const SHORT_KEY: &str = include_str!("../tests/fixtures/update-public-short.pem");
    const VALID: &[u8] = include_bytes!("../tests/fixtures/beta.json");
    const SIGNATURE: &[u8] = include_bytes!("../tests/fixtures/beta.json.sig");
    const SIGNATURE_B: &[u8] = include_bytes!("../tests/fixtures/beta.json.key-b.sig");

    fn with_key_a(
        channel: Channel,
        bytes: &[u8],
        signature: &[u8],
    ) -> Result<VerifiedRelease, UpdateError> {
        let keys = TrustedKeys::parse(&[("a", Feeds, KEY_A)]);
        verify_with_keys(channel, &keys, false, bytes, signature)
    }

    fn verify(
        keys: &TrustedKeys,
        signature: &[u8],
    ) -> Result<VerifiedRelease, UpdateError> {
        verify_with_keys(Channel::Beta, keys, false, VALID, signature)
    }

    #[test]
    fn a_feed_signed_by_any_trusted_key_verifies_and_records_that_key() {
        let a = TrustedKeys::parse(&[("a", Feeds, KEY_A)]);
        let both = TrustedKeys::parse(&[("a", Feeds, KEY_A), ("b", Feeds, KEY_B)]);
        assert_eq!(both.ignored(), &[]);
        assert_eq!(verify(&a, SIGNATURE).unwrap().verified_by().name, "a");
        let by_a = verify(&both, SIGNATURE).unwrap();
        let by_b = verify(&both, SIGNATURE_B).unwrap();
        assert_eq!(by_a.verified_by().name, "a");
        assert_eq!(by_b.verified_by().name, "b");
        assert_ne!(by_a.verified_by().sha256, by_b.verified_by().sha256);
        assert_eq!(by_b.verified_by().sha256.len(), 64);
        // A re-signed feed is the same package, so the floor treats it as equal.
        assert!(by_a.same_package(&by_b));
        assert!(matches!(verify(&a, SIGNATURE_B), Err(UpdateError::Signature)));
        // Order decides only which key is recorded, never what verifies.
        let reversed = TrustedKeys::parse(&[("b", Feeds, KEY_B), ("a", Feeds, KEY_A)]);
        assert_eq!(verify(&reversed, SIGNATURE).unwrap().verified_by().name, "a");
    }

    #[test]
    fn an_empty_unreadable_short_or_repeated_extra_key_is_ignored_and_reported() {
        let garbage = "-----BEGIN PUBLIC KEY-----\nbm90IGEga2V5\n-----END PUBLIC KEY-----\n";
        let truncated = &KEY_B[..KEY_B.len() / 2];
        for (bad, reason) in [
            ("", "the key file is empty"),
            ("  \r\n", "the key file is empty"),
            (garbage, "not an RSA public key in PEM form"),
            (truncated, "not an RSA public key in PEM form"),
            (SHORT_KEY, "shorter than 3072 bits"),
            (KEY_A, "the same key is already trusted"),
        ] {
            let keys = TrustedKeys::parse(&[("a", Feeds, KEY_A), ("next", Feeds, bad)]);
            assert_eq!(
                keys.ignored(),
                &[keys::IgnoredKey { name: "next", reason }]
            );
            assert_eq!(keys.keys().count(), 1);
            assert_eq!(verify(&keys, SIGNATURE).unwrap().verified_by().name, "a");
            assert!(matches!(verify(&keys, SIGNATURE_B), Err(UpdateError::Signature)));
        }
        // With nothing readable, nothing verifies.
        let none = TrustedKeys::parse(&[("a", Feeds, ""), ("b", Feeds, SHORT_KEY)]);
        assert_eq!(none.ignored().len(), 2);
        assert!(matches!(verify(&none, SIGNATURE), Err(UpdateError::Signature)));
    }

    #[test]
    fn a_tampered_feed_fails_with_every_trusted_key() {
        let both = TrustedKeys::parse(&[("a", Feeds, KEY_A), ("b", Feeds, KEY_B)]);
        let mut modified = VALID.to_vec();
        modified[0] ^= 1;
        for signature in [SIGNATURE, SIGNATURE_B] {
            assert!(matches!(
                verify_with_keys(Channel::Beta, &both, false, &modified, signature),
                Err(UpdateError::Signature)
            ));
            assert!(matches!(
                verify_with_keys(Channel::Beta, &both, true, &modified, signature),
                Err(UpdateError::Signature)
            ));
            // A valid signature never admits another channel's feed.
            assert!(matches!(
                verify_with_keys(Channel::Stable, &both, false, VALID, signature),
                Err(UpdateError::InvalidFeed)
            ));
        }
        let mut swapped = SIGNATURE.to_vec();
        swapped[0] ^= 1;
        assert!(matches!(verify(&both, &swapped), Err(UpdateError::Signature)));
    }

    #[test]
    fn a_retired_key_checks_saved_records_but_never_admits_a_new_feed() {
        let retired = TrustedKeys::parse(&[("b", Feeds, KEY_B), ("a", RecordsOnly, KEY_A)]);
        assert!(matches!(verify(&retired, SIGNATURE), Err(UpdateError::Signature)));
        assert_eq!(verify(&retired, SIGNATURE_B).unwrap().verified_by().name, "b");
        let record = verify_with_keys(Channel::Beta, &retired, true, VALID, SIGNATURE).unwrap();
        assert_eq!(record.verified_by().name, "a");
    }

    #[test]
    fn accepts_velopack_notes_html_spelling_without_ignoring_unknown_fields() {
        let bytes=String::from_utf8(VALID.to_vec()).unwrap().replace("NotesHtml","NotesHTML");
        let feed:Feed=serde_json::from_str(&bytes).unwrap();
        assert_eq!(feed.assets.len(),1);
        let duplicate=bytes.replace("\"NotesHTML\": \"\"","\"NotesHTML\": \"\", \"NotesHtml\": \"\"");
        assert!(serde_json::from_str::<Feed>(&duplicate).is_err());
    }
    #[test]
    fn rust_urls_and_identifiers_are_separate() {
        let version = Version::new(0, 48, 0);
        for channel in [Channel::Beta, Channel::Stable] {
            assert!(channel.feed_url().contains(&format!(
                "/download/{}/releases.win-rust-",
                channel.feed_tag()
            )));
            assert!(!channel.feed_url().contains("/latest/"));
            assert!(
                channel
                    .package_url(&version)
                    .contains("/rust-v0.48.0-win-rust-")
            );
            assert!(channel.package_name(&version).starts_with("ShovelRust-"));
        }
        assert!(serde_json::from_str::<Channel>("\"win-beta\"").is_err());
        assert!(serde_json::from_str::<Channel>("\"win-stable\"").is_err());
    }

    #[test]
    fn verifies_powershell_pss_signature_and_exact_package() {
        let release = with_key_a(Channel::Beta, VALID, SIGNATURE).unwrap();
        assert_eq!(release.version(), &Version::new(0, 48, 0));
        assert!(
            release
                .verify_package(&b"Rust package fixture\n"[..])
                .is_ok()
        );
        assert!(
            release
                .verify_package(&b"Rust package fixturf\n"[..])
                .is_err()
        );
        assert!(release.verify_package(&b"short"[..]).is_err());
        assert!(
            release
                .verify_package(&b"Rust package fixture\nextra"[..])
                .is_err()
        );
        assert!(!release.is_newer_than(&Version::new(0, 48, 0)));
        assert!(!release.is_newer_than(&Version::new(0, 49, 0)));
        assert!(release.is_newer_than(&Version::new(0, 47, 0)));
    }

    #[test]
    fn cached_download_reuses_signed_bytes_and_only_removes_the_damaged_target() {
        let release = with_key_a(Channel::Beta, VALID, SIGNATURE).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join(release.file_name());
        let other = directory.path().join("other-release.nupkg");
        std::fs::write(&other, b"retain").unwrap();
        assert!(
            !release
                .prepare_cached_download(directory.path(), || false)
                .unwrap()
        );
        for bad in [
            b"short".as_slice(),
            b"Rust package fixturf\n",
            b"Rust package fixture\nextra",
        ] {
            std::fs::write(&target, bad).unwrap();
            assert!(
                matches!(release.prepare_cached_download(directory.path(), || true), Err(UpdateError::Io(e)) if e.kind() == std::io::ErrorKind::Interrupted)
            );
            assert_eq!(std::fs::read(&target).unwrap(), bad);
            assert!(
                !release
                    .prepare_cached_download(directory.path(), || false)
                    .unwrap()
            );
            assert!(!target.exists());
            assert_eq!(std::fs::read(&other).unwrap(), b"retain");
        }
        std::fs::write(&target, b"Rust package fixture\n").unwrap();
        assert!(
            release
                .prepare_cached_download(directory.path(), || false)
                .unwrap()
        );
        release
            .verify_package(std::fs::File::open(&target).unwrap())
            .unwrap();
    }

    #[test]
    fn rejects_modified_feed_wrong_key_and_swapped_channel() {
        let mut modified = VALID.to_vec();
        modified[0] ^= 1;
        assert!(with_key_a(Channel::Beta, &modified, SIGNATURE).is_err());
        assert!(verify_feed(Channel::Beta, VALID, SIGNATURE).is_err());
        assert!(with_key_a(Channel::Stable, VALID, SIGNATURE).is_err());
    }

    #[test]
    fn rejects_validly_signed_foreign_product_and_unsafe_package() {
        for (bytes, signature) in [
            (
                &include_bytes!("../tests/fixtures/foreign-product.json")[..],
                &include_bytes!("../tests/fixtures/foreign-product.json.sig")[..],
            ),
            (
                &include_bytes!("../tests/fixtures/traversal.json")[..],
                &include_bytes!("../tests/fixtures/traversal.json.sig")[..],
            ),
            (
                &include_bytes!("../tests/fixtures/wrong-architecture.json")[..],
                &include_bytes!("../tests/fixtures/wrong-architecture.json.sig")[..],
            ),
        ] {
            assert!(matches!(
                with_key_a(Channel::Beta, bytes, signature),
                Err(UpdateError::InvalidFeed)
            ));
        }
    }
}
