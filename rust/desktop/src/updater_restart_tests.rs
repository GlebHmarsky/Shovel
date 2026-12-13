//! Restart flow: readiness, preflight failures, handoff and exit.
use super::*;
use crate::update_check::tests::published_offer;
use crate::update_check::{check_for_installation, inspect_cached_package};
use crate::update_download::FrozenSource;
use shovel_core::updates;
use std::fs::OpenOptions;
use velopack::{UpdateManager, VelopackAssetFeed, sources::UpdateSource};

#[test]
#[ignore = "downloads the current public Beta and requires its expected version and commit"]
fn published_beta_downloads_with_native_updater() {
    let version =
        semver::Version::parse(&std::env::var("SHOVEL_VERIFY_BETA_VERSION").unwrap()).unwrap();
    let commit = std::env::var("SHOVEL_VERIFY_BETA_COMMIT").unwrap();
    let root = tempfile::tempdir().unwrap();
    let trusted = root.path().join("trusted");
    let cancel = Cancellation::default();
    let discover = |installed: &semver::Version| {
        check_for_installation(Channel::Beta, installed, &trusted, &cancel)
    };
    let offer = discover(&semver::Version::new(0, 0, 0)).unwrap().unwrap();
    assert_eq!(offer.release.version(), &version);
    assert_eq!(offer.release.source_commit(), commit);
    let target = root.path().join(offer.release.file_name());
    assert_eq!(
        inspect_cached_package(&target, &offer.release, &cancel),
        CachedPackage::MissingOrDamaged
    );
    let source = FrozenSource {
        offer: offer.clone(),
        cancel: cancel.clone(),
    };
    let (send, progress) = mpsc::channel();
    source
        .download_release_entry(&offer.asset, &target, Some(send))
        .unwrap();
    let progress: Vec<_> = progress.into_iter().collect();
    assert_eq!(progress.last(), Some(&100));
    assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(target.metadata().unwrap().len(), offer.release.size());
    let cached = inspect_cached_package(&target, &offer.release, &cancel);
    assert_eq!(cached, CachedPackage::Verified);
    let verified = verify_for_restart(&target, &offer.release).unwrap();
    let mut controller = Controller::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    controller
        .tx
        .send(Event::Checked(
            0,
            Ok(Some(Discovered {
                offer: offer.clone(),
                cached,
            })),
        ))
        .unwrap();
    controller.tick(&ctx, Channel::Beta, false);
    assert!(controller.ready && !controller.restart_requested && !controller.exit_ready());
    assert!(!controller.open);
    controller.open = true;
    let label = text("RustUpdateRestart");
    let frame = |controller: &mut Controller| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                ..Default::default()
            },
            |_| controller.show(&ctx, false, false),
        )
    };
    frame(&mut controller).drop_without_applying_deltas();
    let output = frame(&mut controller);
    let restart_available = output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|access| {
            access
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label.as_str()) && !node.is_disabled())
        });
    output.drop_without_applying_deltas();
    assert!(restart_available);
    controller.tx.send(Event::Applied(Ok(verified))).unwrap();
    controller.tick(&ctx, Channel::Beta, false);
    assert!(controller.exit_ready());
    assert!(
        File::open(&target).is_ok(),
        "the updater can still read the package"
    );
    assert!(OpenOptions::new().write(true).open(&target).is_err());
    assert!(std::fs::remove_file(&target).is_err());
    drop(controller);
    assert!(OpenOptions::new().write(true).open(&target).is_ok());
    updates::floor::recheck(&trusted, &offer.release, &cancel).unwrap();
    assert!(discover(&version).unwrap().is_none());
}

