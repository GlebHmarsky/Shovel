use super::*;
use super::network_forms::cached_remote_branches;
use shovel_core::process::{self, Lifetime};
use std::{fs, path::Path, thread, time::Instant};
pub(super) fn command(git: &Git, path: &Path, args: &[&str]) -> String {
    let output = process::run(
        &git.request(path, args.iter().copied(), Lifetime::AcceptedCommand, 65536),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(output.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}
/// One empty commit on `main` with an empty bare `origin` in `remote.git` inside the work tree.
pub(super) fn fixture() -> (tempfile::TempDir, Arc<Git>, Snapshot) {
    fixture_from("operations", |_, _| {})
}
/// [`fixture`] then `extend(git, worktree)`, built once as template `name`.
pub(super) fn fixture_from(
    name: &str,
    extend: impl FnOnce(&Git, &Path),
) -> (tempfile::TempDir, Arc<Git>, Snapshot) {
    let configured = |path: &Path| {
        let mut git = crate::history_view::tests::discovered_git();
        git.environment.insert(
            "GIT_CONFIG_GLOBAL".into(),
            Some(path.join("isolated.config").into_os_string()),
        );
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        git
    };
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path();
    crate::history_view::tests::from_template(name, path, |path| {
        let git = configured(path);
        fs::write(path.join("isolated.config"), "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[push]\ndefault=current\n").unwrap();
        command(&git, path, &["init", "--initial-branch=main"]);
        command(&git, path, &["commit", "--allow-empty", "-m", "base"]);
        let remote = path.join("remote.git");
        command(&git, path, &["init", "--bare", remote.to_str().unwrap()]);
        command(
            &git,
            path,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        extend(&git, path);
    });
    let git = configured(path);
    let snapshot = git.inspect(path, &Cancellation::default()).unwrap();
    (temporary, Arc::new(git), snapshot)
}
pub(super) fn wait(mut condition: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !condition() {
        assert!(
            Instant::now() < until,
            "worker did not reach expected state"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn network_options_are_modal_persist_on_close_and_do_not_execute() {
    let (_temp, git, snapshot) = fixture();
    let mut controller = Controller {
        options: Some((
            Options::load(&Settings::default(), &snapshot, Kind::Pull),
            snapshot.clone(),
        )),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut settings = Settings::default();
    let scheduler = Scheduler::default();
    assert!(controller.modal_open());
    let render = |controller: &mut Controller, settings: &mut Settings, events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                ..Default::default()
            },
            |_| {
                controller.options_dialog(&ctx, settings, Some(&git), &scheduler);
            },
        )
    };
    let mut nodes = std::collections::HashMap::new();
    for _ in 0..3 {
        let out = render(&mut controller, &mut settings, vec![]);
        if let Some(update) = &out.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if let (Some(label), Some(r)) = (node.label(), node.bounds()) {
                    nodes.insert(
                        label.to_owned(),
                        egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32),
                    );
                }
            }
        }
        out.drop_without_applying_deltas();
    }
    for label in [text("NetworkRebase"), text("CancelOperation")] {
        let point = nodes[&label];
        for events in [
            vec![egui::Event::PointerMoved(point)],
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            render(&mut controller, &mut settings, events).drop_without_applying_deltas();
        }
    }
    assert!(!controller.modal_open());
    assert_eq!(
        Options::load(&settings, &snapshot, Kind::Pull).strategy,
        Strategy::Merge
    );
    assert!(!scheduler.has_accepted_work());
    assert!(controller.runs.is_empty());
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn network_form_aligns_fields_filters_branch_choices_and_activates_only_focused_controls() {
    let (_temp, git, mut snapshot) = fixture();
    snapshot.remotes.extend(["team".into(), "team/docs".into()]);
    for name in [
        "origin/review",
        "team/main",
        "team/docs/handbook",
        "origin/HEAD",
    ] {
        snapshot.references.push(shovel_core::git::Reference {
            name: format!("refs/remotes/{name}"),
            hash: snapshot.head.clone().unwrap(),
            upstream: None,
            date: 0,
        });
    }
    assert_eq!(cached_remote_branches(&snapshot, "team"), ["main"]);
    assert_eq!(cached_remote_branches(&snapshot, "team/docs"), ["handbook"]);
    let mut settings = Settings::default();
    let mut controller = Controller::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let scheduler = Scheduler::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
    let frame = |controller: &mut Controller, settings: &mut Settings, events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |_| {
                controller.options_dialog(&ctx, settings, Some(&git), &scheduler);
            },
        )
    };
    let open = |controller: &mut Controller, settings: &Settings, kind| {
        controller.open_network_options(
            kind,
            &snapshot.worktree,
            Some(&snapshot),
            settings,
            &scheduler,
            &ctx,
        );
    };
    let tap = |controller: &mut Controller, settings: &mut Settings, key| {
        for pressed in [true, false] {
            frame(
                controller,
                settings,
                vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            )
            .drop_without_applying_deltas();
        }
    };
    let click = |controller: &mut Controller, settings: &mut Settings, point| {
        frame(controller, settings, vec![egui::Event::PointerMoved(point)])
            .drop_without_applying_deltas();
        for pressed in [true, false] {
            frame(
                controller,
                settings,
                vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            )
            .drop_without_applying_deltas();
        }
    };
    // Read before the frame is released; `found` checks it afterwards.
    let rect = |output: &egui::FullOutput, key, by_value: bool| {
        let label = text(key);
        let bounds = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                let matched =
                    node.value() == Some(&label) || !by_value && node.label() == Some(&label);
                matched.then(|| node.bounds()).flatten()
            })
            .map(|bounds| {
                egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                )
            });
        (label, bounds)
    };
    let found = |(label, rect): (String, Option<egui::Rect>)| {
        rect.unwrap_or_else(|| panic!("Missing {label}"))
    };
    open(&mut controller, &settings, Kind::Pull);
    frame(&mut controller, &mut settings, vec![]).drop_without_applying_deltas();
    let output = frame(&mut controller, &mut settings, vec![]);
    let rects = [
        ("origin", true),
        ("origin/main", true),
        ("NetworkInto", false),
        ("NetworkRebase", false),
        ("ActionAutoStash", false),
        ("Pull", false),
        ("CancelOperation", false),
        ("WindowClose", false),
    ]
    .map(|(key, by_value)| rect(&output, key, by_value));
    let tree = output.platform_output.accesskit_update.as_ref().unwrap();
    let pull_focused = tree
        .nodes
        .iter()
        .any(|(id, node)| *id == tree.focus && node.label() == Some("Pull"));
    output.drop_without_applying_deltas();
    let [remote, branch, into, rebase, stash, primary, cancel, close] = rects.map(found);
    assert!(remote.top() < branch.top() && branch.bottom() <= into.top());
    assert!(into.bottom() <= rebase.top() && rebase.bottom() <= stash.top());
    assert!((remote.left() - branch.left()).abs() < 1.);
    assert!(primary.right() <= cancel.left() && primary.left() > screen.center().x);
    assert!(close.bottom() <= remote.top() && (close.right() - cancel.right()).abs() < 2.);
    assert!(controller.options.as_ref().unwrap().0.auto_stash);
    assert!(pull_focused);

    click(&mut controller, &mut settings, rebase.center());
    assert_eq!(
        controller.options.as_ref().unwrap().0.strategy,
        Strategy::Merge
    );
    tap(&mut controller, &mut settings, egui::Key::Enter);
    assert_eq!(
        controller.options.as_ref().unwrap().0.strategy,
        Strategy::Rebase
    );
    assert!(controller.runs.is_empty());

    click(&mut controller, &mut settings, branch.center());
    let output = frame(&mut controller, &mut settings, vec![]);
    let review = rect(&output, "review", false);
    let tree = output.platform_output.accesskit_update.as_ref().unwrap();
    let foreign_listed = tree
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some("handbook") || node.label() == Some("HEAD"));
    output.drop_without_applying_deltas();
    assert!(found(review).is_positive());
    assert!(!foreign_listed);
    tap(&mut controller, &mut settings, egui::Key::Escape);
    assert!(controller.modal_open() && !egui::Popup::is_any_open(&ctx));
    tap(&mut controller, &mut settings, egui::Key::Escape);
    assert!(!controller.modal_open() && controller.runs.is_empty());

    // Submission uses a live, disposable snapshot with one local bare remote.
    command(&git, &snapshot.worktree, &["push", "origin", "main"]);
    let snapshot = git
        .inspect(&snapshot.worktree, &Cancellation::default())
        .unwrap();
    controller.open_network_options(
        Kind::Fetch,
        &snapshot.worktree,
        Some(&snapshot),
        &settings,
        &scheduler,
        &ctx,
    );
    frame(&mut controller, &mut settings, vec![]).drop_without_applying_deltas();
    tap(&mut controller, &mut settings, egui::Key::Enter);
    assert!(!controller.modal_open());
    // Running from the form saves its options, unchanged ones too.
    assert!(Options::saved(&settings, &snapshot.worktree, Kind::Fetch).is_some());
    wait(|| {
        controller.poll(&ctx);
        controller.runs.last().is_some_and(|run| run.done)
    });
    assert_eq!(
        controller.runs[0].status,
        text("ActionCompletedShort"),
        "{}",
        controller.runs[0].output
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn repository_options_block_tab_navigation_and_keep_their_captured_owner() {
    use crate::workspace_interaction_tests::{frame, workspace};

    let (_first, git, owner) = fixture();
    let (_second, _, other) = fixture();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.tabs.clear();
    app.git = Some(git);
    app.open(owner.worktree.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    let owner_id = app.tabs[0].id;
    app.ensure_tab(other.worktree.clone());
    app.operations.options = Some((
        Options::load(&app.settings, &owner, Kind::Pull),
        owner.clone(),
    ));
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    let other_name = app.tabs[1].name().into_owned();
    let (other_tab, disabled) = crate::workspace_interaction_tests::sidebar_point(
        &ctx, &mut app, &other_name,
    ).unwrap();
    assert!(disabled);
    for button in [egui::PointerButton::Primary, egui::PointerButton::Middle] {
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(other_tab)])
            .drop_without_applying_deltas();
        for pressed in [true, false] {
            frame(&ctx, &mut app, vec![egui::Event::PointerButton {
                pos: other_tab, button, pressed, modifiers: egui::Modifiers::NONE,
            }]).drop_without_applying_deltas();
        }
    }

    let press = |app: &mut crate::Workspace, key| {
        let modifiers = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        for pressed in [true, false] {
            frame(
                &ctx,
                app,
                vec![
                    egui::Event::ModifiersChanged(modifiers),
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    },
                ],
            )
            .drop_without_applying_deltas();
        }
    };
    press(&mut app, egui::Key::Tab);
    press(&mut app, egui::Key::W);
    assert_eq!(app.tabs[app.selected].id, owner_id);
    assert_eq!(app.tabs.len(), 2);
    assert!(app.retained_tabs.is_empty());

    // Closing an owner through application state still retains its captured
    // context. User tab changes remain blocked until the form is dismissed.
    app.select_tab(1, &ctx);
    app.close_tab(owner_id, &ctx);
    assert_eq!(app.tabs[app.selected].path, other.worktree);
    assert!(app.retained_tabs.iter().any(|tab| tab.id == owner_id));

    let (options, captured) = app.operations.options.as_ref().unwrap();
    assert_eq!(options.kind, Kind::Pull);
    assert_eq!(captured.identity, owner.identity);
    assert_eq!(captured.worktree, owner.worktree);
    assert!(app.operations.runs.is_empty());
    crate::history_view::tests::wait(&mut app, &ctx);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn remembered_flags_persist_and_explicit_targets_are_branch_bound() {
    let (temporary, _, snapshot) = fixture();
    let mut settings = Settings::default();
    let mut options = Options::load(&settings, &snapshot, Kind::Pull);
    options.auto_stash = true;
    options.strategy = Strategy::Merge;
    options.save(&mut settings, &snapshot);
    assert!(matches!(
        Options::load(&settings, &snapshot, Kind::Pull).action(),
        Action::Pull {
            target: None,
            strategy: Strategy::Merge,
            auto_stash: true
        }
    ));
    options.remote = "chosen".into();
    options.branch = "destination".into();
    options.explicit = true;
    options.save(&mut settings, &snapshot);
    let directory = temporary.path().join("profile");
    let mut store = shovel_core::settings::SettingsStore::new(directory.clone());
    store.load().unwrap();
    store.save(&settings).unwrap();
    let restored = shovel_core::settings::SettingsStore::new(directory)
        .load()
        .unwrap();
    assert_eq!(Options::load(&restored, &snapshot, Kind::Pull), options);
    let mut other_branch = snapshot.clone();
    other_branch.branch = Some("next".into());
    let other = Options::load(&restored, &other_branch, Kind::Pull);
    assert!(!other.explicit);
    assert!(other.auto_stash);
    assert_eq!(other.strategy, Strategy::Merge);
    let mut fetch = Options::load(&settings, &snapshot, Kind::Fetch);
    fetch.remote = "chosen".into();
    fetch.all_remotes = true;
    fetch.explicit = true;
    fetch.save(&mut settings, &snapshot);
    assert_eq!(Options::load(&settings, &other_branch, Kind::Fetch), fetch);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn toolbar_push_reaches_native_git_and_survives_leaving_its_view() {
    let (temporary, git, snapshot) = fixture();
    let path = temporary.path();
    let helper = crate::test_askpass();
    assert!(
        helper.is_file(),
        "build shovel-askpass before this focused check"
    );
    let mut controller = Controller {
        helper: Some(helper),
        ..Default::default()
    };
    let scheduler = Scheduler::default();
    let mut settings = Settings::default();
    settings.set(
        shovel_core::settings::NETWORK_BUTTONS,
        serde_json::json!(shovel_core::settings::SEPARATE_BUTTONS),
    );
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 400.));
    let hook = path.join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\necho started > .git/entered\nwhile [ ! -f .git/release ]; do sleep 0.05; done\necho 'warning: fixture push succeeded' >&2\n").unwrap();
    struct Release(PathBuf);
    impl Drop for Release {
        fn drop(&mut self) {
            let _ = fs::write(&self.0, "done");
        }
    }
    let release = Release(path.join(".git/release"));
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            ui.horizontal(|ui| {
                controller.toolbar(
                    ui,
                    &mut settings,
                    Some(&snapshot.worktree),
                    Some(&snapshot),
                    Some(&git),
                    &scheduler,
                );
            });
        },
    );
    let bounds = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Push"))
        .and_then(|(_, node)| node.bounds());
    output.drop_without_applying_deltas();
    let bounds = bounds.expect("Push in the toolbar");
    let point = egui::pos2(
        (bounds.x0 + bounds.x1) as f32 / 2.,
        (bounds.y0 + bounds.y1) as f32 / 2.,
    );
    for events in [
        vec![egui::Event::PointerMoved(point)],
        vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ] {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    controller.toolbar(
                        ui,
                        &mut settings,
                        Some(&snapshot.worktree),
                        Some(&snapshot),
                        Some(&git),
                        &scheduler,
                    );
                });
            },
        )
        .drop_without_applying_deltas();
    }
    assert_eq!(controller.runs.len(), 1);
    wait(|| {
        controller.poll(&ctx);
        path.join(".git/entered").is_file()
    });
    assert!(scheduler.has_accepted_work());
    // A default Push names the remote and branch Git resolved from configuration.
    assert_eq!(
        controller.progress(path, &scheduler).as_deref(),
        Some("Push origin/main · Pushing")
    );
    let header = crate::header_status::current(&controller, &Default::default(), &scheduler, Some(path)).unwrap();
    // The pre-push hook holds Git before it reports any progress.
    assert_eq!((header.title.as_str(), header.context_line()), ("Push", "origin/main".into()));
    // No further view renders while the accepted native hook is held.
    thread::sleep(Duration::from_millis(80));
    assert!(scheduler.has_accepted_work());
    drop(release);
    wait(|| {
        controller.poll(&ctx);
        controller.runs[0].done && !scheduler.has_accepted_work()
    });
    assert_eq!(
        controller.runs[0].status,
        text("RustActionWarning"),
        "{}",
        controller.runs[0].output
    );
    assert!(controller.runs[0].output.contains("fixture push succeeded"));
    // The record leads with the transfer summary, then the exact command and Git's output.
    let record = &controller.runs[0].output;
    let summary = record.lines().next().unwrap();
    assert!(summary.starts_with("Pushed ") && summary.ends_with(", succeeded"), "{record}");
    assert!(record.contains("\n$ git push --porcelain --progress"), "{record}");
    assert!(!record.contains('\r'), "progress updates fold into one line each: {record}");
    assert!(controller.progress(path, &scheduler).is_none());
    assert!(!controller.runs[0].show_failure);
    assert_eq!(
        command(&git, &path.join("remote.git"), &["rev-parse", "main"]),
        snapshot.head.unwrap()
    );
    command(&git, path, &["commit", "--allow-empty", "-m", "rejected"]);
    let snapshot = git.inspect(path, &Cancellation::default()).unwrap();
    fs::write(
        &hook,
        "#!/bin/sh\necho 'fixture push rejected' >&2\nprintf '%045000d' 0 >&2\nexit 1\n",
    )
    .unwrap();
    controller.submit(
        Options::load(&settings, &snapshot, Kind::Push),
        &snapshot,
        git,
        &scheduler,
        &ctx,
    );
    wait(|| {
        controller.poll(&ctx);
        controller.runs.len() == 2 && controller.runs[1].done
    });
    assert!(controller.runs[1].show_failure);
    assert!(controller.runs[1].output.contains("\n$ git push --porcelain --progress"));
    let failed = controller.runs[1].result.as_deref().unwrap();
    assert!(failed.starts_with("Failed: ") && controller.runs[1].output.starts_with(failed), "{failed}");
    assert!(
        controller.runs[1]
            .output
            .ends_with(&text("ActivityOutputLimit"))
    );
    assert!(controller.runs[1].output.len() <= 32768);
    let frame = |controller: &mut Controller| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |_| controller.show_failure(&ctx),
        )
    };
    frame(&mut controller).drop_without_applying_deltas();
    let output = frame(&mut controller);
    let rejection_shown = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .any(|(_, node)| {
            node.label()
                .or_else(|| node.value())
                .is_some_and(|value| value.contains("fixture push rejected"))
        });
    output.drop_without_applying_deltas();
    assert!(rejection_shown);
}
#[test]
fn a_failure_requests_taskbar_attention_once_only_if_every_window_is_inactive() {
    let draw = |controller: &mut Controller, current: bool, child: Option<bool>| {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            focused: current,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .focused = Some(current);
        let id = egui::ViewportId::from_hash_of("commit-editor");
        raw.viewports.insert(
            id,
            egui::ViewportInfo {
                focused: child,
                ..Default::default()
            },
        );
        let output = ctx.run_ui(raw, |_| controller.show_failure(&ctx));
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        let focused = commands
            .iter()
            .any(|cmd| matches!(cmd, egui::ViewportCommand::Focus));
        let requests = commands
            .iter()
            .filter(|cmd| {
                matches!(
                    cmd,
                    egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational
                    )
                )
            })
            .count();
        output.drop_without_applying_deltas();
        assert!(!focused);
        requests
    };
    for (root, child, expected) in [
        (false, Some(false), 1),
        (true, Some(false), 0),
        (false, Some(true), 0),
        (false, None, 0),
    ] {
        let mut controller = Controller::default();
        controller.record_local(
            "repo".into(),
            "ok".into(),
            "remote: warning: retained".into(),
            None,
        );
        assert_eq!(draw(&mut controller, false, Some(false)), 0);
        controller.record_local(
            "repo".into(),
            "failed".into(),
            "original output".into(),
            Some("Push"),
        );
        assert_eq!(draw(&mut controller, root, child), expected);
        assert_eq!(draw(&mut controller, false, Some(false)), 0);
    }
    assert!(crate::activity_output::has_git_warning(
        "To origin
  REMOTE: Warning: message"
    ));
    assert!(!crate::activity_output::has_git_warning(
        "commit subject contains warning: inside"
    ));
}

