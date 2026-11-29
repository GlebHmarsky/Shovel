//! Update download: Velopack fetches only the frozen verified offer into its
//! package cache, and the package is verified again before it counts as ready.
use crate::strings::text;
use crate::update_check::{Offer, failure, recheck_offer};
use crate::update_transfer::{ResponseSize, transfer};
use shovel_core::{process::Cancellation, updates};
use std::{fs::File, path::Path, sync::mpsc, time::Duration};
use velopack::{
    UpdateInfo, UpdateManager, VelopackAsset, VelopackAssetFeed, sources::UpdateSource,
};

/// Download `offer` unless the cache already holds it, reporting percentages.
/// Runs on an update worker thread.
pub(super) fn download_package(
    offer: Offer,
    cancel: &Cancellation,
    report: impl Fn(i16) + Send + 'static,
) -> Result<Offer, String> {
    recheck_offer(&offer, cancel)?;
    let manager = manager(&offer, cancel.clone())?;
    let locator = installed_locator()?;
    let directory = locator.get_packages_dir();
    {
        let _lock = locator
            .try_get_exclusive_lock()
            .map_err(|_| text("RustUpdateCacheUnavailable"))?;
        if offer
            .release
            .prepare_cached_download(&directory, || cancel.is_cancelled())
            .map_err(|_| text("RustUpdateCacheUnavailable"))?
        {
            return Ok(offer);
        }
    }
    with_progress(
        |progress| {
            manager
                .download_updates(
                    &UpdateInfo {
                        TargetFullRelease: offer.asset.clone(),
                        ..Default::default()
                    },
                    Some(progress),
                )
                .map_err(download_error)
        },
        report,
    )?;
    offer
        .release
        .verify_package_cancellable(
            File::open(directory.join(offer.release.file_name())).map_err(failure)?,
            || cancel.is_cancelled(),
        )
        .map_err(|_| text("RustUpdateInvalid"))?;
    Ok(offer)
}

fn with_progress(
    run: impl FnOnce(mpsc::Sender<i16>) -> Result<(), String>,
    report: impl Fn(i16) + Send + 'static,
) -> Result<(), String> {
    std::thread::scope(|scope| {
        let (progress, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                while let Ok(value) = rx.recv() {
                    report(value);
                }
            })
            .map_err(|_| text("RustUpdateWorkerFailed"))?;
        let result = run(progress);
        worker.join().map_err(|_| text("RustUpdateWorkerFailed"))?;
        result
    })
}
#[derive(Clone)]
pub(super) struct FrozenSource {
    pub(super) offer: Offer,
    pub(super) cancel: Cancellation,
}
impl UpdateSource for FrozenSource {
    fn get_release_feed(
        &self,
        channel: &str,
        _: &velopack::bundle::Manifest,
        _: &str,
    ) -> Result<VelopackAssetFeed, velopack::Error> {
        if channel != self.offer.release.channel().id() {
            return Err(velopack::Error::NotSupported("Wrong Rust channel".into()));
        }
        Ok(VelopackAssetFeed {
            Assets: vec![self.offer.asset.clone()],
        })
    }
    fn download_release_entry(
        &self,
        asset: &VelopackAsset,
        path: &Path,
        progress: Option<mpsc::Sender<i16>>,
    ) -> Result<(), velopack::Error> {
        if asset.FileName != self.offer.release.file_name()
            || asset.SHA256 != self.offer.asset.SHA256
        {
            return Err(velopack::Error::InvalidPackage("RustUpdateInvalid".into()));
        }
        let mut file = File::create(path)?;
        transfer(
            &self.offer.release.package_url(),
            &mut file,
            ResponseSize::Exact(self.offer.release.size()),
            Duration::from_secs(600),
            &self.cancel,
            progress.as_ref(),
        )
        .map_err(|key| velopack::Error::Other(key.into()))?;
        file.sync_all()?;
        drop(file);
        self.offer
            .release
            .verify_package_cancellable(File::open(path)?, || self.cancel.is_cancelled())
            .map_err(|error| match error {
                updates::UpdateError::Io(error) => velopack::Error::Io(error),
                _ => velopack::Error::InvalidPackage("RustUpdateInvalid".into()),
            })
    }
}
pub(super) fn download_error(error: velopack::Error) -> String {
    use velopack::Error;
    match error {
        Error::Other(key)
            if matches!(
                key.as_str(),
                "RustUpdateIncomplete"
                    | "RustUpdateInvalid"
                    | "ActionResultCancelled"
                    | "RustUpdateCacheUnavailable"
            ) =>
        {
            text(&key)
        }
        Error::InvalidPackage(_) | Error::SizeInvalid(..) | Error::ChecksumInvalid(..) => {
            text("RustUpdateInvalid")
        }
        Error::Io(_) | Error::FileNotFound(_) => text("RustUpdateCacheUnavailable"),
        _ => text("RustUpdateFailed"),
    }
}
pub(super) fn manager(offer: &Offer, cancel: Cancellation) -> Result<UpdateManager, String> {
    let manager = UpdateManager::new(
        FrozenSource {
            offer: offer.clone(),
            cancel,
        },
        Some(velopack::UpdateOptions {
            ExplicitChannel: Some(offer.release.channel().id().into()),
            AllowVersionDowngrade: false,
            MaximumDeltasBeforeFallback: 0,
        }),
        None,
    )
    .map_err(|_| text("RustUpdateInstallNeeded"))?;
    if manager.get_app_id() != updates::PRODUCT {
        return Err(text("RustUpdateInvalid"));
    }
    Ok(manager)
}
pub(super) fn installed_locator() -> Result<velopack::locator::VelopackLocator, String> {
    velopack::locator::auto_locate_app_manifest(velopack::locator::LocationContext::FromCurrentExe)
        .map_err(|_| text("RustUpdateInstallNeeded"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_forwarder_finishes_on_download_failure_and_success() {
        use std::sync::{Arc, Mutex};
        for fail in [false, true] {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let output = seen.clone();
            let result = with_progress(
                move |tx| {
                    tx.send(12).unwrap();
                    tx.send(47).unwrap();
                    if fail {
                        Err("controlled download failure".into())
                    } else {
                        Ok(())
                    }
                },
                move |value| output.lock().unwrap().push(value),
            );
            assert_eq!(*seen.lock().unwrap(), vec![12, 47]);
            assert_eq!(result.is_err(), fail);
        }
    }
}
