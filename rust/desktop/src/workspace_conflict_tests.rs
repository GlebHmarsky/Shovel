//! The conflict banner opens the configured editor and continues a verified merge.
use super::*;
use crate::workspace_interaction_tests::{RepositoryFixture, frame, record, sidebar_click, sidebar_point, until};

fn conflict_banner_opens_the_configured_editor_and_footer_continues_the_verified_merge(inline: bool) {
    use shovel_core::process::{self, Lifetime};
    // `main` ("current") is mid-merge with a conflicting `incoming` in `file`.
    let fixture = RepositoryFixture::from("workspace-conflict", |fixture, dir| {
        let file = fixture.root.join("file");
        fixture.command(&["switch", "-c", "incoming"]);
        std::fs::write(&file, b"incoming\n").unwrap();
        fixture.command(&["commit", "-am", "incoming"]);
        fixture.command(&["switch", "main"]);
        std::fs::write(&file, b"current\n").unwrap();
        fixture.command(&["commit", "-am", "current"]);
        let merge = fixture.git.request(
            &fixture.root,
            ["merge", "--no-edit", "incoming"],
            Lifetime::AcceptedCommand,
            65536,
        );
        assert!(
            !process::run(&merge, &Cancellation::default(), None)
                .unwrap()
                .success()
        );
        record(dir, "original", &fixture.command(&["rev-parse", "HEAD"]));
    });
    let file = fixture.root.join("file");
    let original = fixture.recorded("original");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = fixture.workspace();
    app.settings
        .set("CommitInWorkspace", serde_json::json!(inline));
    app.draft_store = Some(shovel_core::drafts::Store {
        directory: fixture._temp.path().join("drafts"),
    });
    app.open(fixture.root.clone(), &ctx);
    until(&mut app, &ctx, |app| {
        app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(true)
    });
    let continue_label = recovery_ui::continue_label(shovel_core::recovery::Kind::Merge);
    assert!(sidebar_point(&ctx, &mut app, &continue_label).is_none());
    assert!(sidebar_point(&ctx, &mut app, &strings::text("ActionTitleSkip")).is_none());
    let resolve_label = strings::text("ConflictResolve");
    let (resolve, disabled) = sidebar_point(&ctx, &mut app, &resolve_label).unwrap();
    assert!(resolve.x > 250. && !disabled);
    sidebar_click(&ctx, &mut app, &resolve_label, egui::PointerButton::Primary);
    assert_eq!(app.tabs[0].local_changes, inline);
    assert!(
        app.editors
            .iter()
            .any(|editor| editor.open && editor.inline == inline)
    );
    frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
    until(&mut app, &ctx, |app| {
        app.editors[0].current_context().is_some()
    });
    assert!(sidebar_point(&ctx, &mut app, &continue_label).is_none());
    assert!(fixture.root.join(".git/MERGE_HEAD").exists());

    fixture.command(&["checkout", "--ours", "--", "file"]);
    fixture.command(&["add", "file"]);
    app.editors[0].request_refresh(&ctx);
    until(&mut app, &ctx, |app| {
        app.editors[0]
            .current_context()
            .is_some_and(|c| c.group(shovel_core::working::Group::Conflicted).is_empty())
    });
    if inline {
        sidebar_click(
            &ctx,
            &mut app,
            &continue_label,
            egui::PointerButton::Primary,
        );
    } else {
        frame(
            &ctx,
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
        )
        .drop_without_applying_deltas();
    }
    until(&mut app, &ctx, |app| {
        !app.scheduler.has_accepted_work() && !app.operations.has_pending(&fixture.root)
    });
    assert!(
        !fixture.root.join(".git/MERGE_HEAD").exists(),
        "inline={inline}, scheduler={:?}",
        app.scheduler.records()
    );
    assert_ne!(fixture.command(&["rev-parse", "HEAD"]), original);
    assert_eq!(std::fs::read(&file).unwrap(), b"current\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn conflict_banner_opens_the_inline_editor_and_footer_continues_the_verified_merge() {
    conflict_banner_opens_the_configured_editor_and_footer_continues_the_verified_merge(true);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn conflict_banner_opens_the_commit_window_and_ctrl_enter_continues_the_verified_merge() {
    conflict_banner_opens_the_configured_editor_and_footer_continues_the_verified_merge(false);
}

#[path = "workspace_operation_banner_tests.rs"]
mod operation_banner;
