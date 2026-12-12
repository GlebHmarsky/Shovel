//! Repository tabs: drag, close, restore, names, retained owners and path identity.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, accessibility, button, frame, sidebar_click, sidebar_point, until, workspace};
use eframe::App;

#[test]
fn tab_drag_preserves_selection_restores_on_escape_and_saves_on_drop() {
    let mut app = workspace();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tree = accessibility(&ctx, &mut app, vec![]);
    let center = |label| {
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap();
        let r = node.bounds().unwrap();
        egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32)
    };
    let a = center("Alpha");
    let b = center("Bravo");
    let c = center("Charlie");
    let send =
        |app: &mut Workspace, events| frame(&ctx, app, events).drop_without_applying_deltas();
    // What a frame painted, read after the frame is released.
    let painted = |app: &mut Workspace, events| {
        let mut output = frame(&ctx, app, events);
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        shapes
    };
    for cancel in [true, false] {
        let below = egui::pos2(c.x, 400.);
        for events in [
            vec![egui::Event::PointerMoved(a)],
            vec![button(a, true)],
            vec![egui::Event::PointerMoved(a + egui::vec2(10., 0.))],
            vec![egui::Event::PointerMoved(b)],
            vec![egui::Event::PointerMoved(below)],
        ] {
            send(&mut app, events);
        }
        let preview = painted(&mut app, vec![]);
        let floating_label = |shapes: &[egui::epaint::ClippedShape]| {
            shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Alpha" && t.pos.y > below.y))
        };
        assert!(
            floating_label(&preview),
            "the drag label follows the pointer below the strip"
        );
        assert!(preview.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.rect.contains(c) && r.rect.width() > (c.x - b.x) * 0.9 && r.stroke.width == 2.)));
        assert_eq!(app.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [2, 3, 1]);
        assert_eq!(app.tabs[app.selected].id, 2);
        if cancel {
            send(
                &mut app,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(!floating_label(&painted(&mut app, vec![button(below, false)])));
        if cancel {
            assert_eq!(app.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3]);
        } else {
            assert_eq!(
                app.settings.repositories(),
                ["Bravo", "Charlie", "Alpha"].map(PathBuf::from)
            );
        }
    }
}

#[test]
fn restoring_twenty_tabs_keeps_the_last_selected_repository_and_loads_only_its_history() {
    let fixture = RepositoryFixture::new();
    let profile = fixture._temp.path().join("profile");
    let mut store = SettingsStore::new(profile.clone());
    let mut settings = store.load().unwrap();
    let candidates: Vec<_> = (0..23)
        .map(|i| fixture._temp.path().join(format!("other-{i}")))
        .collect();
    let mut saved = vec![
        String::from("relative"),
        candidates[0].to_string_lossy().replace('\\', "/"),
    ];
    saved.extend(candidates.iter().map(|p| p.to_string_lossy().into_owned()));
    saved.push(fixture.root.to_string_lossy().into_owned());
    settings.set("RepositoryPaths", serde_json::json!(saved));
    settings.set(
        "SelectedRepositoryPath",
        serde_json::json!(fixture.root.to_string_lossy().to_uppercase()),
    );
    settings.set("AutoFetchEnabled", serde_json::json!(false));
    store.save(&settings).unwrap();
    let mut store = SettingsStore::new(profile);
    let restored = store.load().unwrap();
    let paths = restored.repositories();
    assert_eq!(paths.len(), 20);
    assert!(
        paths[..19]
            .iter()
            .zip(&candidates[..19])
            .all(|(a, b)| Workspace::same_path(a, b))
    );
    assert_eq!(paths[19], fixture.root);
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    app.sender
        .send(Event::Initialized(
            Box::new(restored),
            Box::new(store),
            Ok((*fixture.git).clone()),
            None,
        ))
        .unwrap();
    app.receive(&ctx);
    assert_eq!(app.selected, 19);
    assert!(
        app.tabs[..19]
            .iter()
            .all(|t| !t.loading && t.history.is_none() && t.error.is_none())
    );
    until(&mut app, &ctx, |a| !a.tabs[19].loading);
    assert_eq!(
        app.tabs[19].history.as_ref().unwrap().snapshot.worktree,
        fixture.root
    );
    assert!(
        app.tabs[..19]
            .iter()
            .all(|t| t.rows.is_none() && t.history.is_none() && t.error.is_none())
    );
}

