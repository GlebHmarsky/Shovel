//! The message block: subject and description joined in one box under the file lists,
//! its height that follows the description up to the splitter's largest height, the
//! 72-column guide, the Commit split button at its right, and the keys that move between
//! fields.
use super::*;
use crate::workspace_interaction_tests::{Released, button};

fn rect(node: &egui::accesskit::Node) -> egui::Rect {
    let b = node.bounds().unwrap();
    egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
}

/// The first node with `role` (and `label`), in points; text inputs skip the file filter.
fn find(out: &Released, role: egui::Role, label: Option<&str>) -> Option<egui::Rect> {
    let filter = text("CommitFilterName");
    out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
        .find(|(_, n)| {
            n.role() == role
                && n.bounds().is_some()
                && n.label() != Some(filter.as_str())
                && label.is_none_or(|label| n.label() == Some(label))
        })
        .map(|(_, n)| rect(n))
}

fn node(out: &Released, role: egui::Role, label: Option<&str>) -> egui::Rect {
    find(out, role, label).unwrap_or_else(|| panic!("missing {role:?} {label:?}"))
}

/// Draws the inline editor in an area of `size` points at `ctx`'s zoom, released.
fn inline(h: &mut Harness, ctx: &egui::Context, size: egui::Vec2, events: Vec<egui::Event>) -> Released {
    h.editor.poll(&h.ctx);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ui| h.editor.show_inline(ui, true),
    );
    output.textures_delta.clear();
    released(output)
}

fn context(zoom: f32) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_zoom_factor(zoom);
    ctx
}

#[test]
fn the_message_box_joins_its_fields_under_the_lists_with_commit_at_the_right() {
    let mut h = Harness::new();
    h.editor.inline = true;
    // A roomy Local Changes, the same at 150%, and Local Changes in a 900 × 620 main window.
    for (size, zoom) in [(egui::vec2(1100., 680.), 1.), (egui::vec2(1100., 680.), 1.5), (egui::vec2(700., 525.), 1.)] {
        let ctx = context(zoom);
        h.editor.draft = drafts::Text::default();
        inline(&mut h, &ctx, size, vec![]);
        let out = inline(&mut h, &ctx, size, vec![]);
        let at = format!("at {size:?} and {zoom}");
        let subject = node(&out, egui::Role::TextInput, None);
        let description = node(&out, egui::Role::MultilineTextInput, None);
        let amend = node(&out, egui::Role::CheckBox, None);
        let commit = node(&out, egui::Role::Button, Some(&text("Commit")));
        let staged = node(&out, egui::Role::Splitter, Some(&text("CommitResizeLists")));
        let column = node(&out, egui::Role::Splitter, Some("Resize panel"));
        let recent = node(&out, egui::Role::Button, Some(&text("CommitRecentMessages")));
        let chevron = node(&out, egui::Role::Button, Some(&text("CommitMoreActions")));
        // One box: the description sits flush under the subject, as wide, and empty it is
        // one row tall like the subject; the recent-messages button ends the subject's row
        // at the box's right edge.
        assert!((subject.left() - description.left()).abs() < 1. && recent.left() >= subject.right(), "{at}");
        assert!((1. ..=5.).contains(&(description.right() - recent.right())), "{recent:?} {description:?} {at}");
        assert!(recent.top() >= subject.top() && recent.bottom() <= subject.bottom(), "{recent:?} {subject:?} {at}");
        assert!((0. ..=2.).contains(&(description.top() - subject.bottom())), "{subject:?} {description:?} {at}");
        assert!((description.height() - subject.height()).abs() <= 1., "{subject:?} {description:?} {at}");
        // Placeholders inside the fields, and no labels anywhere else.
        for (placeholder, field) in [(text("CommitSubject"), subject), (text("CommitDescription"), description)] {
            let shown: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == placeholder => Some(t.visual_bounding_rect()),
                _ => None,
            }).collect();
            assert!(shown.len() == 1 && field.contains_rect(shown[0]), "{placeholder}: {shown:?} in {field:?} {at}");
        }
        // The block sits under the Staged list in the left column; the diff column splitter
        // runs the full height. Commit and its chevron end at the box's right edge, Amend is at its left, and
        // nothing touches the column's borders: the block keeps 16 points of padding and
        // 14 between the box and the buttons.
        let top = size.y - h.editor.message_height;
        assert!(staged.bottom() <= top + 1. && subject.top() >= top + 14., "{staged:?} above {top}, {subject:?} {at}");
        assert!(column.bottom() >= size.y - 1., "{column:?} {at}");
        let edge = column.center().x;
        assert!((14. ..=24.).contains(&(edge - chevron.right())), "Commit ends at {} of {edge} {at}", chevron.right());
        assert!((chevron.right() - description.right()).abs() <= 1. && amend.left() <= subject.left() + 1., "{at}");
        assert!((chevron.left() - commit.right()).abs() <= 0.5 && chevron.y_range() == commit.y_range(), "{commit:?} {chevron:?} {at}");
        assert!(subject.left() >= 14. && (14. ..=24.).contains(&(size.y - commit.bottom())), "{subject:?} {commit:?} {at}");
        assert!(commit.top() - description.bottom() >= 13., "{description:?} {commit:?} {at}");
        let controls = [subject, recent, description, amend, commit, chevron, node(&out, egui::Role::Button, Some(&text("CommitStage")))];
        for (index, a) in controls.iter().enumerate() {
            assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(*a), "{a:?} clipped {at}");
            for b in &controls[index + 1..] {
                assert!(!a.shrink(0.5).intersects(b.shrink(0.5)), "{a:?} overlaps {b:?} {at}");
            }
        }
        // With Shift, Commit and Push names its target beside the button, still in the column.
        let shift = vec![egui::Event::ModifiersChanged(egui::Modifiers::SHIFT)];
        let out = inline(&mut h, &ctx, size, shift.clone());
        let push = node(&out, egui::Role::Button, Some(&text("CommitAndPush")));
        assert!(push.right() <= edge - 6. && push.left() > amend.right(), "{push:?} {at}");
        assert!(out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
            .any(|(_, n)| n.value() == Some(text("CommitNoUpstream").as_str())));
        inline(&mut h, &ctx, size, vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    }
}

