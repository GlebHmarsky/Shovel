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
