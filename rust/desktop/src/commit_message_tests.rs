//! The message block: subject and description joined in one box under the file lists,
//! its growth, the Commit button at its right, and the keys that move between fields.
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

fn lines(count: usize) -> String {
    (0..count).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n")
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
        // One box: the description sits flush under the subject, as wide and, empty, as tall;
        // the recent-messages button ends the subject's row at the box's right edge.
        assert!((subject.left() - description.left()).abs() < 1. && recent.left() >= subject.right(), "{at}");
        assert!((1. ..=5.).contains(&(description.right() - recent.right())), "{recent:?} {description:?} {at}");
        assert!(recent.top() >= subject.top() && recent.bottom() <= subject.bottom(), "{recent:?} {subject:?} {at}");
        assert!((0. ..=2.).contains(&(description.top() - subject.bottom())), "{subject:?} {description:?} {at}");
        assert!((description.height() - subject.height()).abs() <= 0.5, "{subject:?} {description:?} {at}");
        // Placeholders inside the fields, and no labels anywhere else.
        for (placeholder, field) in [(text("CommitSubject"), subject), (text("CommitDescription"), description)] {
            let shown: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == placeholder => Some(t.visual_bounding_rect()),
                _ => None,
            }).collect();
            assert!(shown.len() == 1 && field.contains_rect(shown[0]), "{placeholder}: {shown:?} in {field:?} {at}");
        }
        // The block sits under the Staged list in the left column; the diff column splitter
        // runs the full height. Commit is at the box's right edge, Amend at its left, and
        // nothing touches the column's borders: the block keeps 16 points of padding and
        // 14 between the box and the buttons.
        let top = size.y - h.editor.message_height;
        assert!(staged.bottom() <= top + 1. && subject.top() >= top + 14., "{staged:?} above {top}, {subject:?} {at}");
        assert!(column.bottom() >= size.y - 1., "{column:?} {at}");
        let edge = column.center().x;
        assert!((14. ..=24.).contains(&(edge - commit.right())), "Commit ends at {} of {edge} {at}", commit.right());
        assert!((commit.right() - description.right()).abs() <= 1. && amend.left() <= subject.left() + 1., "{at}");
        assert!(subject.left() >= 14. && (14. ..=24.).contains(&(size.y - commit.bottom())), "{subject:?} {commit:?} {at}");
        assert!(commit.top() - description.bottom() >= 13., "{description:?} {commit:?} {at}");
        let controls = [subject, recent, description, amend, commit, node(&out, egui::Role::Button, Some(&text("CommitStage")))];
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

