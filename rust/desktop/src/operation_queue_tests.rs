//! Shared helpers for queued operation tests. The tests live in the child
//! modules below, one per feature.
use super::tests::{command, fixture, wait};
use super::*;
use crate::workspace_interaction_tests::{frame, workspace};
use std::fs;

fn controller() -> Controller {
    let helper = crate::test_askpass();
    assert!(
        helper.is_file(),
        "build shovel-askpass before this focused check"
    );
    Controller {
        helper: Some(helper),
        ..Default::default()
    }
}

fn click_label(ctx: &egui::Context, app: &mut crate::Workspace, label: &str) {
    let mut position = None;
    for _ in 0..3 {
        let output = frame(ctx, app, vec![]);
        if let Some(update) = &output.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if node.label() == Some(label)
                    && matches!(
                        node.role(),
                        egui::Role::Button | egui::Role::CheckBox | egui::Role::RadioButton
                    )
                    && !node.is_disabled()
                    && let Some(r) = node.bounds()
                {
                    position = Some(egui::pos2(
                        ((r.x0 + r.x1) / 2.) as f32,
                        ((r.y0 + r.y1) / 2.) as f32,
                    ));
                }
            }
        }
        output.drop_without_applying_deltas();
    }
    let pos = position.unwrap_or_else(|| panic!("missing enabled control: {label}"));
    for events in [
        vec![egui::Event::PointerMoved(pos)],
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }],
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
    ] {
        frame(ctx, app, events).drop_without_applying_deltas();
    }
}

/// Opens the toolbar dropdown labelled `menu` and chooses `item` in it.
fn choose(ctx: &egui::Context, app: &mut crate::Workspace, menu: &str, item: &str) {
    click_label(ctx, app, menu);
    click_label(ctx, app, item);
}

fn enter_branch_name(ctx: &egui::Context, app: &mut crate::Workspace, value: &str) {
    let mut point = None;
    for _ in 0..4 {
        let output = frame(ctx, app, vec![]);
        if let Some(update) = &output.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if node.role() == egui::Role::TextInput
                    && !node.is_disabled()
                    && let Some(r) = node.bounds()
                {
                    point = Some(egui::pos2(
                        ((r.x0 + r.x1) / 2.) as f32,
                        ((r.y0 + r.y1) / 2.) as f32,
                    ));
                }
            }
        }
        output.drop_without_applying_deltas();
    }
    let pos = point.expect("branch name input");
    frame(ctx, app, vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        frame(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            }],
        )
        .drop_without_applying_deltas();
    }
    frame(ctx, app, vec![egui::Event::Text(value.into())]).drop_without_applying_deltas();
}

#[path = "operation_queue_push_tests.rs"]
mod push_tests;
#[path = "operation_queue_options_tests.rs"]
mod options_tests;
#[path = "operation_queue_branch_tests.rs"]
mod branch_tests;