/// A twentieth of a pixel: egui rounds widget rects to 1/32 point.
const GRID: f32 = 0.05;

/// The description as shown: the message box under the subject and its divider. Once the
/// text scrolls, its text field runs past the box.
fn shown_description(out: &Released) -> egui::Rect {
    let subject = node(out, egui::Role::TextInput, None);
    let field = node(out, egui::Role::MultilineTextInput, None);
    let frame = out.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Rect(r) if (r.rect.left_top() - subject.left_top()).length() < 1. && (r.rect.right() - field.right()).abs() < 1. => {
            Some(r.rect)
        }
        _ => None,
    }).expect("the message box");
    egui::Rect::from_x_y_ranges(field.x_range(), subject.bottom() + 1. ..=frame.bottom())
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> [egui::Event; 2] {
    [true, false].map(|pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers })
}

/// The description grows upwards one row per new row of text, wrapped ones included, in
/// the very frame the row appears, while Amend and Commit stay put and the Staged list gives
/// up the room; at the largest height (8 rows by default, less in a short column) it stops
/// and the text scrolls. Deleting lines shrinks it back to one row.
#[test]
fn the_description_grows_a_row_at_a_time_up_to_its_largest_height_and_shrinks_back() {
    let mut h = Harness::new();
    h.editor.inline = true;
    // A roomy Local Changes, the same at 150 %, and Local Changes in a 900 × 620 main window;
    // at 150 % and in the main window the file lists' own minimum stops the box first.
    let roomy = egui::vec2(1100., 900.);
    for (size, zoom) in [(roomy, 1.), (roomy, 1.5), (egui::vec2(700., 525.), 1.)] {
        let at = format!("at {size:?} and {zoom}");
        let ctx = context(zoom);
        // Accessibility bounds, and so the sizes here, are in physical pixels.
        let pixel = 1.;
        h.editor.draft = drafts::Text::default();
        inline(&mut h, &ctx, size, vec![]);
        let out = inline(&mut h, &ctx, size, vec![]);
        let empty = shown_description(&out);
        assert!((empty.height() - node(&out, egui::Role::MultilineTextInput, None).height()).abs() <= GRID, "{at}");
        let commit = node(&out, egui::Role::Button, Some(&text("Commit")));
        let splitter = |out: &Released, name: &str| node(out, egui::Role::Splitter, Some(&text(name)));
        let (edge, lists) = (splitter(&out, "CommitResizeMessage"), splitter(&out, "CommitResizeLists"));
        let point = empty.left_top() + egui::vec2(20., 8.);
        inline(&mut h, &ctx, size, vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            inline(&mut h, &ctx, size, vec![button(point, pressed)]);
        }
        // Each frame as drawn, with no frame to settle in: the box fits its text's rows exactly
        // until it reaches its largest height, which never changes; Commit and the box's
        // bottom never move, and the splitter on its top edge moves with it, the lists above
        // giving up the room.
        // Returns the box's height, the text's rows and a row's height.
        let largest = std::cell::Cell::new(None::<f32>);
        let step = |h: &mut Harness, events: Vec<egui::Event>| -> (f32, usize, f32) {
            let out = inline(h, &ctx, size, events);
            let field = shown_description(&out);
            assert_eq!(node(&out, egui::Role::Button, Some(&text("Commit"))), commit, "{at}");
            assert!((field.bottom() - empty.bottom()).abs() <= GRID, "{} {} {at}", field.bottom(), empty.bottom());
            let moved = splitter(&out, "CommitResizeMessage").top() - edge.top();
            assert!((moved - (field.top() - empty.top())).abs() <= GRID, "{moved} {field:?} {at}");
            assert!(splitter(&out, "CommitResizeLists").top() <= lists.top() + GRID, "{at}");
            let (rows, row) = out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == h.editor.draft.description && !t.galley.rows.is_empty() => {
                    Some((t.galley.rows.len(), t.galley.rows[0].rect().height()))
                }
                _ => None,
            }).unwrap_or((1, empty.height() - 12.));
            let fits = rows as f32 * row + 12.;
            if (field.height() - fits).abs() <= pixel {
                // Not scrolled: the text field is the box.
                let whole = node(&out, egui::Role::MultilineTextInput, None);
                let edges = [(whole.top() - field.top()).abs(), (whole.bottom() - field.bottom()).abs()];
                assert!(edges.iter().all(|&edge| edge <= pixel / 4.), "{whole:?} {field:?} {at}");
                assert!(largest.get().is_none_or(|largest| field.height() <= largest + pixel), "{at}");
            } else {
                assert!(field.height() < fits, "{rows} rows in {field:?} {at}");
                let kept = largest.get().is_none_or(|largest| (field.height() - largest).abs() <= GRID);
                assert!(kept, "{field:?} {:?} {at}", largest.get());
                largest.set(Some(field.height()));
            }
            (field.height(), rows, row)
        };
        let typed = |line: String| {
            let mut events = key(egui::Key::Enter, egui::Modifiers::NONE).to_vec();
            events.push(egui::Event::Text(line));
            events
        };
        let (one, ..) = step(&mut h, vec![egui::Event::Text("line 0".into())]);
        assert!((one - empty.height()).abs() <= GRID, "{one} {empty:?} {at}");
        // A second line grows the box by exactly one row; Commit moved by 0 (in `step`).
        let (two, _, row) = step(&mut h, typed("line 1".into()));
        assert!((two - one - row).abs() <= pixel, "{one} -> {two}, a row is {row} {at}");
        // A line long enough to wrap adds its wrapped rows too.
        let (wrapped, rows, _) = step(&mut h, typed("wrapped ".repeat(30)));
        assert!(rows >= 4 && wrapped > two + row, "{rows} rows: {two} -> {wrapped} {at}");
        for n in 3..12 {
            step(&mut h, typed(format!("line {n}")));
        }
        step(&mut h, vec![]);
        let most = largest.get().expect("the box stopped growing");
        if size == roomy && zoom == 1. {
            assert!((most - (8. * row + 12.)).abs() <= pixel, "8 rows by default: {most}, a row is {row} {at}");
        }
        // Past it the text scrolled inside the box, which shows the caret's row and nothing outside it.
        let out = inline(&mut h, &ctx, size, vec![]);
        let field = shown_description(&out);
        let (top, bottom, clip) = out.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("line 0") => {
                Some((t.pos.y, t.pos.y + t.galley.size().y, shape.clip_rect))
            }
            _ => None,
        }).expect("description text");
        assert!(field.expand(0.5).contains_rect(clip), "{clip:?} outside {field:?} {at}");
        assert!((clip.top()..=clip.bottom() + 1.).contains(&bottom), "caret row {bottom} in {clip:?} {at}");
        assert!(top < clip.top() - 3. * row, "the text scrolled: {top} in {clip:?} {at}");
        // Deleting the lines one by one (Shift+Home, Backspace, Backspace) shrinks the box
        // back, row by row, to one row.
        let mut delete = key(egui::Key::Home, egui::Modifiers::SHIFT).to_vec();
        delete.extend(key(egui::Key::Backspace, egui::Modifiers::NONE));
        delete.extend(key(egui::Key::Backspace, egui::Modifiers::NONE));
        let mut last = most;
        while !h.editor.draft.description.is_empty() {
            let (height, ..) = step(&mut h, delete.clone());
            assert!(height <= last + GRID, "{last} -> {height} {at}");
            last = height;
        }
        let (height, ..) = step(&mut h, vec![]);
        assert!((height - empty.height()).abs() <= GRID, "{height} {empty:?} {at}");
    }
}

