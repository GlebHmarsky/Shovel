use super::super::tests::{command, fixture_from, wait};
use super::*;
use shovel_core::settings::{NETWORK_BUTTONS, SEPARATE_BUTTONS};
use std::fs;

/// `main` pushed to the bare `origin` with its upstream set.
fn tracked() -> (tempfile::TempDir, Arc<Git>, Snapshot) {
    fixture_from("sync-tracked", |git, path| {
        command(git, path, &["push", "--set-upstream", "origin", "main"]);
    })
}

fn screen() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 600.))
}

/// Labels (or values) with their bounds, read before the frame is released.
fn nodes(output: &egui::FullOutput) -> Vec<(String, egui::Rect, Option<String>, bool)> {
    let update = output.platform_output.accesskit_update.as_ref().unwrap();
    update
        .nodes
        .iter()
        .filter_map(|(id, node)| {
            let label = node.label().or_else(|| node.value())?.to_owned();
            let b = node.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            );
            Some((label, rect, node.description().map(str::to_owned), *id == update.focus))
        })
        .collect()
}

fn luminance(color: Color32) -> f32 {
    let channel = |c: u8| {
        let c = f32::from(c) / 255.;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

#[test]
fn counter_hides_zero_counts_and_states_have_fixed_readable_colors_and_tooltips() {
    // Counter: both counts, one count (a narrower box), none (no box).
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut widths = vec![];
    for (behind, ahead) in [(2, 1), (0, 3), (0, 0)] {
        let output = ctx.run_ui(
            egui::RawInput { screen_rect: Some(screen()), ..Default::default() },
            |ui| {
                ui.horizontal(|ui| {
                    sync_button(ui, "Sync", SyncState::Changes, behind, ahead, true, "tip");
                });
            },
        );
        let spoken = strings::format("SyncCounter", &[&behind.to_string(), &ahead.to_string()]);
        let found = nodes(&output);
        output.drop_without_applying_deltas();
        let counter = found.iter().find(|(label, ..)| *label == spoken).map(|(_, rect, ..)| rect.width());
        let button = found.iter().find(|(label, ..)| label == "Sync").cloned();
        let (_, _, description, _) = button.expect("Sync button");
        assert!(description.is_some_and(|d| d.starts_with(&text("SyncStateChanges"))));
        widths.push(counter);
    }
    assert_eq!(counter_parts(2, 1), [(true, "2".into()), (false, "1".into())]);
    assert_eq!(counter_parts(0, 3), [(false, "3".to_owned())]);
    assert!(counter_parts(0, 0).is_empty());
    let (both, one) = (widths[0].unwrap(), widths[1].unwrap());
    assert!(both > one && one > 0., "{widths:?}");
    assert_eq!(widths[2], None);

    // Colors: fixed status colors, readable on both toolbars, distinct, and the system
    // text color in high contrast.
    let states = [SyncState::InSync, SyncState::Changes, SyncState::Conflict, SyncState::Unknown];
    for dark in [true, false] {
        let palette = Palette::for_mode(dark);
        let colors = states.map(|state| state.color(&palette, dark));
        assert_eq!(
            colors,
            ['A', 'M', 'D', 'T'].map(|code| Palette::change_status(code, dark))
        );
        assert_eq!(SyncState::Rejected.color(&palette, dark), colors[1]);
        let background = luminance(palette.chrome);
        for color in colors {
            let (a, b) = (luminance(color), background);
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 3., "{color:?} on {:?}: {ratio}", palette.chrome);
            assert_ne!(color, palette.accent);
        }
        let mut high = palette;
        high.high_contrast = true;
        assert!(states.iter().all(|state| state.color(&high, dark) == high.text));
    }

    // State from cached data; the tooltip only says what Sync does.
    let (_temp, _git, snapshot) = tracked();
    let display = |state| crate::divergence::Display {
        state,
        ..Default::default()
    };
    let even = display(State::Available { ahead: 0, behind: 0 });
    let changes = display(State::Available { ahead: 1, behind: 2 });
    let mut counter = crate::divergence::Counter::default();
    assert!(!counter.display().settling);
    counter.settle();
    let settling = crate::divergence::Display { settling: counter.display().settling, ..changes.clone() };
    assert!(settling.settling);
    let mut paused = snapshot.clone();
    paused.operations.push("rebase".into());
    let cases = [
        (SyncState::derive(&even, Some(&snapshot), true, false), SyncState::Running),
        (SyncState::derive(&even, Some(&paused), false, true), SyncState::Conflict),
        (SyncState::derive(&even, Some(&snapshot), false, true), SyncState::Rejected),
        (SyncState::derive(&even, Some(&snapshot), false, false), SyncState::InSync),
        (SyncState::derive(&changes, Some(&snapshot), false, false), SyncState::Changes),
        (SyncState::derive(&display(State::NoUpstream), Some(&snapshot), false, false), SyncState::Unknown),
        (SyncState::derive(&changes, None, false, false), SyncState::Unknown),
        // A finished Pull, Push or Sync keeps the running look until its new counts arrive.
        (SyncState::derive(&settling, Some(&snapshot), false, false), SyncState::Running),
    ];
    for (actual, expected) in cases {
        assert_eq!(actual, expected);
    }
}

#[test]
fn every_chevron_opens_a_dropdown_and_sync_options_open_from_it_while_sync_runs_at_once() {
    let (_temp, git, snapshot) = tracked();
    let path = snapshot.worktree.clone();
    let mut controller = Controller::default();
    let mut settings = Settings::default();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let frame = |controller: &mut Controller, settings: &mut Settings, events| {
        let output = ctx.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() },
            |ui| {
                ui.horizontal(|ui| {
                    controller.toolbar(ui, settings, Some(&path), Some(&snapshot), Some(&git), &scheduler);
                });
                controller.options_dialog(ui.ctx(), settings, Some(&git), &scheduler);
            },
        );
        let found = nodes(&output);
        output.drop_without_applying_deltas();
        found
    };
    let has = |found: &[(String, egui::Rect, Option<String>, bool)], label: &str| {
        found.iter().find(|(l, ..)| l == label).map(|(_, rect, ..)| *rect)
    };
    let press = |controller: &mut Controller, settings: &mut Settings, key| {
        for pressed in [true, false] {
            let event = egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: egui::Modifiers::NONE };
            frame(controller, settings, vec![event]);
        }
        frame(controller, settings, vec![])
    };
    let click = |controller: &mut Controller, settings: &mut Settings, label: &str| {
        let found = frame(controller, settings, vec![]);
        let point = has(&found, label).unwrap_or_else(|| panic!("missing {label}")).center();
        frame(controller, settings, vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            frame(controller, settings, vec![egui::Event::PointerButton {
                pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
        frame(controller, settings, vec![]);
        frame(controller, settings, vec![])
    };
    // A chevron opens its dropdown and never a form; Escape closes it again.
    let dropdown = |controller: &mut Controller, settings: &mut Settings, menu: &str, items: &[String]| {
        let found = click(controller, settings, menu);
        assert!(!controller.modal_open(), "{menu} opened a form");
        let tops: Vec<f32> = items
            .iter()
            .map(|item| has(&found, item).unwrap_or_else(|| panic!("{menu} lacks {item}")).top())
            .collect();
        assert!(tops.is_sorted(), "{menu}: {items:?} at {tops:?}");
    };
    let close = |controller: &mut Controller, settings: &mut Settings| {
        press(controller, settings, egui::Key::Escape);
        assert!(!egui::Popup::is_any_open(&ctx) && !controller.modal_open());
    };
    let network_menu = |kind: Kind| strings::format("NetworkMenu", &[&text(kind.key())]);

    // Default: Fetch and Sync with its menu; no Pull or Push buttons.
    let found = frame(&mut controller, &mut settings, vec![]);
    let toolbar = ["Fetch", "Pull", "Push"].map(|label| has(&found, label).is_some());
    assert_eq!(toolbar, [true, false, false]);
    // Spoken: the state, then the one-line tooltip on what Sync does, with no counts or refs.
    let spoken = found.iter().find(|(label, ..)| label == "Sync").and_then(|(_, _, d, _)| d.clone());
    let state = controller.sync_state(Some(path.as_path()), Some(&snapshot));
    assert_eq!(spoken, Some(format!("{}. {}", text(state.name()), text("SyncTip"))));
    dropdown(&mut controller, &mut settings, &network_menu(Kind::Fetch), &[text("FetchAllOpen"), text("FetchOptions")]);
    close(&mut controller, &mut settings);
    let sync_items = ["SyncPullOnly", "SyncPushOnly", "SyncOptions", "NetworkButtonsRepository", "ForcePushOffer"].map(text);
    dropdown(&mut controller, &mut settings, &text("SyncMenu"), &sync_items);
    close(&mut controller, &mut settings);

    // From the keyboard: Down enters the list, Enter chooses Sync options…; nothing runs.
    dropdown(&mut controller, &mut settings, &text("SyncMenu"), &sync_items);
    for key in [egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::Enter] {
        press(&mut controller, &mut settings, key);
    }
    assert!(controller.sync_options.is_some() && controller.runs.is_empty());
    let found = frame(&mut controller, &mut settings, vec![]);
    let rect = |label: &str| has(&found, &text(label)).unwrap_or_else(|| panic!("missing {label}"));
    let (rebase, stash, tags, upstream, cancel) =
        (rect("NetworkRebase"), rect("ActionAutoStash"), rect("ActionAllTags"), rect("ActionSetUpstream"), rect("CancelOperation"));
    let primary = found
        .iter()
        .filter(|(label, ..)| label == "Sync")
        .find(|(_, rect, ..)| rect.top() > rebase.top())
        .cloned()
        .expect("Sync primary");
    // Pull on the left, Push on the right, Sync then Cancel at the bottom right, Sync focused.
    assert!(rebase.right() < tags.left() && stash.right() < upstream.left());
    assert!(primary.1.right() <= cancel.left() && primary.1.top() > stash.bottom());
    assert!(primary.3, "Sync starts focused");
    // Escape cancels: no run.
    press(&mut controller, &mut settings, egui::Key::Escape);
    assert!(controller.sync_options.is_none() && controller.runs.is_empty());
    assert!(!scheduler.has_accepted_work());

    // The main button runs at once with the defaults, though nothing was ever confirmed.
    // A held queue keeps Git from starting.
    let common = shovel_core::case::path_key(&snapshot.common_directory);
    let (hold, _) = scheduler.reserve("hold".into(), common, "hold".into(), Lane::Exclusive, |_| {});
    click(&mut controller, &mut settings, "Sync");
    assert!(!controller.modal_open());
    let runs = |controller: &Controller| controller.runs.iter().map(|run| (run.label, run.done)).collect::<Vec<_>>();
    assert_eq!(runs(&controller), [("Sync", false)]);

    // While it waits, Sync and its menu are greyed and ignore clicks; Fetch, Pull and Push wait
    // too, as for any transfer here. A failure brings them all back.
    let enabled = |controller: &mut Controller, settings: &mut Settings| {
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen()), ..Default::default() }, |ui| {
            ui.horizontal(|ui| {
                controller.toolbar(ui, settings, Some(&path), Some(&snapshot), Some(&git), &scheduler);
            });
        });
        let update = output.platform_output.accesskit_update.as_ref().unwrap();
        let labels = ["Fetch", "Pull", "Push", "Sync"].map(String::from).into_iter().chain([text("SyncMenu")]);
        let found: Vec<_> = labels
            .map(|label| update.nodes.iter().find(|(_, n)| n.label() == Some(label.as_str())).map(|(_, n)| !n.is_disabled()))
            .collect();
        output.drop_without_applying_deltas();
        found
    };
    assert_eq!(enabled(&mut controller, &mut settings), [Some(false), None, None, Some(false), Some(false)]);
    assert_eq!(controller.sync_state(Some(path.as_path()), Some(&snapshot)), SyncState::Running);
    click(&mut controller, &mut settings, "Sync");
    assert_eq!(runs(&controller), [("Sync", false)], "a busy Sync ignores the click");
    settings.set(NETWORK_BUTTONS, serde_json::json!(SEPARATE_BUTTONS));
    assert_eq!(enabled(&mut controller, &mut settings), [Some(false), Some(false), Some(false), None, None]);
    controller.network_clicked(Kind::Pull, &path, Some(&snapshot), &settings, &git, &scheduler, &ctx);
    assert_eq!(runs(&controller), [("Sync", false)], "Pull from any other path is refused too");
    let sequence = controller.runs[0].sequence;
    controller.sender.send(Event::completed(sequence, Err("fixture failure".into()), None)).unwrap();
    controller.poll(&ctx);
    assert_eq!(enabled(&mut controller, &mut settings), [Some(true), Some(true), Some(true), None, None]);
    assert!(scheduler.remove_waiting(controller.runs[0].request) && scheduler.remove_waiting(hold));

    // Separate Pull and Push: the toolbar is exactly as before, each chevron a dropdown.
    let found = frame(&mut controller, &mut settings, vec![]);
    let toolbar = ["Fetch", "Pull", "Push", "Sync"].map(|label| has(&found, label).is_some());
    assert_eq!(toolbar, [true, true, true, false]);
    for kind in [Kind::Pull, Kind::Push] {
        dropdown(&mut controller, &mut settings, &network_menu(kind), &[text(kind.options_key()), text("NetworkButtonsRepository")]);
        close(&mut controller, &mut settings);
    }
    // Choosing Push options… opens the Push form.
    dropdown(&mut controller, &mut settings, &network_menu(Kind::Push), &[text("PushOptions")]);
    click(&mut controller, &mut settings, &text("PushOptions"));
    assert_eq!(controller.options.as_ref().map(|(options, _)| options.kind), Some(Kind::Push));
    assert!(!egui::Popup::is_any_open(&ctx));
}

