//! The interactive rebase editor's menu reasons, keyboard and validation,
//! drawn headless without a repository.
use super::*;
use crate::dialog_keyboard_tests::{controls, tap};
use eframe::egui::{Event, Key, Modifiers};

fn hash(digit: char) -> String {
    digit.to_string().repeat(40)
}

fn commit(digit: char, parents: &[char], message: &str) -> Commit {
    serde_json::from_value(serde_json::json!({
        "hash": hash(digit), "parents": parents.iter().map(|p| hash(*p)).collect::<Vec<_>>(),
        "author": "Fixture", "email": "fixture@example.invalid", "authored": "2026-01-01T00:00:00+00:00",
        "committer": "Fixture", "committer_email": "fixture@example.invalid",
        "committed": "2026-01-01T00:00:00+00:00", "message": message,
    }))
    .unwrap()
}

fn snapshot(branch: Option<&str>, head: char, operations: &[&str]) -> Snapshot {
    serde_json::from_value(serde_json::json!({
        "identity": {"root": "C:/repo", "git": "C:/repo/.git", "common": "C:/repo/.git", "fingerprint": "f"},
        "worktree": "C:/repo", "git_directory": "C:/repo/.git", "common_directory": "C:/repo/.git",
        "branch": branch, "head": hash(head), "upstream": null, "remotes": [],
        "operations": operations, "shallow": false, "fingerprint": "f", "references": [],
    }))
    .unwrap()
}

fn entries(commits: &[Commit]) -> Vec<HistoryEntry> {
    commits
        .iter()
        .map(|commit| HistoryEntry {
            commit: commit.clone(),
            graph: shovel_core::graph::Row {
                node: 0,
                color: 0,
                width: 1,
                is_merge: false,
                stash_link: None,
                lines: vec![],
            },
            references: vec![],
        })
        .collect()
}

#[test]
fn menu_offers_linear_ranges_on_the_current_branch_and_names_why_not() {
    // Newest first, as History lists them: m merges side branch s into 3.
    let page = entries(&[
        commit('5', &['4'], "five"),
        commit('4', &['m'], "four"),
        commit('m', &['3', 's'], "merge"),
        commit('s', &['2'], "side"),
        commit('3', &['2'], "three"),
        commit('2', &['1'], "two"),
        commit('1', &[], "root"),
    ]);
    let on_main = snapshot(Some("main"), '5', &[]);
    let range = range(&on_main, &page, &hash('4'), false).unwrap();
    assert_eq!(range.iter().map(|c| c.subject()).collect::<Vec<_>>(), ["four", "five"]);
    for (snapshot, target, filtered, reason) in [
        (&on_main, '2', false, "RebaseUnavailableMerge"),
        (&on_main, 'x', false, "RebaseUnavailableBranch"),
        (&on_main, '4', true, "RebaseUnavailableFiltered"),
        (&snapshot(None, '5', &[]), '4', false, "RebaseUnavailableDetached"),
        (&snapshot(Some("main"), '5', &["rebase"]), '4', false, "RebaseUnavailableOperation"),
        (&snapshot(Some("main"), '9', &[]), '4', false, "RebaseUnavailableNewest"),
    ] {
        assert_eq!(super::range(snapshot, &page, &hash(target), filtered).err(), Some(reason));
    }
    // A linear branch reaches its root commit, which rebases with --root.
    let linear = entries(&[commit('2', &['1'], "two"), commit('1', &[], "root")]);
    let all = super::range(&snapshot(Some("main"), '2', &[]), &linear, &hash('1'), false).unwrap();
    assert_eq!(Editor::new(on_main.clone(), all, false).plan().base, None);
}

fn draw(ctx: &egui::Context, editor: &mut Editor, decision: &mut Option<Plan>, events: Vec<Event>) -> egui::FullOutput {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 620.))),
            events,
            ..Default::default()
        },
        |ui| match editor.show(ui.ctx(), true) {
            Decision::Submit(plan) => *decision = Some(plan),
            Decision::Close => panic!("the editor closed"),
            Decision::Visible => {}
        },
    );
    output.textures_delta.clear();
    output
}

/// The focused node's role and name; the commit list is not a button.
fn focus(output: egui::FullOutput) -> (egui::accesskit::Role, String) {
    let tree = output.platform_output.accesskit_update.clone().unwrap();
    output.drop_without_applying_deltas();
    let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    (node.role(), node.label().unwrap_or_default().to_owned())
}