#[test]
fn duplicate_tab_names_use_the_shortest_distinct_path_and_keep_equal_slots() {
    let mut app = workspace();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.tabs.clear();
    let paths = [
        r"C:\projects\client\tools\Shovel",
        r"D:\projects\server\tools\shovel",
        r"C:\games\Aurora",
        r"Z:\",
    ];
    for path in paths {
        app.ensure_tab(PathBuf::from(path));
    }
    let names = [
        r"client\tools\Shovel",
        r"server\tools\shovel",
        "Aurora",
        r"Z:\",
    ];
    assert_eq!(app.tabs.iter().map(Tab::name).collect::<Vec<_>>(), names);
    let tree = accessibility(&ctx, &mut app, vec![]);
    let nodes = &tree.nodes;
    let mut widths = Vec::new();
    for (name, path) in names.into_iter().zip(paths) {
        let node = nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some(name) && node.description() == Some(path))
            .unwrap();
        let rect = node.bounds().unwrap();
        widths.push(rect.x1 - rect.x0);
    }
    assert!(widths.iter().all(|w| (*w - widths[0]).abs() < 1.1));
    app.close_tab(app.tabs[1].id, &ctx);
    assert_eq!(app.tabs[0].name(), "Shovel");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn inactive_tab_menu_targets_its_own_repository_without_activating_it() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.truncate(2);
    app.selected = 0;
    app.tabs[0].path = temp.path().join("active");
    app.tabs[1].path = temp.path().join("inactive");
    std::fs::create_dir(&app.tabs[0].path).unwrap();
    app.settings.set("BashExecutable", serde_json::json!(temp.path().join("absent-bash.exe")));
    sidebar_click(&ctx, &mut app, "inactive", egui::PointerButton::Secondary);
    assert!(sidebar_point(&ctx, &mut app, &strings::text("RepositoryOpenExplorer"))
        .is_some_and(|(_, disabled)| !disabled));
    sidebar_click(&ctx, &mut app, &strings::text("RepositoryOpenConsole"), egui::PointerButton::Primary);
    // Tool failures show in the Open In error dialog.
    until(&mut app, &ctx, |app| app.tool_error.is_some());
    assert_eq!(app.tool_error.as_deref(), Some(strings::text("RepositoryUnavailable").as_str()));
    assert_eq!(app.selected, 0);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn closing_and_reopening_during_initialization_keeps_owner_and_result() {
    let fixture = RepositoryFixture::new();
    let mut app = fixture.workspace();
    let ctx = egui::Context::default();
    app.open(fixture.root.clone(), &ctx);
    let id = app.tabs[0].id;
    assert!(app.tabs[0].loading);
    app.close_tab(id, &ctx);
    assert!(app.tabs.is_empty());
    assert!(app.retained_tabs[0].loading);
    app.open(fixture.root.clone(), &ctx);
    assert_eq!(app.tabs[0].id, id);
    assert!(
        !app.tabs[0].refresh_again,
        "reattachment must not schedule duplicate initialization"
    );
    app.close_tab(id, &ctx);
    until(&mut app, &ctx, |app| !app.retained_tabs[0].loading);
    assert!(app.retained_tabs[0].error.is_none());
    assert_eq!(app.retained_tabs[0].rows.as_ref().unwrap().len(), 1);
    app.open(fixture.root.clone(), &ctx);
    assert_eq!(app.tabs[0].id, id);
    assert!(!app.tabs[0].loading);
    assert!(app.retained_tabs.is_empty());
    assert_eq!(app.settings.repositories(), [fixture.root]);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn accepted_checkout_hook_finishes_with_no_tabs_and_reopening_observes_result() {
    use shovel_core::branches::{Action, Changes, Checkout};
    let fixture = RepositoryFixture::new();
    let mut app = fixture.workspace();
    let ctx = egui::Context::default();
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| !app.tabs[0].loading);
    let id = app.tabs[0].id;
    let before_head = fixture.command(&["rev-parse", "HEAD"]);
    let before_index = fixture.command(&["ls-files", "--stage", "-z"]);
    std::fs::write(fixture.root.join(".git/hooks/post-checkout"),
        "#!/bin/sh\ntouch .git/hook-started\nwhile test ! -f .git/hook-release; do sleep .05; done\ntouch .git/hook-finished\n").unwrap();
    // Ensure an assertion cannot strand the deliberately held native command.
    struct Release(PathBuf);
    impl Drop for Release {
        fn drop(&mut self) {
            let _ = std::fs::write(&self.0, b"");
        }
    }
    let release = Release(fixture.root.join(".git/hook-release"));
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
                name: "retained".into(),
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
        fixture.root.join(".git/hook-started").exists()
    });
    app.close_tab(id, &ctx);
    assert!(app.tabs.is_empty() && app.scheduler.has_accepted_work());
    app.close(&ctx);
    assert!(
        !app.exit_ready && !app.closing,
        "accepted work must block shutdown"
    );
    app.prune_retained_tabs();
    assert!(app.retained_tabs.iter().any(|t| t.id == id));
    drop(release);
    until(&mut app, &ctx, |app| !app.scheduler.has_accepted_work());
    app.receive(&ctx);
    assert!(fixture.root.join(".git/hook-finished").exists());
    assert_eq!(
        fixture.command(&["symbolic-ref", "--short", "HEAD"]),
        b"retained\n"
    );
    assert_eq!(fixture.command(&["rev-parse", "HEAD"]), before_head);
    assert_eq!(
        fixture.command(&["ls-files", "--stage", "-z"]),
        before_index
    );
    assert_eq!(std::fs::read(fixture.root.join("file")).unwrap(), b"base\n");
    assert!(app.retained_tabs[0].refresh_again);
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| !app.tabs[0].loading);
    assert_eq!(app.tabs[0].id, id);
    assert_eq!(
        app.tabs[0]
            .history
            .as_ref()
            .unwrap()
            .snapshot
            .branch
            .as_deref(),
        Some("retained")
    );
}