#[test]
fn a_failure_explained_inline_ends_failed_without_the_failure_window() {
    let mut controller = Controller::default();
    let activity = |request, done, inline| crate::commit::OwnedActivity {
        request,
        label: "CommitPhaseStage",
        status: "status".into(),
        output: String::new(),
        done,
        failed: done,
        reopen_commit: None,
        inline,
    };
    controller.record_owned(PathBuf::from("repo"), activity(1, false, false));
    controller.record_owned(PathBuf::from("repo"), activity(1, true, true));
    controller.record_owned(PathBuf::from("repo"), activity(2, true, false));
    let endings = controller.runs.iter().map(|run| (run.show_failure, run.ending)).collect::<Vec<_>>();
    assert_eq!(endings, [(false, Some(Ending::Failed)), (true, Some(Ending::Failed))]);
}

/// A Commit and Push from Local Changes greys Fetch, Pull, Push and Sync in its repository until
/// it ends, though its commit is already pushed (nothing left to push); none shows a spinner of
/// its own, and the greyed buttons name what they wait for.
#[test]
fn a_push_from_local_changes_greys_every_network_button_until_it_ends() {
    use shovel_core::settings::{NETWORK_BUTTONS, SEPARATE_BUTTONS, SYNC_BUTTON};
    let (_temporary, git, snapshot) = fixture_from("operations-upstream", |git, path| {
        command(git, path, &["push", "--set-upstream", "origin", "main"]);
    });
    let path = snapshot.worktree.clone();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut controller = Controller::default();
    // Each toolbar button's (label, greyed), with the Sync button or with Pull and Push.
    let toolbar = |controller: &mut Controller, buttons: &str| {
        let mut settings = Settings::default();
        settings.set(NETWORK_BUTTONS, serde_json::json!(buttons));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 400.))),
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    controller.toolbar(ui, &mut settings, Some(&path), Some(&snapshot), Some(&git), &scheduler);
                });
            },
        );
        let nodes = output.platform_output.accesskit_update.take().unwrap().nodes;
        output.drop_without_applying_deltas();
        ["Fetch", "Pull", "Push", "Sync"]
            .into_iter()
            .filter_map(|label| {
                let (_, node) = nodes.iter().find(|(_, node)| node.label() == Some(label) && node.role() == egui::Role::Button)?;
                Some((label, node.is_disabled()))
            })
            .collect::<Vec<_>>()
    };
    let activity = |done| crate::commit::OwnedActivity {
        request: 7,
        label: "CommitAndPush",
        status: String::new(),
        output: String::new(),
        done,
        failed: false,
        reopen_commit: None,
        inline: false,
    };
    let idle = [("Fetch", false), ("Pull", false), ("Push", false)];
    assert_eq!(toolbar(&mut controller, SEPARATE_BUTTONS), idle);
    assert_eq!(toolbar(&mut controller, SYNC_BUTTON), [("Fetch", false), ("Sync", false)]);
    controller.record_owned(path.clone(), activity(false));
    assert_eq!(toolbar(&mut controller, SEPARATE_BUTTONS), [("Fetch", true), ("Pull", true), ("Push", true)]);
    assert_eq!(toolbar(&mut controller, SYNC_BUTTON), [("Fetch", true), ("Sync", true)]);
    for action in [NetworkAction::Fetch, NetworkAction::Pull, NetworkAction::Push, NetworkAction::Sync] {
        assert!(controller.busy(action, &path) && !controller.running(action, &path), "{action:?}");
        let tip = strings::format("NetworkBusyFor", &[&text("CommitAndPush")]);
        assert_eq!(controller.busy_tip(action, &path, &scheduler), tip);
    }
    assert!(!controller.busy(NetworkAction::Sync, Path::new("elsewhere")));
    // A menu or shortcut cannot start one either.
    assert!(controller.submit_default(Kind::Pull, &snapshot, git.clone(), &scheduler, &ctx).is_none());
    controller.record_owned(path.clone(), activity(true));
    assert_eq!(toolbar(&mut controller, SEPARATE_BUTTONS), idle);
    assert_eq!(toolbar(&mut controller, SYNC_BUTTON), [("Fetch", false), ("Sync", false)]);
}

