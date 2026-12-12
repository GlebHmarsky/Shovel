//! Sidebar references: tags, stashes, remotes and branch checkout gestures.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, frame, record, sidebar_click, sidebar_point, until, visible_label, workspace};
use eframe::App;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_opens_with_nothing_selected_and_saves_section_choices_per_repository() {
    // `main`, `origin/main` and tag `v1` all point at the commit History selects on open.
    let f = RepositoryFixture::from("workspace-sidebar-sections", |fixture, dir| {
        let remote = dir.join("remote.git");
        fixture.command(&["clone", "--quiet", "--bare", ".", remote.to_str().unwrap()]);
        fixture.command(&["remote", "add", "origin", remote.to_str().unwrap()]);
        fixture.command(&["fetch", "--quiet", "origin"]);
        fixture.command(&["tag", "v1"]);
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    crate::workspace_style::install_icon_font(&ctx);
    let mut app = f.workspace();
    app.open(f.root.clone(), &ctx);
    until(&mut app, &ctx, |app| {
        let tab = &app.tabs[0];
        !tab.loading && tab.rows.is_some() && tab.sidebar.value.is_some()
    });
    let header = |app: &mut Workspace, key: &str| {
        let name = strings::text(key);
        visible_label(&ctx, app, |_, label| label.starts_with(&format!("{name}  "))).unwrap()
    };
    let worktree = format!("repo  main · {}", strings::text("WorktreeMain"));
    let rows = ["main", worktree.as_str(), "v1"];
    // Rows present in one frame, and whether any of them reads as selected.
    let shown = |app: &mut Workspace| {
        let tree = crate::workspace_interaction_tests::accessibility(&ctx, app, vec![]);
        let shown: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.label().is_some_and(|l| rows.contains(&l))).collect();
        // A selected row reports itself as toggled on.
        let selected = shown.iter().any(|(_, n)| n.toggled() == Some(egui::accesskit::Toggled::True));
        let mut labels: Vec<_> = shown.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect();
        labels.sort();
        labels.dedup();
        (labels, selected)
    };

    assert!(app.tabs[0].selected.is_some(), "History highlights HEAD");
    // Only Branches (and Stashes) start open, and nothing in them is selected.
    assert_eq!(shown(&mut app), (vec!["main".to_owned()], false));
    for key in ["Tags", "Remotes", "Worktrees"] {
        let label = header(&mut app, key);
        sidebar_click(&ctx, &mut app, &label, egui::PointerButton::Primary);
    }
    // The current branch, its remote branch, the tag on HEAD and this worktree stay unselected.
    assert_eq!(shown(&mut app), (rows.map(str::to_owned).to_vec(), false));
    // Remotes carry the cloud on the section header, on `origin` and on `origin/main`.
    let painted = frame(&ctx, &mut app, vec![]);
    let cloud = crate::workspace_style::icon::CLOUD.to_string();
    let clouds = painted
        .shapes
        .iter()
        .filter(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == cloud))
        .count();
    painted.drop_without_applying_deltas();
    assert_eq!(clouds, 3, "the Remotes header, the remote and its branch");
    // The choice is saved for this repository only.
    assert!(app.preferences_dirty && app.settings.sidebar_section_open(&f.root, "Tags"));
    assert!(!app.settings.sidebar_section_open(&f.root.join("other"), "Tags"));
    sidebar_click(&ctx, &mut app, "v1", egui::PointerButton::Primary);
    assert_eq!(app.tabs[0].view.sidebar_selection.as_deref(), Some("refs/tags/v1"));
    assert!(shown(&mut app).1);
}

