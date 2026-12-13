//! App exit with accepted work, failed saves and pickers, and update-restart repository checks.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, frame, sidebar_click, until, workspace};

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shutdown_save_completion_and_failed_save_exit_recheck_accepted_native_work() {
    use shovel_core::branches::{Action, Changes, Checkout};
    let fixture = RepositoryFixture::new();
    let mut app = fixture.workspace();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| !app.tabs[0].loading);
    let profile = fixture._temp.path().join("profile");
    let mut store = SettingsStore::new(profile.clone());
    store.load().unwrap();
    store.save(&app.settings).unwrap();
    app.store = Some(store);

    // Start the shutdown save, then accept work before processing its completion.
    app.closing = true;
    app.save_preferences(&ctx);
    std::fs::write(fixture.root.join(".git/hooks/post-checkout"),
        "#!/bin/sh\ntouch .git/exit-hook-started\nwhile test ! -f .git/exit-hook-release; do sleep .05; done\ntouch .git/exit-hook-finished\n").unwrap();
    struct Release(PathBuf);
    impl Drop for Release {
        fn drop(&mut self) {
            let _ = std::fs::write(&self.0, b"");
        }
    }
    let release = Release(fixture.root.join(".git/exit-hook-release"));
    let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
    let start = snapshot
        .references
        .iter()
        .find(|r| r.name == "refs/heads/main")
        .unwrap()
        .clone();
    let review = Arc::new(
        fixture
            .git
            .working_copy(&fixture.root, &Cancellation::default())
            .unwrap(),
    );
    app.operations.submit_branch(
        "ActionTitleSwitchBranch",
        Action::Checkout {
            target: Checkout::New {
                name: "shutdown-held".into(),
                start,
                track: false,
            },
            review,
            changes: Changes::Keep,
            stash_message: String::new(),
        },
        &snapshot,
        fixture.git.clone(),
        &app.scheduler,
        &ctx,
    );
    until(&mut app, &ctx, |_| {
        fixture.root.join(".git/exit-hook-started").exists()
    });
    until(&mut app, &ctx, |app| !app.saving);
    assert!(!app.exit_ready && !app.closing);
    assert_eq!(
        app.notice.as_deref(),
        Some(strings::text("AppCommandRunningClose").as_str())
    );
    assert!(app.scheduler.has_accepted_work());

    // A competing writer causes a real failed save; the choice must not bypass
    // accepted work even if it was already open when a separate view submitted.
    let foreign = b"preserve competing profile bytes";
    std::fs::write(profile.join("settings.json"), foreign).unwrap();
    app.closing = true;
    app.save_preferences(&ctx);
    until(&mut app, &ctx, |app| !app.saving);
    assert!(app.confirm_exit_without_save);
    let loading = app.tabs[0].loading;
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::F5,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    )
    .drop_without_applying_deltas();
    assert_eq!(
        app.tabs[0].loading, loading,
        "failed-save decision must gate workspace shortcuts"
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("RustExitWithoutSaving"),
        egui::PointerButton::Primary,
    );
    assert!(!app.exit_ready && !app.confirm_exit_without_save);
    assert!(app.scheduler.has_accepted_work());
    assert_eq!(
        std::fs::read(profile.join("settings.json")).unwrap(),
        foreign
    );
    assert!(!fixture.root.join(".git/exit-hook-finished").exists());

    drop(release);
    until(&mut app, &ctx, |app| !app.scheduler.has_accepted_work());
    assert!(fixture.root.join(".git/exit-hook-finished").exists());
    assert_eq!(
        fixture.command(&["symbolic-ref", "--short", "HEAD"]),
        b"shutdown-held\n"
    );
    assert_eq!(std::fs::read(fixture.root.join("file")).unwrap(), b"base\n");
    app.confirm_exit_without_save = true;
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("RustExitWithoutSaving"),
        egui::PointerButton::Primary,
    );
    // The accepted checkout may have started a fresh history read. The
    // discard choice remains pending until that native read has drained.
    assert!(app.exit_ready || (app.pending_exit && app.discard_settings_on_exit));
    until(&mut app, &ctx, |app| app.exit_ready);
    assert_eq!(
        std::fs::read(profile.join("settings.json")).unwrap(),
        foreign
    );
}