#[test]
fn completed_activity_eviction_preserves_every_refresh_and_every_active_request() {
    let mut controller = Controller::default();
    let ctx = egui::Context::default();
    for id in 1..=132 {
        controller.record_owned(
            PathBuf::from(format!("repo-{id}")),
            crate::commit::OwnedActivity {
                request: id,
                label: "Push",
                status: "running".into(),
                output: String::new(),
                done: false,
                failed: false,
                reopen_commit: None,
                inline: false,
            },
        );
    }
    assert_eq!(controller.runs.len(), 132);
    for id in 1..=6 {
        controller
            .sender
            .send(Event::Completed(id, Box::new(Err("fixture".into())), "Failed: fixture".into()))
            .unwrap();
    }
    let changed = controller.poll(&ctx);
    assert_eq!(
        changed,
        (1..=6)
            .map(|id| PathBuf::from(format!("repo-{id}")))
            .collect::<Vec<_>>()
    );
    assert!(controller.poll(&ctx).is_empty());
    assert_eq!(controller.runs.len(), 128);
    assert_eq!(controller.runs.iter().filter(|r| !r.done).count(), 126);
    for _ in 0..150 {
        controller.record_local("newest".into(), "done".into(), String::new(), None);
    }
    assert_eq!(controller.runs.len(), 128);
    assert_eq!(controller.runs.iter().filter(|r| !r.done).count(), 126);
}