#[test]
fn native_helper_launch_failure_keeps_the_package_ready_for_retry() {
    let directory = tempfile::tempdir().unwrap();
    let config = velopack::locator::create_config_from_root_dir(directory.path());
    std::fs::create_dir(&config.CurrentBinaryDir).unwrap();
    std::fs::create_dir(&config.PackagesDir).unwrap();
    std::fs::write(
        &config.ManifestPath,
        "<package><metadata><id>ShovelRust</id><version>0.50.3</version>+             <mainExe>Shovel.exe</mainExe></metadata></package>",
    )
    .unwrap();
    // Windows rejects this file as a malformed executable, so no helper starts.
    std::fs::write(&config.UpdateExePath, b"invalid executable").unwrap();
    let offer = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    );
    let package = config.PackagesDir.join(offer.release.file_name());
    let manager = UpdateManager::new(
        FrozenSource {
            offer: offer.clone(),
            cancel: Cancellation::default(),
        },
        None,
        Some(config),
    )
    .unwrap();
    assert!(matches!(
        handoff_update(&manager, &offer, []),
        Err(ApplyError::DownloadAgain)
    ));
    // Verification is covered by the public-package test. This fixture
    // checks only the result of handing an existing path to the launcher.
    std::fs::write(&package, b"package fixture").unwrap();
    let result = handoff_update(&manager, &offer, []);
    let error = result.unwrap_err();
    let mut controller = Controller {
        offer: Some(offer),
        ready: true,
        restart_requested: true,
        phase: Phase::Applying,
        ..Default::default()
    };
    controller.tx.send(Event::Applied(Err(error))).unwrap();
    controller.tick(&egui::Context::default(), Channel::Beta, false);
    assert_eq!(controller.status, text("RustUpdateHelperFailed"));
    assert!(controller.open && controller.ready);
    assert!(!controller.restart_requested && !controller.exit_ready());
    assert_eq!(std::fs::read(package).unwrap(), b"package fixture");
}

#[test]
fn restart_rechecks_the_signed_release_and_requires_new_approval_after_withdrawal() {
    let old = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.3.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.3.json.sig"),
    );
    let new = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    );
    assert!(confirm_published_offer(&old.release, Ok(Some(old.clone()))).is_ok());
    let mut controller = Controller::default();
    for (result, retained) in [
        (Ok(None), false),
        (Ok(Some(new)), false),
        (Err(CheckError::Rejected("RustUpdateInvalid")), false),
        (Err(CheckError::Unavailable(text("RustUpdateFailed"))), true),
    ] {
        controller.offer = Some(old.clone());
        controller.ready = true;
        controller.tools_confirmed = true;
        controller.restart_requested = true;
        let error = confirm_published_offer(&old.release, result).unwrap_err();
        controller.tx.send(Event::Applied(Err(error))).unwrap();
        controller.tick(&egui::Context::default(), Channel::Beta, false);
        assert_eq!(controller.offer.is_some(), retained);
        assert_eq!(controller.ready, retained);
        assert_eq!(controller.tools_confirmed, retained);
        assert!(controller.open && !controller.restart_requested && !controller.exit_ready());
    }
}

#[test]
fn pending_restart_survives_a_read_found_after_the_settings_save() {
    let ctx = egui::Context::default();
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.saving = true;
    app.closing = true;
    app.updater.restart_requested = true;
    app.updater.ready = true;
    let pending = app.read_workers.start_required();
    let profile = tempfile::tempdir().unwrap();
    let store = crate::SettingsStore::new(profile.path().into());
    app.sender
        .send(crate::Event::Saved(Box::new(store), Ok(())))
        .unwrap();
    app.receive(&ctx);
    assert!(app.pending_exit && app.updater.restart_requested && !app.exit_ready);
    assert!(!app.closing && !app.saving);
    drop(pending);
    app.sender.send(crate::Event::ToolFinished(Ok(()))).unwrap();
    app.receive(&ctx);
    assert!(!app.pending_exit && !app.exit_ready && !app.updater.restart_requested);
    assert!(app.updater.ready && app.updater.open);
}

