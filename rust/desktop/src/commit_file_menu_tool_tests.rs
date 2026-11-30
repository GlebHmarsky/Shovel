//! External diff tool, Git LFS and ignore submenus.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn configured_external_diff_menu_submits_directly_and_tool_survives_closed_view() {
    let mut h = Harness::new();
    let old = h.editor.context.as_ref().unwrap().config_stamp.clone();
    for args in [
        vec!["config", "diff.guitool", "fixture"],
        vec![
            "config",
            "difftool.fixture.cmd",
            "cat \"$LOCAL\" > tool-old; cat \"$REMOTE\" > tool-new; touch tool-started; while test ! -e tool-release; do sleep .05; done; printf 'tool edited\\n' > \"$REMOTE\"; echo tool-finished",
        ],
    ] {
        let r = process::run(
            &h.editor
                .git
                .request(&h.editor.path, args, Lifetime::AcceptedCommand, 65536),
            &Cancellation::default(),
            None,
        )
        .unwrap();
        assert!(r.success(), "{r:?}");
    }
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.config_stamp != old));
    let original = h.editor.git.clone();
    let mut missing = (*original).clone();
    missing.executable = h._temp.path().join("missing-git.exe");
    h.editor.git = Arc::new(missing);
    h.menu();
    assert!(!h.editor.scheduler.has_accepted_work() && !h.editor.loading);
    h.editor.git = original;
    h.click(&text("FileExternalDiff"));
    assert!(h.editor.busy && h.editor.file_confirmation.is_none());
    h.until(|e| e.path.join("tool-started").exists());
    assert_eq!(
        fs::read(h.editor.path.join("tool-old")).unwrap(),
        b"staged\n"
    );
    assert_eq!(
        fs::read(h.editor.path.join("tool-new")).unwrap(),
        b"worktree\n"
    );
    h.editor.request_leave(Leave::Close, &h.ctx);
    assert!(!h.editor.open && h.editor.blocks_exit() && h.editor.scheduler.has_accepted_work());
    fs::write(h.editor.path.join("tool-release"), "").unwrap();
    h.until(|e| !e.busy);
    assert_eq!(h.editor.status, Some(text("CommitSucceededExternalDiff")));
    assert!(h.editor.operation_output.contains("tool-finished"));
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"tool edited\n"
    );
    assert!(!h.editor.open);
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.group == Group::Unstaged && e.path == "file.txt")
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn lfs_and_ignore_submenus_write_only_the_selected_root_rules() {
    let mut h = Harness::new();
    // The LFS submenu applies an attribute reset, and Ignore is disabled for a tracked file.
    h.menu();
    let out = released(h.render(vec![]));
    assert!(
        out.platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(text("FileIgnoreMenu").as_str()) && n.is_disabled())
    );
    h.click(&text("FileLfsMenu"));
    assert!(!h.editor.scheduler.has_accepted_work());
    h.click(&text("FileLfsUntrack"));
    assert!(h.editor.busy && h.editor.file_confirmation.is_none());
    h.until(|e| !e.busy);
    assert_eq!(h.editor.status, Some(text("CommitSucceededLfsUntrack")));
    assert_eq!(
        fs::read(h.editor.path.join(".gitattributes")).unwrap(),
        b"\"/file.txt\" !filter !diff !merge !text\n"
    );
    assert_eq!(
        fs::read(h.editor.path.join("file.txt")).unwrap(),
        b"worktree\n"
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
    h.until(|e| !e.loading && !e.refresh_pending && !e.busy && !e.scheduler.has_accepted_work());

    // The Ignore submenu reads nothing and writes only the selected untracked root rule.
    fs::write(h.editor.path.join("new [literal].tmp"), "keep selected").unwrap();
    fs::write(h.editor.path.join("keep.tmp"), "keep unrelated").unwrap();
    h.editor.refresh(&h.ctx);
    h.until(|e| {
        !e.loading
            && e.context
                .as_ref()
                .is_some_and(|c| c.entries.iter().any(|e| e.path == "new [literal].tmp"))
    });
    let original = h.editor.git.clone();
    let mut missing = (*original).clone();
    missing.executable = h._temp.path().join("missing-git.exe");
    h.editor.git = Arc::new(missing);
    let point = h.point("Untracked · new [literal].tmp");
    h.click_at(point, egui::PointerButton::Secondary);
    h.click(&text("FileIgnoreMenu"));
    assert!(!h.editor.loading && !h.editor.scheduler.has_accepted_work());
    assert!(!h.editor.path.join(".gitignore").exists());
    h.editor.git = original;
    h.click(&text("FileIgnorePaths"));
    // The Ignore dialog reads its rule files on a worker and starts on the root .gitignore.
    h.until(|e| {
        e.file_confirmation
            .as_ref()
            .and_then(|c| c.ignore.as_ref())
            .is_some_and(|form| form.chosen().is_some())
    });
    assert!(!h.editor.busy && !h.editor.scheduler.has_accepted_work());
    // The dialog fits its loaded body over the next frames.
    for _ in 0..3 {
        h.render(vec![]).drop_without_applying_deltas();
    }
    let out = released(h.render(vec![]));
    let labels: Vec<String> = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect();
    let global = strings::format("FileIgnoreTargetGlobal", &[""]);
    for target in [text("FileIgnoreTargetRoot"), text("FileIgnoreTargetExclude")] {
        assert!(labels.contains(&target), "{target} in {labels:?}");
    }
    assert!(labels.iter().any(|label| label.starts_with(&global) && label.len() > global.len()));
    h.click(&text("FileIgnoreButton"));
    assert!(h.editor.busy && h.editor.file_confirmation.is_none());
    h.until(|e| !e.busy);
    assert_eq!(h.editor.status, Some(text("CommitSucceededIgnoreFiles")));
    assert_eq!(
        fs::read(h.editor.path.join(".gitignore")).unwrap(),
        b"/new\\ \\[literal\\].tmp\n"
    );
    assert_eq!(
        fs::read(h.editor.path.join("new [literal].tmp")).unwrap(),
        b"keep selected"
    );
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.path == "keep.tmp")
    );
    assert!(
        !h.editor
            .context
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.path == "new [literal].tmp")
    );
}
