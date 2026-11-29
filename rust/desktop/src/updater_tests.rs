//! Update checks, downloads and the Updates dialog.
use super::*;
use crate::update_check::tests::published_offer;
use crate::update_transfer::{ResponseSize, copy_response};
use std::io::Read;

#[test]
fn discovery_drops_readiness_for_changed_or_damaged_packages_but_keeps_a_sharing_retry() {
    let older = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.3.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.3.json.sig"),
    );
    let newer = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    );
    let ctx = egui::Context::default();
    let mut controller = Controller::default();
    for (offer, cached, ready) in [
        (older.clone(), CachedPackage::Unavailable, false),
        (older.clone(), CachedPackage::Verified, true),
        (older.clone(), CachedPackage::Unavailable, true),
        (older.clone(), CachedPackage::MissingOrDamaged, false),
        (older, CachedPackage::Verified, true),
        (newer.clone(), CachedPackage::Unavailable, false),
        (newer.clone(), CachedPackage::Verified, true),
        (newer, CachedPackage::MissingOrDamaged, false),
    ] {
        controller
            .tx
            .send(Event::Checked(0, Ok(Some(Discovered { offer, cached }))))
            .unwrap();
        controller.tick(&ctx, Channel::Beta, false);
        assert_eq!(controller.ready, ready);
        assert!(!controller.restart_requested && !controller.exit_ready());
    }
}

#[test]
fn bounded_transfer_reports_each_percentage_once_and_renders_download_progress() {
    struct ShortReads(usize);
    impl Read for ShortReads {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = buffer.len().min(self.0).min(2);
            buffer[..count].fill(7);
            self.0 -= count;
            Ok(count)
        }
    }
    let (tx, rx) = mpsc::channel();
    let mut output = vec![];
    copy_response(
        ShortReads(1000),
        &mut output,
        ResponseSize::Exact(1000),
        &Cancellation::default(),
        Some(&tx),
    )
    .unwrap();
    assert_eq!(output, vec![7; 1000]);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        (0..=100).collect::<Vec<_>>()
    );
    assert!(
        copy_response(
            ShortReads(1002),
            &mut Vec::new(),
            ResponseSize::Exact(1000),
            &Cancellation::default(),
            None
        )
        .is_err()
    );

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut controller = Controller {
        open: true,
        phase: Phase::Downloading(0),
        ..Default::default()
    };
    controller.tx.send(Event::Progress(0, 47)).unwrap();
    controller.tick(&ctx, Channel::Beta, false);
    let expected = format("RustUpdateProgress", &["47"]);
    assert_eq!(controller.status, expected);
    let mut visible = false;
    for _ in 0..3 {
        let frame = ctx.run_ui(egui::RawInput::default(), |_| {
            controller.show(&ctx, false, false)
        });
        if let Some(update) = &frame.platform_output.accesskit_update {
            visible |= update.nodes.iter().any(|(_, node)| {
                node.role() == egui::Role::ProgressIndicator
                    && node.label() == Some(expected.as_str())
            });
        }
        frame.drop_without_applying_deltas();
    }
    assert!(visible);
}

#[test]
fn obsolete_update_events_cannot_restore_previous_channel_or_progress() {
    let mut controller = Controller {
        channel: Channel::Stable,
        generation: 3,
        status: "current".into(),
        ..Default::default()
    };
    controller.tx.send(Event::Checked(2, Ok(None))).unwrap();
    controller
        .tx
        .send(Event::Downloaded(2, Err("old failure".into())))
        .unwrap();
    controller.tx.send(Event::Progress(2, 99)).unwrap();
    controller.tick(&egui::Context::default(), Channel::Stable, false);
    assert_eq!(controller.status, "current");
    assert!(!controller.ready);
    assert!(controller.offer.is_none());
}