#[test]
fn a_repository_can_choose_its_own_network_buttons_from_a_right_click() {
    let (_temp, git, snapshot) = tracked();
    let path = snapshot.worktree.clone();
    let other = path.join("other");
    let controller = std::cell::RefCell::new(Controller::default());
    let mut settings = Settings::default();
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let frame = |settings: &mut Settings, path: &PathBuf, events| {
        let mut changed = false;
        let output = ctx.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() },
            |ui| {
                ui.horizontal(|ui| {
                    changed = controller.borrow_mut().toolbar(ui, settings, Some(path), Some(&snapshot), Some(&git), &scheduler);
                });
            },
        );
        let found = nodes(&output);
        output.drop_without_applying_deltas();
        (found, changed)
    };
    let shown = |found: &[(String, egui::Rect, Option<String>, bool)]| {
        ["Pull", "Push", "Sync"].map(|label| found.iter().any(|(l, ..)| l == label))
    };
    let center = |found: &[(String, egui::Rect, Option<String>, bool)], label: &str| {
        found.iter().find(|(l, ..)| l == label).map(|(_, rect, ..)| rect.center()).unwrap_or_else(|| panic!("missing {label}"))
    };
    let click = |settings: &mut Settings, pos, button| {
        let mut changed = frame(settings, &path, vec![egui::Event::PointerMoved(pos)]).1;
        for pressed in [true, false] {
            let event = egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
            changed |= frame(settings, &path, vec![event]).1;
        }
        let (found, after) = frame(settings, &path, vec![]);
        (found, changed || after)
    };

    // Right-click Sync, then choose Pull and Push for this repository only.
    let (found, _) = frame(&mut settings, &path, vec![]);
    assert_eq!(shown(&found), [false, false, true]);
    let (found, _) = click(&mut settings, center(&found, "Sync"), egui::PointerButton::Secondary);
    assert!(found.iter().any(|(l, ..)| *l == text("NetworkButtonsRepository")));
    let (found, changed) =
        click(&mut settings, center(&found, &text("NetworkButtonsUseSeparate")), egui::PointerButton::Primary);
    assert!(changed && settings.sync_button());
    assert_eq!(settings.repository_sync_button(&path), Some(false));
    assert_eq!(shown(&found), [true, true, false]);
    let (found, _) = frame(&mut settings, &other, vec![]);
    assert_eq!(shown(&found), [false, false, true], "another repository keeps the default");

    // Right-click Pull, back to the default: Sync again.
    let (found, _) = frame(&mut settings, &path, vec![]);
    let (found, _) = click(&mut settings, center(&found, "Pull"), egui::PointerButton::Secondary);
    let (found, changed) =
        click(&mut settings, center(&found, &text("NetworkButtonsUseDefault")), egui::PointerButton::Primary);
    assert!(changed && settings.repository_sync_button(&path).is_none());
    assert_eq!(shown(&found), [false, false, true]);

    // Pull's and Push's chevrons offer the same choice: separate buttons, then back to Sync.
    for kind in [Kind::Pull, Kind::Push] {
        settings.set_repository_sync_button(&path, Some(false));
        let (mut found, _) = frame(&mut settings, &path, vec![]);
        let menu = strings::format("NetworkMenu", &[&text(kind.key())]);
        for label in [menu, text("NetworkButtonsRepository")] {
            found = click(&mut settings, center(&found, &label), egui::PointerButton::Primary).0;
        }
        let (found, changed) =
            click(&mut settings, center(&found, &text("NetworkButtonsUseSync")), egui::PointerButton::Primary);
        assert!(changed, "{kind:?}");
        assert_eq!(settings.repository_sync_button(&path), Some(true), "{kind:?}");
        assert_eq!(shown(&found), [false, false, true], "{kind:?}");
    }
}

