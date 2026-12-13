//! Frame times of a long diff (slow tier; the numbers print with `--nocapture`).
use super::*;
use crate::frame_probe::FrameTimes;

/// A Local Changes diff of `hunks` hunks of 100 rows: a header, then runs of context,
/// removed and added lines, the way an edited source file reads.
fn long_diff(hunks: usize) -> FileDiff {
    const RUNS: [(char, usize); 9] = [(' ', 12), ('-', 6), ('+', 9), (' ', 20), ('-', 3), ('+', 3), (' ', 15), ('+', 12), (' ', 19)];
    let mut patch = String::from("diff --git a/src/long.rs b/src/long.rs\nindex 1111111..2222222 100644\n--- a/src/long.rs\n+++ b/src/long.rs\n");
    let (mut old, mut new) = (1, 1);
    for hunk in 0..hunks {
        let count = |skip: char| RUNS.iter().filter(|(kind, _)| *kind != skip).map(|(_, n)| n).sum::<usize>();
        let (old_count, new_count) = (count('+'), count('-'));
        patch += &format!("@@ -{old},{old_count} +{new},{new_count} @@ fn section_{hunk}() {{\n");
        for (kind, run) in RUNS {
            for _ in 0..run {
                let number = if kind == '+' { new } else { old };
                patch += &format!("{kind}    let value_{number} = compute(\"line {number} of section {hunk}\", {number}, &settings);\n");
                old += usize::from(kind != '+');
                new += usize::from(kind != '-');
            }
        }
        // The next hunk starts a little further down, past lines the diff leaves out.
        old += 30;
        new += 30;
    }
    FileDiff::text(patch).unwrap()
}

/// Times frames of a Local Changes diff of about 20,000 lines, unified and side by side, with
/// and without selected lines, while the pointer moves over the rows each frame (so hovered
/// blocks change and every frame repaints). Compare the numbers between releases on one machine.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn frame_time_over_a_long_diff() {
    let diff = long_diff(199);
    let changed = (0..diff.lines.len()).filter(|i| changed_kind(diff.lines[*i].kind)).collect::<Vec<_>>();
    assert!(diff.lines.len() > 19_000, "{} lines", diff.lines.len());
    let actions = LineActions { staged: false, discard: true, enabled: true };
    let size = egui::vec2(1200., 900.);
    let mut report = vec![];
    for side_by_side in [false, true] {
        for selected in [false, true] {
            let ctx = egui::Context::default();
            crate::workspace_style::install_windows_font(&ctx);
            crate::workspace_style::apply(&ctx, false);
            let mut view = View { side_by_side, ..View::default() };
            if selected {
                // The first block's lines: their Stage and Discard buttons show at the top.
                view.selection.select(changed[..15].iter().copied());
            }
            let mut frames = FrameTimes::default();
            for frame in 0..260 {
                let pointer = egui::pos2(200. + (frame % 7) as f32 * 90., 60. + (frame * 37 % 800) as f32);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    focused: true,
                    ..Default::default()
                };
                frames.run(&ctx, input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        view.show_titled(ui, Some(&diff), "src/long.rs", None, Some(actions));
                    });
                });
                if frame == 59 {
                    frames.clear();
                }
            }
            assert_eq!(view.selection.lines().len(), if selected { 15 } else { 0 }, "moving the pointer picks nothing");
            assert!(frames.shapes > 100, "the diff was painted: {} shapes", frames.shapes);
            report.push(format!(
                "DIFF-FRAME-TIME {} lines, {}, {}, 1200x900 pt: {}",
                diff.lines.len(),
                if side_by_side { "side by side" } else { "unified" },
                if selected { "15 lines selected" } else { "no selection" },
                frames.summary(2),
            ));
        }
    }
    for line in report {
        println!("{line}");
    }
}