#[test]
fn the_description_starts_one_line_high_grows_per_line_to_ten_then_scrolls_and_shrinks_back() {
    let mut h = Harness::new();
    h.editor.inline = true;
    for (size, zoom) in [(egui::vec2(1100., 680.), 1.), (egui::vec2(1100., 680.), 1.5), (egui::vec2(700., 525.), 1.)] {
        let ctx = context(zoom);
        // One frame per draft, as a restored draft gets: the block is at its final height at
        // once, stays there, and the lists end where it starts.
        let show = |h: &mut Harness, description: String| {
            h.editor.draft.description = description;
            let out = inline(h, &ctx, size, vec![]);
            let height = h.editor.message_height;
            let staged = node(&out, egui::Role::Splitter, Some(&text("CommitResizeLists")));
            assert!(staged.bottom() <= size.y - height + 1., "lists run under the box at {zoom}");
            inline(h, &ctx, size, vec![]);
            assert_eq!(h.editor.message_height, height, "the box grew over frames at {zoom}");
            (height, staged.top(), out)
        };
        // The new context applies its zoom in its first frame.
        inline(&mut h, &ctx, size, vec![]);
        let (minimum, lists, _) = show(&mut h, String::new());
        assert_eq!(show(&mut h, lines(1)).0, minimum);
        let row = show(&mut h, lines(2)).0 - minimum;
        assert!(row > 10., "row {row}");
        // The column has room for ten rows at 680 points, not at 525: there the lists keep
        // their minimum and the box stops sooner.
        let ten = show(&mut h, lines(10));
        let cap = size.y - file_list::FILE_LISTS_MINIMUM;
        if size.y > 600. {
            assert!((ten.0 - minimum - 9. * row).abs() <= 1., "ten rows {} from {minimum} at {zoom}", ten.0);
            assert!(ten.1 < lists - 4. * row, "the Staged list gave the box its room");
        } else {
            assert!(ten.0 <= cap + 0.5, "{} past {cap}", ten.0);
        }
        assert_eq!(show(&mut h, lines(11)).0, ten.0);
        // One long line wraps at the box's width and grows it by its wrapped rows.
        assert!(show(&mut h, "x".repeat(700)).0 >= (minimum + 2. * row - 0.5).min(cap), "wrapped at {zoom}");
        // A long draft stops at the cap and scrolls.
        let (capped, _, out) = show(&mut h, lines(200));
        assert_eq!(capped, ten.0);
        let description = |out: &Released| {
            out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("line 0\n") => {
                    Some((t.pos.y + t.galley.size().y, shape.clip_rect))
                }
                _ => None,
            }).expect("description text")
        };
        let (bottom, clip) = description(&out);
        assert!(bottom > clip.bottom() + 100., "the capped box scrolls");
        // Typing at the end scrolls the caret into view without resizing anything.
        let field = node(&out, egui::Role::MultilineTextInput, None);
        let point = field.left_top() + egui::vec2(20., 8.);
        inline(&mut h, &ctx, size, vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            inline(&mut h, &ctx, size, vec![button(point, pressed)]);
        }
        let end = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        inline(&mut h, &ctx, size, vec![egui::Event::Key {
            key: egui::Key::End, physical_key: Some(egui::Key::End), pressed: true, repeat: false, modifiers: end,
        }]);
        inline(&mut h, &ctx, size, vec![egui::Event::Text("!".into())]);
        let out = inline(&mut h, &ctx, size, vec![]);
        assert!(h.editor.draft.description.ends_with("line 199!"));
        assert_eq!(h.editor.message_height, capped);
        let (bottom, clip) = description(&out);
        assert!((clip.top()..=clip.bottom() + 1.).contains(&bottom), "caret row {bottom} in {clip:?}");
        // Removing the text shrinks the box back to one line.
        assert_eq!(show(&mut h, String::new()).0, minimum);
    }
    // The separate Commit window, drawn by the same function, takes the height from its lists.
    h.editor.inline = false;
    let measure = |h: &mut Harness, description: &str| {
        h.editor.draft.description = description.into();
        let out = released(h.render(vec![]));
        let staged = node(&out, egui::Role::Splitter, Some(&text("CommitResizeLists")));
        (h.editor.message_height, staged.top())
    };
    let (short, files) = measure(&mut h, "");
    let (tall, higher) = measure(&mut h, &lines(6));
    assert!(tall > short + 50., "{short} → {tall}");
    // The lists split the height they lose by their saved shares, half each.
    assert!(((files - higher) - (tall - short) / 2.).abs() <= 1., "{files} → {higher}");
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
    // The subject's length against the recommended 50, inside the subject at its right.
    let out = released(h.render(vec![]));
    let subject = node(&out, egui::Role::TextInput, None);
    assert!(out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(t)
        if t.galley.text() == "15/50" && subject.contains_rect(t.visual_bounding_rect())
            && t.visual_bounding_rect().center().x > subject.center().x)), "15/50 in {subject:?}");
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

#[test]
fn typing_part_of_a_changed_file_suggests_it_tab_inserts_and_escape_closes() {
    let mut h = Harness::new();
    focus_subject(&mut h);
    h.render(vec![egui::Event::Text("Fix tw".into())]).drop_without_applying_deltas();
    assert!(buttons(&released(h.render(vec![]))).contains(&"two.txt".to_owned()));
    tap(&mut h, egui::Key::Tab, egui::Modifiers::NONE);
    assert_eq!(h.editor.draft.subject, "Fix two.txt");
    h.render(vec![egui::Event::Text(" and ne".into())]).drop_without_applying_deltas();
    // "ne" is inside "one.txt": a word containing the typed text is suggested too.
    assert!(buttons(&released(h.render(vec![]))).contains(&"one.txt".to_owned()));
    // Escape closes the suggestions, not the Commit window.
    tap(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.editor.open);
    assert!(!buttons(&released(h.render(vec![]))).contains(&"one.txt".to_owned()));
    // With the popup closed, Enter moves to the description as before.
    tap(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    h.render(vec![egui::Event::Text("Body".into())]).drop_without_applying_deltas();
    assert_eq!(h.editor.draft.subject, "Fix two.txt and ne");
    assert_eq!(h.editor.draft.description, "Body");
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