fn sync(git: &Git, path: &Path) -> shovel_core::sync::Synced {
    let context = git.prepare_network(path, &Cancellation::default()).unwrap();
    let plan = SyncForms::load(&Settings::default(), &context.repository).plan();
    git.execute_sync(&context, &plan, None, None, None).unwrap()
}

fn commit(git: &Git, path: &Path, file: &str, contents: &str) {
    fs::write(path.join(file), contents).unwrap();
    command(git, path, &["add", "--", file]);
    command(git, path, &["commit", "-m", file]);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sync_skips_idle_steps_pulls_then_pushes_and_stops_at_a_conflicted_pull() {
    use shovel_core::sync::Step;
    let (temp, git, _) = tracked();
    let work = temp.path();
    let remote = work.join("remote.git");
    let other_dir = tempfile::tempdir().unwrap();
    let other = other_dir.path().join("other");
    command(&git, work, &["clone", "--branch", "main", remote.to_str().unwrap(), other.to_str().unwrap()]);
    let tip = |path: &Path| command(&git, path, &["rev-parse", "main"]);

    // Nothing to do: only Fetch.
    let synced = sync(&git, work);
    assert_eq!(synced.steps, [Step::Fetch]);
    assert!(synced.completed.succeeded() && synced.incoming == 0 && synced.outgoing == 0);

    // Outgoing only: Fetch, then Push.
    commit(&git, work, "mine.txt", "mine\n");
    let synced = sync(&git, work);
    assert_eq!((synced.steps.as_slice(), synced.outgoing), ([Step::Fetch, Step::Push].as_slice(), 1));
    assert!(synced.completed.succeeded(), "{}", synced.completed.output);
    assert_eq!(tip(&remote), tip(work));

    // Incoming only: Fetch, then Pull.
    command(&git, &other, &["pull", "--ff-only"]);
    commit(&git, &other, "theirs.txt", "theirs\n");
    command(&git, &other, &["push", "origin", "main"]);
    let synced = sync(&git, work);
    assert_eq!((synced.steps.as_slice(), synced.incoming), ([Step::Fetch, Step::Pull].as_slice(), 1));
    assert!(synced.completed.succeeded(), "{}", synced.completed.output);
    assert_eq!(tip(work), tip(&remote));

    // Both: the rebased local commit is pushed on top of the incoming one.
    commit(&git, &other, "second.txt", "second\n");
    command(&git, &other, &["push", "origin", "main"]);
    let incoming = tip(&other);
    commit(&git, work, "local.txt", "local\n");
    let synced = sync(&git, work);
    assert_eq!(synced.steps, [Step::Fetch, Step::Pull, Step::Push]);
    assert!(synced.completed.succeeded(), "{}", synced.completed.output);
    assert_eq!(tip(&remote), tip(work));
    command(&git, work, &["merge-base", "--is-ancestor", &incoming, "main"]);

    // A conflicting Pull pauses the rebase and never pushes.
    command(&git, &other, &["pull", "--ff-only"]);
    commit(&git, &other, "shared.txt", "theirs\n");
    command(&git, &other, &["push", "origin", "main"]);
    let published = tip(&remote);
    commit(&git, work, "shared.txt", "mine\n");
    let synced = sync(&git, work);
    assert_eq!(synced.steps, [Step::Fetch, Step::Pull]);
    assert!(!synced.completed.succeeded() && !synced.push_rejected);
    let paused = synced.completed.updated.as_ref().unwrap();
    assert!(!paused.operations.is_empty(), "{}", synced.completed.output);
    assert_eq!(
        SyncState::derive(&Default::default(), Some(paused), false, false),
        SyncState::Conflict
    );
    assert_eq!(tip(&remote), published);
    command(&git, work, &["rebase", "--abort"]);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sync_works_in_shallow_clones_and_refuses_only_without_a_shared_commit() {
    use shovel_core::sync::Step;
    let (temp, git, _) = tracked();
    let full = temp.path();
    let remote = full.join("remote.git");
    for file in ["one.txt", "two.txt", "three.txt"] {
        commit(&git, full, file, "x\n");
    }
    command(&git, full, &["push", "origin", "main"]);
    let url = format!("file:///{}", remote.to_string_lossy().replace('\\', "/"));
    let clones = tempfile::tempdir().unwrap();
    let clone = |name: &str| {
        let path = clones.path().join(name);
        command(&git, clones.path(), &["clone", "--depth=1", "--branch", "main", &url, name]);
        path
    };
    let tip = |path: &Path| command(&git, path, &["rev-parse", "main"]);
    let work = clone("work");
    let state = |path: &Path| {
        let snapshot = git.inspect(path, &Cancellation::default()).unwrap();
        assert!(snapshot.shallow);
        git.divergence(&snapshot, &Cancellation::default()).unwrap()
    };

    // Equal tips on the cutoff commit itself.
    assert_eq!(state(&work), State::Available { ahead: 0, behind: 0 });
    let synced = sync(&git, &work);
    assert!(synced.completed.succeeded() && synced.counted, "{:?}", synced.completed.message);
    assert_eq!(synced.steps, [Step::Fetch]);

    // Outgoing, incoming, then both.
    commit(&git, &work, "mine.txt", "mine\n");
    assert_eq!(state(&work), State::Available { ahead: 1, behind: 0 });
    let synced = sync(&git, &work);
    assert!(synced.completed.succeeded(), "{}", synced.completed.output);
    assert_eq!((synced.outgoing, tip(&remote)), (1, tip(&work)));
    command(&git, full, &["pull", "--ff-only"]);
    commit(&git, full, "theirs.txt", "theirs\n");
    command(&git, full, &["push", "origin", "main"]);
    let synced = sync(&git, &work);
    assert!(synced.completed.succeeded() && synced.incoming == 1, "{}", synced.completed.output);
    assert_eq!(tip(&work), tip(&remote));
    commit(&git, full, "more.txt", "more\n");
    command(&git, full, &["push", "origin", "main"]);
    commit(&git, &work, "local.txt", "local\n");
    let synced = sync(&git, &work);
    assert!(synced.completed.succeeded(), "{}", synced.completed.output);
    assert_eq!(synced.steps, [Step::Fetch, Step::Pull, Step::Push]);
    assert_eq!(tip(&remote), tip(&work));

    // Uncountable but connected: upstream merged a branch that the clone cuts off.
    command(&git, full, &["pull", "--ff-only"]);
    command(&git, full, &["checkout", "-b", "old", "main~4"]);
    commit(&git, full, "old.txt", "old\n");
    command(&git, full, &["checkout", "main"]);
    command(&git, full, &["merge", "--no-edit", "old"]);
    command(&git, full, &["push", "origin", "main"]);
    let old = command(&git, full, &["rev-parse", "old"]);
    command(&git, &work, &["fetch", "origin"]);
    let shallow = work.join(".git/shallow");
    let mut cutoff = fs::read_to_string(&shallow).unwrap();
    cutoff += &format!("{old}\n");
    fs::write(&shallow, cutoff).unwrap();
    commit(&git, &work, "again.txt", "again\n");
    assert_eq!(state(&work), State::Shallow);
    let synced = sync(&git, &work);
    assert!(synced.completed.succeeded(), "{:?} {}", synced.completed.message, synced.completed.output);
    assert_eq!(synced.steps, [Step::Fetch, Step::Pull, Step::Push]);
    assert!(!synced.counted && synced.incoming == 0 && synced.outgoing == 0);
    assert_eq!(tip(&remote), tip(&work));

    // No shared commit: nothing is pulled or pushed, and the reason is plain.
    let cut = clone("cut");
    commit(&git, &cut, "cut.txt", "cut\n");
    command(&git, full, &["pull", "--ff-only"]);
    commit(&git, full, "last.txt", "last\n");
    command(&git, full, &["push", "origin", "main"]);
    command(&git, &cut, &["fetch", "--depth=1", "origin"]);
    let (local, published) = (tip(&cut), tip(&remote));
    assert_eq!(state(&cut), State::Shallow);
    let synced = sync(&git, &cut);
    assert_eq!(synced.steps, [Step::Fetch]);
    assert!(!synced.completed.succeeded() && !synced.counted);
    assert_eq!(synced.completed.message.as_deref(), Some("SyncShallow"));
    assert_eq!((tip(&cut), tip(&remote)), (local, published));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn rejected_sync_push_opens_the_failure_and_publish_sets_the_upstream_once() {
    let (temp, git, _) = tracked();
    let work = temp.path().to_path_buf();
    let remote = work.join("remote.git");
    let helper = crate::test_askpass();
    assert!(helper.is_file(), "build shovel-askpass before this focused check");
    let mut controller = Controller { helper: Some(helper), ..Default::default() };
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut settings = Settings::default();
    let finish = |controller: &mut Controller| {
        wait(|| {
            controller.poll(&ctx);
            controller.runs.last().is_some_and(|run| run.done)
        });
    };

    // The remote refuses the push: a failure window, a yellow button, the remote untouched.
    let hook = remote.join("hooks/pre-receive");
    fs::write(&hook, "#!/bin/sh\necho 'fixture refuses pushes' >&2\nexit 1\n").unwrap();
    commit(&git, &work, "refused.txt", "refused\n");
    let published = command(&git, &remote, &["rev-parse", "main"]);
    let snapshot = git.inspect(&work, &Cancellation::default()).unwrap();
    let forms = SyncForms::load(&settings, &snapshot);
    controller.submit_sync(forms, &snapshot, git.clone(), &scheduler, &ctx).unwrap();
    let target = controller.runs.last().unwrap().title();
    finish(&mut controller);
    let run = controller.runs.last().unwrap();
    assert_eq!(target, strings::format("ActivityLabelTarget", &[&text("Sync"), "origin/main"]));
    assert_eq!(run.status, text("ActionFailedShort"), "{}", run.output);
    assert!(run.output.contains("fixture refuses pushes"), "{}", run.output);
    assert_eq!(run.result.as_deref(), Some("Failed: the remote refused it"), "{}", run.output);
    assert!(!controller.failures().is_empty());
    assert!(controller.push_rejected(&work));
    let fresh = git.inspect(&work, &Cancellation::default()).unwrap();
    assert_eq!(controller.sync_state(Some(&work), Some(&fresh)), SyncState::Rejected);
    assert_eq!(command(&git, &remote, &["rev-parse", "main"]), published);
    fs::remove_file(&hook).unwrap();

    // Publish: a branch without upstream. One click pushes it and sets the upstream.
    command(&git, &work, &["switch", "--create", "feature"]);
    commit(&git, &work, "feature.txt", "feature\n");
    let snapshot = git.inspect(&work, &Cancellation::default()).unwrap();
    assert!(snapshot.upstream.is_none());
    let frame = |controller: &mut Controller, settings: &mut Settings, events| {
        let output = ctx.run_ui(
            egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() },
            |ui| {
                ui.horizontal(|ui| {
                    controller.toolbar(ui, settings, Some(&work), Some(&snapshot), Some(&git), &scheduler);
                });
                controller.options_dialog(ui.ctx(), settings, Some(&git), &scheduler);
            },
        );
        let found = nodes(&output);
        output.drop_without_applying_deltas();
        found
    };
    let found = frame(&mut controller, &mut settings, vec![]);
    let publish = found.iter().find(|(label, ..)| label == "Publish").map(|(_, rect, ..)| rect.center());
    let point = publish.expect("Publish replaces Sync without an upstream");
    frame(&mut controller, &mut settings, vec![egui::Event::PointerMoved(point)]);
    for pressed in [true, false] {
        frame(&mut controller, &mut settings, vec![egui::Event::PointerButton {
            pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        }]);
    }
    assert!(controller.options.is_none());
    assert_eq!(controller.runs.last().unwrap().title(), strings::format("ActivityLabelTarget", &[&text("Push"), "origin/feature"]));
    finish(&mut controller);
    let run = controller.runs.last().unwrap();
    assert_eq!(run.status, text("ActionCompletedShort"), "{}", run.output);
    assert_eq!(run.result.as_deref(), Some("1 new branch"), "{}", run.output);
    let published = git.inspect(&work, &Cancellation::default()).unwrap();
    assert_eq!(published.upstream.as_deref(), Some("refs/remotes/origin/feature"));
    // Publishing does not turn on Set upstream for later pushes.
    assert!(!Options::load(&settings, &published, Kind::Push).set_upstream);
}