#[test]
fn password_prompt_masks_accessibility_and_closes_when_broker_finishes() {
    let mut controller = Controller::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (answer, _received) = mpsc::channel();
    let closed = Cancellation::default();
    controller.prompts.push_back(Question {
        run: 1,
        prompt: authentication::Prompt {
            kind: authentication::Kind::Secret,
            message: "Fixture password:".into(),
            answer,
            closed: closed.clone(),
        },
        response: Zeroizing::new("fixture-secret".into()),
        focus: true,
    });
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                events,
                ..Default::default()
            },
            |_ui| controller.show_prompt(&ctx),
        )
    };
    frame(vec![]).drop_without_applying_deltas();
    let output = frame(vec![egui::Event::Text("x".into())]);
    let update = output.platform_output.accesskit_update.clone().unwrap();
    output.drop_without_applying_deltas();
    assert!(!format!("{update:?}").contains("fixture-secret"));
    let (input, node) = update.nodes.iter().find(|(_, node)| {
        node.role() == egui::Role::PasswordInput
    }).expect("password input");
    assert_eq!(update.focus, *input);
    assert!(update.nodes.iter().any(|(id, label)| {
        node.labelled_by().contains(id) && label.value() == Some(text("AuthResponse").as_str())
    }));
    assert_eq!(controller.prompts.front().unwrap().response.len(), "fixture-secret".len() + 1);
    assert!(controller.modal_open());
    closed.cancel();
    controller.poll(&ctx);
    assert!(!controller.modal_open());
}

