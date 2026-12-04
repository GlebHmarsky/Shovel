//! Discard and stash reviews: frozen targets, stale state, accepted work and keyboard order.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn file_menu_reads_nothing_and_confirmation_freezes_actual_targets_before_discard() {
    let mut h = Harness::new();
    let original = h.editor.git.clone();
    let mut missing = (*original).clone();
    missing.executable = h._temp.path().join("missing-git.exe");
    h.editor.git = Arc::new(missing);
    h.menu();
    assert!(!h.editor.loading && !h.editor.busy && h.editor.diff_deferred);
    assert!(!h.editor.scheduler.has_accepted_work());
    h.editor.git = original;
    h.click(&text("FileMenuCopy"));
    assert_eq!(h.copied, vec!["file.txt"]);
    h.menu();
    h.click(&text("FileDiscardMenu"));
    assert!(h.editor.file_confirmation.is_some());
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    assert!(
        nodes.iter().any(|(_, n)| n.value()
            == Some(strings::format("FileDiscardWorktreeTarget", &["file.txt"]).as_str())),
        "{:?}",
        nodes
            .iter()
            .filter_map(|(_, n)| n.value())
            .collect::<Vec<_>>()
    );
    assert!(nodes.iter().any(|(_, n)| {
        n.value().is_some_and(|v| {
            v.contains(
                h.editor
                    .context
                    .as_ref()
                    .unwrap()
                    .repository
                    .worktree
                    .to_string_lossy()
                    .as_ref(),
            )
        })
    }));
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"worktree\n"
    );
    h.click(&text("ActionCancel"));
    assert!(!h.editor.busy);
    // Cancel returns focus to the row the menu was opened on.
    for _ in 0..2 {
        h.render(vec![]).drop_without_applying_deltas();
    }
    assert!(h.editor.files_focus.is_some());
    assert_eq!(h.ctx.memory(|memory| memory.focused()), h.editor.files_focus);
    h.menu();
    h.click(&text("FileDiscardMenu"));
    h.click(&text("FileDiscardButton"));
    h.until(|e| !e.busy);
    assert_eq!(h.editor.status, Some(text("CommitSucceededDiscard")));
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"staged\n"
    );
    assert_eq!(
        fs::read(h.editor.path.join("other.txt")).unwrap(),
        b"keep changed\n"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stale_confirmation_disables_discard_and_delete_does_not_allow_commit_shortcut() {
    let mut h = Harness::new();
    h.click("Unstaged · Modified · file.txt");
    h.editor.draft.subject = "must not commit".into();
    h.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert!(h.editor.file_confirmation.is_some());
    let head = h.editor.context.as_ref().unwrap().repository.head.clone();
    h.key(
        egui::Key::Enter,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    );
    // Discard has the focus, yet Ctrl+Enter neither commits nor discards.
    assert!(!h.editor.busy && h.editor.open && h.editor.file_confirmation.is_some());
    assert_eq!(h.editor.context.as_ref().unwrap().repository.head, head);
    let result = process::run(
        &h.editor.git.request(&h.editor.path, ["add", "--", "file.txt"], Lifetime::AcceptedCommand, 65536),
        &Cancellation::default(),
        None,
    ).unwrap();
    assert!(result.success());
    let updated = h
        .editor
        .git
        .working_copy(&h.editor.path, &Cancellation::default())
        .unwrap();
    h.editor.apply(updated, &h.ctx);
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    assert!(nodes.iter().any(|(_, n)| n.role() == egui::Role::Button
        && n.label() == Some(text("FileDiscardButton").as_str())
        && n.is_disabled()));
    h.click(&text("ActionCancel"));
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"worktree\n"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn accepted_discard_drains_native_hook_and_reconciles_after_view_closes() {
    let mut h = Harness::new();
    fs::write(
        h.editor.path.join(".git/hooks/post-index-change"),
        "#!/bin/sh\ntouch hook-started\nwhile test ! -f hook-release; do sleep .05; done\n",
    )
    .unwrap();
    h.menu();
    h.click(&text("FileDiscardMenu"));
    h.click(&text("FileDiscardButton"));
    h.until(|e| e.path.join("hook-started").exists());
    h.editor.request_leave(Leave::Close, &h.ctx);
    assert!(!h.editor.open && h.editor.blocks_exit() && h.editor.scheduler.has_accepted_work());
    fs::write(h.editor.path.join("hook-release"), "").unwrap();
    h.until(|e| !e.busy);
    assert_eq!(h.editor.status, Some(text("CommitSucceededDiscard")));
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"staged\n"
    );
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.path == "file.txt" && e.group == Group::Staged)
    );
    assert!(!h.editor.open);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn selected_stash_confirms_frozen_paths_and_message_then_finishes_after_view_closes() {
    let mut h = Harness::new();
    let original = h.editor.git.clone();
    let mut missing = (*original).clone();
    missing.executable = h._temp.path().join("missing-git.exe");
    h.editor.git = Arc::new(missing);
    h.menu();
    h.click(&strings::format("FileStashLabel", &["1"]));
    assert!(!h.editor.scheduler.has_accepted_work());
    assert!(
        h.editor
            .file_confirmation
            .as_ref()
            .is_some_and(|c| c.action == file_menu::FileAction::Stash)
    );
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    assert!(nodes.iter().any(
        |(_, n)| n.value() == Some(strings::format("FileStashTarget", &["file.txt"]).as_str())
    ));
    let input = nodes
        .iter()
        .find(|(_, n)| {
            n.role() == egui::Role::TextInput
                && n.bounds().is_some_and(|r| r.height() < 60.)
                && nodes.iter().any(|(id, label)| {
                    n.labelled_by().contains(id)
                        && label.value() == Some(text("StashMessage").as_str())
                })
        })
        .unwrap();
    let bounds = input.1.bounds().unwrap();
    let point = egui::pos2(
        (bounds.x0 + bounds.x1) as f32 / 2.,
        (bounds.y0 + bounds.y1) as f32 / 2.,
    );
    h.click_at(point, egui::PointerButton::Primary);
    h.render(vec![egui::Event::Text("selected שלום".into())])
        .drop_without_applying_deltas();
    assert_eq!(
        h.editor.file_confirmation.as_ref().unwrap().message,
        "selected שלום"
    );
    h.click(&text("ActionCancel"));
    assert!(!h.editor.busy);
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"worktree\n"
    );
    h.editor.git = original;
    h.menu();
    h.click(&strings::format("FileStashLabel", &["1"]));
    h.editor.file_confirmation.as_mut().unwrap().message = "selected שלום".into();
    h.click(&text("FileStashButton"));
    assert!(h.editor.busy);
    h.editor.request_leave(Leave::Close, &h.ctx);
    assert!(!h.editor.open && h.editor.blocks_exit());
    h.until(|e| !e.busy);
    assert!(
        h.editor
            .status
            .as_deref()
            .unwrap()
            .starts_with(&text("CommitSucceededStashFiles")),
        "{:?}",
        h.editor.status
    );
    assert_eq!(fs::read(h.editor.path.join("file.txt")).unwrap(), b"base\n");
    assert_eq!(
        fs::read(h.editor.path.join("other.txt")).unwrap(),
        b"keep changed\n"
    );
    let context = h.editor.context.as_ref().unwrap();
    let list = h
        .editor
        .git
        .stashes(&context.repository, &Cancellation::default())
        .unwrap();
    assert_eq!(list.entries.len(), 1);
    assert!(list.entries[0].message.ends_with("selected שלום"));
    assert!(!h.editor.open);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_window_reviews_start_on_their_answer_and_tab_in_footer_order() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    use egui::{Key, Modifiers};
    let mut h = Harness::new();
    let [close, cancel] = ["WindowClose", "ActionCancel"].map(text);
    let head = h.editor.context.as_ref().unwrap().repository.head.clone();

    // Amend rewrites history: it starts on Cancel, so Enter keeps HEAD.
    h.editor.amend = true;
    h.editor.draft.subject = "reviewed replacement".into();
    h.editor.edited();
    h.editor.request_commit(false, &h.ctx);
    assert!(h.editor.confirm_amend.is_some());
    let amend = text("CommitAmendReview");
    let mut render = |e| h.render(e);
    assert_keyboard_path(&mut render, &cancel, &[&*close, &*amend, &*cancel]);
    tap(&mut render, Key::Enter, Modifiers::NONE);
    drop(render);
    assert!(h.editor.confirm_amend.is_none() && !h.editor.busy);
    h.editor.amend = false;

    // A stash starts on its message field, and Escape cancels it.
    h.menu();
    h.click(&strings::format("FileStashLabel", &["1"]));
    let (message, stash) = (text("StashMessage"), text("FileStashButton"));
    let mut render = |e| h.render(e);
    assert_keyboard_path(&mut render, &message, &[&*close, &*message, &*stash, &*cancel]);
    tap(&mut render, Key::Escape, Modifiers::NONE);
    drop(render);
    assert!(h.editor.file_confirmation.is_none() && !h.editor.busy);

    // A discard starts on its Discard button. Escape and Cancel keep the file and return
    // focus to the list, so Delete reviews again without a click.
    let discard = text("FileDiscardButton");
    h.click("Unstaged · Modified · file.txt");
    for cancelled in [Key::Escape, Key::Tab] {
        h.key(Key::Delete, Modifiers::NONE);
        assert!(h.editor.file_confirmation.is_some());
        let mut render = |e| h.render(e);
        assert_keyboard_path(&mut render, &discard, &[&*close, &*discard, &*cancel]);
        if cancelled == Key::Tab {
            // Cancel, the next control after Discard.
            tap(&mut render, Key::Tab, Modifiers::NONE);
            tap(&mut render, Key::Enter, Modifiers::NONE);
        } else {
            tap(&mut render, Key::Escape, Modifiers::NONE);
        }
        drop(render);
        assert!(h.editor.file_confirmation.is_none() && !h.editor.busy);
    }
    assert_eq!(fs::read(h.editor.path.join("file.txt")).unwrap(), b"worktree\n");
    assert_eq!(h.editor.context.as_ref().unwrap().repository.head, head);

    // A Ctrl+Enter held from before the review (with no message, so nothing commits) does
    // not answer it, even once Ctrl is let go; a fresh Enter discards.
    h.editor.draft = Default::default();
    h.editor.edited();
    let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
    let enter = |pressed, modifiers| egui::Event::Key {
        key: Key::Enter, physical_key: Some(Key::Enter), pressed, repeat: false, modifiers,
    };
    h.render(vec![enter(true, ctrl)]).drop_without_applying_deltas();
    h.key(Key::Delete, Modifiers::NONE);
    assert!(h.editor.file_confirmation.is_some());
    for modifiers in [ctrl, Modifiers::NONE, Modifiers::NONE] {
        h.render(vec![enter(true, modifiers)]).drop_without_applying_deltas();
    }
    assert!(h.editor.file_confirmation.is_some() && !h.editor.busy);
    h.render(vec![enter(false, Modifiers::NONE)]).drop_without_applying_deltas();
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.editor.file_confirmation.is_none() && h.editor.busy);
    h.until(|editor| !editor.busy);
    assert_eq!(fs::read(h.editor.path.join("file.txt")).unwrap(), b"staged\n");
    // The discarded row left Unstaged: its neighbour there takes the focus and the diff.
    h.until(|editor| editor.diff_current);
    assert_eq!(h.editor.focused.as_ref().map(|entry| (entry.group, entry.path.as_str())), Some((Group::Unstaged, "other.txt")));
    assert_eq!(h.editor.displayed_file, Some((Group::Unstaged, "other.txt".into())));
}