/// The splitter on the box's top edge sets the box's largest height: while dragged the box
/// follows it, let go it fits its text again, a long description stops growing there, and a
/// restart keeps it.
#[test]
fn dragging_the_block_edge_sets_its_largest_height_and_a_restart_keeps_it() {
    let mut h = Harness::new();
    let out = released(h.render(vec![]));
    let edge = node(&out, egui::Role::Splitter, Some(&text("CommitResizeMessage")));
    let staged = node(&out, egui::Role::Splitter, Some(&text("CommitResizeLists")));
    let (before, from) = (h.editor.message_height, edge.center());
    // Up by 80 points: while dragged the block grows by as much and the lists give it the room.
    h.render(vec![egui::Event::PointerMoved(from)]).drop_without_applying_deltas();
    h.render(vec![button(from, true)]).drop_without_applying_deltas();
    for step in 1..=2 {
        h.render(vec![egui::Event::PointerMoved(from - egui::vec2(0., 40. * step as f32))]).drop_without_applying_deltas();
    }
    let out = released(h.render(vec![]));
    let height = h.editor.message_height;
    assert!((height - before - 80.).abs() <= 1., "{before} -> {height}");
    assert!(node(&out, egui::Role::Splitter, Some(&text("CommitResizeLists"))).top() < staged.top() - 30.);
    // Let go, the empty description is one row again; 40 lines stop at the dragged height.
    h.render(vec![button(from - egui::vec2(0., 80.), false)]).drop_without_applying_deltas();
    h.render(vec![]).drop_without_applying_deltas();
    assert_eq!(h.editor.message_height, before);
    let long = (1..=40).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    h.editor.draft.description = long.clone();
    h.render(vec![]).drop_without_applying_deltas();
    assert!((h.editor.message_height - height).abs() <= 0.5, "{height} -> {}", h.editor.message_height);
    // Saved in the settings file and the same after a restart.
    let mut settings = shovel_core::settings::Settings::default();
    h.editor.save_layout(&mut settings);
    let mut store = shovel_core::settings::SettingsStore::new(h._temp.path().join("profile"));
    store.load().unwrap();
    store.save(&settings).unwrap();
    let reloaded = store.load().unwrap();
    let mut reopened = Editor::new(h.editor.path.clone(), h.editor.git.clone(), Scheduler::default(), h.editor.store.clone());
    reopened.restore_layout(&reloaded);
    h.editor = reopened;
    h.editor.draft.description = long;
    for _ in 0..2 {
        h.render(vec![]).drop_without_applying_deltas();
    }
    assert!((h.editor.message_height - height).abs() <= 0.5, "{height} -> {}", h.editor.message_height);
}