#[test]
fn interrupted_discovery_releases_the_update_worker_and_allows_retry() {
    let ctx = egui::Context::default();
    let offer = published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    );
    let mut controller = Controller {
        offer: Some(offer),
        ready: true,
        ..Default::default()
    };
    let start = Instant::now();
    let settle = |controller: &mut Controller| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while controller.busy() {
            controller.tick_at(&ctx, Channel::Beta, false, start, |_, _| {
                unreachable!("manual checks must not trigger automatic retries")
            });
            assert!(Instant::now() < deadline, "update worker did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(controller.workers.idle());
    };

    controller.begin_check(&ctx, start, |_, _| panic!("fixture discovery unwind"));
    settle(&mut controller);
    assert_eq!(controller.status, text("RustUpdateWorkerFailed"));
    assert!(controller.ready && controller.offer.is_some());

    controller.begin_check(&ctx, start, |_, _| Ok(None));
    settle(&mut controller);
    assert_eq!(controller.status, text("RustUpdateCurrent"));
}

#[test]
fn shutdown_drains_held_update_check_before_final_close() {
    let ctx = egui::Context::default();
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    let temp = tempfile::tempdir().unwrap();
    let mut store = crate::SettingsStore::new(temp.path().into());
    app.settings = store.load().unwrap();
    app.store = Some(store);
    let (started, token) = mpsc::channel();
    let (release, held) = mpsc::channel();
    app.updater
        .begin_check(&ctx, Instant::now(), move |_, cancel| {
            started.send(cancel.clone()).unwrap();
            held.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(cancel.is_cancelled());
            Err(text("ActionResultCancelled").into())
        });
    let cancel = token.recv_timeout(Duration::from_secs(5)).unwrap();
    app.close(&ctx);
    assert!(cancel.is_cancelled());
    assert!(app.pending_exit && !app.exit_ready && !app.closing);
    assert_eq!(app.notice, Some(text("RustShutdownUpdates")));
    app.receive(&ctx);
    assert!(!app.exit_ready);
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app.exit_ready {
        app.receive(&ctx);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.updater.stop_and_drained());
    assert!(!app.updater.ready);
}

#[test]
fn channel_change_cannot_forget_old_worker_and_checks_resume_after_drain() {
    let ctx = egui::Context::default();
    let mut controller = Controller::default();
    let (started, token) = mpsc::channel();
    let (release, held) = mpsc::channel();
    controller.begin_check(&ctx, Instant::now(), move |channel, cancel| {
        assert_eq!(channel, Channel::Beta);
        started.send(cancel).unwrap();
        held.recv_timeout(Duration::from_secs(10)).unwrap();
        Err(CheckError::Unavailable("obsolete beta failure".into()))
    });
    let cancel = token.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!controller.stop_and_drained());
    controller.tick(&ctx, Channel::Stable, false);
    assert!(cancel.is_cancelled());
    assert!(!controller.busy());
    assert!(
        !controller.stop_and_drained(),
        "presentation idle is not worker completion"
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !controller.stop_and_drained() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    controller.tick(&ctx, Channel::Stable, false);
    assert_ne!(controller.status, "obsolete beta failure");
    controller.resume();
    controller.begin_check(&ctx, Instant::now(), |channel, _| {
        assert_eq!(channel, Channel::Stable);
        Ok(None)
    });
    while controller.busy() {
        controller.tick(&ctx, Channel::Stable, false);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(controller.status, text("RustUpdateCurrent"));
}

#[test]
fn later_closes_updates_and_preserves_the_verified_offer() {
    use crate::workspace_interaction_tests::{frame, workspace};

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    app.updater.open = true;
    app.updater.ready = true;
    app.updater.offer = Some(published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    ));
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    // Later, not the restart, takes initial focus and Enter; Tab reads in order.
    use crate::dialog_keyboard_tests::{assert_reading_order, focused, from_close, names, tab_cycle, tap};
    let mut render = |events| frame(&ctx, &mut app, events);
    assert_eq!(focused(&mut render).unwrap().name, text("RustUpdateLater"));
    let cycle = from_close(tab_cycle(&mut render));
    assert_eq!(names(&cycle).last(), Some(&text("RustUpdateLater").as_str()));
    assert!(names(&cycle).contains(&text("RustUpdateRestart").as_str()));
    assert_reading_order(&cycle);
    tap(&mut render, egui::Key::Enter, egui::Modifiers::NONE);
    drop(render);

    assert!(!app.updater.open && app.updater.ready);
    assert_eq!(
        app.updater.available_version(Channel::Beta),
        Some(&semver::Version::new(0, 50, 14)),
    );
    assert!(!app.updater.restart_requested && !app.updater.exit_ready());
    assert!(!app.closing && !app.exit_ready);
}

