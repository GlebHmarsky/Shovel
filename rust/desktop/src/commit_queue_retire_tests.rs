//! Failed commit retirement, Activity reopen, recovery copies and shutdown draft saves.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_commit_can_retire_and_activity_reopens_its_durable_draft_and_real_index() {
    exercise_retired_commit(false);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_commit_activity_preserves_the_message_when_another_repo_takes_its_path() {
    exercise_retired_commit(true);
}

fn exercise_retired_commit(replace: bool) {
    use crate::workspace_interaction_tests::{frame, workspace};
    let mut h = Harness::new();
    h.git(&["add", "one.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading);
    h.editor.draft.subject = "retain failed subject".into();
    h.editor.draft.description = "retain failed body".into();
    h.editor.edited();
    fs::write(
        h.editor.path.join(".git/hooks/pre-commit"),
        "#!/bin/sh\necho retired-fixture-failure >&2\nexit 1\n",
    )
    .unwrap();
    let head = h.git(&["rev-parse", "HEAD"]);
    let index = h.git(&["ls-files", "--stage", "-z"]);
    let config = fs::read(h.editor.path.join(".git/config")).unwrap();
    h.editor.request_commit(false, &h.ctx);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert!(h.editor.failed_commit);
    assert!(h.editor.can_retire());
    let root = h.editor.path.clone();
    assert_eq!(h.activity.failure_path(), Some(root.as_path()));
    let ctx = h.ctx.clone();
    let git = h.editor.git.clone();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = 0;
    app.git = Some(git.clone());
    app.draft_store = Some(h.editor.store.clone());
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    app.operations = std::mem::take(&mut h.activity);
    app.editors.push(h.editor);
    app.open(root.clone(), &ctx);
    let start = Instant::now();
    while app.tabs[0].loading {
        app.receive(&ctx);
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    let owner = app.tabs[0].id;
    app.close_tab(owner, &ctx);
    // Add three newer idle closed owners, without reading any other repository.
    app.git = None;
    for mut tab in workspace().tabs {
        tab.id += 100;
        tab.path = h._temp.path().join(format!("unused-cache-{}", tab.id));
        let id = tab.id;
        app.tabs.push(tab);
        app.close_tab(id, &ctx);
    }
    app.git = Some(git.clone());
    assert_eq!(app.retained_tabs.len(), 3);
    assert!(!app.retained_tabs.iter().any(|tab| tab.id == owner));
    assert!(
        app.editors.is_empty(),
        "saved failed editors must not grow without bound"
    );
    assert!(app.tabs.is_empty());
    let parked = h._temp.path().join("parked-original");
    let store = app.draft_store.clone().unwrap();
    let original = identity::read(&root).unwrap();
    let foreign = drafts::Text {
        subject: "replacement draft".into(),
        description: "separate owner".into(),
    };
    let cancel = Cancellation::default();
    if replace {
        fs::rename(&root, &parked).unwrap();
        fs::create_dir(&root).unwrap();
        command(&git, &root, &["init", "--initial-branch=unrelated"]);
        fs::write(root.join("foreign.txt"), b"new repository").unwrap();
        command(&git, &root, &["add", "foreign.txt"]);
        let replacement = identity::read(&root).unwrap();
        assert_ne!(original, replacement);
        store.save(&replacement, None, &foreign, &cancel).unwrap();
    }
    let foreign_index = replace.then(|| command(&git, &root, &["ls-files", "--stage", "-z"]));
    app.activity_open = true;
    app.activity_all = true;
    let mut point = None;
    let mut copy_point = None;
    let mut saw_failure_log = false;
    for _ in 0..3 {
        let mut out = frame(&ctx, &mut app, vec![]);
        // Released at once: the asserts below run while the frame is inspected.
        out.textures_delta.clear();
        for (_, node) in &out.platform_output.accesskit_update.as_ref().unwrap().nodes {
            saw_failure_log |= node
                .label()
                .or_else(|| node.value())
                .is_some_and(|label| label.contains("retired-fixture-failure"));
            let target = if node.label() == Some(text("ReopenCommit").as_str()) {
                &mut point
            } else if node.label() == Some(text("CopySubmittedMessage").as_str()) {
                &mut copy_point
            } else {
                continue;
            };
            assert!(!node.is_disabled());
            let r = node.bounds().unwrap();
            *target = Some(egui::pos2(
                (r.x0 + r.x1) as f32 / 2.,
                (r.y0 + r.y1) as f32 / 2.,
            ));
        }
        out.drop_without_applying_deltas();
    }
    assert!(saw_failure_log, "the failure log survives editor retirement");
    let mut click = |pos| {
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
        let mut copied = None;
        for pressed in [true, false] {
            let out = frame(
                &ctx,
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
            for command in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(value) = command {
                    copied = Some(value.clone());
                }
            }
            out.drop_without_applying_deltas();
        }
        copied
    };
    assert_eq!(
        click(copy_point.unwrap()).as_deref(),
        Some("retain failed subject\n\nretain failed body")
    );
    click(point.expect("completed Activity retains Reopen after editor retirement"));
    assert_eq!(app.tabs[app.selected].path, root);
    let start = Instant::now();
    while app.tabs[app.selected].loading
        || app.tabs[app.selected].view.reopen_commit_owner.is_some()
        || (!replace
            && app
                .editors
                .first()
                .is_none_or(|e| !e.draft_loaded || e.loading))
    {
        app.receive(&ctx);
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    if replace {
        assert!(app.editors.is_empty());
        assert_eq!(
            app.notice.as_deref(),
            Some(text("FailedCommitOwnerUnavailable").as_str())
        );
        assert!(app.tabs[app.selected].view.identity_blocked);
        assert!(app.tabs[app.selected].history.is_none());
        assert_eq!(
            command(&git, &root, &["ls-files", "--stage", "-z"]),
            foreign_index.unwrap()
        );
        assert_eq!(
            fs::read(root.join("foreign.txt")).unwrap(),
            b"new repository"
        );
        assert_eq!(
            store
                .load(&identity::read(&root).unwrap(), &cancel)
                .unwrap()
                .text,
            foreign
        );
        fs::rename(&root, h._temp.path().join("parked-replacement")).unwrap();
        fs::rename(&parked, &root).unwrap();
        assert_eq!(
            store.load(&original, &cancel).unwrap().text.message(),
            "retain failed subject\n\nretain failed body"
        );
        return;
    }
    assert_eq!(app.editors.len(), 1);
    assert!(app.editors[0].open);
    assert_eq!(app.editors[0].draft.subject, "retain failed subject");
    assert_eq!(app.editors[0].draft.description, "retain failed body");
    assert_eq!(command(&git, &root, &["rev-parse", "HEAD"]), head);
    assert_eq!(command(&git, &root, &["ls-files", "--stage", "-z"]), index);
    assert_eq!(fs::read(root.join(".git/config")).unwrap(), config);
    assert_eq!(fs::read(root.join("one.txt")).unwrap(), b"one\n");
    assert_eq!(fs::read(root.join("two.txt")).unwrap(), b"two\n");
    assert!(
        app.editors[0]
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.group == Group::Staged && entry.path == "one.txt")
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn closing_a_tab_during_failed_commit_reopen_leaves_the_editor_closed() {
    let h = Harness::new();
    let root = h.editor.path.clone();
    let owner = identity::read(&root).unwrap().fingerprint;
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.git = Some(h.editor.git.clone());
    app.draft_store = Some(h.editor.store.clone());
    app.settings
        .set("AutoFetchEnabled", serde_json::json!(false));
    let (started, release) = crate::history_cache::tests::hold_read(root.clone());
    app.reopen_failed_commit(root, owner, &h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(app.tabs[0].view.reopen_commit_owner.is_some());
    app.close_tab(app.tabs[0].id, &h.ctx);
    release.send(()).unwrap();
    let start = Instant::now();
    while app.retained_tabs[0].loading {
        app.receive(&h.ctx);
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(app.tabs.is_empty() && app.editors.is_empty());
    assert!(app.retained_tabs[0].view.reopen_commit_owner.is_none());
}

#[test]
fn retirement_keeps_failed_or_pending_draft_writes_and_unfinished_initialization() {
    let mut h = Harness::new();
    h.editor.open = false;
    assert!(h.editor.can_retire());
    h.editor.draft_loaded = false;
    assert!(
        !h.editor.can_retire(),
        "an unresolved draft load retains its owner"
    );
    h.editor.draft_loaded = true;
    let blocked = h._temp.path().join("blocked-profile");
    fs::write(&blocked, "existing file").unwrap();
    h.editor.store.directory = blocked.clone();
    h.editor.draft.subject = "unsaved text must remain".into();
    h.editor.edited();
    assert!(!h.editor.can_retire());
    h.editor.flush(&h.ctx);
    assert!(!h.editor.can_retire());
    h.until(|e| !e.draft_saving && e.draft_error.is_some());
    assert!(
        !h.editor.can_retire(),
        "failed save/recovery must keep the only in-memory text"
    );
    assert_eq!(h.editor.draft.subject, "unsaved text must remain");
    assert_eq!(fs::read_to_string(blocked).unwrap(), "existing file");
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.editors.push(h.editor);
    app.close(&h.ctx);
    assert!(
        !app.pending_exit && !app.closing && !app.exit_ready,
        "a failed draft write must leave the workspace usable for recovery"
    );
    assert!(app.notice.is_some());
    assert!(app.editors[0].open && !app.editors[0].inline);
}

#[test]
fn recovery_copy_preserves_other_files_and_unlocks_exit_only_for_the_saved_text() {
    let mut h = Harness::new();
    let destination = h._temp.path().join("recovered");
    fs::create_dir(&destination).unwrap();
    let primary = destination.join("Shovel commit message.txt");
    fs::write(&primary, b"keep prior copy").unwrap();
    let blocked = h._temp.path().join("invalid-profile");
    fs::write(&blocked, b"preserve profile").unwrap();
    h.editor.store.directory = blocked.clone();
    let index = fs::read(h.editor.path.join(".git/index")).unwrap();
    h.editor.draft.subject = "First β version".into();
    h.editor.draft.description = "Line one\n\nLine two  ".into();
    h.editor.edited();
    h.editor.flush(&h.ctx);
    h.until(|e| e.draft_problem().is_some());
    h.point(&text("CommitDraftCopy"));
    h.editor.begin_draft_copy(&h.ctx, |_| None);
    h.until(|e| !e.draft_copying);
    assert!(h.editor.blocks_exit());
    assert_eq!(h.editor.status, Some(text("CommitDraftCopyCancelled")));
    let metadata = h.editor.path.join(".git");
    h.editor.begin_draft_copy(&h.ctx, move |_| Some(metadata));
    h.until(|e| !e.draft_copying);
    assert!(h.editor.draft_problem().is_some());
    assert!(
        !h.editor
            .path
            .join(".git/Shovel commit message.txt")
            .exists()
    );
    let (release, wait) = mpsc::channel();
    let first = destination.clone();
    h.editor.begin_draft_copy(&h.ctx, move |_| {
        wait.recv_timeout(Duration::from_secs(8)).unwrap();
        Some(first)
    });
    h.editor.request_leave(Leave::Close, &h.ctx);
    assert!(h.editor.open && h.editor.native_picker_open());
    let earlier = h.editor.draft.message();
    h.editor.draft.description.push_str("\nNew typing");
    h.editor.edited();
    release.send(()).unwrap();
    h.until(|e| !e.draft_copying);
    assert!(h.editor.draft_dirty && h.editor.blocks_exit());
    let contents = || {
        fs::read_dir(&destination)
            .unwrap()
            .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(contents().contains(&earlier));
    h.editor.flush(&h.ctx);
    h.until(|e| e.draft_problem().is_some());
    let final_folder = destination.clone();
    h.editor
        .begin_draft_copy(&h.ctx, move |_| Some(final_folder));
    h.until(|e| !e.draft_copying);
    assert!(!h.editor.draft_dirty && !h.editor.blocks_exit());
    assert!(contents().contains(&h.editor.draft.message()));
    assert_eq!(contents().len(), 3);
    assert_eq!(fs::read(primary).unwrap(), b"keep prior copy");
    assert_eq!(fs::read(blocked).unwrap(), b"preserve profile");
    assert_eq!(fs::read(h.editor.path.join(".git/index")).unwrap(), index);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shutdown_waits_for_required_draft_restore_and_saves_newer_typing_before_exit() {
    let h = Harness::new();
    let identity = h.editor.identity.clone().unwrap();
    let old = drafts::Text {
        subject: "restored subject".into(),
        description: "saved body".into(),
    };
    h.editor
        .store
        .save(
            &identity,
            h.editor.revision.as_deref(),
            &old,
            &Cancellation::default(),
        )
        .unwrap();
    let head = h.git(&["rev-parse", "HEAD"]);
    let index = h.git(&["ls-files", "--stage"]);
    let mut app = crate::workspace_interaction_tests::workspace();
    app.tabs.clear();
    app.git = Some(h.editor.git.clone());
    let mut profile = crate::SettingsStore::new(h._temp.path().join("profile"));
    app.settings = profile.load().unwrap();
    app.store = Some(profile);
    let mut editor = Editor::new(
        h.editor.path.clone(),
        h.editor.git.clone(),
        app.scheduler.clone(),
        h.editor.store.clone(),
    );
    editor.read_workers = app.read_workers.clone();
    let (started, release) = crate::history_cache::tests::hold_read(editor.store.directory.clone());
    editor.initialize(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    editor.draft.subject = "newer typing during restore".into();
    editor.draft.description = "Unicode \u{05e9}\u{05dc}\u{05d5}\u{05dd}".into();
    editor.edited();
    let expected = editor.draft.clone();
    app.editors.push(editor);
    app.close(&h.ctx);
    assert!(app.pending_exit && !app.exit_ready);
    assert!(!app.editors[0].draft_loaded);
    assert!(!app.read_workers.cancel_and_drained());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app.exit_ready {
        app.receive(&h.ctx);
        assert!(Instant::now() < deadline, "{:?}", app.notice);
        thread::sleep(Duration::from_millis(3));
    }
    assert!(app.editors[0].draft_loaded);
    assert!(!app.editors[0].draft_dirty && !app.editors[0].draft_saving);
    assert!(app.editors[0].draft_error.is_none());
    let actual = h
        .editor
        .store
        .load(&identity, &Cancellation::default())
        .unwrap();
    assert_eq!(actual.text, expected);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(h.git(&["ls-files", "--stage"]), index);
}