#[test]
fn reference_navigation_finds_old_tags_and_inspects_stashes_from_the_sidebar() {
    // `old-tag` and a stash sit at the base commit, 220 commits below `main`.
    let temp = tempfile::tempdir().unwrap();
    let configured = |root: &std::path::Path| {
        RepositoryFixture::configured(tempfile::tempdir().unwrap(), root.to_owned())
    };
    crate::history_view::tests::from_template("workspace-old-references", temp.path(), |dir| {
        let root = &dir.join("repo");
        std::fs::create_dir(root).unwrap();
        let fixture = configured(root);
        let command = |args: &[&str], input: Vec<u8>| {
            crate::history_view::tests::run_git(&fixture.git, root, args, &input)
                .trim()
                .to_owned()
        };
        command(&["init", "-b", "main"], vec![]);
        std::fs::write(root.join("file"), "base").unwrap();
        command(&["add", "file"], vec![]);
        command(
            &["-c", "commit.gpgsign=false", "commit", "-m", "base"],
            vec![],
        );
        let base = command(&["rev-parse", "HEAD"], vec![]);
        command(&["tag", "old-tag"], vec![]);
        std::fs::write(root.join("file"), "stash").unwrap();
        command(&["stash", "push", "-m", "old stash"], vec![]);
        let stash = command(&["rev-parse", "refs/stash"], vec![]);
        let mut stream = String::new();
        for n in 0..220 {
            let message = format!("commit {n}");
            stream += &format!(
                "commit refs/heads/main\nmark :{}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{}\nfrom {}\n\n",
                n + 1,
                1800000000 + n,
                message.len(),
                message,
                if n == 0 {
                    base.clone()
                } else {
                    format!(":{n}")
                }
            );
        }
        command(&["fast-import", "--quiet"], stream.into_bytes());
        for (name, value) in [("base", base), ("stash", stash)] {
            record(dir, name, value.as_bytes());
        }
    });
    let root = temp.path().join("repo");
    let recorded = |name| std::fs::read_to_string(temp.path().join(name)).unwrap();
    let (base, stash) = (recorded("base"), recorded("stash"));
    let git = Arc::unwrap_or_clone(configured(&root).git);
    let history = git
        .history(
            git.inspect(&root, &Cancellation::default()).unwrap(),
            &Cancellation::default(),
        )
        .unwrap();
    let rows = git.rows(&history, None, &Cancellation::default()).unwrap();
    let mut app = workspace();
    app.tabs.truncate(1);
    app.selected = 0;
    app.tabs[0].path = root.clone();
    app.git = Some(Arc::new(git));
    app.tabs[0].history = Some(history);
    app.tabs[0].rows = Some(crate::history_rows::Rows::fixed(rows));
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    app.locate(base.clone(), &ctx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while app.tabs[0].locating.is_some() {
        assert!(std::time::Instant::now() < deadline);
        app.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&base));
    assert!(app.tabs[0].scroll_selected);
    let rows = &app.tabs[0].rows.as_ref().unwrap().index;
    let entries = rows.entries(0..rows.len());
    let leaf = entries.iter().position(|entry| entry.commit.hash == stash).unwrap();
    assert!(entries[leaf].graph.is_stash());
    assert_eq!(entries[leaf + 1].commit.hash, base);
    app.settings.set("CommitInWorkspace", serde_json::json!(true));
    app.draft_store = Some(shovel_core::drafts::Store { directory: root.join("drafts") });
    app.open_commit();
    assert!(app.tabs[0].local_changes);
    let label = "stash@{0}  On main: old stash";
    sidebar_click(&ctx, &mut app, label, egui::PointerButton::Primary);
    crate::history_view::tests::wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&stash));
    assert!(!app.tabs[0].local_changes);
    assert!(app.stash_views.is_empty());
    let (point, _) = sidebar_point(&ctx, &mut app, label).unwrap();
    // A single sidebar click leaves the stash row focused for keyboard inspection.
    assert!(point.y > 0.);
    frame(&ctx, &mut app, vec![egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]).drop_without_applying_deltas();
    assert!(app.stash_views.iter().any(|view| view.open));
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&stash));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_stash_with_detached_base_opens_inspector_without_changing_history_selection() {
    // `main` is checked out; the only stash was saved on a detached commit above it.
    let fixture = RepositoryFixture::from("workspace-detached-stash", |fixture, _| {
        fixture.command(&["switch", "--detach", "HEAD"]);
        fixture.command(&["commit", "--allow-empty", "-m", "detached base"]);
        std::fs::write(fixture.root.join("file"), b"detached changes\n").unwrap();
        fixture.command(&["stash", "push", "-m", "detached saved"]);
        fixture.command(&["switch", "main"]);
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    let selected = app.tabs[0].selected.clone();
    let label = visible_label(&ctx, &mut app, |_, label| {
        label.starts_with("stash@{0}") && label.contains("detached saved")
    })
    .unwrap();
    sidebar_click(&ctx, &mut app, &label, egui::PointerButton::Primary);
    crate::history_view::tests::wait(&mut app, &ctx);
    assert!(
        app.stash_views
            .iter()
            .any(|view| view.open && view.path == fixture.root)
    );
    assert_eq!(app.tabs[0].selected, selected);
    assert!(app.tabs[0].error.is_none());
    let rows = &app.tabs[0].rows.as_ref().unwrap().index;
    assert!(rows.entries(0..rows.len()).iter().all(|entry| !entry.graph.is_stash()));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_remote_fetch_uses_clicked_target_without_changing_toolbar_flags() {
    use crate::history_view::tests::{Fixture, wait};
    use shovel_core::scheduler::{Lane, Outcome};
    // Bare `origin` and `other` beside the repository each have a new `main` commit
    // the repository has not fetched.
    let f = Fixture::from("history-two-remotes", |git, root| {
        let command = |args: &[&str], input: &[u8]| {
            crate::history_view::tests::run_git(git, root, args, input)
        };
        for name in ["origin", "other"] {
            let path = root.parent().unwrap().join(format!("{name}.git"));
            let path = path.to_str().unwrap();
            command(&["init", "--bare", path], &[]);
            command(&["remote", "add", name, path], &[]);
            command(&["push", name, "main"], &[]);
            let tip = command(
                &[
                    "--git-dir",
                    path,
                    "commit-tree",
                    "refs/heads/main^{tree}",
                    "-p",
                    "refs/heads/main",
                ],
                name.as_bytes(),
            );
            command(
                &["--git-dir", path, "update-ref", "refs/heads/main", &tip],
                &[],
            );
            record(root.parent().unwrap(), &format!("{name}.tip"), tip.as_bytes());
        }
        let old = command(&["rev-parse", "HEAD"], &[]);
        record(root.parent().unwrap(), "old.tip", old.as_bytes());
    });
    let root = f.root.to_str().unwrap();
    let tip = |name: &str| {
        std::fs::read_to_string(f._temp.path().join(format!("{name}.tip"))).unwrap()
    };
    let tips = [tip("origin"), tip("other")];
    let old = tip("old");
    let before_config = f.command(&["config", "--local", "--list"], &[]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = f.app(&ctx);
    app.operations.set_authentication_helper(
        crate::test_askpass(),
    );
    crate::workspace_interaction_tests::expand_sidebar(&mut app);
    let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
    let prefs = serde_json::json!([{"Path":snapshot.worktree.to_string_lossy(),"Action":2,"Branch":"main",
        "SourceBranch":"main","Remote":"other","RemoteBranch":"main","Strategy":0,"AllRemotes":true,"AllTags":false,
        "SetUpstream":false,"AutoStash":false,"ExplicitTarget":true}]);
    app.settings.set("NetworkActions", prefs.clone());
    let common = shovel_core::case::path_key(&snapshot.common_directory);
    let (held, _) = app.scheduler.reserve(
        snapshot.identity.fingerprint.clone(),
        common.clone(),
        "held".into(),
        Lane::Exclusive,
        |_| {},
    );
    let fetch = strings::text("ActionTitleFetch");
    sidebar_click(&ctx, &mut app, "origin", egui::PointerButton::Secondary);
    sidebar_click(&ctx, &mut app, &fetch, egui::PointerButton::Primary);
    // While origin's Fetch waits, its Fetch is greyed with the busy reason and refused.
    sidebar_click(&ctx, &mut app, "origin", egui::PointerButton::Secondary);
    let (_, disabled) = sidebar_point(&ctx, &mut app, &fetch).unwrap();
    assert!(disabled, "a second Fetch of the same remote is greyed");
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut app, vec![escape]).drop_without_applying_deltas();
    let git = app.git.clone().unwrap();
    app.operations.fetch_remote("origin", &snapshot, git, &app.scheduler, &ctx);
    assert_eq!(
        app.scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        2,
        "a second Fetch of the same remote is refused"
    );
    assert!(
        app.scheduler
            .records()
            .iter()
            .any(|r| {
                r.outcome.is_none()
                    && !r.running
                    && r.lane == Lane::Fetch
                    && r.repository == snapshot.identity.fingerprint
                    && r.common == common
            }),
        "the selected remote fetch waits behind the repository's held operation"
    );
    assert_eq!(app.settings.get("NetworkActions"), Some(&prefs));
    // Each fetch here runs about ten Git processes and is followed by a history and
    // remotes refresh of about twenty more, one after another. A single 60 s guard
    // over two fetches tripped on a loaded machine while Git was still making
    // progress, so every fetch start, fetch end and the final refresh get their own.
    let drain = |app: &mut Workspace, worktree: &std::path::Path| {
        let fetches = app
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none() && r.lane == Lane::Fetch)
            .map(|r| r.id)
            .collect::<Vec<_>>();
        for id in fetches {
            for finished in [false, true] {
                until(app, &ctx, |app| {
                    app.scheduler.records().iter().any(|r| {
                        r.id == id && (r.outcome.is_some() || (!finished && r.running))
                    })
                });
            }
        }
        until(app, &ctx, |app| {
            !app.scheduler.has_accepted_work() && !app.operations.has_pending(worktree)
        });
    };
    let owner = app.tabs[0].id;
    app.close_tab(owner, &ctx);
    assert!(app.scheduler.remove_waiting(held));
    drain(&mut app, &snapshot.worktree);
    app.receive(&ctx);
    assert_eq!(
        f.command(&["rev-parse", "refs/remotes/origin/main"], &[]),
        tips[0]
    );
    assert_eq!(
        f.command(&["rev-parse", "refs/remotes/other/main"], &[]),
        old
    );
    assert_eq!(f.command(&["rev-parse", "HEAD"], &[]), old);
    assert_eq!(
        f.command(&["config", "--local", "--list"], &[]),
        before_config
    );
    assert!(
        app.scheduler
            .records()
            .iter()
            .any(|r| r.outcome == Some(Outcome::Succeeded))
    );
    app.open(PathBuf::from(root), &ctx);
    wait(&mut app, &ctx);
    let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
    let (held, _) = app.scheduler.reserve(
        snapshot.identity.fingerprint.clone(),
        common,
        "held-again".into(),
        Lane::Exclusive,
        |_| {},
    );
    // A Fetch of another remote is not refused: it queues behind the waiting one.
    for name in ["origin", "other"] {
        sidebar_click(&ctx, &mut app, name, egui::PointerButton::Secondary);
        sidebar_click(&ctx, &mut app, &fetch, egui::PointerButton::Primary);
    }
    assert_eq!(
        app.scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        3,
        "different remotes queue as separate requests"
    );
    assert!(app.scheduler.remove_waiting(held));
    drain(&mut app, &snapshot.worktree);
    app.receive(&ctx);
    wait(&mut app, &ctx);
    assert_eq!(
        f.command(&["rev-parse", "refs/remotes/other/main"], &[]),
        tips[1]
    );
    assert_eq!(f.command(&["rev-parse", "HEAD"], &[]), old);
    assert_eq!(app.settings.get("NetworkActions"), Some(&prefs));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sidebar_enter_and_double_click_open_review_then_switch_the_captured_branch() {
    use crate::history_view::tests::{Fixture, wait};
    use std::time::{Duration, Instant};
    // Branch `target` points 350 commits below `main`.
    let f = Fixture::from("history-old-branch", |git, root| {
        let tip = crate::history_view::tests::run_git(git, root, &["rev-parse", "HEAD~350"], &[]);
        crate::history_view::tests::run_git(git, root, &["branch", "target", &tip], &[]);
        record(root.parent().unwrap(), "target", tip.as_bytes());
    });
    let tip = std::fs::read_to_string(f._temp.path().join("target")).unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = f.app(&ctx);
    sidebar_click(&ctx, &mut app, "target", egui::PointerButton::Primary);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].selected.as_deref(), Some(tip.as_str()));
    assert!(!app.branches.is_open());
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    )
    .drop_without_applying_deltas();
    assert!(
        app.branches.is_open(),
        "Enter should open the reviewed checkout"
    );
    assert_eq!(
        f.command(&["symbolic-ref", "--short", "HEAD"], &[]),
        "main",
        "opening review cannot switch"
    );
    for expected in ["target", "main"] {
        if expected == "main" {
            // Native Git elapsed time does not advance egui's synthetic frame
            // clock. Separate this gesture from the earlier confirmation click.
            let time = ctx.input(|i| i.time) + 0.5;
            ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 620.),
                    )),
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            )
            .drop_without_applying_deltas();
            sidebar_click(&ctx, &mut app, "main", egui::PointerButton::Primary);
            sidebar_click(&ctx, &mut app, "main", egui::PointerButton::Primary);
            assert!(
                app.branches.is_open(),
                "double-click should open the reviewed checkout"
            );
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        while sidebar_point(&ctx, &mut app, &strings::text("ActionTitleSwitchBranch"))
            .is_none_or(|(_, disabled)| disabled)
        {
            app.receive(&ctx);
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        sidebar_click(
            &ctx,
            &mut app,
            &strings::text("ActionTitleSwitchBranch"),
            egui::PointerButton::Primary,
        );
        let deadline = Instant::now() + Duration::from_secs(60);
        while app.scheduler.has_accepted_work() {
            app.receive(&ctx);
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        app.receive(&ctx);
        wait(&mut app, &ctx);
        assert_eq!(
            f.command(&["symbolic-ref", "--short", "HEAD"], &[]),
            expected
        );
    }
}