/// A Push running in a tab not shown spins on that tab, with the action in its tooltip. When
/// it ends there, the tab's ahead count updates at once (the tab strip reads it) and a green
/// badge says it succeeded, all without opening the tab; opening it clears the badge and shows
/// nothing left to push. A failed Push in the background leaves a red badge instead.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_push_that_ends_in_a_background_tab_spins_then_updates_its_counts_and_badge() {
    use shovel_core::divergence::State;
    let ahead = RepositoryFixture::from("workspace-three-ahead", |fixture, dir| {
        let remote = dir.join("remote.git");
        fixture.command(&["clone", "--bare", ".", remote.to_str().unwrap()]);
        fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()]);
        fixture.command(&["fetch", "origin"]);
        fixture.command(&["branch", "--set-upstream-to=origin/main"]);
        for message in ["one", "two", "three"] {
            fixture.command(&["-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", message]);
        }
    });
    let other = RepositoryFixture::new();
    let git_dir = ahead.root.join(".git");
    std::fs::write(
        git_dir.join("hooks/pre-push"),
        "#!/bin/sh\n: > .git/push-entered\nwhile [ ! -f .git/push-release ]; do sleep 0.05; done\ntest ! -f .git/push-fail\n",
    )
    .unwrap();
    struct Release(PathBuf);
    impl Drop for Release {
        fn drop(&mut self) {
            let _ = std::fs::write(&self.0, b"");
        }
    }
    let release = Release(git_dir.join("push-release"));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = ahead.workspace();
    app.operations.set_authentication_helper(crate::test_askpass());
    // Frames, as the app runs them: the toolbar, the tab strip and the watchers.
    let run = |app: &mut Workspace, ready: &dyn Fn(&Workspace) -> bool| {
        let start = std::time::Instant::now();
        loop {
            app.receive(&ctx);
            frame(&ctx, app, vec![]).drop_without_applying_deltas();
            if ready(app) {
                return;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(60), "hang guard");
            thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let counts = |app: &Workspace| app.tab_markers.summary(&app.tabs[0]).counts();
    // The first tab's spoken description (path, then its work or badge) and the badge discs
    // the strip painted, read from one released frame.
    let (green, red) = (crate::workspace_style::Palette::change_status('A', true), crate::workspace_style::Palette::change_status('D', true));
    let strip = |app: &mut Workspace| {
        let output = crate::workspace_interaction_tests::released(frame(&ctx, app, vec![]));
        let tree = output.platform_output.accesskit_update.expect("accessibility is on");
        let description = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::Tab)
            .min_by(|(_, a), (_, b)| a.bounds().unwrap().x0.total_cmp(&b.bounds().unwrap().x0))
            .and_then(|(_, node)| node.description().map(str::to_owned))
            .unwrap_or_default();
        let badges: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Circle(circle) if [green, red].contains(&circle.fill) => Some(circle.fill),
                _ => None,
            })
            .collect();
        (description, badges)
    };
    let watch = |app: &mut Workspace, ready: &dyn Fn(&Workspace, &str, &[egui::Color32]) -> bool| {
        let start = std::time::Instant::now();
        loop {
            app.receive(&ctx);
            let (description, badges) = strip(app);
            if ready(app, &description, &badges) {
                return (description, badges);
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(60), "hang guard: {description} {badges:?}");
            thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let working = strings::text("Push");
    app.open(ahead.root.clone(), &ctx);
    run(&mut app, &|app| app.tabs[0].divergence.state() == State::Available { ahead: 3, behind: 0 });
    sidebar_click(&ctx, &mut app, &strings::text("Push"), egui::PointerButton::Primary);
    run(&mut app, &|_| git_dir.join("push-entered").exists());
    app.open(other.root.clone(), &ctx);
    assert_eq!(app.selected, 1);
    // The push holds in its hook: the first tab spins, naming the Push.
    let (_, badges) = watch(&mut app, &|_, description, _| description.contains(&working));
    assert!(badges.is_empty());
    assert!(app.tab_markers.outcome(app.tabs[0].id).is_none());
    drop(release);
    run(&mut app, &|app| !app.scheduler.has_accepted_work());
    // The background tab compares again on its own; the tab strip reads its counts, and the
    // tab shows that the push succeeded.
    run(&mut app, &|app| counts(app) == (0, 0) && !app.tabs[0].divergence.display().settling);
    assert_eq!(app.selected, 1);
    let (description, badges) = watch(&mut app, &|_, _, badges| !badges.is_empty());
    assert_eq!(badges, [green]);
    let (outcome, lapses) = app.tab_markers.outcome(app.tabs[0].id).expect("a success badge");
    assert!(!outcome.failed && lapses.is_some(), "a success badge lapses");
    assert!(description.contains(&outcome.text), "{description}");
    // Back on the tab, its first frame already has nothing to push, and its History read
    // keeps that. Opening it clears the badge.
    app.select_tab(0, &ctx);
    let display = app.tabs[0].divergence.display();
    assert_eq!((display.ahead, display.behind), (None, None));
    run(&mut app, &|app| !app.tabs[0].loading && !app.tabs[0].refresh_again && !app.tabs[0].view.stale);
    let display = app.tabs[0].divergence.display();
    assert_eq!((display.ahead, display.state), (None, State::Available { ahead: 0, behind: 0 }));
    assert!(!app.operations.busy(crate::operations::NetworkAction::Push, &ahead.root));
    assert!(app.tab_markers.outcome(app.tabs[0].id).is_none());

    // A push that fails while its tab is in the background leaves a red badge until opened.
    for file in ["push-entered", "push-release"] {
        std::fs::remove_file(git_dir.join(file)).unwrap();
    }
    std::fs::write(git_dir.join("push-fail"), b"").unwrap();
    let release = Release(git_dir.join("push-release"));
    ahead.command(&["-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", "four"]);
    app.refresh(&ctx);
    run(&mut app, &|app| app.tabs[0].divergence.state() == State::Available { ahead: 1, behind: 0 } && !app.tabs[0].loading);
    sidebar_click(&ctx, &mut app, &strings::text("Push"), egui::PointerButton::Primary);
    run(&mut app, &|_| git_dir.join("push-entered").exists());
    app.select_tab(1, &ctx);
    drop(release);
    run(&mut app, &|app| !app.scheduler.has_accepted_work());
    // The failure's dialog greys the workspace until Escape closes it; the badge outlasts it.
    run(&mut app, &|app| app.operations.failure_path().is_some());
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    for pressed in [true, false] {
        let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(&ctx, &mut app, vec![escape]).drop_without_applying_deltas();
    }
    assert!(app.operations.failure_path().is_none(), "Escape closes the failure dialog");
    let (description, badges) = watch(&mut app, &|_, _, badges| !badges.is_empty());
    assert_eq!(badges, [red]);
    let (outcome, lapses) = app.tab_markers.outcome(app.tabs[0].id).expect("a failure badge");
    assert!(outcome.failed && lapses.is_none(), "a failure badge stays until the tab is opened");
    assert!(description.contains(&outcome.text), "{description}");
    app.select_tab(0, &ctx);
    let (_, badges) = strip(&mut app);
    assert!(badges.is_empty() && app.tab_markers.outcome(app.tabs[0].id).is_none());
}

#[test]
fn idle_retirement_never_evicts_initializing_owner_and_keeps_recent_three() {
    let mut app = workspace();
    let ctx = egui::Context::default();
    app.tabs[0].loading = true;
    for name in ["Delta", "Echo", "Foxtrot", "Golf"] {
        app.open(name.into(), &ctx);
    }
    let ids = app.tabs.iter().map(|t| t.id).collect::<Vec<_>>();
    for id in ids {
        app.close_tab(id, &ctx);
    }
    assert_eq!(app.retained_tabs.len(), 4);
    assert_eq!(app.retained_tabs[0].id, 1);
    app.sender
        .send(Event::Failed(
            1,
            0,
            history_view::Failure {
                message: "fixture failure".into(),
                identity: false,
            },
        ))
        .unwrap();
    app.receive(&ctx);
    assert_eq!(app.retained_tabs.len(), 3);
    assert!(!app.retained_tabs.iter().any(|t| t.id == 1));
}

#[test]
fn middle_close_and_keyboard_selection_preserve_tab_owner_and_saved_order() {
    let mut app = workspace();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tree = accessibility(&ctx, &mut app, vec![]);
    let node = &tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Bravo"))
        .unwrap()
        .1;
    let rect = node.bounds().unwrap();
    let pos = egui::pos2(
        (rect.x0 + rect.x1) as f32 / 2.,
        (rect.y0 + rect.y1) as f32 / 2.,
    );
    for events in [
        vec![egui::Event::PointerMoved(pos)],
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Middle,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ] {
        frame(&ctx, &mut app, events).drop_without_applying_deltas();
    }
    assert_eq!(app.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(app.tabs[app.selected].id, 3);
    assert_eq!(app.retained_tabs[0].id, 2);
    // Egui 0.37 tracks held modifiers through its explicit modifier event.
    let modifiers = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };
    ctx.run_ui(
        egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900., 620.),
            )),
            ..Default::default()
        },
        |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
    )
    .drop_without_applying_deltas();
    assert_eq!(app.tabs[app.selected].id, 1);
    assert_eq!(
        app.settings.repositories(),
        ["Alpha", "Charlie"].map(PathBuf::from)
    );
    app.tab_action(workspace_tabs::TabAction::CloseOthers(1), &ctx);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].id, 1);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn selected_dos_alias_binds_waiting_fetch_and_reuses_the_verified_tab_and_preview() {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let mut fixture = RepositoryFixture::with_remote();
    let long = fixture._temp.path().join("Repository With A Long Name");
    std::fs::rename(&fixture.root, &long).unwrap();
    fixture.root = long;
    let wide: Vec<_> = fixture
        .root
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut buffer = vec![0; 32768];
    let len = unsafe { GetShortPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) }
        as usize;
    assert!(len > 0 && len < buffer.len());
    let alias = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len]));
    let ctx = egui::Context::default();
    let mut app = fixture.workspace();
    let mut store = SettingsStore::new(fixture._temp.path().join("profile"));
    store.load().unwrap();
    app.store = Some(store);
    let identity = shovel_core::identity::read(&alias).unwrap();
    app.remember_identity(
        &alias,
        identity
            .previous_fingerprint()
            .unwrap_or(&identity.fingerprint),
    );
    app.open(alias.clone(), &ctx);
    let owner = app.tabs[0].id;
    app.operations.defer_network(
        crate::operations::Kind::Fetch,
        &alias,
        &app.settings,
        &app.scheduler,
        &ctx,
    );
    app.operations.defer_network(
        crate::operations::Kind::Fetch,
        &fixture.root,
        &app.settings,
        &app.scheduler,
        &ctx,
    );
    app.close_tab(owner, &ctx);
    until(&mut app, &ctx, |app| !app.scheduler.has_accepted_work());
    let records = app.scheduler.records();
    let completed = |outcome| {
        records
            .iter()
            .filter(|r| r.outcome == Some(outcome))
            .count()
    };
    assert_eq!(completed(shovel_core::scheduler::Outcome::Succeeded), 1);
    if !Workspace::same_path(&alias, &fixture.root) {
        assert_eq!(completed(shovel_core::scheduler::Outcome::Coalesced), 1);
    }
    assert_eq!(
        fixture.command(&["rev-parse", "refs/remotes/origin/main"]),
        fixture.command(&["rev-parse", "HEAD"])
    );
    assert_eq!(
        app.known_identity(&alias).as_deref(),
        Some(identity.fingerprint.as_str())
    );
    app.open(fixture.root.clone(), &ctx);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].id, owner);
    until(&mut app, &ctx, |app| {
        !app.tabs[0].loading && !app.tabs[0].view.stale
    });
    let preview = app.capture_startup_preview().unwrap();
    assert_eq!(preview.directory, alias);
    let cache = app.startup_store().unwrap();
    cache.save(Some(&preview));
    assert!(cache.read(&alias, &identity.fingerprint).is_some());
}