#[test]
fn opening_updates_refreshes_once_and_keeps_restart_ready_if_offline() {
    let ctx = egui::Context::default();
    let now = Instant::now();
    let mut controller = Controller {
        ready: true,
        offer: Some(published_offer(
            include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
            include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
        )),
        ..Default::default()
    };
    let (started, checking) = mpsc::channel();
    let (release, held) = mpsc::channel();
    controller.open_at(&ctx, now, move |channel, _| {
        started.send(channel).unwrap();
        held.recv_timeout(Duration::from_secs(5)).unwrap();
        Err(CheckError::Unavailable(text("RustUpdateFailed")))
    });
    assert_eq!(
        checking.recv_timeout(Duration::from_secs(5)).unwrap(),
        Channel::Beta,
    );
    assert!(controller.open && controller.ready && controller.busy());
    assert!(controller.phase == Phase::Checking);
    let generation = controller.generation;
    controller.open_at(&ctx, now, |_, _| panic!("overlapping discovery"));
    assert_eq!(controller.generation, generation);
    assert_eq!(controller.last, Some(now));
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while controller.busy() {
        controller.tick_at(&ctx, Channel::Beta, false, now, |_, _| {
            panic!("unexpected periodic discovery")
        });
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(controller.status, text("RustUpdateFailed"));
    assert!(controller.open && controller.ready && controller.offer.is_some());
    assert!(!controller.restart_requested && !controller.exit_ready());
}

#[test]
fn startup_check_is_async_and_hourly_checks_follow_the_channel_and_preference() {
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut controller = Controller {
        last: None,
        ..Default::default()
    };
    let (calls, received) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let startup = calls.clone();
    controller.tick_at(&ctx, Channel::Stable, false, start, move |channel, _| {
        startup.send(channel).unwrap();
        held.recv_timeout(Duration::from_secs(5)).unwrap();
        Ok(None)
    });
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)).unwrap(),
        Channel::Stable
    );
    assert!(controller.busy() && !controller.open);
    let tick = |controller: &mut Controller, periodic, now| {
        let calls = calls.clone();
        controller.tick_at(&ctx, Channel::Stable, periodic, now, move |channel, _| {
            calls.send(channel).unwrap();
            Ok(None)
        });
    };
    let hour = start + Duration::from_secs(3600);
    tick(&mut controller, true, hour);
    assert_eq!(controller.last, Some(start));
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while controller.busy() {
        tick(&mut controller, false, start);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    tick(&mut controller, true, hour - Duration::from_secs(1));
    tick(&mut controller, false, hour);
    assert_eq!(controller.last, Some(start));
    assert!(received.try_recv().is_err());
    tick(&mut controller, true, hour);
    assert_eq!(controller.last, Some(hour));
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)).unwrap(),
        Channel::Stable
    );
    assert!(!controller.open);
}

#[test]
fn update_offer_keeps_the_repository_header_in_place() {
    use crate::workspace_interaction_tests::{frame, workspace};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let bounds = |app: &mut crate::Workspace| {
        let output = frame(&ctx, app, vec![]);
        let access = output.platform_output.accesskit_update.as_ref().unwrap();
        let find = |label| {
            access.nodes.iter().find_map(|(_, node)| {
                (node.label() == Some(label))
                    .then(|| node.bounds())
                    .flatten()
            })
        };
        let result = (
            find(&text("ActivityTitle")).unwrap(),
            find(&text("UpdateShovel")),
        );
        output.drop_without_applying_deltas();
        result
    };
    let (before, none) = bounds(&mut app);
    assert!(none.is_none());
    app.updater.offer = Some(published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    ));
    let (after, update) = bounds(&mut app);
    assert_eq!(before, after);
    assert!(update.unwrap().x1 <= after.x0);
}