/// Branch create and delete show in the sidebar and on History's labels the moment they are
/// accepted, while the repository's queue still holds them; the snapshot every request is
/// checked against stays real. Success keeps the drawing until the real read shows it; a
/// failure (an invalid name) drops its entry at once.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn branch_create_and_delete_show_at_once_and_a_failure_takes_its_entry_back() {
    use shovel_core::branches::{Action, Manage};
    use shovel_core::scheduler::Lane;
    let f = RepositoryFixture::from("workspace-ref-optimistic", |fixture, _| {
        fixture.command(&["branch", "other"]);
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = f.workspace();
    app.open(f.root.clone(), &ctx);
    until(&mut app, &ctx, |app| {
        let tab = &app.tabs[0];
        !tab.loading && tab.rows.is_some() && tab.sidebar.value.is_some()
    });
    let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
    let main = snapshot.references.iter().find(|r| r.name == "refs/heads/main").unwrap().clone();
    let other = snapshot.references.iter().find(|r| r.name == "refs/heads/other").unwrap().clone();
    // The repository's queue is held, so nothing below has run yet.
    let (held, _) = app.scheduler.reserve(
        snapshot.identity.fingerprint.clone(),
        shovel_core::case::path_key(&snapshot.common_directory),
        "held".into(),
        Lane::Exclusive,
        |_| {},
    );
    let git = app.git.clone().unwrap();
    for action in [
        Action::Create { name: "fresh".into(), start: main.clone() },
        Action::Manage { branch: other.clone(), action: Manage::Delete },
        Action::Create { name: "bad..name".into(), start: main.clone() },
    ] {
        assert!(app.operations.submit_branch("ActionTitleNewBranch", action, &snapshot, git.clone(), &app.scheduler, &ctx).is_some());
    }
    let row = |app: &mut Workspace, name: &str| {
        crate::workspace_interaction_tests::accessibility(&ctx, app, vec![])
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name) && node.bounds().is_some())
            .map(|(_, node)| node.is_disabled())
    };
    assert_eq!(row(&mut app, "fresh"), Some(true), "drawn at once, muted and not clickable");
    assert_eq!(row(&mut app, "bad..name"), Some(true));
    assert_eq!(row(&mut app, "other"), None, "a deleted branch leaves at once");
    assert_eq!(row(&mut app, "main"), Some(false));
    let tab = &app.tabs[0];
    let names = |references: &[shovel_core::git::Reference]| references.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&tab.history.as_ref().unwrap().snapshot.references), names(&snapshot.references), "the real state is untouched");
    let rows = &tab.rows.as_ref().unwrap().index;
    let labels: Vec<_> = app.operations.refs.tab(tab).entries(&rows.entries(0..1))[0].references.iter().map(|r| r.name.clone()).collect();
    assert!(labels.contains(&"refs/heads/fresh".to_owned()) && !labels.contains(&"refs/heads/other".to_owned()), "{labels:?}");

    assert!(app.scheduler.remove_waiting(held));
    until(&mut app, &ctx, |app| !app.scheduler.has_accepted_work());
    app.receive(&ctx);
    // The failed create is gone at once; the successful ones stay drawn until the real read.
    assert_eq!(row(&mut app, "bad..name"), None, "a failure takes its entry back");
    assert!(row(&mut app, "fresh").is_some() && row(&mut app, "other").is_none(), "never blanks in between");
    until(&mut app, &ctx, |app| {
        let tab = &app.tabs[0];
        // The real read shows the result and settles every drawn change.
        !tab.loading
            && tab.history.as_ref().unwrap().snapshot.references.iter().any(|r| r.name == "refs/heads/fresh")
            && app.operations.refs.tab(tab).is_empty()
    });
    crate::workspace_interaction_tests::dismiss_failure(&ctx, &mut app);
    assert_eq!(row(&mut app, "fresh"), Some(false), "now a real branch");
    assert_eq!(row(&mut app, "other"), None);
    assert_eq!(f.command(&["branch", "--format=%(refname:short)"]), b"fresh\nmain\n");
}