#[test]
fn enter_backspace_and_a_pasted_message_move_between_subject_and_description() {
    let mut h = Harness::new();
    let out = released(h.render(vec![]));
    let subject = node(&out, egui::Role::TextInput, None).center();
    h.render(vec![egui::Event::PointerMoved(subject)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        h.render(vec![button(subject, pressed)]).drop_without_applying_deltas();
    }
    let key = |h: &mut Harness, key: egui::Key, modifiers: egui::Modifiers| {
        for pressed in [true, false] {
            h.render(vec![egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }])
                .drop_without_applying_deltas();
        }
    };
    h.render(vec![egui::Event::Text("Fix ".into())]).drop_without_applying_deltas();
    // A pasted message: its first line goes in the subject, the rest after the blank line
    // in the description.
    h.render(vec![egui::Event::Paste("the beacon\r\n\r\nIt pulses twice.\nThen waits.".into())])
        .drop_without_applying_deltas();
    assert_eq!(h.editor.draft.subject, "Fix the beacon");
    assert_eq!(h.editor.draft.description, "It pulses twice.\nThen waits.");
    assert!(h.editor.draft_dirty);
    // Enter moves to the start of the description, adding no line anywhere.
    key(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    h.render(vec![egui::Event::Text("Body. ".into())]).drop_without_applying_deltas();
    assert_eq!(h.editor.draft.subject, "Fix the beacon");
    assert_eq!(h.editor.draft.description, "Body. It pulses twice.\nThen waits.");
    // Backspace inside the description deletes; at its very start it moves to the subject's end.
    key(&mut h, egui::Key::Backspace, egui::Modifiers::NONE);
    let start = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
    key(&mut h, egui::Key::Home, start);
    key(&mut h, egui::Key::Backspace, egui::Modifiers::NONE);
    h.render(vec![egui::Event::Text("!".into())]).drop_without_applying_deltas();
    assert_eq!(h.editor.draft.subject, "Fix the beacon!");
    assert_eq!(h.editor.draft.description, "Body.It pulses twice.\nThen waits.");
    // The commit message is the subject, a blank line and the description.
    assert_eq!(h.editor.draft.message(), "Fix the beacon!\n\nBody.It pulses twice.\nThen waits.");
    // The characters left of the recommended 50, inside the subject at its right.
    let out = released(h.render(vec![]));
    let subject = node(&out, egui::Role::TextInput, None);
    assert!(out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(t)
        if t.galley.text() == "35" && subject.contains_rect(t.visual_bounding_rect())
            && t.visual_bounding_rect().center().x > subject.center().x)), "35 in {subject:?}");
}

/// Where character `index` of the drawn text `shown` sits, a little inside its row.
fn char_point(out: &Released, shown: &str, index: usize) -> egui::Pos2 {
    out.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(t) if t.galley.text() == shown => {
            let at = t.galley.pos_from_cursor(egui::text::CCursor::new(index));
            Some(t.pos + at.left_center().to_vec2() + egui::vec2(1., 0.))
        }
        _ => None,
    }).unwrap_or_else(|| panic!("{shown:?} is not drawn"))
}

#[test]
fn a_click_inside_either_field_puts_the_caret_where_it_lands() {
    let mut h = Harness::new();
    h.editor.draft = drafts::Text { subject: "alpha beta gamma".into(), description: "first line\nsecond line".into() };
    h.editor.edited();
    for (shown, index) in [("alpha beta gamma", 6), ("first line\nsecond line", 18)] {
        let out = released(h.render(vec![]));
        let point = char_point(&out, shown, index);
        h.render(vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            h.render(vec![button(point, pressed)]).drop_without_applying_deltas();
        }
        // Typed text goes in at the click, and nothing was selected to replace.
        h.render(vec![egui::Event::Text("X".into())]).drop_without_applying_deltas();
    }
    assert_eq!(h.editor.draft.subject, "alpha Xbeta gamma");
    assert_eq!(h.editor.draft.description, "first line\nsecond Xline");
}

/// The labels of the buttons drawn in `out`, top to bottom: popup rows are buttons named by their text.
fn buttons(out: &Released) -> Vec<String> {
    let mut found: Vec<_> = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
        .filter(|(_, n)| n.role() == egui::Role::Button && n.bounds().is_some())
        .filter_map(|(_, n)| Some((n.bounds()?.y0, n.label()?.to_owned())))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, label)| label).collect()
}

fn tap(h: &mut Harness, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        h.render(vec![egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }])
            .drop_without_applying_deltas();
    }
}

