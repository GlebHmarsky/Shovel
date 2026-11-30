use super::super::tests::{command, fixture_from, wait};
use super::*;
use crate::dialog_keyboard_tests::{focused, tap};
use egui::accesskit::{self, ActionRequest};
use std::fs;

/// Every label or value painted, and the node of the button named `button`.
fn read(output: egui::FullOutput, button: &str) -> (Vec<String>, Option<accesskit::NodeId>, accesskit::TreeId) {
    let tree = output.platform_output.accesskit_update.clone().unwrap();
    output.drop_without_applying_deltas();
    let texts = tree
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
        .collect();
    let node = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == egui::Role::Button && node.label() == Some(button))
        .map(|(id, _)| *id);
    (texts, node, tree.tree_id)
}

fn click(tree: accesskit::TreeId, node: accesskit::NodeId) -> Vec<egui::Event> {
    vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: accesskit::Action::Click,
        target_tree: tree,
        target_node: node,
        data: None,
    })]
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_refused_push_offers_a_reviewed_lease_that_only_its_button_confirms() {
    let (temp, git, _) = fixture_from("sync-tracked", |git, path| {
        command(git, path, &["push", "--set-upstream", "origin", "main"]);
    });
    let work = temp.path().to_path_buf();
    let remote = work.join("remote.git");
    let other_dir = tempfile::tempdir().unwrap();
    let other = other_dir.path().join("other");
    command(&git, &work, &["clone", "--branch", "main", remote.to_str().unwrap(), other.to_str().unwrap()]);
    let commit = |path: &Path, file: &str| {
        fs::write(path.join(file), file).unwrap();
        command(&git, path, &["add", "--", file]);
        command(&git, path, &["commit", "-m", file]);
        command(&git, path, &["rev-parse", "main"])
    };
    let theirs = commit(&other, "theirs.txt");
    command(&git, &other, &["push", "origin", "main"]);
    let mine = commit(&work, "mine.txt");
    let remote_tip = || command(&git, &remote, &["rev-parse", "main"]);

    let helper = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/ShovelAskPass.exe");
    assert!(helper.is_file(), "build shovel-askpass before this focused check");
    let mut controller = Controller { helper: Some(helper), ..Default::default() };
    let scheduler = Scheduler::default();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut settings = Settings::default();
    let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 700.)));

    // The separate Push button's push is refused: its failure window offers the review.
    let snapshot = git.inspect(&work, &Cancellation::default()).unwrap();
    controller
        .submit(Options::load(&settings, &snapshot, Kind::Push), &snapshot, git.clone(), &scheduler, &ctx)
        .unwrap();
    wait(|| {
        controller.poll(&ctx);
        controller.runs.last().is_some_and(|run| run.done)
    });
    let failure = |controller: &mut Controller, events| {
        ctx.run_ui(egui::RawInput { screen_rect: screen, events, ..Default::default() }, |_| controller.show_failure(&ctx))
    };
    failure(&mut controller, vec![]).drop_without_applying_deltas();
    let (texts, offer, tree) = read(failure(&mut controller, vec![]), &text("ForcePushOffer"));
    assert!(texts.contains(&text("ForcePushRejectedHint")), "{texts:?}");
    failure(&mut controller, click(tree, offer.expect("the failure offers a forced push"))).drop_without_applying_deltas();
    assert!(controller.failures().is_empty(), "choosing it closes the failure");
    controller.start_requested_force_review(&git, &scheduler, &ctx);
    wait(|| {
        controller.poll(&ctx);
        controller.force_ready.is_some()
    });
    let review = controller.force_ready.clone().unwrap();
    assert!(controller.modal_open(), "the arrived review blocks the workspace until shown");
    assert_eq!(review.preview.expected, theirs);
    assert_eq!(review.preview.target.commit.as_deref(), Some(mine.as_str()));

    // The confirmation names the target and both sides, and starts on Cancel.
    let render = |controller: &mut Controller, settings: &mut Settings, events| {
        ctx.run_ui(egui::RawInput { screen_rect: screen, events, ..Default::default() }, |ui| {
            controller.options_dialog(ui.ctx(), settings, Some(&git), &scheduler);
        })
    };
    render(&mut controller, &mut settings, vec![]).drop_without_applying_deltas();
    let (texts, _, _) = read(render(&mut controller, &mut settings, vec![]), "");
    for expected in [
        strings::format("ForcePushSummary", &["main", "origin/main"]),
        strings::format("ForcePushOverwritten", &["1"]),
        strings::format("ForcePushReplacing", &["1"]),
        "theirs.txt".into(),
        "mine.txt".into(),
        theirs[..8].into(),
    ] {
        assert!(texts.contains(&expected), "missing {expected}: {texts:?}");
    }
    let runs = controller.runs.len();
    for key in [egui::Key::Enter, egui::Key::Escape] {
        controller.force_review = Some(review.clone());
        let mut frame = |events| render(&mut controller, &mut settings, events);
        assert_eq!(focused(&mut frame).map(|c| c.name), Some(text("CancelOperation")));
        tap(&mut frame, key, egui::Modifiers::NONE);
        drop(frame);
        assert!(controller.force_review.is_none(), "{key:?} closes the review");
        assert_eq!(controller.runs.len(), runs, "{key:?} never forces");
    }
    assert_eq!(remote_tip(), theirs);

    // Only Force push forces, leasing the reviewed remote commit.
    controller.force_review = Some(review);
    render(&mut controller, &mut settings, vec![]).drop_without_applying_deltas();
    let (_, button, tree) = read(render(&mut controller, &mut settings, vec![]), &text("ForcePushButton"));
    render(&mut controller, &mut settings, click(tree, button.unwrap())).drop_without_applying_deltas();
    assert!(controller.force_review.is_none());
    let run = controller.runs.last().unwrap();
    assert_eq!(run.title(), strings::format("ActivityLabelTarget", &[&text("ForcePushRun"), "origin/main"]));
    wait(|| {
        controller.poll(&ctx);
        controller.runs.last().is_some_and(|run| run.done)
    });
    let run = controller.runs.last().unwrap();
    assert_eq!(run.status, text("ActionCompletedShort"), "{}", run.output);
    assert_eq!(remote_tip(), mine);
}
