//! Inspection menu entries, copy, failed or local read errors and large snapshots.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn file_inspection_menu_opens_real_history_and_blame_and_copy_keeps_the_logical_focused_path() {
    let mut h = Harness::new();
    let original = h.editor.git.clone();
    let mut missing = (*original).clone();
    missing.executable = h._temp.path().join("missing-git.exe");
    h.editor.git = Arc::new(missing);
    h.menu();
    assert!(!h.editor.busy && !h.editor.scheduler.has_accepted_work());
    h.editor.git = original;
    h.click(&text("FileHistoryMenu"));
    assert!(
        h.editor
            .inspector
            .as_ref()
            .is_some_and(|v| !v.busy && v.page.is_none())
    );
    h.until(|e| {
        e.inspector
            .as_ref()
            .is_some_and(|v| !v.busy && v.page.is_some())
    });
    assert_eq!(
        h.editor
            .inspector
            .as_ref()
            .unwrap()
            .page
            .as_ref()
            .unwrap()
            .entries
            .len(),
        1
    );
    h.editor.inspector.as_mut().unwrap().close();
    h.render(vec![]).drop_without_applying_deltas();
    h.menu();
    h.click(&text("FileBlameMenu"));
    assert!(
        h.editor
            .inspector
            .as_ref()
            .is_some_and(|v| !v.busy && v.blame.is_empty())
    );
    h.until(|e| {
        e.inspector
            .as_ref()
            .is_some_and(|v| !v.busy && !v.blame.is_empty())
    });
    assert_eq!(h.editor.inspector.as_ref().unwrap().blame[0].text, "base");
    h.editor.inspector.as_mut().unwrap().close();
    h.render(vec![]).drop_without_applying_deltas();

    // The shared menu style: Stage first and Discard last, each naming its key; a submenu
    // closes when another item is hovered; Escape or a click outside closes the menu.
    h.menu();
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    let keyed = |keys: &str| {
        nodes
            .iter()
            .find(|(_, n)| n.keyboard_shortcut() == Some(keys) && n.bounds().is_some())
            .map(|(_, n)| (n.label().unwrap_or_default().to_owned(), n.bounds().unwrap().y0))
            .unwrap_or_else(|| panic!("no item for {keys}"))
    };
    let order = [text("FileMenuStageKeys"), text("FileMenuOpenKeys"), text("FileMenuCopyKeys"), "Delete".into()]
        .map(|keys| keyed(&keys));
    assert_eq!(order[0].0, text("CommitStage"));
    assert_eq!(order[3].0, text("FileDiscardMenu"));
    assert!(order.windows(2).all(|pair| pair[0].1 < pair[1].1), "{order:?}");
    let shown = |h: &mut Harness, label: &str| {
        let out = released(h.render(vec![]));
        out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter().any(|(_, n)| n.label() == Some(label))
    };
    for (label, open) in [(text("FileLfsMenu"), true), (text("FileMenuCopy"), false)] {
        let point = h.point(&label);
        for _ in 0..3 {
            h.render(vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
        }
        assert_eq!(shown(&mut h, &text("FileLfsTrack")), open, "hovering {label}");
    }
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.editor.file_menu.is_none() && h.editor.file_confirmation.is_none());
    h.menu();
    h.click_at(egui::pos2(1390., 990.), egui::PointerButton::Primary);
    assert!(h.editor.file_menu.is_none() && !shown(&mut h, &text("FileMenuCopy")));

    // Native Copy and the full-path shortcut follow the focused file list.
    h.click("Unstaged · Modified · file.txt");
    h.render(vec![egui::Event::Copy])
        .drop_without_applying_deltas();
    h.key(
        egui::Key::C,
        egui::Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(
        h.copied,
        ["file.txt", h.editor.path.join("file.txt").to_str().unwrap()]
    );
    h.ctx
        .memory_mut(|memory| memory.surrender_focus(h.editor.files_focus.unwrap()));
    h.render(vec![egui::Event::Copy])
        .drop_without_applying_deltas();
    assert_eq!(h.copied.len(), 2);

    // Bidirectional file rows and the discard review keep the logical target.
    h.copied.clear();
    let file = "שלום.txt";
    let target = h.editor.path.join(file);
    fs::write(&target, b"keep this file").unwrap();
    h.editor.refresh(&h.ctx);
    h.until(|e| {
        !e.loading
            && e.current_context()
                .is_some_and(|c| c.change(Group::Untracked, file).is_some())
    });
    let name = "Untracked · \u{2066}שלום.txt\u{2069}";
    let out = released(h.render(vec![]));
    assert!(
        out.shapes.iter().any(
            |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("םולש.txt"))
        )
    );
    h.click(name);
    h.render(vec![egui::Event::Copy])
        .drop_without_applying_deltas();
    assert_eq!(h.copied, [file]);
    h.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert!(h.editor.file_confirmation.is_some());
    let out = released(h.render(vec![]));
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("םולש.txt") && t.galley.text().contains("permanently remove"))));
    assert!(
        out.platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node.value().is_some_and(
                |v| v.contains("\u{2066}שלום.txt\u{2069}") && v.contains("permanently remove")
            ))
    );
    assert_eq!(fs::read(target).unwrap(), b"keep this file");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_status_read_keeps_rows_and_copy_but_requires_refresh_before_writing() {
    let mut h = Harness::new();
    h.click("Unstaged · Modified · file.txt");
    let reviewed = h.editor.context.clone().unwrap();
    let index = fs::read(h.editor.path.join(".git/index")).unwrap();
    let good = h.editor.git.clone();
    let mut missing = (*good).clone();
    missing.executable = h._temp.path().join("missing-git.exe");
    h.editor.git = Arc::new(missing);
    h.key(egui::Key::F5, egui::Modifiers::NONE);
    h.until(|editor| !editor.loading && editor.snapshot_error.is_some());
    assert!(Arc::ptr_eq(&reviewed, h.editor.context.as_ref().unwrap()));
    assert!(h.editor.current_context().is_none() && !h.editor.working_ready());
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    for key in ["CommitStage", "Commit"] {
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.label() == Some(text(key).as_str()) && n.is_disabled())
        );
    }
    assert!(nodes.iter().any(|(_, n)| n.label().or(n.value()) == Some(text("CommitPreviousStatus").as_str())));
    h.render(vec![egui::Event::Copy]).drop_without_applying_deltas();
    assert_eq!(h.copied, ["file.txt"]);
    h.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert!(h.editor.file_confirmation.is_none());
    h.editor.stage(false, true, &h.ctx);
    assert!(!h.editor.scheduler.has_accepted_work());
    assert_eq!(fs::read(h.editor.path.join(".git/index")).unwrap(), index);
    h.editor.git = good;
    h.key(egui::Key::F5, egui::Modifiers::NONE);
    h.until(|editor| editor.working_ready());
    assert!(!Arc::ptr_eq(&reviewed, h.editor.context.as_ref().unwrap()));
    assert!(h.editor.snapshot_error.is_none());
    h.click(&text("CommitStage"));
    h.until(|editor| !editor.busy && editor.working_ready());
    assert!(h.editor.current_context().unwrap().change(Group::Unstaged, "file.txt").is_none());
    assert!(h.editor.current_context().unwrap().change(Group::Staged, "file.txt").is_some());
}