fn focus_subject(h: &mut Harness) {
    let out = released(h.render(vec![]));
    let subject = node(&out, egui::Role::TextInput, None);
    let point = subject.left_center() + egui::vec2(20., 0.);
    h.render(vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        h.render(vec![button(point, pressed)]).drop_without_applying_deltas();
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recent_messages_list_own_commits_and_a_failed_message_and_one_undo_restores_the_fields() {
    let mut h = Harness::new();
    h.git(&["commit", "--allow-empty", "--quiet", "--author", "Other <other@example.invalid>", "-m", "Not mine"]);
    h.git(&["commit", "--allow-empty", "--quiet", "-m", "Own subject", "-m", "Own body"]);
    // A commit the pre-commit hook refuses keeps its message among the recent ones.
    fs::write(h.editor.path.join(".git/hooks/pre-commit"), "#!/bin/sh\nexit 1\n").unwrap();
    h.refresh();
    h.until(|e| !e.loading);
    h.stage("one.txt");
    h.until(|e| !e.busy && e.context.as_ref().is_some_and(|c| !c.group(Group::Staged).is_empty()));
    h.submit_commit("Failed attempt");
    h.until(|e| !e.busy && e.read_workers.idle());
    h.editor.open = true;
    h.editor.draft = drafts::Text { subject: "Work in progress".into(), description: "Half done".into() };
    h.editor.edited();
    // The button inside the subject opens the list: the failed message first (it is newest),
    // then the user's own commits; someone else's commit is not listed.
    h.click(&text("CommitRecentMessages"));
    h.until(|e| e.read_workers.idle());
    let listed = buttons(&released(h.render(vec![])));
    let rows: Vec<_> = ["Failed attempt", "Own subject", "base", "Not mine"]
        .iter()
        .map(|subject| listed.iter().position(|label| label == subject))
        .collect();
    assert!(matches!(rows[..], [Some(a), Some(b), Some(c), None] if a < b && b < c), "{listed:?}");
    // Down and Enter choose the second row: both fields are replaced.
    tap(&mut h, egui::Key::ArrowDown, egui::Modifiers::NONE);
    tap(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(h.editor.draft, drafts::Text { subject: "Own subject".into(), description: "Own body".into() });
    assert!(h.editor.open, "Enter in the list neither commits nor closes the window");
    assert!(!buttons(&released(h.render(vec![]))).iter().any(|label| label == "base"), "the list closed");
    // One Ctrl+Z puts back both fields.
    tap(&mut h, egui::Key::Z, egui::Modifiers { ctrl: true, command: true, ..Default::default() });
    assert_eq!(h.editor.draft, drafts::Text { subject: "Work in progress".into(), description: "Half done".into() });
}

/// Typed text, cleared or replaced, is never kept or listed; a commit made through Shovel
/// in repository A is listed in B only with "Show from all repositories" ticked, and the
/// choice is saved.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn recent_messages_skip_typed_text_and_show_other_repositories_only_when_ticked() {
    let mut h = Harness::new();
    // Repository A, committing through Shovel with the same profile.
    let mut a = Harness::new();
    a.editor.store = h.editor.store.clone();
    a.stage("one.txt");
    a.until(|e| !e.busy && e.context.as_ref().is_some_and(|c| !c.group(Group::Staged).is_empty()));
    a.submit_commit("Bump the beacon");
    a.until(|e| !e.busy && e.read_workers.idle());
    assert_eq!(a.git(&["log", "-1", "--format=%s"]), "Bump the beacon");

    // In B: a letter typed and cleared, and text a chosen message replaced.
    focus_subject(&mut h);
    h.render(vec![egui::Event::Text("x".into())]).drop_without_applying_deltas();
    tap(&mut h, egui::Key::Backspace, egui::Modifiers::NONE);
    assert!(h.editor.draft.is_empty());
    h.editor.draft = drafts::Text { subject: "Half typed".into(), description: String::new() };
    h.editor.edited();
    h.click(&text("CommitRecentMessages"));
    h.until(|e| e.read_workers.idle());
    h.click("base");
    assert_eq!(h.editor.draft.subject, "base");
    h.until(|e| e.read_workers.idle());
    let key = drafts::Store::key(h.editor.identity.as_ref().unwrap());
    assert!(!h.editor.store.directory.join(format!("{key}.recent.json")).exists(), "typed text is not kept");

    let listed = |h: &mut Harness| {
        h.until(|e| e.read_workers.idle());
        buttons(&released(h.render(vec![])))
    };
    h.click(&text("CommitRecentMessages"));
    let rows = listed(&mut h);
    assert!(rows.contains(&"base".to_owned()), "{rows:?}");
    assert!(!rows.iter().any(|row| ["x", "Half typed", "Bump the beacon"].contains(&row.as_str())), "{rows:?}");
    tick(&mut h, &text("CommitRecentAllRepositories"));
    let rows = listed(&mut h);
    assert!(rows.contains(&"Bump the beacon".to_owned()) && rows.contains(&"base".to_owned()), "{rows:?}");
    assert_eq!(h.editor.take_recent_scope_change(), Some(true));
    assert_eq!(h.editor.take_recent_scope_change(), None);
    tick(&mut h, &text("CommitRecentAllRepositories"));
    assert!(!listed(&mut h).contains(&"Bump the beacon".to_owned()));
    assert_eq!(h.editor.take_recent_scope_change(), Some(false));
    // The workspace saves the choice; a reopened Local Changes starts with it.
    let mut settings = shovel_core::settings::Settings::default();
    settings.set(shovel_core::settings::COMMIT_RECENT_ALL_REPOSITORIES, serde_json::json!(true));
    let mut reopened = Editor::new(h.editor.path.clone(), h.editor.git.clone(), Scheduler::default(), h.editor.store.clone());
    reopened.apply_preferences(&settings);
    assert!(reopened.recent_all_repositories.0);
}

#[test]
fn typing_part_of_a_changed_file_suggests_it_tab_inserts_and_escape_closes() {
    let mut h = Harness::new();
    focus_subject(&mut h);
    h.render(vec![egui::Event::Text("Fix tw".into())]).drop_without_applying_deltas();
    assert!(buttons(&released(h.render(vec![]))).contains(&"two".to_owned()));
    tap(&mut h, egui::Key::Tab, egui::Modifiers::NONE);
    assert_eq!(h.editor.draft.subject, "Fix two");
    h.render(vec![egui::Event::Text(" and ne".into())]).drop_without_applying_deltas();
    // "ne" is inside "one": a word containing the typed text is suggested too.
    assert!(buttons(&released(h.render(vec![]))).contains(&"one".to_owned()));
    // Escape closes the suggestions, not the Commit window.
    tap(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.editor.open);
    assert!(!buttons(&released(h.render(vec![]))).contains(&"one".to_owned()));
    // With the popup closed, Enter moves to the description as before.
    tap(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    h.render(vec![egui::Event::Text("Body".into())]).drop_without_applying_deltas();
    assert_eq!(h.editor.draft.subject, "Fix two and ne");
    assert_eq!(h.editor.draft.description, "Body");
}

/// Ctrl+Space as the app gets it: no text, since egui types none for a key held with Ctrl;
/// a space sent alongside is dropped anyway.
fn summon(h: &mut Harness) {
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
    let mut events = key(egui::Key::Space, ctrl).to_vec();
    events.insert(1, egui::Event::Text(" ".into()));
    h.render(events).drop_without_applying_deltas();
}

#[test]
fn ctrl_space_opens_the_bare_file_names_at_the_caret_without_typing_a_space() {
    let mut h = Harness::new();
    h.git(&["checkout", "--", "."]);
    let root = h.editor.path.clone();
    fs::create_dir_all(root.join("a/b")).unwrap();
    for name in ["a/b/PlayerController.cpp", "PlayerController.h", "Lobby.uasset"] {
        fs::write(root.join(name), "x
").unwrap();
    }
    h.git(&["add", "."]);
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 3));
    let files = |h: &mut Harness| {
        let shown = buttons(&released(h.render(vec![])));
        let words = ["PlayerController", "Lobby"].map(|word| shown.iter().any(|label| label == word));
        // No path or extension is ever offered (the file list's rows have longer labels).
        let unwanted = ["a/b/PlayerController.cpp", "PlayerController.cpp", "PlayerController.h", "Lobby.uasset", "a", "a/b"];
        assert!(!shown.iter().any(|label| unwanted.contains(&label.as_str())), "{shown:?}");
        assert!(shown.iter().filter(|label| *label == "PlayerController").count() <= 1, "listed once: {shown:?}");
        words
    };
    // In the empty description, Ctrl+Space lists every file, once, and types nothing.
    focus_subject(&mut h);
    tap(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(files(&mut h), [false, false], "nothing typed: no automatic suggestions");
    summon(&mut h);
    assert_eq!(files(&mut h), [true, true]);
    assert_eq!(h.editor.draft, drafts::Text::default());
    // Escape closes the list, not the Commit window.
    tap(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.editor.open);
    assert_eq!(files(&mut h), [false, false]);
    // One letter is too few for the automatic list; Ctrl+Space shows its matches and they
    // follow the typing.
    h.render(vec![egui::Event::Text("P".into())]).drop_without_applying_deltas();
    assert_eq!(files(&mut h), [false, false]);
    summon(&mut h);
    assert_eq!(files(&mut h), [true, false]);
    h.render(vec![egui::Event::Text("la".into())]).drop_without_applying_deltas();
    assert_eq!(files(&mut h), [true, false]);
    // After Escape, "Pla" stays closed until Ctrl+Space opens it again.
    tap(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(files(&mut h), [false, false]);
    summon(&mut h);
    assert_eq!(files(&mut h), [true, false]);
    tap(&mut h, egui::Key::Tab, egui::Modifiers::NONE);
    assert_eq!(h.editor.draft.description, "PlayerController");
}

/// A context with Shovel's fonts and Dark theme, so the body font of egui's placeholders
/// and the fields' monospace font differ as they do in the app.
fn themed(zoom: f32) -> egui::Context {
    let ctx = context(zoom);
    crate::workspace_style::install_windows_font(&ctx);
    crate::workspace_style::apply(&ctx, false);
    ctx
}

/// Where the drawn text `shown` starts, its first row's height, and the width it wraps at.
fn drawn_text(out: &Released, shown: &str) -> (egui::Pos2, f32, f32) {
    out.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(t) if t.galley.text() == shown => {
            Some((t.pos, t.galley.rows[0].rect().height(), t.galley.job.wrap.max_width))
        }
        _ => None,
    }).unwrap_or_else(|| panic!("{shown:?} is not drawn"))
}

/// The vertical lines drawn inside `field` that span most of its visible height, by x;
/// the first 100 points, where the caret after one letter is, are left out.
fn vertical_lines(out: &Released, field: egui::Rect) -> Vec<(f32, egui::Rangef)> {
    out.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::LineSegment { points, .. } if points[0].x == points[1].x => {
            let top = points[0].y.min(points[1].y).max(shape.clip_rect.top()).max(field.top());
            let bottom = points[0].y.max(points[1].y).min(shape.clip_rect.bottom()).min(field.bottom());
            ((field.left() + 100. ..=field.right() - 2.).contains(&points[0].x) && bottom - top > field.height() / 2.)
                .then_some((points[0].x, egui::Rangef::new(top, bottom)))
        }
        _ => None,
    }).collect()
}