#[test]
fn the_sidebar_header_names_the_repository_and_its_buttons_search_and_open_settings() {
    use crate::workspace_interaction_tests::{accessibility, button};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let click = |app: &mut Workspace, label: &str| {
        let tree = accessibility(&ctx, app, vec![]);
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.role() == egui::accesskit::Role::Button)
            .unwrap_or_else(|| panic!("{label} is shown"));
        let r = node.bounds().unwrap();
        let at = egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32);
        for events in [vec![egui::Event::PointerMoved(at)], vec![button(at, true)], vec![button(at, false)]] {
            frame(&ctx, app, events).drop_without_applying_deltas();
        }
    };
    // Without the History row the search button sits in the header; with it, at its right end.
    for inline in [false, true] {
        let mut app = workspace();
        app.settings.set("CommitInWorkspace", serde_json::json!(inline));
        let tree = accessibility(&ctx, &mut app, vec![]);
        assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("Bravo")));
        assert!(!app.tabs[app.selected].view.filter.is_open());
        click(&mut app, "Search commits");
        assert!(app.tabs[app.selected].view.filter.is_open(), "search opens the filter bar as Ctrl+F does");
        let tree = accessibility(&ctx, &mut app, vec![]);
        assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("File name")), "the bar has a File name field");
        click(&mut app, "Repository settings…");
        assert!(app.repository_settings.is_some());
    }
}
