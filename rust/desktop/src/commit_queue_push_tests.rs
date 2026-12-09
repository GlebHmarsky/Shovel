//! Commit and Push, non-fast-forward reports and confirmed amend or merge commits.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn ctrl_shift_enter_commits_and_pushes_the_reviewed_upstream_after_the_window_closes() {
    let mut h = Harness::new();
    let remote = h.upstream();
    h.stage("one.txt");
    h.until(|e| !e.busy);
    let before = h.git(&["rev-parse", "HEAD"]);
    let hook = h.editor.path.join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\ntouch .git/push-entered\nwhile test ! -f .git/push-release; do sleep .05; done\ngit add -- two.txt\n").unwrap();
    let release = HookRelease(h.editor.path.join(".git/push-release"));
    h.modifiers = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
    // Keep Enter held from a press with an empty draft. egui derives repeats
    // from its key-down set, just like the real window integration.
    h.render(vec![egui::Event::Key {
        key: egui::Key::Enter, physical_key: Some(egui::Key::Enter), pressed: true,
        repeat: false, modifiers: h.modifiers,
    }]).drop_without_applying_deltas();
    h.editor.draft.subject = "keyboard commit and push".into();
    h.editor.edited();
    h.commit_shortcut(true, true);
    assert!(h.editor.open && !h.editor.busy, "ignore key repeat");
    h.commit_shortcut(true, false);
    assert!(!h.editor.open && h.editor.blocks_exit());
    h.until(|e| e.path.join(".git/push-entered").exists());
    let created = h.git(&["rev-parse", "HEAD"]);
    assert_ne!(created, before);
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        before
    );
    assert_eq!(h.editor.status, Some(text("ActionStagePushing")));
    drop(release);
    h.until(|e| !e.busy && !e.draft_saving && !e.draft_dirty);
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        created
    );
    assert_eq!(h.git(&["rev-list", "--count", "HEAD"]), "2");
    assert!(h.editor.draft.is_empty() && !h.editor.failed_commit);
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .change(Group::Staged, "two.txt")
            .is_some()
    );
    assert!(
        h.activity
            .summary(&h.editor.path)
            .unwrap()
            .contains(&strings::format("CommitCreatedPushed", &[&created]))
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_and_push_from_the_chevron_preserves_new_draft_and_reports_a_non_fast_forward_separately() {
    let mut h = Harness::new();
    let remote = h.upstream();
    let external = h.git(&[
        "commit-tree",
        "HEAD^{tree}",
        "-p",
        "HEAD",
        "-m",
        "remote work",
    ]);
    h.git(&[
        "push",
        "team",
        &format!("{external}:refs/heads/review/main"),
    ]);
    h.stage("one.txt");
    h.until(|e| !e.busy);
    h.editor.draft.subject = "local work".into();
    h.editor.edited();
    let barrier = h.barrier();
    // The chevron beside Commit offers Commit and Push to the mouse alone.
    h.click(&text("CommitMoreActions"));
    h.click(&text("CommitAndPush"));
    assert!(!h.editor.open && h.editor.blocks_exit());
    h.editor.draft.subject = "next draft".into();
    h.editor.edited();
    drop(barrier);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    let created = h.git(&["rev-parse", "HEAD"]);
    assert_eq!(h.git(&["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "local work");
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        external
    );
    assert_eq!(h.editor.draft.subject, "next draft");
    assert!(!h.editor.failed_commit);
    assert_eq!(h.activity.failure_path(), Some(h.editor.path.as_path()));
    assert!(h.editor.status.as_ref().unwrap().contains(&created));
    assert!(
        h.editor
            .status
            .as_ref()
            .unwrap()
            .contains("Use Push to retry")
    );
    assert!(h.editor.output.contains("[rejected]"));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn amend_confirmation_keeps_the_reviewed_head_and_destination_through_refresh() {
    let mut h = Harness::new();
    let remote = h.upstream();
    let original = h.git(&["rev-parse", "HEAD"]);
    h.editor.amend = true;
    h.editor.draft.subject = "reviewed replacement".into();
    h.editor.edited();
    h.commit_shortcut(true, false);
    assert!(h.editor.confirm_amend.is_some() && !h.editor.busy);
    h.git(&["commit", "--allow-empty", "-m", "external commit"]);
    let external = h.git(&["rev-parse", "HEAD"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| {
        !e.loading && e.context.as_ref().unwrap().repository.head.as_ref() == Some(&external)
    });
    let frame = released(h.render(vec![]));
    let nodes = &frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    assert!(
        nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|v| v.contains(&original[..8])))
    );
    assert!(nodes.iter().any(|(_, n)| n.value()
        == Some(strings::format("CommitPushTarget", &["team", "review/main"]).as_str())));
    h.click(&text("CommitAmendReview"));
    h.until(|e| !e.busy);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), external);
    assert_eq!(
        command(&h.editor.git, &remote, &["rev-parse", "review/main"]),
        original
    );
    assert!(h.editor.failed_commit);
    assert_eq!(h.editor.draft.subject, "reviewed replacement");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn confirmed_amend_and_merge_from_the_editor_preserve_native_parents() {
    let mut h = Harness::new();
    let first = h.git(&["rev-parse", "HEAD"]);
    h.editor.amend = true;
    h.editor.draft.subject = "amended base".into();
    h.editor.edited();
    h.commit_shortcut(false, false);
    assert!(h.editor.confirm_amend.is_some());
    h.click(&text("CommitAmendReview"));
    h.until(|e| !e.busy && !e.draft_saving && !e.draft_dirty);
    let amended = h.git(&["rev-parse", "HEAD"]);
    assert_ne!(first, amended);
    assert!(h.git(&["log", "-1", "--format=%P"]).is_empty());
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "amended base");

    h.git(&["switch", "-c", "side"]);
    fs::write(h.editor.path.join("side"), "side\n").unwrap();
    h.git(&["add", "side"]);
    h.git(&["commit", "-m", "side"]);
    let side = h.git(&["rev-parse", "HEAD"]);
    h.git(&["switch", "main"]);
    h.git(&["merge", "--no-ff", "--no-commit", "side"]);
    let merge_message = fs::read_to_string(h.editor.path.join(".git/MERGE_MSG")).unwrap();
    Arc::make_mut(&mut h.editor.git)
        .environment
        .insert("GIT_EDITOR".into(), Some("true".into()));
    h.editor.activate();
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().unwrap().repository.operations == ["merge"]);
    h.editor.draft.subject = "merge side".into();
    h.editor.draft.description = "reviewed in Local Changes".into();
    h.editor.edited();
    h.commit_shortcut(false, false);
    let review = h.editor.take_continue_request().unwrap();
    let mut operations = crate::operations::Controller::default();
    crate::recovery_ui::submit_continue(
        &mut operations,
        &review.repository,
        &h.editor.git,
        &h.editor.scheduler,
        &h.ctx,
    );
    h.until(|e| !e.scheduler.has_accepted_work());
    operations.poll(&h.ctx);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().unwrap().repository.operations.is_empty());
    assert_eq!(
        h.git(&["log", "-1", "--format=%P"]),
        format!("{amended} {side}")
    );
    assert_eq!(
        h.git(&["log", "-1", "--format=%B"]),
        merge_message.trim_end()
    );
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .repository
            .operations
            .is_empty()
    );
    assert_eq!(h.editor.draft.subject, "merge side");
    assert_eq!(
        fs::read_to_string(h.editor.path.join("one.txt")).unwrap(),
        "one\n"
    );
}