/// The first letter typed into an empty field sits exactly where its placeholder was, in a
/// row as high and a field as wide, and changes nothing else: neither field moves or grows,
/// nor does the 72-column guide, drawn in the description only, at 100, 125 and 150 %.
#[test]
fn the_first_typed_letter_sits_where_the_placeholder_was_and_the_guide_stays_at_column_72() {
    let mut h = Harness::new();
    h.editor.inline = true;
    // A left column wide enough for the 72-column guide.
    h.editor.files_width = 900.;
    let size = egui::vec2(1600., 680.);
    for zoom in [1., 1.25, 1.5] {
        let ctx = themed(zoom);
        assert_eq!(ctx.global_style().spacing.scroll.allocated_width(), 0., "the scroll bar floats over the text");
        for (role, placeholder) in [(egui::Role::TextInput, "CommitSubject"), (egui::Role::MultilineTextInput, "CommitDescription")] {
            let at = format!("{placeholder} at {zoom}");
            h.editor.draft = drafts::Text::default();
            inline(&mut h, &ctx, size, vec![egui::Event::PointerGone]);
            let out = inline(&mut h, &ctx, size, vec![]);
            let font = egui::TextStyle::Monospace.resolve(&ctx.global_style());
            let column = ctx.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * 72.;
            let fields = (node(&out, egui::Role::TextInput, None), node(&out, egui::Role::MultilineTextInput, None));
            let (subject, description) = fields;
            let block = h.editor.message_height;
            assert!(description.width() > 600., "{description:?} {at}");
            // One guide, in the description, 72 monospace columns from where its text starts.
            let hint = drawn_text(&out, &text(placeholder));
            let guide = vertical_lines(&out, description);
            assert!(vertical_lines(&out, subject).is_empty(), "no guide in the subject {at}");
            let start = drawn_text(&out, &text("CommitDescription")).0.x;
            assert!(guide.len() == 1 && (guide[0].0 - start - column).abs() <= 0.5 / zoom + 0.01, "{guide:?} from {start} {at}");
            let point = fields_point(&out, role);
            inline(&mut h, &ctx, size, vec![egui::Event::PointerMoved(point)]);
            for pressed in [true, false] {
                inline(&mut h, &ctx, size, vec![button(point, pressed)]);
            }
            inline(&mut h, &ctx, size, vec![egui::Event::Text("W".into())]);
            let out = inline(&mut h, &ctx, size, vec![]);
            let typed = drawn_text(&out, "W");
            let after = (node(&out, egui::Role::TextInput, None), node(&out, egui::Role::MultilineTextInput, None));
            assert_eq!(after, fields, "both fields kept their place and size {at}");
            assert_eq!(h.editor.message_height, block, "the box kept its height {at}");
            assert_eq!(vertical_lines(&out, description), guide, "the guide stayed {at}");
            assert_eq!((typed.0, typed.1), (hint.0, hint.1), "the letter sits where the placeholder was {at}");
            if role == egui::Role::MultilineTextInput {
                assert_eq!(typed.2, hint.2, "the text wraps at the same width {at}");
            }
        }
    }
}