#[test]
fn approval_prompt_starts_on_decline_so_enter_never_approves() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    let mut controller = Controller::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (answer, received) = mpsc::channel();
    controller.prompts.push_back(Question {
        run: 1,
        prompt: authentication::Prompt {
            kind: authentication::Kind::Confirmation,
            message: "Fixture host key?".into(),
            answer,
            closed: Cancellation::default(),
        },
        response: Zeroizing::new(String::new()),
        focus: true,
    });
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                events,
                ..Default::default()
            },
            |_ui| controller.show_prompt(&ctx),
        )
    };
    let [close, approve, decline] = ["WindowClose", "AuthApprove", "RustAuthDecline"].map(text);
    assert_keyboard_path(&mut frame, &decline, &[&close, &approve, &decline]);
    tap(&mut frame, egui::Key::Enter, egui::Modifiers::NONE);
    drop(frame);
    assert!(received.try_recv().unwrap().is_none(), "Enter declined");
    assert!(!controller.modal_open());
}

#[test]
fn file_in_use_question_names_the_file_and_enter_tries_again() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    let mut controller = Controller::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (answer, received) = mpsc::channel();
    let ask = |answer| Question {
        run: 1,
        prompt: authentication::Prompt {
            kind: authentication::Kind::FileInUse,
            message: "Unlink of file 'Content/Maps/L_Campus.umap' failed. Should I try again?".into(),
            answer,
            closed: Cancellation::default(),
        },
        response: Zeroizing::new(String::new()),
        focus: true,
    };
    controller.prompts.push_back(ask(answer.clone()));
    controller.prompts.push_back(ask(answer));
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 620.))),
                events,
                ..Default::default()
            },
            |_ui| controller.show_prompt(&ctx),
        )
    };
    let output = frame(vec![]);
    let update = format!("{:?}", output.platform_output.accesskit_update);
    output.drop_without_applying_deltas();
    let question = strings::format("FileInUseQuestion", &["Content/Maps/L_Campus.umap"]);
    assert!(update.contains(&question), "{update}");
    let [close, yes, no] = ["WindowClose", "FileInUseYes", "FileInUseNo"].map(text);
    assert_keyboard_path(&mut frame, &yes, &[&close, &yes, &no]);
    tap(&mut frame, egui::Key::Enter, egui::Modifiers::NONE);
    assert!(received.try_recv().unwrap().is_some(), "Enter tried again");
    // The next question (Git asks again while the file stays held); Escape stops.
    frame(vec![]).drop_without_applying_deltas();
    tap(&mut frame, egui::Key::Escape, egui::Modifiers::NONE);
    drop(frame);
    assert!(received.try_recv().unwrap().is_none(), "Escape answered no");
    assert!(!controller.modal_open());
}