#[test]
fn distinct_unicode_repository_paths_keep_separate_tabs_and_pending_owners() {
    let temporary = tempfile::tempdir().unwrap();
    let mut app = workspace();
    app.tabs.clear();
    for name in ["straße", "strasse", "ﬃ", "ffi", "ı", "i"] {
        let path = temporary.path().join(name);
        std::fs::create_dir(&path).unwrap();
        app.ensure_tab(path);
    }
    assert_eq!(
        app.tabs.len(),
        6,
        "full uppercase must not collapse distinct directories"
    );
    let first = app.tabs[0].id;
    app.ensure_tab(temporary.path().join("STRAßE"));
    assert_eq!(app.tabs.len(), 6);
    assert_eq!(app.tabs[0].id, first);
    app.remember_tabs();
    assert_eq!(
        app.settings
            .get("RepositoryPaths")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let ctx = egui::Context::default();
    for tab in &app.tabs {
        app.operations
            .defer_new_branch(&tab.path, &app.settings, &app.scheduler, &ctx);
    }
    assert_eq!(app.scheduler.records().len(), 6);
    let mut owners: Vec<_> = app
        .scheduler
        .records()
        .into_iter()
        .map(|r| r.repository)
        .collect();
    owners.sort();
    owners.dedup();
    assert_eq!(owners.len(), 6);
    for record in app.scheduler.records() {
        assert!(app.scheduler.remove_waiting(record.id));
    }
    app.operations.poll(&ctx);
    assert!(!app.scheduler.has_accepted_work());
}

#[test]
fn workspaces_keep_their_own_tabs_and_the_toolbar_menu_and_dialog_manage_them() {
    use shovel_core::settings::{HOME_WORKSPACE, WORK_WORKSPACE};
    let mut app = workspace();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    // Clicks the centre of the node labelled `label` in a fresh frame's tree.
    let click = |app: &mut Workspace, label: &str| {
        let tree = accessibility(&ctx, app, vec![]);
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| panic!("{label} is shown"));
        let r = node.bounds().unwrap();
        let at = egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32);
        for events in [vec![egui::Event::PointerMoved(at)], vec![button(at, true)], vec![button(at, false)]] {
            frame(&ctx, app, events).drop_without_applying_deltas();
        }
    };
    let names = |app: &Workspace| app.tabs.iter().map(|t| t.path.to_string_lossy().into_owned()).collect::<Vec<_>>();
    app.select_tab(1, &ctx);
    assert_eq!(app.settings.active_workspace(), WORK_WORKSPACE);
    // The toolbar button names the workspace; its menu switches to Home, which has no tabs.
    click(&mut app, "Workspace: Work");
    click(&mut app, "Home");
    assert_eq!(app.settings.active_workspace(), HOME_WORKSPACE);
    assert!(app.tabs.is_empty());
    app.open(PathBuf::from("Delta"), &ctx);
    app.switch_workspace(WORK_WORKSPACE, &ctx);
    assert_eq!(names(&app), ["Alpha", "Bravo", "Charlie"]);
    assert_eq!(app.selected, 1, "the selected tab comes back");
    app.switch_workspace(HOME_WORKSPACE, &ctx);
    assert_eq!(names(&app), ["Delta"]);
    // Configure…: + adds a workspace at the end and starts renaming it.
    click(&mut app, "Workspace: Home");
    click(&mut app, "Configure…");
    assert!(app.workspaces_dialog.is_some());
    click(&mut app, "Add workspace");
    assert_eq!(app.settings.workspaces().len(), 3);
    // The rename field takes focus on the frame after +.
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    frame(&ctx, &mut app, vec![egui::Event::Text("x".into())]).drop_without_applying_deltas();
    let key = |key, pressed, modifiers| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    let press = |app: &mut Workspace, k, modifiers| {
        frame(&ctx, app, vec![key(k, true, modifiers), key(k, false, modifiers)]).drop_without_applying_deltas();
    };
    press(&mut app, egui::Key::Enter, Default::default());
    let added = app.settings.workspaces().pop().unwrap();
    assert_ne!(added.name, "New workspace", "typing replaced the name");
    let order = |app: &Workspace| app.settings.workspaces().into_iter().map(|e| e.name).collect::<Vec<_>>();
    // Dragging a row moves it: the new one goes above Work.
    let row = |app: &mut Workspace, label: &str| {
        let tree = accessibility(&ctx, app, vec![]);
        let r = tree.nodes.iter().find(|(_, n)| n.label() == Some(label)).unwrap().1.bounds().unwrap();
        egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32)
    };
    let from = row(&mut app, &added.name);
    let to = row(&mut app, "Work") - egui::vec2(0., 8.);
    frame(&ctx, &mut app, vec![egui::Event::PointerMoved(from), button(from, true)]).drop_without_applying_deltas();
    for step in 1..=6 {
        let at = from + (to - from) * (step as f32 / 6.);
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
    }
    frame(&ctx, &mut app, vec![button(to, false)]).drop_without_applying_deltas();
    assert_eq!(order(&app), [added.name.as_str(), "Work", "Home"]);
    // Alt+Down moves the selected one back a place.
    press(&mut app, egui::Key::ArrowDown, egui::Modifiers::ALT);
    assert_eq!(order(&app), ["Work", added.name.as_str(), "Home"]);
    // Removing asks first; Cancel keeps it.
    click(&mut app, &added.name);
    click(&mut app, "Remove workspace");
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    press(&mut app, egui::Key::Escape, Default::default());
    assert_eq!(app.settings.workspaces().len(), 3);
    assert!(app.workspaces_dialog.is_some(), "Escape closed only the confirmation");
    // Removing the open Home (a default) switches to the workspace before it, the last in the list.
    click(&mut app, "Home");
    click(&mut app, "Remove workspace");
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    press(&mut app, egui::Key::Enter, Default::default());
    assert_eq!(order(&app), ["Work", added.name.as_str()]);
    assert_eq!(app.settings.active_workspace(), added.id, "removing the open workspace switches to its neighbour");
    assert!(app.tabs.is_empty());
    // Work goes too; the last workspace cannot be removed.
    click(&mut app, "Work");
    press(&mut app, egui::Key::Delete, Default::default());
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    press(&mut app, egui::Key::Enter, Default::default());
    assert_eq!(order(&app), [added.name.as_str()]);
    let tree = accessibility(&ctx, &mut app, vec![]);
    let remove = tree.nodes.iter().find(|(_, n)| n.label() == Some("Remove workspace")).unwrap();
    assert!(remove.1.is_disabled(), "one workspace always stays");
    // Nothing brings the defaults back.
    app.settings.normalize();
    assert_eq!(order(&app), [added.name.as_str()]);
}