/// A point inside the field with `role`, a little in from its top left.
fn fields_point(out: &Released, role: egui::Role) -> egui::Pos2 {
    let field = node(out, role, None);
    field.left_top() + egui::vec2(20., field.height().min(16.) / 2.)
}

/// A disabled Commit split button is grey as a whole: its chevron shares the action's
/// faded body, border and divider and its grey label colour; hovering the chevron lights
/// that end only, and a click still opens its menu.
#[test]
fn a_disabled_commit_button_is_grey_as_a_whole_and_its_chevron_still_opens_the_menu() {
    let mut h = Harness::new();
    h.editor.inline = true;
    let size = egui::vec2(1100., 680.);
    let ctx = themed(1.);
    h.editor.draft = drafts::Text::default();
    inline(&mut h, &ctx, size, vec![]);
    let out = inline(&mut h, &ctx, size, vec![]);
    let commit = node(&out, egui::Role::Button, Some(&text("Commit")));
    let chevron = node(&out, egui::Role::Button, Some(&text("CommitMoreActions")));
    let whole = commit.union(chevron);
    // What is painted inside `part` alone, by kind and colour; the body spans both parts.
    let paint = |out: &Released, part: egui::Rect| -> Vec<(char, egui::Color32)> {
        out.shapes.iter().filter_map(|shape| {
            let bounds = shape.shape.visual_bounding_rect();
            if !bounds.is_positive() || !part.expand(0.5).contains_rect(bounds) {
                return None;
            }
            match &shape.shape {
                egui::Shape::Rect(r) => Some(('r', r.fill)),
                egui::Shape::Text(t) => Some(('t', t.override_text_color.unwrap_or(t.fallback_color))),
                _ => None,
            }
        }).collect()
    };
    let style = ctx.global_style();
    let faded = |color: egui::Color32| style.visuals.disable(color);
    let inactive = style.visuals.widgets.inactive;
    let body: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Rect(r) if (r.rect.min - whole.min).length() < 1. && (r.rect.max - whole.max).length() < 1. => {
            Some((r.fill, r.stroke.color))
        }
        _ => None,
    }).collect();
    assert!(body.iter().any(|&(fill, _)| fill == faded(inactive.weak_bg_fill)), "faded body fill: {body:?}");
    assert!(body.iter().any(|&(_, stroke)| stroke == faded(inactive.bg_stroke.color)), "faded border: {body:?}");
    let grey = crate::workspace_style::Palette::current_in(&ctx).disabled;
    let action = paint(&out, commit);
    assert_eq!(action, [('t', grey)], "the action part: only its grey label");
    let rest = paint(&out, chevron);
    assert!(rest.contains(&('t', grey)) && !rest.iter().any(|&(kind, _)| kind == 'r'), "the chevron at rest: {rest:?}");
    let divider: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::LineSegment { points, stroke } if points[0].x == points[1].x && (points[0].x - chevron.left()).abs() <= 1.
            && whole.y_range().contains(points[0].y) => Some(stroke.color),
        _ => None,
    }).collect();
    assert_eq!(divider, [faded(crate::workspace_style::Palette::current_in(&ctx).border)], "the divider is as grey as the border");
    // Hovering the chevron lights it alone.
    inline(&mut h, &ctx, size, vec![egui::Event::PointerMoved(chevron.center())]);
    let out = inline(&mut h, &ctx, size, vec![]);
    assert_eq!(paint(&out, commit), action, "hovering the chevron left the action as it was");
    let hovered = paint(&out, chevron);
    assert!(hovered.iter().any(|&(kind, _)| kind == 'r') && hovered != rest, "the chevron lights up: {hovered:?}");
    for pressed in [true, false] {
        inline(&mut h, &ctx, size, vec![button(chevron.center(), pressed)]);
    }
    let out = inline(&mut h, &ctx, size, vec![]);
    assert!(buttons(&out).contains(&text("CommitAndPush")), "the chevron opened its menu: {:?}", buttons(&out));
}
/// Draws until spell check has a result for both fields; the underlined words, in order.
fn misspelled(h: &mut Harness) -> Vec<(String, egui::Rect)> {
    let started = Instant::now();
    loop {
        h.render(vec![]).drop_without_applying_deltas();
        if let Some(found) = Editor::misspelled(&h.ctx) {
            return found;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "spell check did not finish");
        thread::sleep(Duration::from_millis(10));
    }
}

fn right_click(h: &mut Harness, at: egui::Pos2) {
    h.render(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        let button = egui::PointerButton::Secondary;
        h.render(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE }])
            .drop_without_applying_deltas();
    }
}