#[test]
fn commit_refused_for_a_missing_identity_offers_the_identity_page() {
    use egui::accesskit::{Action, ActionRequest};
    assert!(missing_identity("Author identity unknown\n\n*** Please tell me who you are."));
    assert!(!missing_identity("error: pathspec 'x' did not match any file(s) known to git"));
    for (log, offered) in [
        ("Author identity unknown\n\n*** Please tell me who you are.\nfatal: unable to auto-detect email address", true),
        ("error: failed to push some refs", false),
    ] {
        let mut controller = Controller::default();
        controller.record_local(PathBuf::from("C:/repo"), "Commit failed".into(), log.into(), Some("Commit"));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let render = |controller: &mut Controller, events| {
            ctx.run_ui(egui::RawInput { events, ..Default::default() }, |_| controller.show_failure(&ctx))
        };
        render(&mut controller, vec![]).drop_without_applying_deltas();
        let output = render(&mut controller, vec![]);
        let tree = output.platform_output.accesskit_update.clone().unwrap();
        output.drop_without_applying_deltas();
        let button = tree.nodes.iter().find(|(_, node)| node.label() == Some(text("CommitSetIdentity").as_str()));
        assert_eq!(button.is_some(), offered, "{log}");
        // The dialog starts on the action it offers, else on Close, and Escape closes it.
        let mut keys = |events| render(&mut controller, events);
        let start = if offered { "CommitSetIdentity" } else { "OperationAttentionDismiss" };
        assert_eq!(crate::dialog_keyboard_tests::focused(&mut keys).map(|c| c.name), Some(text(start)), "{log}");
        if !offered {
            crate::dialog_keyboard_tests::tap(&mut keys, egui::Key::Escape, egui::Modifiers::NONE);
            assert!(!controller.runs[0].show_failure, "Escape closes the failure dialog");
        }
        if let Some((target, _)) = button {
            render(&mut controller, vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: tree.tree_id,
                target_node: *target,
                data: None,
            })]).drop_without_applying_deltas();
            assert!(controller.take_identity_request());
            assert!(!controller.take_identity_request(), "the request is taken once");
            assert!(!controller.runs[0].show_failure, "the failure dialog closes");
        }
    }
}

