use super::*;
use shovel_core::process::{self, Lifetime};
fn command(git: &Git, path: &std::path::Path, args: &[&str]) {
    let result = process::run(
        &git.request(
            path,
            args.iter().copied(),
            Lifetime::AcceptedCommand,
            1024 * 1024,
        ),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(result.success(), "{result:?}");
}
fn settle(editor: &mut Editor, ctx: &egui::Context, ready: impl Fn(&Editor) -> bool) {
    let start = Instant::now();
    loop {
        editor.poll(ctx);
        if ready(editor) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(28),
            "{}",
            editor.status.as_deref().unwrap_or("timeout")
        );
        thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn native_window_geometry_preserves_commit_size_and_panes_across_profile_reload() {
    use crate::window_geometry::{fixture_input, points};
    let temp = tempfile::tempdir().unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    // Isolated from the owner's Git configuration.
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some("NUL".into()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let git = Arc::new(git);
    let new_editor = || {
        Editor::new(
            temp.path().join("unused-repository"),
            git.clone(),
            Scheduler::default(),
            drafts::Store {
                directory: temp.path().join("drafts"),
            },
        )
    };
    for zoom in [0.7, 1.1, 2.] {
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(zoom);
        let native = egui::vec2(1188., 792.);
        let mut editor = new_editor();
        editor.files_width = 413.;
        for _ in 0..2 {
            ctx.run_ui(fixture_input(native / zoom, 1.5, false), |ui| {
                editor.observe_geometry(ui.ctx(), egui::ViewportClass::Immediate)
            })
            .drop_without_applying_deltas();
        }
        let mut settings = shovel_core::settings::Settings::default();
        editor.save_layout(&mut settings);
        let mut store = shovel_core::settings::SettingsStore::new(
            temp.path().join(format!("profile-{zoom}")),
        );
        store.load().unwrap();
        store.save(&settings).unwrap();
        let reloaded = store.load().unwrap();
        let mut reopened = new_editor();
        reopened.restore_layout(&reloaded);
        assert!((reopened.size - native).length() < 0.01);
        assert_eq!(reopened.files_width, 413.);
        assert!((points(&ctx, reopened.size) * zoom - native).length() < 0.01);
        // Embedded test layouts must not overwrite the native Commit geometry.
        ctx.run_ui(fixture_input(egui::vec2(400., 300.), 1.5, false), |ui| {
            reopened.observe_geometry(ui.ctx(), egui::ViewportClass::EmbeddedWindow)
        })
        .drop_without_applying_deltas();
        assert!((reopened.size - native).length() < 0.01);
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn inline_changes_keep_rows_diff_and_draft_until_their_worktree_changes() {
    use crate::history_view::tests::{Fixture, paint, wait};

    let first = Fixture::new();
    let second = Fixture::new();
    std::fs::write(first.root.join("visible.txt"), "initial change\n").unwrap();
    let ctx = egui::Context::default();
    let mut app = first.app(&ctx);
    app.settings
        .set("CommitInWorkspace", serde_json::json!(true));
    app.draft_store = Some(drafts::Store {
        directory: first._temp.path().join("drafts"),
    });
    let until = |app: &mut crate::Workspace, ready: &dyn Fn(&Editor) -> bool| {
        let started = Instant::now();
        while !ready(&app.editors[0]) {
            assert!(started.elapsed() < Duration::from_secs(15));
            app.receive(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let started = Instant::now();
    while app.tab_markers.preview_rows(&app.tabs[0]).is_none() {
        assert!(started.elapsed() < Duration::from_secs(15));
        app.receive(&ctx);
        thread::sleep(Duration::from_millis(5));
    }
    let (scanning, release) = crate::history_cache::tests::hold_read(first.root.clone());
    app.open_commit();
    paint(&mut app, &ctx, vec![]);
    scanning.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(app.editors[0].context.is_none());
    assert!(
        app.editors[0]
            .preview_rows
            .as_ref()
            .unwrap()
            .iter()
            .any(|entry| entry.path == "visible.txt")
    );
    release.send(()).unwrap();
    until(&mut app, &|editor| {
        editor.draft_loaded && editor.current_context().is_some()
    });
    let editor = &mut app.editors[0];
    let previous = editor.context.clone().unwrap();
    let entry = previous
        .change(Group::Untracked, "visible.txt")
        .unwrap()
        .clone();
    let selected = (entry.group, entry.path.clone());
    editor.selection.insert(selected.clone());
    editor.show_diff(entry, &ctx);
    editor.draft.subject = "retained repository draft".into();
    editor.edited();
    until(&mut app, &|editor| editor.diff.is_some());
    let previous_diff = app.editors[0].diff_generation;

    app.open(second.root.clone(), &ctx);
    wait(&mut app, &ctx);
    assert!(!app.editors[0].open);
    assert!(!app.editors[0].refresh_pending);
    let started = Instant::now();
    app.select_tab(0, &ctx);
    paint(&mut app, &ctx, vec![]);
    app.receive(&ctx);
    println!("warm Local Changes layout: {:?}", started.elapsed());
    let editor = &app.editors[0];
    assert!(editor.open && !editor.loading);
    assert!(Arc::ptr_eq(editor.context.as_ref().unwrap(), &previous));
    assert!(editor.selection.contains(&selected));
    assert_eq!(editor.diff_generation, previous_diff);
    assert_eq!(editor.draft.subject, "retained repository draft");

    app.select_tab(1, &ctx);
    std::fs::write(first.root.join("external.txt"), "added while inactive\n").unwrap();
    // The watch named the new file: Local Changes reads that path again on return.
    until(&mut app, &|editor| editor.refresh_paths.is_some());
    assert!(!app.editors[0].loading);
    let started = Instant::now();
    app.select_tab(0, &ctx);
    assert!(Arc::ptr_eq(
        app.editors[0].context.as_ref().unwrap(),
        &previous
    ));
    until(&mut app, &|editor| {
        editor.current_context().is_some_and(|context| {
            context.change(Group::Untracked, "external.txt").is_some()
        })
    });
    println!("dirty Local Changes return to fresh rows: {:?}", started.elapsed());
    assert!(app.editors[0].selection.contains(&selected));
    assert_eq!(app.editors[0].draft.subject, "retained repository draft");
    until(&mut app, &|editor| editor.diff_current);
    std::fs::remove_file(first.root.join("visible.txt")).unwrap();
    app.editors[0].refresh(&ctx);
    until(&mut app, &|editor| {
        !editor.loading && editor.focused.is_none()
    });
    assert!(app.editors[0].diff.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn branch_changes_refresh_attached_and_reopened_views_without_replacing_drafts() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    let config = temporary.path().join("isolated.config");
    std::fs::write(
        &config,
        "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n",
    )
    .unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, &root, &["init", "--initial-branch=main"]);
    command(&git, &root, &["commit", "--allow-empty", "-m", "base"]);
    command(&git, &root, &["branch", "target"]);
    let mut editor = Editor::new(
        root.clone(),
        Arc::new(git),
        Scheduler::default(),
        drafts::Store {
            directory: temporary.path().join("drafts"),
        },
    );
    let ctx = egui::Context::default();
    editor.initialize(&ctx);
    settle(&mut editor, &ctx, |e| !e.loading && e.draft_loaded);
    editor.draft.subject = "retained text".into();
    editor.draft.description = "retained body".into();
    editor.edited();
    command(&editor.git, &root, &["switch", "target"]);
    editor.external_changed();
    settle(&mut editor, &ctx, |e| {
        !e.loading
            && e.context
                .as_ref()
                .is_some_and(|c| c.repository.branch.as_deref() == Some("target"))
    });
    assert_eq!(editor.draft.subject, "retained text");
    assert_eq!(editor.draft.description, "retained body");
    editor.open = false;
    command(&editor.git, &root, &["switch", "main"]);
    editor.external_changed();
    editor.poll(&ctx);
    assert!(!editor.loading);
    assert!(editor.refresh_pending);
    editor.activate();
    settle(&mut editor, &ctx, |e| {
        !e.loading
            && !e.refresh_pending
            && e.context
                .as_ref()
                .is_some_and(|c| c.repository.branch.as_deref() == Some("main"))
    });
    assert_eq!(editor.draft.subject, "retained text");
    settle(&mut editor, &ctx, |e| !e.draft_dirty && !e.draft_saving);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn accepted_commit_closes_window_preserves_new_typing_and_reopens_failed_draft() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    let config = temp.path().join("isolated.config");
    std::fs::write(
        &config,
        "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n",
    )
    .unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, &root, &["init", "--initial-branch=main"]);
    std::fs::write(root.join("file"), "one\n").unwrap();
    command(&git, &root, &["add", "--", "file"]);
    let store = drafts::Store {
        directory: temp.path().join("drafts"),
    };
    let scheduler = Scheduler::default();
    let mut editor = Editor::new(
        root.clone(),
        Arc::new(git),
        scheduler.clone(),
        store.clone(),
    );
    let ctx = egui::Context::default();
    editor.initialize(&ctx);
    editor.draft.subject = "submitted subject".into();
    editor.edited();
    settle(&mut editor, &ctx, |e| !e.loading && e.draft_loaded);
    assert_eq!(editor.draft.subject, "submitted subject");
    // Hold the native hook. Closing/reopening the view cannot cancel it.
    std::fs::write(
        root.join(".git/hooks/pre-commit"),
        "#!/bin/sh\ntouch hook-started\nwhile test ! -f hook-release; do sleep .05; done\n",
    )
    .unwrap();
    editor.request_commit(false, &ctx);
    assert!(!editor.open);
    assert!(editor.blocks_exit());
    let start = Instant::now();
    while !root.join("hook-started").exists() {
        editor.poll(&ctx);
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(scheduler.has_accepted_work());
    editor.activate();
    editor.draft.subject = "next message".into();
    editor.edited();
    editor.open = false;
    std::fs::write(root.join("hook-release"), "").unwrap();
    settle(&mut editor, &ctx, |e| {
        !e.busy && !e.draft_dirty && !e.draft_saving
    });
    assert_eq!(editor.draft.subject, "next message");
    assert!(!editor.failed_commit);
    let identity = identity::read(&root).unwrap();
    assert_eq!(
        store
            .load(&identity, &Cancellation::default())
            .unwrap()
            .text
            .subject,
        "next message"
    );
    std::fs::write(root.join("file"), "two\n").unwrap();
    command(&editor.git, &root, &["add", "--", "file"]);
    std::fs::write(
        root.join(".git/hooks/pre-commit"),
        "#!/bin/sh\necho fixture-failure >&2\nexit 1\n",
    )
    .unwrap();
    editor.refresh(&ctx);
    settle(&mut editor, &ctx, |e| !e.loading);
    let stamp = editor.context.as_ref().unwrap().index_stamp.clone();
    editor.activate();
    editor.request_commit(false, &ctx);
    assert!(!editor.open);
    settle(&mut editor, &ctx, |e| !e.busy);
    assert!(editor.failed_commit);
    assert!(editor.output.contains("fixture-failure"));
    assert_eq!(editor.draft.subject, "next message");
    assert_eq!(editor.context.as_ref().unwrap().index_stamp, stamp);
    editor.activate();
    assert!(editor.open);
}

/// A Sync whose rebase is clean never shows Local Changes paused: no disabled Commit or
/// Amend and no Continue or "Checking" footer while the rebase passes through.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_clean_sync_rebase_never_shows_local_changes_paused() {
    use crate::workspace_interaction_tests::{RepositoryFixture, frame, sidebar_click, sidebar_point};
    // `main` is one commit behind `origin/main` and one ahead of it: Sync rebases it.
    let fixture = RepositoryFixture::from("commit-diverged-sync", |fixture, dir| {
        let remote = dir.join("remote.git");
        fixture.command(&["clone", "--bare", ".", remote.to_str().unwrap()]);
        fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()]);
        fixture.command(&["fetch", "origin"]);
        fixture.command(&["branch", "--set-upstream-to=origin/main"]);
        for file in ["incoming", "local"] {
            std::fs::write(fixture.root.join(file), "x\n").unwrap();
            fixture.command(&["add", file]);
            fixture.command(&["-c", "commit.gpgsign=false", "commit", "-m", file]);
            if file == "incoming" {
                fixture.command(&["push", "origin", "main"]);
                fixture.command(&["reset", "--hard", "HEAD~1"]);
            }
        }
    });
    // Git runs `post-rewrite` before it removes `rebase-merge`: the rebase waits there.
    let git_dir = fixture.root.join(".git");
    let (reached, release) = (git_dir.join("rewrite-reached"), git_dir.join("rewrite-release"));
    std::fs::write(
        git_dir.join("hooks/post-rewrite"),
        "#!/bin/sh\ncat >/dev/null\n: > .git/rewrite-reached\n\
         while [ ! -f .git/rewrite-release ]; do sleep 0.05; done\n",
    )
    .unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    // Sync's fetch needs the askpass helper built beside the tests (`cargo build -p shovel-askpass`).
    app.operations.set_authentication_helper(crate::test_askpass());
    app.settings.set("CommitInWorkspace", serde_json::json!(true));
    app.draft_store = Some(drafts::Store { directory: fixture._temp.path().join("drafts") });
    app.settings.set(
        shovel_core::settings::NETWORK_BUTTONS,
        serde_json::json!(shovel_core::settings::SYNC_BUTTON),
    );
    app.settings.set(
        "NetworkActions",
        serde_json::json!([{ "Path": fixture.root.to_string_lossy(), "Action": 5, "Confirmed": true }]),
    );
    app.open(fixture.root.clone(), &ctx);
    let paused = |app: &crate::Workspace| {
        app.editors
            .first()
            .and_then(|editor| editor.context.as_ref())
            .is_some_and(|context| !context.repository.operations.is_empty())
    };
    // Polls the workspace until `ready`, telling whether Local Changes looked paused.
    let watch = |app: &mut crate::Workspace, ready: &dyn Fn(&crate::Workspace) -> bool| {
        let start = Instant::now();
        let mut shown = false;
        loop {
            app.receive(&ctx);
            shown |= paused(app);
            if ready(app) {
                return shown;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "hang guard");
            thread::sleep(Duration::from_millis(5));
        }
    };
    let settled = |app: &crate::Workspace| {
        let editor = &app.editors[0];
        editor.current_context().is_some() && !editor.loading && !editor.refresh_pending
    };
    watch(&mut app, &|app| app.tabs.first().is_some_and(|tab| tab.history.is_some() && !tab.loading));
    app.open_commit();
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    watch(&mut app, &settled);
    sidebar_click(&ctx, &mut app, &strings::text("Sync"), egui::PointerButton::Primary);
    assert!(!watch(&mut app, &|_| reached.exists()));

    // A scan that starts and ends inside the run finds the rebase and is not shown.
    let generation = app.editors[0].generation;
    app.editors[0].request_refresh(&ctx);
    let shown = watch(&mut app, &|app| app.editors[0].generation > generation && settled(app));
    assert!(git_dir.join("rebase-merge").is_dir(), "the scan ran inside the rebase");
    assert!(!shown);
    for label in ["RecoveryStatusChecking", "CommitUnresolved"] {
        assert!(sidebar_point(&ctx, &mut app, &strings::text(label)).is_none(), "{label}");
    }

    std::fs::write(&release, "").unwrap();
    assert!(!watch(&mut app, &|app| {
        !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
    }));
    assert!(!watch(&mut app, &settled));
    assert!(!git_dir.join("rebase-merge").exists());
    let head = String::from_utf8(fixture.command(&["rev-parse", "HEAD"])).unwrap();
    let context = app.editors[0].current_context().unwrap();
    assert_eq!(context.repository.head.as_deref(), Some(head.trim()));
}