#[test]
fn keyboard_reorders_and_sets_steps_and_validation_guards_apply() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let commits = vec![commit('a', &['0'], "alpha"), commit('b', &['a'], "beta"), commit('c', &['b'], "gamma")];
    let mut editor = Editor::new(snapshot(Some("main"), 'c', &[]), commits, false);
    let mut plan = None;
    let mut render = |events| draw(&ctx, &mut editor, &mut plan, events);
    for _ in 0..2 {
        render(vec![]).drop_without_applying_deltas();
    }
    assert_eq!(focus(render(vec![])), (egui::accesskit::Role::List, text("RebaseEditorRows")));
    // S squashes the first row into nothing; Down, Alt+Up lifts beta above it.
    tap(&mut render, Key::S, Modifiers::NONE);
    tap(&mut render, Key::ArrowDown, Modifiers::NONE);
    tap(&mut render, Key::ArrowUp, Modifiers::ALT);
    tap(&mut render, Key::ArrowDown, Modifiers::NONE);
    tap(&mut render, Key::ArrowDown, Modifiers::NONE);
    tap(&mut render, Key::R, Modifiers::NONE);
    let (_, focused) = focus(render(vec![]));
    drop(render);
    assert_eq!(focused, text("RebaseEditorRows"), "keys never leave the list");
    let order: Vec<_> = editor.rows.iter().map(|row| (row.commit.subject(), row.step)).collect();
    assert_eq!(order, [("beta", Step::Pick), ("alpha", Step::Squash), ("gamma", Step::Reword)]);
    assert_eq!(editor.problem(), None);
    let built = editor.plan();
    assert_eq!(built.base, Some(hash('0')));
    assert_eq!(built.entries[1].message.as_deref(), Some("beta\n\nalpha"), "squash supplies the combined message");
    assert_eq!(built.entries[2].message.as_deref(), Some("gamma"));
    editor.rows[2].reword = " ".into();
    assert_eq!(editor.problem(), Some("RebasePlanEmptyMessage"));
    editor.rows[2].step = Step::Pick;
    editor.rows[0].step = Step::Fixup;
    assert_eq!(editor.problem(), Some("RebasePlanFoldsFirst"));

    // Dropping everything asks once more; Escape there keeps the editor open.
    for row in &mut editor.rows {
        row.step = Step::Drop;
    }
    let mut render = |events| draw(&ctx, &mut editor, &mut plan, events);
    let apply = |render: &mut dyn FnMut(Vec<Event>) -> egui::FullOutput, name: &str| {
        let (all, _) = controls(render(vec![]));
        let target = all.iter().find(|control| control.name == name).unwrap_or_else(|| panic!("{name}: {all:?}"));
        let pos = target.rect.center();
        for pressed in [true, false] {
            render(vec![Event::PointerMoved(pos), crate::workspace_interaction_tests::button(pos, pressed)])
                .drop_without_applying_deltas();
        }
    };
    apply(&mut render, &text("RebaseEditorApply"));
    tap(&mut render, Key::Escape, Modifiers::NONE);
    apply(&mut render, &text("RebaseEditorApply"));
    apply(&mut render, &text("RebaseDropAllConfirm"));
    drop(render);
    let plan = plan.expect("the confirmed plan is submitted");
    assert!(plan.entries.iter().all(|entry| entry.step == Step::Drop) && !plan.autostash);
}

/// Escape (even typing in a message), the close button and Cancel ask "Discard your edited
/// messages?" before an edited editor closes. The question starts on Discard; Keep editing
/// and Escape return to the messages. An unedited editor closes at once.
#[test]
fn closing_with_edited_messages_asks_before_discarding_them() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let commits = vec![commit('a', &['0'], "alpha"), commit('b', &['a'], "beta")];
    let closed = std::cell::Cell::new(false);
    let mut editor = Editor::new(snapshot(Some("main"), 'b', &[]), commits.clone(), false);
    let render = |editor: &mut Editor, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 620.))),
                events,
                ..Default::default()
            },
            |ui| {
                // The workspace drops a closed editor; here it stays, so the first Close counts.
                if matches!(editor.show(ui.ctx(), true), Decision::Close) {
                    closed.set(true);
                }
            },
        );
        output.textures_delta.clear();
        output
    };
    // Steps alone are not typed text: Escape closes.
    editor.rows[0].step = Step::Squash;
    let mut frame = |events| render(&mut editor, events);
    for _ in 0..2 {
        frame(vec![]).drop_without_applying_deltas();
    }
    tap(&mut frame, Key::Escape, Modifiers::NONE);
    drop(frame);
    assert!(closed.get(), "an unedited editor closes on Escape");

    closed.set(false);
    let mut editor = Editor::new(snapshot(Some("main"), 'b', &[]), commits, false);
    editor.rows[1].step = Step::Reword;
    let field = format("RebaseEditorNewMessage", &[short(&hash('b'))]);
    let mut frame = |events| render(&mut editor, events);
    for _ in 0..2 {
        frame(vec![]).drop_without_applying_deltas();
    }
    let (all, _) = controls(frame(vec![]));
    let message = all.iter().find(|control| control.name == field).unwrap_or_else(|| panic!("{all:?}")).rect.center();
    for pressed in [true, false] {
        frame(vec![Event::PointerMoved(message), crate::workspace_interaction_tests::button(message, pressed)])
            .drop_without_applying_deltas();
    }
    frame(vec![Event::Text(" typed".into())]).drop_without_applying_deltas();
    tap(&mut frame, Key::Escape, Modifiers::NONE);
    let question = text("RebaseDiscardConfirm");
    assert_eq!(crate::dialog_keyboard_tests::focused(&mut frame).map(|c| c.name), Some(question.clone()));
    // Escape keeps editing; so does Keep editing after Cancel asks again.
    tap(&mut frame, Key::Escape, Modifiers::NONE);
    let (all, _) = controls(frame(vec![]));
    assert!(!all.iter().any(|control| control.name == question), "Escape returned to the editor");
    let click = |frame: &mut dyn FnMut(Vec<Event>) -> egui::FullOutput, name: &str| {
        let (all, _) = controls(frame(vec![]));
        let pos = all.iter().find(|control| control.name == name).unwrap_or_else(|| panic!("{name}: {all:?}")).rect.center();
        for pressed in [true, false] {
            frame(vec![Event::PointerMoved(pos), crate::workspace_interaction_tests::button(pos, pressed)])
                .drop_without_applying_deltas();
        }
    };
    click(&mut frame, &text("ActionCancel"));
    click(&mut frame, &text("RebaseKeepEditing"));
    drop(frame);
    assert!(!closed.get() && editor.rows[1].reword.ends_with(" typed"), "the typed message is kept");
    // Enter on Discard closes.
    let mut frame = |events| render(&mut editor, events);
    click(&mut frame, &text("WindowClose"));
    assert_eq!(crate::dialog_keyboard_tests::focused(&mut frame).map(|c| c.name), Some(question));
    tap(&mut frame, Key::Enter, Modifiers::NONE);
    drop(frame);
    assert!(closed.get(), "Discard closes the editor");
}