#[test]
fn misspelled_words_are_underlined_and_a_suggestion_or_add_to_dictionary_clears_them() {
    let mut h = Harness::new();
    // A word list stands in for Windows' checker: anything not in it is misspelled.
    Editor::spell_with_list(&h.ctx, &["fix", "the", "ten", "and", "body"], &[("teh", &["the", "ten"])]);
    h.editor.draft = drafts::Text { subject: "Fix teh one.txt and two `wrold`".into(), description: "Mispeled body".into() };
    h.editor.edited();
    // The changed files' names ("one.txt", "two" of two.txt) and code in backticks are not flagged.
    let found = misspelled(&mut h);
    let words: Vec<_> = found.iter().map(|(word, _)| word.as_str()).collect();
    assert_eq!(words, ["teh", "Mispeled"]);
    // A right click on the word lists its suggestions; choosing one replaces it, and Ctrl+Z puts it back.
    right_click(&mut h, found[0].1.center());
    let listed = buttons(&released(h.render(vec![])));
    assert!(["the", "ten"].iter().all(|s| listed.iter().any(|l| l == s)), "{listed:?}");
    assert!(listed.contains(&text("CommitSpellingAdd")), "{listed:?}");
    h.click("the");
    assert_eq!(h.editor.draft.subject, "Fix the one.txt and two `wrold`");
    let words: Vec<_> = misspelled(&mut h).into_iter().map(|(word, _)| word).collect();
    assert_eq!(words, ["Mispeled"]);
    tap(&mut h, egui::Key::Z, egui::Modifiers { ctrl: true, command: true, ..Default::default() });
    assert_eq!(h.editor.draft.subject, "Fix teh one.txt and two `wrold`");
    // Add to dictionary stops flagging the word at once and keeps it for every repository.
    let found = misspelled(&mut h);
    right_click(&mut h, found[1].1.center());
    h.click(&text("CommitSpellingAdd"));
    let words: Vec<_> = misspelled(&mut h).into_iter().map(|(word, _)| word).collect();
    assert_eq!(words, ["teh"]);
    h.until(|e| e.read_workers.idle());
    assert_eq!(h.editor.store.spelling_words(&Cancellation::default()).unwrap(), ["Mispeled"]);
}

/// Clicks the check box labelled `label`.
fn tick(h: &mut Harness, label: &str) {
    let out = released(h.render(vec![]));
    let p = node(&out, egui::Role::CheckBox, Some(label)).center();
    for pressed in [true, false] {
        h.render(vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }])
            .drop_without_applying_deltas();
    }
}

/// Amend, as in Fork: ticking it shows the last commit's message and "Amend Last Commit",
/// Staged lists the whole amended commit (a file only in the last commit, a newly staged
/// one, and one in both as a single change against the parent), a pushed last commit is
/// named left of the button, Unstage takes a file out of the amended commit, and unticking
/// gives back the draft and the ordinary list.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn amend_shows_the_whole_last_commit_and_unticking_restores_the_draft() {
    let mut h = Harness::new();
    let root = h.editor.path.clone();
    fs::write(root.join("other.txt"), "last\n").unwrap();
    h.git(&["add", "other.txt", "one.txt"]);
    h.git(&["commit", "-m", "last subject\n\nlast body"]);
    fs::write(root.join("one.txt"), "one again\n").unwrap();
    h.git(&["add", "one.txt", "two.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 2));
    let own = drafts::Text { subject: "my draft".into(), description: "my notes".into() };
    h.editor.draft = own.clone();
    h.editor.edited();
    let staged = |e: &Editor| {
        let rows = e.context.as_ref().unwrap().group(Group::Staged);
        rows.iter().map(|row| row.path.clone()).collect::<Vec<_>>()
    };
    let has = |out: &Released, role: egui::Role, label: &str| find(out, role, Some(label)).is_some();
    // The hint is a label: screen readers get its text as the value.
    let hint = |out: &Released, text: &str| {
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        nodes.iter().find(|(_, n)| n.value() == Some(text) && n.bounds().is_some()).map(|(_, n)| rect(n))
    };
    let (amend, last, warning) = (text("CommitAmend"), text("CommitAmendLast"), text("CommitAmendPushed"));

    tick(&mut h, &amend);
    h.until(|e| e.amend_shown().is_some());
    assert_eq!((h.editor.draft.subject.as_str(), h.editor.draft.description.as_str()), ("last subject", "last body"));
    assert_eq!(staged(&h.editor), ["one.txt", "other.txt", "two.txt"]);
    let one = h.editor.context.as_ref().unwrap().change(Group::Staged, "one.txt").unwrap().clone();
    assert_eq!((one.head_object, one.index_object), (h.git(&["rev-parse", "HEAD~1:one.txt"]), h.git(&["rev-parse", ":one.txt"])));
    let out = released(h.render(vec![]));
    assert!(has(&out, egui::Role::Button, &last) && hint(&out, &warning).is_none());

    // A remote-tracking branch holding the last commit: the hint appears left of the button.
    h.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| e.amend_pushed());
    let out = released(h.render(vec![]));
    let (shown, button) = (hint(&out, &warning).expect("pushed hint"), node(&out, egui::Role::Button, Some(&last)));
    assert!(shown.right() <= button.left() && shown.y_range().contains(button.center().y), "{shown:?} {button:?}");

    // Unstage takes a file only in the last commit out of the amended commit; the worktree keeps it.
    h.click("Staged · Modified · other.txt");
    h.click(&text("CommitUnstage"));
    h.until(|e| !e.busy && e.amend_shown().is_some_and(|view| view.entries.len() == 2) && e.optimistic.is_empty());
    assert_eq!(staged(&h.editor), ["one.txt", "two.txt"]);
    assert_eq!(h.git(&["rev-parse", ":other.txt"]), h.git(&["rev-parse", "HEAD~1:other.txt"]));
    assert!(h.editor.context.as_ref().unwrap().change(Group::Unstaged, "other.txt").is_some());

    tick(&mut h, &amend);
    assert_eq!(h.editor.draft, own);
    // Against HEAD, the index now undoes the last commit's other.txt.
    assert_eq!(staged(&h.editor), ["one.txt", "other.txt", "two.txt"]);
    let out = released(h.render(vec![]));
    assert!(has(&out, egui::Role::Button, &text("Commit")) && hint(&out, &warning).is_none());
}