#[test]
fn local_read_errors_bound_and_redact_the_original_git_output() {
    let error = working::Error::Git(shovel_core::git::Error::Command {
        outcome: process::Outcome::Exited,
        code: 1,
        output: format!("fatal: https://fixture:sample@host.invalid/r?q=sample\n{}", "x".repeat(40_000)),
    });
    let message = error_text(error);
    assert!(message.contains("fatal: https://[redacted]@host.invalid/r?[redacted]"));
    assert!(!message.contains("sample"));
    assert!(message.chars().count() <= 32769 + text("ActionReadFailed").chars().count());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn large_snapshot_groups_visible_rows_and_names_both_message_fields() {
    let mut h = Harness::new();
    let mut context = (**h.editor.context.as_ref().unwrap()).clone();
    let mut rename = context.group(Group::Staged)[0].clone();
    rename.code = 'R';
    rename.path = "src/новое.rs".into();
    rename.original = Some("old/name.rs".into());
    let mut conflict = rename.clone();
    conflict.group = Group::Conflicted;
    conflict.code = 'U';
    conflict.path = "conflict.txt".into();
    conflict.original = None;
    let mut tracked = conflict.clone();
    tracked.group = Group::Unstaged;
    tracked.code = 'M';
    tracked.path = "src/שלום.txt".into();
    context.entries = vec![conflict, rename, tracked.clone()];
    for index in 0..19_997 {
        let mut entry = tracked.clone();
        entry.group = Group::Untracked;
        entry.code = '?';
        entry.path = format!("nested/new-{index:05}.txt");
        context.entries.push(entry);
    }
    let panes = file_tree::build(&context.entries, file_tree::ViewMode::List, &|_| true);
    let list = &panes[0];
    // Untracked files share the Unstaged list in path order: only Conflicted keeps a heading.
    assert_eq!((list.total, list.rows.len()), (19_999, 20_000));
    let file = |row| match list.rows[row] {
        file_tree::Row::File { entry, .. } => entry,
        other => panic!("{other:?} is not a file"),
    };
    assert_eq!(context.entries[file(2)].path, "nested/new-00000.txt");
    assert_eq!(file(19_999), 2, "src/ sorts after nested/");
    h.editor.context = Some(Arc::new(context));
    for light in [false, true] {
        crate::workspace_style::apply(&h.ctx, light);
        h.render(vec![]).drop_without_applying_deltas();
        let out = released(h.render(vec![]));
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let labels = nodes
            .iter()
            .filter_map(|(_, n)| n.label().or(n.value()))
            .collect::<Vec<_>>();
        for expected in [
            "Conflicted (1)",
            "Unstaged (19999)",
            "Conflicted · Unmerged · conflict.txt",
            "Staged · Renamed · src/новое.rs\nOriginal path: old/name.rs",
            "Untracked · nested/new-00000.txt",
            "Untracked · nested/new-00001.txt",
        ] {
            assert!(
                labels.contains(&expected),
                "{expected} missing from {labels:?}"
            );
        }
        assert!(!labels.contains(&"Untracked · nested/new-19996.txt"));
        assert!(
            nodes.len() < 300,
            "off-screen file rows must remain virtual"
        );
        for expected in [text("CommitSubject"), text("CommitDescription")] {
            assert!(nodes.iter().any(|(_, input)| input.labelled_by().iter().any(|id|
                nodes.iter().any(|(label_id, label)| label_id == id && label.value() == Some(expected.as_str()))
            )), "Missing input label {expected}");
        }
    }
    Arc::make_mut(h.editor.context.as_mut().unwrap())
        .entries
        .clear();
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    // Empty panes show only their background; screen readers still hear that they are empty.
    for key in ["CommitNoStaged", "CommitNoUnstaged"] {
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.value() == Some(text(key).as_str()))
        );
        assert!(!out.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == text(key))
        }));
    }
}