/// Apply closes the editor at once, but a plan the job refuses (here HEAD moved after the
/// editor opened) brings it back with the typed message and the reason, and no failure
/// window. A plan Git runs drops the waiting editor.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_refused_plan_reopens_the_editor_with_the_typed_messages_and_the_reason() {
    use crate::workspace_interaction_tests::{RepositoryFixture, sidebar_click, until};
    let fixture = RepositoryFixture::from("workspace-rebase-two", |fixture, _| {
        for subject in ["one", "two"] {
            fixture.command(&["-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", subject]);
        }
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.workspace();
    app.open(fixture.root.clone(), &ctx);
    crate::history_view::tests::wait(&mut app, &ctx);
    let open = |app: &mut Workspace| {
        let tab = &app.tabs[app.selected];
        let snapshot = tab.history.as_ref().unwrap().snapshot.clone();
        let rows = &tab.rows.as_ref().unwrap().index;
        let entries = rows.entries(0..rows.len());
        let one = entries.iter().find(|entry| entry.commit.subject() == "one").unwrap().commit.hash.clone();
        let commits = range(&snapshot, &entries, &one, false).unwrap();
        app.open_rebase_editor(snapshot, commits);
        let editor = app.rebase_editor.as_mut().unwrap();
        editor.local_changes = false;
        editor.rows[1].step = Step::Reword;
        editor.rows[1].reword = "two, reworded".into();
    };
    let apply = |app: &mut Workspace| {
        sidebar_click(&ctx, app, &text("RebaseEditorApply"), egui::PointerButton::Primary);
        assert!(app.rebase_editor.is_none(), "Apply closes the editor");
        until(app, &ctx, |app| !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root));
        app.receive(&ctx);
        crate::workspace_interaction_tests::frame(&ctx, app, vec![]).drop_without_applying_deltas();
    };

    open(&mut app);
    fixture.command(&["-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", "three"]);
    apply(&mut app);
    let editor = app.rebase_editor.as_ref().expect("the refused plan's editor came back");
    assert_eq!(editor.rows[1].reword, "two, reworded");
    assert!(editor.refusal.as_ref().is_some_and(|reason| !reason.is_empty()), "{:?}", editor.refusal);
    assert!(app.operations.failure_path().is_none(), "the editor shows why, not a failure window");
    assert!(app.parked_rebase_editors.is_empty());

    // From the refreshed History, the same edit runs and nothing waits any more.
    app.rebase_editor = None;
    let head = String::from_utf8(fixture.command(&["rev-parse", "HEAD"])).unwrap().trim().to_owned();
    let start = std::time::Instant::now();
    while !app.tabs[app.selected].history.as_ref().is_some_and(|history| history.snapshot.head.as_ref() == Some(&head))
        || app.tabs[app.selected].loading
    {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "hang guard: History did not refresh");
        crate::workspace_interaction_tests::frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        app.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    crate::history_view::tests::wait(&mut app, &ctx);
    open(&mut app);
    apply(&mut app);
    assert!(app.rebase_editor.is_none() && app.parked_rebase_editors.is_empty());
    let subjects = String::from_utf8(fixture.command(&["log", "--format=%s"])).unwrap();
    assert_eq!(subjects.lines().collect::<Vec<_>>(), ["three", "two, reworded", "one", "base"]);
}