#[test]
fn activity_names_queued_targets_and_removes_only_the_chosen_waiting_request() {
    use egui::accesskit::{Action, ActionRequest};
    let (_temporary, git, mut snapshot) = fixture();
    // The cached upstream is what a default Pull resolves; no network command runs here.
    snapshot.upstream_target = Some(Target { remote: "origin".into(), branch: "main".into() });
    let scheduler = Scheduler::default();
    let common = shovel_core::case::path_key(&snapshot.common_directory);
    let (release, held) = mpsc::channel::<()>();
    let (hold, _) = scheduler.submit(
        snapshot.identity.fingerprint.clone(),
        common.clone(),
        "fixture hold".into(),
        Lane::Exclusive,
        move || {
            let _ = held.recv();
            Outcome::Succeeded
        },
        |_| {},
    );
    wait(|| scheduler.active_records().iter().any(|r| r.id == hold && r.running));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut ops = Controller::default();
    let pull = Options::load(&Settings::default(), &snapshot, Kind::Pull);
    let pull = ops.submit(pull, &snapshot, git.clone(), &scheduler, &ctx).unwrap();
    // The toolbar's Fetch is greyed while the Pull waits; the sidebar's Fetch of one remote queues.
    let mut fetch = Options::load(&Settings::default(), &snapshot, Kind::Fetch);
    fetch.all_remotes = true;
    assert!(ops.submit(fetch, &snapshot, git.clone(), &scheduler, &ctx).is_none());
    let fetch = ops.fetch_remote("origin", &snapshot, git, &scheduler, &ctx).unwrap();
    let (automatic, _) = scheduler.submit(
        snapshot.identity.fingerprint.clone(),
        common,
        format!("automatic-fetch:{}", snapshot.worktree.display()),
        Lane::Fetch,
        || Outcome::Succeeded,
        |_| {},
    );
    let header = crate::header_status::current(&ops, &Default::default(), &scheduler, Some(&snapshot.worktree)).unwrap();
    assert_eq!(header.title, "Pull");
    assert_eq!(
        header.context_line(),
        format!("{}, origin/main, {}", text("HeaderWaiting"), strings::format("HeaderQueued", &["1"]))
    );

    let path = Some(snapshot.worktree.clone());
    let render = |ops: &mut Controller, events| {
        let out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            ops.activity(ui, path.as_ref(), &scheduler, &Default::default());
        });
        let tree = out.platform_output.accesskit_update.clone().unwrap();
        out.drop_without_applying_deltas();
        tree
    };
    let rows = |tree: &egui::accesskit::TreeUpdate| {
        // An entry's title is its label; its result, repository and time are its value.
        tree.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect::<Vec<_>>()
    };
    let remove = |ops: &mut Controller| {
        let tree = render(ops, vec![]);
        let label = text("CancelWaitingRequest");
        let (button, _) = tree.nodes.iter().find(|(_, n)| n.label() == Some(label.as_str())).expect("remove button");
        render(ops, vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: tree.tree_id,
            target_node: *button,
            data: None,
        })]);
    };
    render(&mut ops, vec![]);
    let all = rows(&render(&mut ops, vec![]));
    let fetching = strings::format("ActivityEntryTitle", &[&text("Fetch"), "origin"]);
    for shown in [text("RustAutomaticFetch"), "Pull 'origin/main'".into(), fetching.clone()] {
        assert!(all.iter().any(|row| row.contains(&shown)), "{shown} in {all:?}");
    }
    // Background shows the waiting automatic fetch first; removing it leaves user work queued.
    ops.filter = ActivityFilter::Background;
    remove(&mut ops);
    let removed = |id| scheduler.records().iter().any(|r| r.id == id && r.outcome == Some(Outcome::Removed));
    assert!(removed(automatic) && !removed(pull) && !removed(fetch));
    ops.filter = ActivityFilter::User;
    let user = rows(&render(&mut ops, vec![]));
    assert!(!user.iter().any(|row| row.contains(&text("RustAutomaticFetch"))), "{user:?}");
    // The newest user request is selected: the Fetch goes, the Pull stays queued.
    remove(&mut ops);
    wait(|| removed(fetch));
    ops.poll(&ctx);
    assert!(!removed(pull));
    let fetch_run = ops.runs.iter().find(|r| r.request == fetch).unwrap();
    assert_eq!((fetch_run.done, fetch_run.status.as_str()), (true, text("QueuedRequestCancelled").as_str()));
    assert_eq!((fetch_run.ending, fetch_run.result.as_deref()), (Some(Ending::Cancelled), Some("Cancelled by you")));
    // Accepted, running work offers no removal.
    assert!(!scheduler.remove_waiting(hold));

    // Waiting is visible once the held work is an Activity entry ("Create stash"): the
    // header's second line, the busy button's tooltip and the waiting entry name it.
    ops.record_owned(snapshot.worktree.clone(), crate::commit::OwnedActivity {
        request: hold,
        label: "ActionTitleStashCreate",
        status: String::new(),
        output: String::new(),
        done: false,
        failed: false,
        reopen_commit: None,
        inline: false,
    });
    let header = crate::header_status::current(&ops, &Default::default(), &scheduler, Some(&snapshot.worktree)).unwrap();
    assert_eq!((header.title.as_str(), header.waiting.is_none(), header.waiting_in.is_some()), (text("ActionTitleStashCreate").as_str(), true, true));
    // After the first moments of waiting, so a quick wait never flashes it.
    ops.pin_times(Utc::now() - chrono::Duration::seconds(5), 0);
    let header = crate::header_status::current(&ops, &Default::default(), &scheduler, Some(&snapshot.worktree)).unwrap();
    let stash = text("ActionTitleStashCreate");
    assert_eq!(header.waiting, Some(strings::format("HeaderWaitingFor", &["Pull", &stash])));
    assert_eq!(ops.busy_tip(NetworkAction::Pull, &snapshot.worktree, &scheduler), strings::format("WaitingForTip", &[&stash]));
    // Push is greyed by the Pull, and says so.
    assert_eq!(ops.busy_tip(NetworkAction::Push, &snapshot.worktree, &scheduler), strings::format("NetworkBusyFor", &["Pull"]));
    ops.filter = ActivityFilter::All;
    let tree = render(&mut ops, vec![]);
    let waiting = strings::format("ActivityWaitingFor", &[&stash]);
    assert!(tree.nodes.iter().any(|(_, node)| node.value().is_some_and(|value| value.contains(&waiting))), "{waiting}");
    assert!(scheduler.remove_waiting(pull));
    drop(release);
}

