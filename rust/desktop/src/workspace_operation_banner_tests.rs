//! The operation banner above History: hidden while Shovel's own Sync rebases, shown for
//! a pause from outside Shovel once it has lasted `recovery_ui::EXTERNAL_PAUSE`.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, frame, sidebar_click, sidebar_point, until};
use std::time::{Duration, Instant};

fn paused(app: &Workspace) -> bool {
    app.tabs[0]
        .history
        .as_ref()
        .is_some_and(|history| !history.snapshot.operations.is_empty())
}

/// The tab shows a finished read and wants no other.
fn settled(app: &Workspace) -> bool {
    let tab = &app.tabs[0];
    tab.history.is_some() && !tab.loading && !tab.refresh_again && !tab.view.stale
}

/// [`until`], also telling whether History showed a paused sequence on the way.
fn until_watching(app: &mut Workspace, ctx: &egui::Context, ready: impl Fn(&Workspace) -> bool) -> bool {
    let start = Instant::now();
    let mut shown = false;
    loop {
        app.receive(ctx);
        shown |= paused(app);
        if ready(app) {
            return shown;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "hang guard");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_clean_sync_rebase_never_shows_the_operation_banner() {
    // `main` is one commit behind `origin/main` and one ahead of it: Sync rebases it.
    let fixture = RepositoryFixture::from("workspace-diverged-sync", |fixture, dir| {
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
    app.operations.set_authentication_helper(crate::test_askpass());
    app.settings.set(
        shovel_core::settings::NETWORK_BUTTONS,
        serde_json::json!(shovel_core::settings::SYNC_BUTTON),
    );
    app.settings.set(
        "NetworkActions",
        serde_json::json!([{ "Path": fixture.root.to_string_lossy(), "Action": 5, "Confirmed": true }]),
    );
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, settled);
    sidebar_click(&ctx, &mut app, &strings::text("Sync"), egui::PointerButton::Primary);
    assert!(!until_watching(&mut app, &ctx, |_| reached.exists()));

    // A read that starts and ends inside the run finds the rebase and is not shown.
    let generation = app.tabs[0].view.generation;
    app.refresh_at(0, &ctx);
    let shown = until_watching(&mut app, &ctx, |app| {
        let tab = &app.tabs[0];
        tab.view.generation > generation && !tab.loading && !tab.refresh_again
    });
    assert!(git_dir.join("rebase-merge").is_dir(), "the read ran inside the rebase");
    assert!(!shown);
    let abort = strings::text("ActionTitleAbort");
    assert!(sidebar_point(&ctx, &mut app, &abort).is_none());

    std::fs::write(&release, "").unwrap();
    assert!(!until_watching(&mut app, &ctx, |app| {
        !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
    }));
    assert!(!until_watching(&mut app, &ctx, settled));
    assert!(!git_dir.join("rebase-merge").exists());
    let head = String::from_utf8(fixture.command(&["rev-parse", "HEAD"])).unwrap();
    let history = app.tabs[0].history.as_ref().unwrap();
    assert_eq!(history.snapshot.head.as_deref(), Some(head.trim()));
    assert_eq!(fixture.command(&["rev-parse", "origin/main"]), head.as_bytes());
    assert!(sidebar_point(&ctx, &mut app, &abort).is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn an_outside_rebase_shows_its_banner_after_two_seconds_until_it_continues() {
    use shovel_core::process::{self, Lifetime};
    // `main` and `side` both change `file`: rebasing `main` onto `side` conflicts.
    let fixture = RepositoryFixture::from("workspace-outside-rebase", |fixture, _| {
        for (branch, text) in [("side", "side\n"), ("main", "main\n")] {
            if branch == "side" {
                fixture.command(&["switch", "-c", "side"]);
            } else {
                fixture.command(&["switch", "main"]);
            }
            std::fs::write(fixture.root.join("file"), text).unwrap();
            fixture.command(&["-c", "commit.gpgsign=false", "commit", "-am", branch]);
        }
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.draft_store = Some(shovel_core::drafts::Store { directory: fixture._temp.path().join("drafts") });
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, settled);

    // A terminal starts the rebase; it stops at the conflict.
    let started = Instant::now();
    let rebase = fixture.git.request(&fixture.root, ["rebase", "side"], Lifetime::AcceptedCommand, 65536);
    assert!(!process::run(&rebase, &Cancellation::default(), None).unwrap().success());
    until(&mut app, &ctx, paused);
    assert!(started.elapsed() >= recovery_ui::EXTERNAL_PAUSE);
    until(&mut app, &ctx, |app| app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(true));
    for label in ["ConflictResolve", "ActionTitleSkip", "ActionTitleAbort"] {
        let (_, disabled) = sidebar_point(&ctx, &mut app, &strings::text(label)).unwrap();
        assert!(!disabled, "{label}");
    }

    // Window focus and F5 recheck the conflicts: the verified Resolve button stays drawn
    // and Skip and Abort stay put, with no checking text before `CHECKING_DELAY`.
    let labels = ["ConflictResolve", "ActionTitleSkip", "ActionTitleAbort"];
    let places = |app: &mut Workspace| {
        labels.map(|label| sidebar_point(&ctx, app, &strings::text(label)).map(|(place, _)| place))
    };
    // Focus changes the window's spacing, so it is measured in a focused window.
    frame(&ctx, &mut app, vec![egui::Event::WindowFocused(true)]).drop_without_applying_deltas();
    until(&mut app, &ctx, |app| settled(app) && app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(true));
    let before = places(&mut app);
    let rechecked = Instant::now();
    app.tab_markers.invalidate(app.tabs[0].id);
    app.refresh_at(0, &ctx);
    assert!(app.tabs[0].loading);
    assert_eq!(places(&mut app), before);
    let checking = sidebar_point(&ctx, &mut app, &strings::text("RecoveryStatusChecking"));
    assert!(checking.is_none() || rechecked.elapsed() >= recovery_ui::CHECKING_DELAY);
    // Continue is still refused while the file is unresolved.
    let continue_label = recovery_ui::continue_label(shovel_core::recovery::Kind::Rebase);
    assert!(sidebar_point(&ctx, &mut app, &continue_label).is_none());
    until(&mut app, &ctx, |app| settled(app) && app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(true));

    // Resolved outside, continued from the banner: the banner goes away.
    fixture.command(&["checkout", "--theirs", "--", "file"]);
    fixture.command(&["add", "file"]);
    until(&mut app, &ctx, |app| app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(false));
    sidebar_click(&ctx, &mut app, &continue_label, egui::PointerButton::Primary);
    until(&mut app, &ctx, |app| {
        !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
    });
    until(&mut app, &ctx, |app| settled(app) && !paused(app));
    assert!(!fixture.root.join(".git/rebase-merge").exists());
    assert!(sidebar_point(&ctx, &mut app, &strings::text("ActionTitleAbort")).is_none());
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_stash_that_comes_back_with_conflicts_shows_a_band_that_leads_to_them() {
    // A stashed change to `file` pops onto a commit that changed the same line.
    let fixture = RepositoryFixture::from("workspace-stash-pop-conflict", |fixture, _| {
        std::fs::write(fixture.root.join("file"), "stashed\n").unwrap();
        fixture.command(&["stash", "push", "-m", "mine"]);
        std::fs::write(fixture.root.join("file"), "committed\n").unwrap();
        fixture.command(&["-c", "commit.gpgsign=false", "commit", "-am", "theirs"]);
        let pop = fixture.git.request(&fixture.root, ["stash", "pop"], shovel_core::process::Lifetime::AcceptedCommand, 65536);
        let popped = shovel_core::process::run(&pop, &Cancellation::default(), None).unwrap();
        assert!(!popped.success(), "the pop conflicts");
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.draft_store = Some(shovel_core::drafts::Store { directory: fixture._temp.path().join("drafts") });
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| settled(app) && app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(true));
    assert!(!paused(&app));
    let (_, disabled) = sidebar_point(&ctx, &mut app, &strings::text("ConflictResolve")).expect("the band's Resolve");
    assert!(!disabled);
    sidebar_click(&ctx, &mut app, &strings::text("ConflictResolve"), egui::PointerButton::Primary);
    assert!(app.editors.iter().any(|editor| editor.open));
}