#[test]
fn shutdown_failed_save_stay_open_and_retry_preserve_competing_profile() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    let mut store = SettingsStore::new(temp.path().into());
    app.settings = store.load().unwrap();
    store.save(&app.settings).unwrap();
    app.store = Some(store);
    let foreign = b"other writer";
    std::fs::write(temp.path().join("settings.json"), foreign).unwrap();
    app.close(&ctx);
    until(&mut app, &ctx, |app| !app.saving);
    assert!(app.confirm_exit_without_save);
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("RustStayOpen"),
        egui::PointerButton::Primary,
    );
    assert!(!app.confirm_exit_without_save && !app.exit_ready && !app.closing);
    // A deliberate second close retries, but cannot overwrite another writer.
    app.close(&ctx);
    until(&mut app, &ctx, |app| !app.saving);
    assert!(app.confirm_exit_without_save);
    assert_eq!(
        std::fs::read(temp.path().join("settings.json")).unwrap(),
        foreign
    );
    sidebar_click(
        &ctx,
        &mut app,
        &strings::text("RustExitWithoutSaving"),
        egui::PointerButton::Primary,
    );
    assert!(app.exit_ready);
    assert_eq!(
        std::fs::read(temp.path().join("settings.json")).unwrap(),
        foreign
    );
}