/// A1: Stash, then a new branch, both clicked before the stash ran: the branch is created on
/// the stash's result. A queued drop finds its stash by commit after another stash renumbered
/// it. A change made outside Shovel between the click and the run is still refused.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn queued_requests_accept_shovels_own_earlier_jobs_but_not_outside_changes() {
    use shovel_core::{branches, stashes};
    let (temporary, git, _) = fixture_from("handoff", |git, path| {
        fs::write(path.join("tracked.txt"), "base
").unwrap();
        command(git, path, &["add", "tracked.txt"]);
        command(git, path, &["commit", "-m", "tracked"]);
    });
    let path = temporary.path().to_path_buf();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    let mut ops = Controller::default();
    let inspect = || git.inspect(&path, &Cancellation::default()).unwrap();
    let edit = |text: &str| fs::write(path.join("tracked.txt"), text).unwrap();
    let stash = |message: &str| stashes::Action::Create { message: message.into(), include_untracked: false };
    let branch = |name: &str, snapshot: &Snapshot| branches::Action::Create {
        name: name.into(),
        start: snapshot.references.iter().find(|r| r.name == "refs/heads/main").unwrap().clone(),
    };
    let settle = |ops: &mut Controller| {
        wait(|| {
            ops.poll(&ctx);
            !scheduler.has_accepted_work()
        });
        ops.poll(&ctx);
    };
    let failed = |ops: &Controller| {
        ops.runs.iter().filter(|run| run.show_failure).map(|run| (run.title(), run.output.clone())).collect::<Vec<_>>()
    };
    let stash_list = || command(&git, &path, &["stash", "list", "--format=%H"]);

    edit("first
");
    let clicked = inspect();
    ops.submit_stash("ActionTitleStashCreate", stash("first"), &clicked, git.clone(), &scheduler, &ctx).unwrap();
    ops.submit_branch("ActionTitleNewBranch", branch("queued", &clicked), &clicked, git.clone(), &scheduler, &ctx).unwrap();
    settle(&mut ops);
    assert_eq!(failed(&ops), vec![]);
    assert_eq!(command(&git, &path, &["branch", "--list", "queued", "--format=%(refname)"]), "refs/heads/queued");
    let first = stash_list();

    // The drop was reviewed as stash@{0}; the stash before it makes it stash@{1}.
    edit("second
");
    let clicked = inspect();
    let list = git.stashes(&clicked, &Cancellation::default()).unwrap();
    let target = stashes::Target::reviewed(&list, &list.entries[0]);
    assert_eq!(target.hash, first);
    ops.submit_stash("ActionTitleStashCreate", stash("second"), &clicked, git.clone(), &scheduler, &ctx).unwrap();
    ops.submit_stash("ActionTitleStashDrop", stashes::Action::Drop(target), &clicked, git.clone(), &scheduler, &ctx).unwrap();
    settle(&mut ops);
    assert_eq!(failed(&ops), vec![]);
    let remaining = stash_list();
    assert!(!remaining.is_empty() && !remaining.contains(&first), "{remaining}");

    // Held while another program adds a tag: the stash still runs, the branch is refused.
    edit("third
");
    let clicked = inspect();
    let (release, held) = mpsc::channel::<()>();
    scheduler.submit(
        clicked.identity.fingerprint.clone(),
        shovel_core::case::path_key(&clicked.common_directory),
        "fixture hold".into(),
        Lane::Exclusive,
        move || {
            let _ = held.recv();
            Outcome::Succeeded
        },
        |_| {},
    );
    ops.submit_stash("ActionTitleStashCreate", stash("third"), &clicked, git.clone(), &scheduler, &ctx).unwrap();
    ops.submit_branch("ActionTitleNewBranch", branch("refused", &clicked), &clicked, git.clone(), &scheduler, &ctx).unwrap();
    command(&git, &path, &["tag", "outside"]);
    drop(release);
    settle(&mut ops);
    let failures = failed(&ops);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].0.contains("refused") && failures[0].1.starts_with(&text("BranchManageChanged")), "{failures:?}");
    assert_eq!(stash_list().lines().count(), 2);
    assert_eq!(command(&git, &path, &["branch", "--list", "refused"]), "");
}