#[test]
fn a_new_tool_handoff_reopens_restart_confirmation_while_exit_is_pending() {
    let ctx = egui::Context::default();
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.external_tools_opened = true;
    app.updater.tools_confirmed = true;
    app.updater.ready = true;
    app.updater.restart_requested = true;
    app.pending_exit = true;
    app.sender.send(crate::Event::ToolFinished(Ok(()))).unwrap();
    app.receive(&ctx);
    assert!(app.updater.open && app.updater.ready);
    assert!(app.updater.needs_tool_confirmation(true));
    assert!(!app.updater.restart_requested && !app.updater.exit_ready());
    assert!(!app.pending_exit && !app.closing && !app.exit_ready);
}

#[test]
fn interrupted_restart_preflight_restores_the_verified_update_and_workspace() {
    let ctx = egui::Context::default();
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.closing = true;
    app.updater.last = Some(Instant::now());
    app.updater.offer = Some(published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    ));
    app.updater.ready = true;
    app.updater.restart_requested = true;
    assert!(app.updater.stop_and_drained());
    let (started, helper) = mpsc::channel();
    app.updater.start_apply(
        &ctx,
        || -> Result<(), ApplyError> { panic!("fixture restart preflight unwind") },
        move |()| {
            started.send(()).unwrap();
            Ok(tempfile::tempfile().unwrap())
        },
    );

    let deadline = Instant::now() + Duration::from_secs(60);
    while app.updater.busy() {
        app.receive(&ctx);
        assert!(
            Instant::now() < deadline,
            "restart preflight did not settle"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    app.receive(&ctx);

    assert!(matches!(
        helper.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert_eq!(app.updater.status, text("RustUpdateWorkerFailed"));
    assert!(app.updater.open && app.updater.ready && app.updater.offer.is_some());
    assert!(!app.updater.workers.stopping() && !app.updater.restart_requested);
    assert!(!app.closing && !app.pending_exit && !app.exit_ready && !app.updater.exit_ready());
}

/// The restart waits for an accepted command without asking for frames meanwhile; the
/// command ending, on its own thread, wakes the window to close.
#[test]
fn updater_handoff_waits_for_accepted_work_before_requesting_native_close() {
    use shovel_core::scheduler::Lane;
    use std::time::{Duration, Instant};
    let ctx = egui::Context::default();
    let mut app = crate::workspace_interaction_tests::workspace();
    let main = crate::idle_tests::Loop::new(&ctx);
    main.settle(&ctx, &mut app, Duration::from_secs(5));
    app.closing = true;
    app.updater.restart_requested = true;
    let (request, _) = app.scheduler.reserve(
        "workspace fixture".into(),
        "workspace fixture".into(),
        "accepted Git command".into(),
        Lane::Exclusive,
        |_| {},
    );
    app.updater
        .tx
        .send(Event::Applied(Ok(tempfile::tempfile().unwrap())))
        .unwrap();
    // The worker that sent it wakes the window.
    main.input(vec![]);
    let waiting = main.run(&ctx, &mut app, Instant::now() + Duration::from_millis(500));
    eprintln!("restart waiting 500 ms: {} frames", waiting.len());
    assert!(app.updater.exit_ready());
    assert!(!app.exit_ready);
    assert_eq!(waiting.len(), 1, "frames while waiting: {waiting:?}");
    let scheduler = app.scheduler.clone();
    std::thread::spawn(move || assert!(scheduler.remove_waiting(request))).join().unwrap();
    main.until(&ctx, &mut app, |app| app.exit_ready);
}

#[test]
fn failed_profile_save_returns_to_the_ready_update_without_retrying_or_exiting() {
    use crate::workspace_interaction_tests::{frame, sidebar_click, workspace};
    use shovel_core::settings::SettingsStore;

    let directory = tempfile::tempdir().unwrap();
    let mut store = SettingsStore::new(directory.path().into());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    app.settings = store.load().unwrap();
    store.save(&app.settings).unwrap();
    app.store = Some(store);
    app.updater.offer = Some(published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    ));
    app.updater.ready = true;
    app.updater.open = true;
    let foreign = b"competing profile writer";
    let profile = directory.path().join("settings.json");
    std::fs::write(&profile, foreign).unwrap();

    sidebar_click(
        &ctx,
        &mut app,
        &text("RustUpdateRestart"),
        egui::PointerButton::Primary,
    );
    assert!(app.saving);
    let deadline = Instant::now() + Duration::from_secs(60);
    while app.saving {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
        app.receive(&ctx);
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    }
    for _ in 0..3 {
        app.receive(&ctx);
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    }
    assert!(!app.saving && !app.closing && !app.exit_ready);
    assert!(!app.confirm_exit_without_save && !app.updater.restart_requested);
    assert!(app.updater.open && app.updater.ready && app.updater.offer.is_some());
    assert_eq!(app.updater.status, text("RustUpdateSaveBlocked"));
    assert_eq!(std::fs::read(profile).unwrap(), foreign);
}

#[test]
fn damaged_or_missing_package_returns_to_download_but_a_blocked_restart_stays_ready() {
    let directory = tempfile::tempdir().unwrap();
    let feed = include_bytes!("../../core/tests/fixtures/beta-0.50.14.json");
    let sig = include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig");
    let release = updates::verify_feed(Channel::Beta, feed, sig).unwrap();
    let asset = serde_json::from_slice::<VelopackAssetFeed>(feed)
        .unwrap()
        .Assets
        .remove(0);
    let path = directory.path().join(release.file_name());
    let mut controller = Controller {
        offer: Some(Offer { release, asset }),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    for damaged in [false, true] {
        controller.ready = true;
        controller.restart_requested = true;
        if damaged {
            std::fs::write(&path, b"incomplete").unwrap();
        }
        let result = verify_for_restart(&path, &controller.offer.as_ref().unwrap().release);
        assert!(matches!(result, Err(ApplyError::DownloadAgain)));
        controller.tx.send(Event::Applied(result)).unwrap();
        controller.tick(&ctx, Channel::Beta, false);
        assert!(controller.open && controller.offer.is_some());
        assert!(!controller.ready && !controller.restart_requested && !controller.exit_ready());
        assert_eq!(controller.status, text("RustUpdateDownloadAgain"));
    }
    assert_eq!(std::fs::read(path).unwrap(), b"incomplete");
    controller.ready = true;
    controller
        .tx
        .send(Event::Applied(Err(ApplyError::Retry(text(
            "RustUpdateInstances",
        )))))
        .unwrap();
    controller.tick(&ctx, Channel::Beta, false);
    assert!(controller.ready && !controller.exit_ready());
    assert_eq!(controller.status, text("RustUpdateInstances"));
}

#[test]
fn approved_download_automatically_requests_restart_when_work_finishes() {
    let ctx = egui::Context::default();
    let offer = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    );
    let mut controller = Controller {
        offer: Some(offer.clone()),
        phase: Phase::Downloading(0),
        apply_when_ready: true,
        tools_confirmed: true,
        ..Default::default()
    };
    controller
        .tx
        .send(Event::Downloaded(0, Ok(offer.clone())))
        .unwrap();
    controller.tick(&ctx, Channel::Beta, false);
    controller.request_approved_restart(true, true);
    assert!(controller.ready && controller.apply_when_ready && !controller.restart_requested);
    controller.request_approved_restart(false, true);
    assert!(controller.restart_requested && !controller.apply_when_ready);

    let mut cancelled = Controller {
        offer: Some(offer.clone()),
        phase: Phase::Downloading(0),
        apply_when_ready: true,
        ..Default::default()
    };
    cancelled.cancel_update();
    cancelled.tx.send(Event::Downloaded(0, Ok(offer))).unwrap();
    cancelled.tick(&ctx, Channel::Beta, false);
    cancelled.request_approved_restart(false, false);
    assert!(!cancelled.restart_requested);
}