fn shutdown_drains_real_automatic_fetch_then_preserves_save_or_discard_intent(discard: bool) {
    let fixture = RepositoryFixture::with_remote();
    let script = fixture._temp.path().join("held-upload-pack.sh");
    let marker = fixture._temp.path().join("fetch-started");
    let marker_shell = marker.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{marker_shell}'\nsleep 60\nexit 1\n"),
    )
    .unwrap();
    let upload = format!("sh '{}'", script.to_string_lossy().replace('\\', "/"));
    fixture.command(&["config", "remote.origin.uploadpack", &upload]);
    let ctx = egui::Context::default();
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| !app.tabs[0].loading);
    let profile = fixture._temp.path().join("profile");
    let mut store = SettingsStore::new(profile.clone());
    store.load().unwrap();
    store.save(&app.settings).unwrap();
    app.store = Some(store);
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(true));
    app.auto_fetch.due_now(fixture.root.clone());
    until(&mut app, &ctx, |_| marker.exists());
    assert!(!app.auto_fetch.drained());
    if !discard {
        use shovel_core::{
            scheduler::{Lane, Outcome},
            working::Action,
        };
        std::fs::write(fixture.root.join("during-fetch"), b"staged while fetching\n").unwrap();
        let review = fixture.git.working_copy(&fixture.root, &Cancellation::default()).unwrap();
        let entry = review.entries.iter().find(|e| e.path == "during-fetch").unwrap().clone();
        let git = fixture.git.clone();
        let (sent, staged) = mpsc::channel();
        app.scheduler.submit(
            review.repository.identity.fingerprint.clone(),
            shovel_core::case::path_key(&review.repository.common_directory),
            "fixture stage during automatic fetch".into(),
            Lane::WorkingCopy,
            move || {
                let completed = git
                    .execute_working(&review, &Action::Stage(vec![entry]), None)
                    .unwrap();
                sent.send(completed.succeeded()).unwrap();
                Outcome::Succeeded
            },
            |_| panic!("stage was removed"),
        );
        // A hang guard like the others: 10 s tripped while the machine was loaded.
        assert!(staged.recv_timeout(std::time::Duration::from_secs(60)).unwrap());
        assert_eq!(fixture.command(&["show", ":during-fetch"]), b"staged while fetching\n");
        assert!(app.scheduler.active_records().iter().any(|r| r.running && r.lane == Lane::Fetch));
    }
    let original_head = fixture.command(&["rev-parse", "HEAD"]);
    let original_index = fixture.command(&["ls-files", "--stage", "-z"]);
    let foreign = b"other writer; exit without saving must preserve this";
    if discard {
        std::fs::write(profile.join("settings.json"), foreign).unwrap();
        app.confirm_exit_without_save = true;
        app.exit_without_saving(&ctx);
    } else {
        app.close(&ctx);
    }
    assert!(app.pending_exit && !app.exit_ready && !app.closing);
    assert_eq!(app.discard_settings_on_exit, discard);
    assert_eq!(app.notice, Some(strings::text("RustShutdownBackground")));
    let started = std::time::Instant::now();
    until(&mut app, &ctx, |app| app.exit_ready);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "automatic fetch cancellation must drain instead of waiting for the 60-second transport"
    );
    assert!(app.auto_fetch.drained());
    assert!(!app.scheduler.has_accepted_work());
    assert_eq!(
        app.operations.background_count(),
        1,
        "shutdown must not start another automatic fetch"
    );
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), original_head);
    assert_eq!(
        fixture.command(&["ls-files", "--stage", "-z"]),
        original_index
    );
    assert_eq!(std::fs::read(fixture.root.join("file")).unwrap(), b"base\n");
    if discard {
        assert_eq!(
            std::fs::read(profile.join("settings.json")).unwrap(),
            foreign
        );
    } else {
        let saved = SettingsStore::new(profile).load().unwrap();
        assert_eq!(saved.repositories(), vec![fixture.root.clone()]);
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shutdown_drains_real_automatic_fetch_then_saves_on_close() {
    shutdown_drains_real_automatic_fetch_then_preserves_save_or_discard_intent(false);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shutdown_drains_real_automatic_fetch_then_exits_without_saving() {
    shutdown_drains_real_automatic_fetch_then_preserves_save_or_discard_intent(true);
}

#[test]
fn shutdown_waits_for_tool_handoff_completion() {
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    let profile = tempfile::tempdir().unwrap();
    let mut store = SettingsStore::new(profile.path().into());
    app.settings = store.load().unwrap();
    app.store = Some(store);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    app.begin_tool_handoff(&ctx, move || {
        started_tx.send(()).unwrap();
        release_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        Ok(())
    });
    started_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let closed = std::time::Instant::now();
    app.close(&ctx);
    assert!(app.pending_exit && !app.exit_ready);
    assert!(!app.external_tools_opened);
    // The wait starts silently: no notice and no dimmed, disabled window at first...
    let notice = strings::text("RustShutdownReads");
    let shown = |app: &mut Workspace| {
        let output = frame(&ctx, app, vec![]);
        let painted = output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == notice)
        });
        output.drop_without_applying_deltas();
        (painted, app.exit_wait_visible(&ctx))
    };
    let quiet = shown(&mut app);
    // On a loaded machine that frame alone can outlast the quiet wait; only a faster one proves it.
    if closed.elapsed() < crate::workspace_lifecycle::QUIET_EXIT_WAIT {
        assert_eq!(quiet, (false, false));
    }
    assert_eq!(app.notice.as_deref(), Some(notice.as_str()));
    // ...and says so once it outlasts the quiet wait: one frame then, none polling meanwhile.
    let main = crate::idle_tests::Loop::new(&ctx);
    let quiet = crate::workspace_lifecycle::QUIET_EXIT_WAIT;
    let waiting = main.run(&ctx, &mut app, std::time::Instant::now() + quiet + std::time::Duration::from_millis(300));
    eprintln!("exit waiting {} ms: {} frames", (quiet + std::time::Duration::from_millis(300)).as_millis(), waiting.len());
    // This frame and the one that shows the wait. The close and this loop's first frame both
    // ask for that one; egui may deliver the second ask as one more frame. Polling would be
    // dozens (a 25 ms poll is 24; a busy loop was 183).
    assert!(waiting.len() <= 3, "frames while waiting: {waiting:?}");
    assert_eq!(shown(&mut app), (true, true));
    // The handoff's worker ending wakes the window, which then exits.
    release_tx.send(()).unwrap();
    main.until(&ctx, &mut app, |app| app.exit_ready);
    assert!(app.external_tools_opened);
    assert!(app.read_workers.cancel_and_drained());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn update_restart_checks_known_identity_and_index_conflicts_without_touching_git_state() {
    use crate::update_restart::{Repository, check_repositories};
    let repo = RepositoryFixture::new();
    let mut target = Repository {
        path: repo.root.clone(),
        observed: None,
        identity_blocked: false,
    };
    let inspect =
        |target: &Repository| check_repositories(Some(&repo.git), std::slice::from_ref(target));
    assert!(check_repositories(None, &[]).is_ok());
    assert!(
        check_repositories(None, std::slice::from_ref(&target))
            .unwrap_err()
            .contains(repo.root.to_str().unwrap())
    );
    std::fs::write(repo.root.join("untracked"), "user edit").unwrap();
    inspect(&target).unwrap();
    target.observed = Some(shovel_core::identity::read(&repo.root).unwrap());
    let other = RepositoryFixture::new();
    target.path = other.root.clone();
    assert!(inspect(&target).is_err());
    target.path = repo.root.clone();
    target.identity_blocked = true;
    assert!(inspect(&target).is_err());
    target.identity_blocked = false;
    repo.command(&["switch", "-c", "side"]);
    std::fs::write(repo.root.join("file"), "side\n").unwrap();
    repo.command(&["commit", "-am", "side"]);
    repo.command(&["switch", "main"]);
    std::fs::write(repo.root.join("file"), "main\n").unwrap();
    repo.command(&["commit", "-am", "main"]);
    let result = shovel_core::process::run(
        &repo.git.request(
            &repo.root,
            ["merge", "--no-edit", "side"],
            shovel_core::process::Lifetime::AcceptedCommand,
            65_536,
        ),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert_eq!(result.exit_code, 1);
    assert!(repo.root.join(".git/MERGE_HEAD").is_file());
    assert!(inspect(&target).is_err());
    repo.command(&["merge", "--quit"]);
    assert!(!repo.root.join(".git/MERGE_HEAD").exists());
    let unresolved = repo.command(&["ls-files", "-u", "-z"]);
    assert!(!unresolved.is_empty());
    let index = std::fs::read(repo.root.join(".git/index")).unwrap();
    assert!(inspect(&target).is_err());
    assert_eq!(std::fs::read(repo.root.join(".git/index")).unwrap(), index);
    assert_eq!(repo.command(&["ls-files", "-u", "-z"]), unresolved);
    std::fs::write(repo.root.join("file"), "resolved\n").unwrap();
    repo.command(&["add", "file"]);
    inspect(&target).unwrap();
    assert_eq!(
        std::fs::read(repo.root.join("untracked")).unwrap(),
        b"user edit"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn update_restart_blocks_an_active_bisect_and_preserves_its_state() {
    use crate::update_restart::{Repository, check_repositories};
    let repo = RepositoryFixture::new();
    let target = Repository {
        path: repo.root.clone(),
        observed: Some(shovel_core::identity::read(&repo.root).unwrap()),
        identity_blocked: false,
    };
    for content in ["middle\n", "tip\n"] {
        std::fs::write(repo.root.join("file"), content).unwrap();
        repo.command(&["commit", "-am", content.trim()]);
    }
    repo.command(&["bisect", "start", "HEAD", "HEAD~2"]);
    let state = repo.root.join(".git/BISECT_START");
    let before = std::fs::read(&state).unwrap();
    let head = repo.command(&["rev-parse", "HEAD"]);
    let index = std::fs::read(repo.root.join(".git/index")).unwrap();
    let targets = std::slice::from_ref(&target);
    assert!(check_repositories(Some(&repo.git), targets).is_err());
    assert_eq!(std::fs::read(state).unwrap(), before);
    assert_eq!(repo.command(&["rev-parse", "HEAD"]), head);
    assert_eq!(std::fs::read(repo.root.join(".git/index")).unwrap(), index);
    repo.command(&["bisect", "reset"]);
    check_repositories(Some(&repo.git), targets).unwrap();
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn update_restart_checks_index_without_enumerating_large_reference_sets() {
    use crate::update_restart::{Repository, check_repositories};
    use std::fmt::Write;

    let repo = RepositoryFixture::new();
    let head = repo.command(&["rev-parse", "HEAD"]);
    let oid = std::str::from_utf8(&head).unwrap().trim();
    let suffix = "long-reference".repeat(15);
    let mut packed = String::from("# pack-refs with: sorted\n");
    for n in 0..17_000 {
        writeln!(packed, "{oid} refs/tags/{n:05}-{suffix}").unwrap();
    }
    let refs = repo.root.join(".git/packed-refs");
    std::fs::write(&refs, &packed).unwrap();
    // Opening such a repository succeeds (0.91.2); the restart check must too,
    // and it must leave refs, HEAD and the index untouched.
    repo.git.inspect(&repo.root, &Cancellation::default()).unwrap();
    let index = std::fs::read(repo.root.join(".git/index")).unwrap();
    let target = Repository {
        path: repo.root.clone(),
        observed: Some(shovel_core::identity::read(&repo.root).unwrap()),
        identity_blocked: false,
    };
    check_repositories(Some(&repo.git), &[target]).unwrap();
    assert_eq!(std::fs::read_to_string(refs).unwrap(), packed);
    assert_eq!(repo.command(&["rev-parse", "HEAD"]), head);
    assert_eq!(std::fs::read(repo.root.join(".git/index")).unwrap(), index);
}

#[test]
fn shutdown_refuses_open_repository_picker_and_keeps_single_picker() {
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    let profile = tempfile::tempdir().unwrap();
    let mut store = SettingsStore::new(profile.path().into());
    app.settings = store.load().unwrap();
    app.store = Some(store);
    let (release_tx, release_rx) = mpsc::channel();
    app.begin_repository_picker(&ctx, move || {
        release_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        None
    });
    app.begin_repository_picker(&ctx, || panic!("duplicate picker"));
    app.close(&ctx);
    assert!(!app.pending_exit && !app.closing && !app.exit_ready);
    assert_eq!(app.errors.current(), Some(strings::text("RustRepositoryChooserOpen").as_str()));
    release_tx.send(()).unwrap();
    until(&mut app, &ctx, |app| app.repository_picker.is_none());
    app.close(&ctx);
    until(&mut app, &ctx, |app| app.exit_ready);
    assert!(app.read_workers.cancel_and_drained());
}
