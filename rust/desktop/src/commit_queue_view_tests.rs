//! Local Changes view: message fields, diff cards, hunks, LFS and file selection.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_message_fields_accept_pointer_input_and_ctrl_enter_commits_without_an_upstream() {
    let mut h = Harness::new();
    // A left column wide enough for the description's 72-column guide.
    h.ctx = egui::Context::default();
    h.ctx.enable_accesskit();
    h.ctx.set_embed_viewports(true);
    h.editor.files_width = 900.;
    // A fresh context forgets the panel's stored width; let it lay the list out again.
    for _ in 0..3 {
        h.render(vec![]).drop_without_applying_deltas();
    }
    h.stage("one.txt");
    h.until(|e| !e.action_busy());
    // The subject counter counts down from 50 inside the field and below zero past it:
    // hidden while empty, grey up to 50, yellow-orange from 51 and red from 73; it never limits typing.
    let counter = |h: &mut Harness, subject: &str| {
        h.editor.draft.subject = subject.into();
        let out = released(h.render(vec![]));
        let field = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
            .find(|(_, node)| node.role() == egui::Role::TextInput && node.label() != Some(text("CommitFilterName").as_str()))
            .and_then(|(_, node)| node.bounds()).unwrap();
        let field = egui::Rect::from_min_max(egui::pos2(field.x0 as f32, field.y0 as f32), egui::pos2(field.x1 as f32, field.y1 as f32));
        let mut texts = out.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(s) if field.contains_rect(s.visual_bounding_rect()) => Some(s),
            _ => None,
        });
        let count = texts.find(|s| s.galley.text().parse::<i64>().is_ok() && s.galley.text() != subject)?;
        // Right of the typed text, which ends before it.
        let rect = count.visual_bounding_rect();
        assert!(rect.left() > field.center().x && field.right() - rect.right() < 12., "{rect:?} in {field:?}");
        let typed = out.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(s) if s.galley.text() == subject => Some(shape.clip_rect.intersect(s.visual_bounding_rect())),
            _ => None,
        }).unwrap();
        assert!(typed.right() < rect.left(), "typed text {typed:?} runs under the counter {rect:?}");
        Some((count.galley.text().to_owned(), count.galley.job.sections[0].format.color))
    };
    assert_eq!(counter(&mut h, ""), None);
    let [(quiet, grey), (at, grey_too), (warn, orange), (still, orange_too), (over, red)] =
        [10, 50, 51, 72, 73].map(|length| counter(&mut h, &"S".repeat(length)).unwrap());
    assert_eq!([&*quiet, &*at, &*warn, &*still, &*over], ["40", "0", "-1", "-22", "-23"]);
    let palette = crate::workspace_style::Palette::current_in(&h.ctx);
    assert!(grey == palette.disabled && grey_too == grey);
    assert!(orange == orange_too && orange != grey && red != orange && red != grey);
    // A subject far past the field's width still keeps clear of the counter.
    counter(&mut h, &"W".repeat(400)).unwrap();
    let legacy_subject = "S".repeat(82);
    h.editor.draft.subject = legacy_subject.clone();
    let out = released(h.render(vec![]));
    assert_eq!(h.editor.draft.subject, legacy_subject);
    assert!(out.shapes.iter().any(
        |shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-32")
    ));
    let tree = out.platform_output.accesskit_update.as_ref().unwrap();
    let filter = text("CommitFilterName");
    let bounds = |role| {
        tree.nodes
            .iter()
            .filter(|(_, node)| node.label() != Some(filter.as_str()))
            .find_map(|(_, node)| (node.role() == role).then(|| node.bounds()).flatten())
            .unwrap()
    };
    let subject = bounds(egui::Role::TextInput);
    let description = bounds(egui::Role::MultilineTextInput);
    let amend = bounds(egui::Role::CheckBox);
    assert!(subject.y1 <= description.y0 && description.y1 <= amend.y0);
    // The 72-column guide is drawn in the empty description only, not in the subject.
    let guides = |top: f64, bottom: f64| out.shapes.iter().filter(|shape| matches!(&shape.shape,
        egui::Shape::LineSegment { points, .. } if points[0].x == points[1].x
            && f64::from(points[0].x) > subject.x0 + 300. && f64::from(points[0].x) < subject.x1 - 60.
            && f64::from(points[0].y.max(shape.clip_rect.top())) >= top - 1.
            && f64::from(points[1].y.min(shape.clip_rect.bottom())) <= bottom + 1.)).count();
    assert_eq!((guides(subject.y0, subject.y1), guides(description.y0, description.y1)), (0, 1));
    let point = egui::pos2(
        (subject.x0 + 15.) as f32,
        ((subject.y0 + subject.y1) / 2.) as f32,
    );
    h.render(vec![egui::Event::PointerMoved(point)])
        .drop_without_applying_deltas();
    for pressed in [true, false] {
        h.render(vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }])
        .drop_without_applying_deltas();
    }
    h.select_all();
    let out = released(h.render(vec![egui::Event::Text("S".repeat(82))]));
    assert_eq!(h.editor.draft.subject, "S".repeat(82));
    assert!(
        out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-32"))
    );
    h.select_all();
    h.render(vec![egui::Event::Paste("é".repeat(90))])
        .drop_without_applying_deltas();
    // No hard limit: the whole 90-character subject is kept and committed.
    let title = "é".repeat(90);
    assert_eq!(h.editor.draft.subject, title);
    for pressed in [true, false] {
        h.render(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }])
        .drop_without_applying_deltas();
    }
    assert!(h.editor.draft.description.is_empty());
    let first_line = "B".repeat(93);
    let out = released(h.render(vec![egui::Event::Text(first_line.clone())]));
    assert!(
        !out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-21"))
    );
    let out = released(h.render(vec![egui::Event::Paste("\nTail".into())]));
    assert!(
        !out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "68"))
    );
    assert_eq!(h.editor.draft.subject, title);
    assert_eq!(h.editor.draft.description, format!("{first_line}\nTail"));
    h.select_all();
    let body = format!("{first_line}\n{}Tail", "More\n".repeat(30));
    h.render(vec![egui::Event::Paste(body.clone())])
        .drop_without_applying_deltas();
    assert_eq!(h.editor.draft.description, body);
    assert_eq!(h.editor.draft.subject, title);
    h.point(&text("Commit"));
    // Without an upstream, Shift disables only Commit and Push, and Ctrl+Shift+Enter
    // leaves the draft; Ctrl+Enter still commits.
    h.modifiers = egui::Modifiers::SHIFT;
    let frame = released(h.render(vec![]));
    let nodes = &frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    assert!(nodes.iter().any(
        |(_, node)| node.label() == Some(text("CommitAndPush").as_str()) && node.is_disabled()
    ));
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.value() == Some(text("CommitNoUpstream").as_str()))
    );
    h.commit_shortcut(true, false);
    assert!(h.editor.open && !h.editor.busy);
    h.commit_shortcut(false, false);
    h.until(|e| !e.busy && e.draft.is_empty() && !e.draft_dirty && !e.draft_saving);
    assert_eq!(
        h.git(&["log", "-1", "--format=%B"]),
        format!("{title}\n\n{body}")
    );
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), title);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn local_changes_shows_added_markers_and_centers_binary_cards() {
    let mut h = Harness::new();
    let pointer = |size| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {size}\n",
            "a".repeat(64),
        )
    };
    let root = h.editor.path.clone();
    fs::write(root.join("existing.uasset"), pointer(5)).unwrap();
    h.git(&["add", "existing.uasset"]);
    h.git(&["commit", "-m", "Add an LFS asset"]);
    fs::write(root.join("existing.uasset"), pointer(7)).unwrap();
    fs::write(root.join("new.uasset"), pointer(9)).unwrap();
    fs::write(root.join("new.cpp"), "return 42;\n").unwrap();
    h.git(&["add", "new.cpp"]);
    h.refresh();
    h.until(|editor| !editor.loading);

    let out = released(h.render(vec![]));
    let added_markers = out
        .shapes
        .iter()
        .filter(|shape| crate::workspace_style::added_badge_rect(&shape.shape).is_some())
        .count();
    assert_eq!(added_markers, 2);

    for (row, tiles) in [
        ("Untracked · new.uasset", 1),
        ("Unstaged · Modified · existing.uasset", 2),
    ] {
        h.click(row);
        h.until(|editor| editor.diff_current);
        let out = released(h.render(vec![]));
        let mut preview_tiles = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.rect.height() == 105. => Some(rect.rect),
                _ => None,
            })
            .collect::<Vec<_>>();
        preview_tiles.dedup();
        assert_eq!(preview_tiles.len(), tiles);
        for (index, tile) in preview_tiles.iter().enumerate() {
            let side = text(if tiles == 2 && index == 0 {
                "DiffOldSide"
            } else {
                "DiffNewSide"
            });
            let heading = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(label)
                        if matches!(label.galley.text(), "LFS") || label.galley.text() == side =>
                    {
                        let rect = label.visual_bounding_rect();
                        (rect.bottom() < tile.top() && tile.x_range().contains(rect.center().x))
                            .then_some(rect)
                    }
                    _ => None,
                })
                .reduce(egui::Rect::union)
                .unwrap();
            assert!((heading.center().x - tile.center().x).abs() < 5.);
        }
    }
    h.click("Staged · Added · new.cpp");
    h.until(|editor| editor.diff_current);
    let out = released(h.render(vec![]));
    assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(label) if label.galley.text().ends_with("+ return 42;")
    )));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn diff_remains_visible_during_selection_refresh_and_after_the_file_becomes_clean() {
    let mut h = Harness::new();
    h.click("Unstaged · Modified · one.txt");
    h.until(|editor| editor.diff_current);
    let assert_visible = |h: &mut Harness, line: &str| {
        let output = released(h.render(vec![]));
        let expected = format!(" + {line}");
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(label) if label.galley.text().ends_with(&expected) => {
                Some(label.visual_bounding_rect().top())
            }
            _ => None,
        }).unwrap_or_else(|| panic!("missing diff line {line}"))
    };
    let before_selection = assert_visible(&mut h, "one");
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    let switched = Instant::now();
    h.click("Unstaged · Modified · two.txt");
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!h.editor.diff_current);
    assert_eq!(assert_visible(&mut h, "one"), before_selection);
    // "Showing previous diff" waits for `CHECKING_DELAY`: a quick re-read shows nothing.
    let previous = text("CommitDiffPrevious");
    assert!(!painted(&mut h, &previous) || switched.elapsed() >= crate::recovery_ui::CHECKING_DELAY);
    thread::sleep(crate::recovery_ui::CHECKING_DELAY);
    assert!(painted(&mut h, &previous));
    release.send(()).unwrap();
    h.until(|editor| editor.diff_current);
    let before_refresh = assert_visible(&mut h, "two");

    fs::write(h.editor.path.join("two.txt"), "updated\n").unwrap();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    let refreshed = Instant::now();
    h.refresh();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(assert_visible(&mut h, "two"), before_refresh);
    // The same file's line actions stay enabled while it is briefly read again.
    assert!(h.editor.line_actions().unwrap().enabled || refreshed.elapsed() >= crate::recovery_ui::CHECKING_DELAY);
    release.send(()).unwrap();
    h.until(|editor| editor.diff_current && editor.diff.as_ref().is_some_and(|diff| {
        diff.lines.iter().any(|line| line.text == "updated")
    }));
    assert_visible(&mut h, "updated");

    // A file that leaves the list outside Shovel hands the focus to its neighbour at once.
    fs::write(h.editor.path.join("two.txt"), "base\n").unwrap();
    h.refresh();
    h.until(|editor| !editor.loading && editor.focused.as_ref().is_some_and(|entry| entry.path == "one.txt"));
    assert!(h.editor.diff.is_none() && h.editor.displayed_file.is_none(), "the removed file's diff is gone");
    assert_eq!(h.editor.selection, BTreeSet::from([(Group::Unstaged, "one.txt".into())]));
    h.until(|editor| editor.diff_current);
    assert_visible(&mut h, "one");
    // The last file leaving empties the pane at once.
    fs::write(h.editor.path.join("one.txt"), "base\n").unwrap();
    h.refresh();
    h.until(|editor| !editor.loading && editor.focused.is_none());
    assert!(h.editor.diff.is_none() && h.editor.displayed_file.is_none() && h.editor.selection.is_empty());
    let output = released(h.render(vec![]));
    let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label) => Some(label.galley.text()),
        _ => None,
    }).collect::<Vec<_>>();
    assert!(!texts.iter().any(|line| line.ends_with(" + one") || line.contains("one.txt")), "{texts:?}");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn files_leaving_their_list_select_the_next_file_or_the_same_file_in_the_other_list() {
    let mut h = Harness::new();
    let focus = |e: &Editor| e.focused.as_ref().map(|entry| (entry.group, entry.path.clone()));
    let diff_shows = |h: &mut Harness, line: &str| {
        let output = released(h.render(vec![]));
        output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(label) if label.galley.text().ends_with(line)))
    };
    // Staging one.txt selects two.txt below it in Unstaged, not one.txt in Staged.
    h.stage("one.txt");
    h.until(|e| !e.busy && e.diff_current);
    assert_eq!(focus(&h.editor), Some((Group::Unstaged, "two.txt".into())));
    assert_eq!(h.editor.selection, BTreeSet::from([(Group::Unstaged, "two.txt".into())]));
    assert!(diff_shows(&mut h, " + two") && !diff_shows(&mut h, " + one"));
    // Staging the last unstaged file selects it in Staged at once, its diff still drawn, and
    // no frame between the moved row and Git's own read loses that selection.
    let release = h.barrier();
    h.click(&text("CommitStage"));
    let staged_two = Some((Group::Staged, "two.txt".to_owned()));
    assert_eq!(focus(&h.editor), staged_two);
    assert!(diff_shows(&mut h, " + two"));
    release.send(()).unwrap();
    h.until(|e| {
        assert_eq!(focus(e), staged_two, "{:?}", e.status);
        assert_eq!(e.selection, BTreeSet::from([(Group::Staged, "two.txt".into())]));
        assert!(e.diff.is_some());
        !e.busy && e.verified.is_none() && e.diff_current
    });
    assert!(diff_shows(&mut h, " + two"));
    // Unstaging every staged file empties Staged: the first of them is selected in Unstaged.
    h.click("Staged · Modified · one.txt");
    h.select_all();
    assert_eq!(h.editor.selection.len(), 2);
    h.click(&text("CommitUnstage"));
    h.until(|e| !e.busy && e.verified.is_none() && e.diff_current);
    assert_eq!(focus(&h.editor), Some((Group::Unstaged, "one.txt".into())));
    assert_eq!(h.editor.selection, BTreeSet::from([(Group::Unstaged, "one.txt".into())]));
    // Several files staged at once: the file after the last of them is selected.
    fs::write(h.editor.path.join("other.txt"), "other
").unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.change(Group::Unstaged, "other.txt").is_some()));
    h.modifiers = egui::Modifiers::SHIFT;
    h.click("Unstaged · Modified · other.txt");
    h.modifiers = egui::Modifiers::NONE;
    assert_eq!(h.editor.selection.len(), 2);
    h.click(&text("CommitStage"));
    h.until(|e| !e.busy && e.verified.is_none() && e.diff_current);
    assert_eq!(focus(&h.editor), Some((Group::Unstaged, "two.txt".into())));
    assert!(diff_shows(&mut h, " + two"));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn discard_selects_the_files_staged_side_then_the_next_file_and_clears_only_when_none_is_left() {
    let mut h = Harness::new();
    let focus = |e: &Editor| e.focused.as_ref().map(|entry| (entry.group, entry.path.clone()));
    let discard = |h: &mut Harness, row: &str| {
        let point = h.point(row);
        h.render(vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            h.render(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }])
            .drop_without_applying_deltas();
        }
        h.click(&text("FileDiscardMenu"));
        h.click(&text("FileDiscardButton"));
        h.until(|e| !e.busy && e.verified.is_none() && (e.focused.is_none() || e.diff_current));
    };
    // two.txt has staged changes and newer unstaged ones.
    h.git(&["add", "two.txt"]);
    fs::write(h.editor.path.join("two.txt"), "two again
").unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.change(Group::Staged, "two.txt").is_some()));
    // Without staged changes, the next file in the list takes the selection.
    discard(&mut h, "Unstaged · Modified · one.txt");
    assert_eq!(focus(&h.editor), Some((Group::Unstaged, "two.txt".into())));
    // With them, the same file is selected in Staged, its staged diff shown.
    discard(&mut h, "Unstaged · Modified · two.txt");
    assert_eq!(focus(&h.editor), Some((Group::Staged, "two.txt".into())));
    assert_eq!(h.editor.selection, BTreeSet::from([(Group::Staged, "two.txt".into())]));
    assert!(h.editor.diff.as_ref().is_some_and(|diff| diff.lines.iter().any(|line| line.text == "two")));
    // Nothing left to select: the diff pane empties.
    discard(&mut h, "Staged · Modified · two.txt");
    assert_eq!(focus(&h.editor), None);
    assert!(h.editor.diff.is_none() && h.editor.selection.is_empty());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn lfs_preview_shows_both_extensions_and_logical_sizes_without_text_controls() {
    let mut h = Harness::new();
    let relative = "nested/meter.uasset";
    let root = h.editor.path.clone();
    let path = root.join(relative);
    fs::create_dir(root.join("nested")).unwrap();
    let pointer = |size| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {size}\n",
            "a".repeat(64)
        )
    };
    fs::write(&path, pointer(131651)).unwrap();
    command(&h.editor.git, &root, &["add", "--", relative]);
    fs::write(&path, pointer(140650)).unwrap();
    h.refresh();
    h.until(|editor| !editor.loading && editor.working_ready());
    h.click("Unstaged · Modified · nested/meter.uasset");
    h.until(|editor| editor.diff_current);
    let output = released(h.render(vec![]));
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(label) => Some(label.galley.text()),
            _ => None,
        })
        .collect();
    for label in ["LFS", ".uasset"] {
        assert_eq!(labels.iter().filter(|value| **value == label).count(), 2);
    }
    for (compact, bytes) in [("128", "131651"), ("137", "140650")] {
        let size = strings::format("BinarySizeCompact", &[compact, &text("BinaryKiB"), bytes]);
        assert!(labels.contains(&size.as_str()));
    }
    for key in [
        "DiffIgnoreWhitespace",
        "DiffWholeFile",
        "DiffSideBySide",
        "CommitRefresh",
    ] {
        assert!(!labels.contains(&text(key).as_str()));
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn text_diff_and_whole_file_stage_work_during_status_scans_and_shift_stages_whole_groups() {
    let mut h = Harness::new();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.editor.refresh(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    h.click("Unstaged · Modified · one.txt");
    h.until(|editor| editor.diff_current);
    assert!(h.editor.loading);
    let output = released(h.render(vec![]));
    let rows = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label)
            if label.galley.text().ends_with(" - base") || label.galley.text().ends_with(" + one") =>
        {
            Some((label.pos.x, shape.clip_rect.left()))
        }
        _ => None,
    }).collect::<Vec<_>>();
    let controls = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label) => Some(label.galley.text()),
        _ => None,
    }).any(|label| ["DiffIgnoreWhitespace", "DiffWholeFile", "DiffSideBySide", "DiffPreviousHunk", "DiffNextHunk"]
        .iter().any(|key| label == text(key)));
    assert_eq!(rows.len(), 2);
    assert!(!controls);
    for (x, left) in rows {
        assert!((0. ..=6.).contains(&(x - left)), "diff row was offset from its left edge");
    }
    release.send(()).unwrap();
    h.until(|editor| !editor.loading);

    // The settled diff starts under its header without Git headers.
    h.click("Unstaged · Modified · one.txt");
    h.until(|e| e.diff_current && !e.loading);
    let output = released(h.render(vec![]));
    let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label) => Some((label.galley.text().to_owned(), egui::Rect::from_min_size(label.pos, label.galley.size()))),
        _ => None,
    }).collect::<Vec<_>>();
    for header in ["diff --git", "index ", "--- a/", "+++ b/"] {
        assert!(!texts.iter().any(|(text, _)| text.contains(header)), "Git header {header:?} was painted: {texts:?}");
    }
    let hunk = texts.iter().find(|(text, _)| text.contains("@@ -1")).expect("hunk line").1;
    // The file name in the diff header bar, not the file-list row on the left.
    let title = texts.iter().filter(|(text, _)| text == "one.txt").map(|(_, rect)| *rect)
        .max_by(|a, b| a.left().total_cmp(&b.left())).expect("file name in the diff header bar");
    assert!(title.left() > 300., "header bar title sits over the diff: {title:?}");
    let gap = hunk.top() - title.bottom();
    assert!((0. ..=18. + 4.).contains(&gap), "first hunk line starts {gap} px under the header bar");
    let removed = texts.iter().find(|(text, _)| text.ends_with(" - base")).expect("removed line").1;
    let step = removed.top() - hunk.top();
    assert!((17. ..=18. + 6.).contains(&step), "rows are {step} px apart instead of one row height");

    // Each staging button's chevron offers the whole group to the mouse alone.
    h.click("Unstaged · Modified · one.txt");
    h.click(&text("CommitStageMenu"));
    h.click(&text("CommitStageAll"));
    h.until(|editor| editor.working_ready() && !editor.busy);
    assert_eq!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .group(Group::Staged)
            .len(),
        2
    );
    h.click(&text("CommitUnstageMenu"));
    h.click(&text("CommitUnstageAll"));
    h.until(|editor| editor.working_ready() && !editor.busy);
    let context = h.editor.context.as_ref().unwrap();
    assert!(context.group(Group::Staged).is_empty());
    assert_eq!(context.group(Group::Unstaged).len(), 2);
    // Shift stays a shortcut: it turns each staging button into its whole-group action.
    h.click("Unstaged · Modified · one.txt");
    let normal = h.point(&text("CommitStage"));
    h.modifiers = egui::Modifiers::SHIFT;
    assert_eq!(h.point(&text("CommitStageAll")), normal);
    let output = released(h.render(vec![]));
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    assert!(
        nodes
            .iter()
            .all(|(_, node)| !matches!(node.label(), Some("Stage" | "Unstage" | "Refresh")))
    );
    h.modifiers = egui::Modifiers::NONE;

    // Whole-file Stage remains available during an ordinary status refresh.
    h.until(|e| !e.loading && !e.busy && !e.refresh_pending);
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.editor.refresh(&h.ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(h.editor.loading);
    h.stage("one.txt");
    h.until(|e| !e.busy && e.current_context().is_some_and(|c| c.change(Group::Staged, "one.txt").is_some()));
    assert_eq!(h.git(&["show", ":one.txt"]), "one");
    release.send(()).unwrap();
    h.until(|e| !e.loading);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn previous_and_next_change_move_between_hunks() {
    let mut h = Harness::new();
    // Three hunks, each taller than the pane, so one header is on screen at a time.
    let lines = |changed: &[std::ops::RangeInclusive<usize>]| {
        (1..=300)
            .map(|n| if changed.iter().any(|r| r.contains(&n)) { format!("changed {n}\n") } else { format!("line {n}\n") })
            .collect::<String>()
    };
    fs::write(h.editor.path.join("long.txt"), lines(&[])).unwrap();
    h.git(&["add", "long.txt"]);
    h.git(&["commit", "-m", "long"]);
    fs::write(h.editor.path.join("long.txt"), lines(&[5..=60, 120..=175, 240..=295])).unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.current_context().is_some_and(|c| c.change(Group::Unstaged, "long.txt").is_some()));
    h.click("Unstaged · Modified · long.txt");
    h.until(|editor| editor.diff_current);
    // Which hunk headers are painted, by their old start line.
    let headers = |h: &mut Harness| {
        let output = released(h.render(vec![]));
        ["@@ -2,", "@@ -117,", "@@ -237,"]
            .map(|header| output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(label) if label.galley.text().contains(header))
            }))
    };
    let key = |h: &mut Harness, shift: bool| {
        let modifiers = if shift { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
        h.modifiers = modifiers;
        for pressed in [true, false] {
            h.render(vec![egui::Event::Key {
                key: egui::Key::F7,
                physical_key: Some(egui::Key::F7),
                pressed,
                repeat: false,
                modifiers,
            }])
            .drop_without_applying_deltas();
        }
        h.modifiers = egui::Modifiers::NONE;
        h.render(vec![]).drop_without_applying_deltas();
    };
    // The first header sits below the file's metadata rows yet counts as the current hunk.
    assert_eq!(headers(&mut h), [true, false, false]);
    key(&mut h, false);
    assert_eq!(headers(&mut h), [false, true, false], "F7 moves to the second hunk, not past it");
    h.click(&text("DiffNextHunk"));
    h.render(vec![]).drop_without_applying_deltas();
    assert_eq!(headers(&mut h), [false, false, true]);
    key(&mut h, true);
    assert_eq!(headers(&mut h), [false, true, false], "Shift+F7 returns to the previous hunk");
    h.click(&text("DiffPreviousHunk"));
    h.render(vec![]).drop_without_applying_deltas();
    assert_eq!(headers(&mut h), [true, false, false]);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shift_selects_a_file_range_window_focus_controls_its_color_and_select_all_takes_the_focused_list() {
    let mut h = Harness::new();
    for file in ["new.txt", "z-last.txt"] {
        fs::write(h.editor.path.join(file), b"untracked").unwrap();
    }
    h.refresh();
    h.until(|editor| !editor.loading);
    let one = "Unstaged · Modified · one.txt";
    let two = "Unstaged · Modified · two.txt";
    let new = "Untracked · new.txt";
    let last = "Untracked · z-last.txt";

    // Untracked files sort into the Unstaged list by path: new, one, two, z-last.
    h.click(one);
    h.modifiers.shift = true;
    h.click(last);
    assert_eq!(h.editor.selection.len(), 3);
    h.click(two);
    assert_eq!(h.editor.selection.len(), 2);

    h.modifiers.shift = false;
    h.modifiers.ctrl = true;
    h.click(new);
    h.modifiers.shift = true;
    h.click(last);
    assert_eq!(h.editor.selection.len(), 4);
    h.modifiers.shift = false;
    h.click(new);
    assert_eq!(h.editor.selection.len(), 3);
    assert!(!h.editor.selection.contains(&(Group::Untracked, "new.txt".into())));
    assert!(!h.editor.scheduler.has_accepted_work());

    h.modifiers = egui::Modifiers::NONE;
    let points = [h.point(one), h.point(two), h.point(last)];
    let palette = crate::workspace_style::Palette::for_mode(h.ctx.global_style().visuals.dark_mode);
    for focused in [true, false, true] {
        let output = released(h.render(vec![egui::Event::WindowFocused(focused)]));
        let expected = if focused {
            palette.active_selection
        } else if h.ctx.global_style().visuals.dark_mode {
            palette.selected
        } else {
            egui::Color32::from_gray(96)
        };
        let filled = points.map(|point| output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Rect(rect) if rect.rect.height() == 22.
                && rect.rect.contains(point) && rect.fill == expected)
        }));
        let labels = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text()),
            _ => None,
        }).collect::<Vec<_>>();
        let unstaged = labels.iter().filter(|&&label| label == "Unstaged (4)").count();
        let subgroup = labels.contains(&"Untracked (2)");
        let duplicate = labels.iter().any(|label| label.starts_with("Tracked files"));
        assert_eq!(filled, [true; 3], "window focus = {focused}");
        assert_eq!(unstaged, 1);
        assert!(!subgroup, "untracked files have no subheading of their own");
        assert!(!duplicate);
    }

    // Select All uses the whole focused file list.
    for file in ["new.txt", "z-last.txt"] {
        fs::remove_file(h.editor.path.join(file)).unwrap();
    }
    let untracked = "extra.txt";
    fs::write(h.editor.path.join(untracked), "untracked").unwrap();
    h.refresh();
    h.until(|editor| !editor.loading);
    h.click("Unstaged · Modified · one.txt");
    h.select_all();
    assert_eq!(h.editor.selection, BTreeSet::from([
        (Group::Unstaged, "one.txt".into()),
        (Group::Unstaged, "two.txt".into()),
        (Group::Untracked, untracked.into()),
    ]));

    h.git(&["add", "one.txt", "two.txt"]);
    h.refresh();
    h.until(|editor| !editor.loading);
    h.click("Staged · Modified · one.txt");
    h.select_all();
    assert_eq!(h.editor.selection, BTreeSet::from([
        (Group::Staged, "one.txt".into()),
        (Group::Staged, "two.txt".into()),
    ]));
    assert_eq!(h.editor.focused.as_ref().unwrap().path, "one.txt");
    assert!(!h.editor.scheduler.has_accepted_work());
}

/// The file rows painted, by their accessible labels.
fn file_rows(h: &mut Harness) -> Vec<String> {
    let out = released(h.render(vec![]));
    out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .filter(|label| ["Unstaged · ", "Staged · ", "Untracked · "].iter().any(|group| label.starts_with(group)))
        .collect()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stage_moves_the_row_before_git_runs_and_a_failed_stage_puts_it_back_with_its_error() {
    let mut h = Harness::new();
    // The held lane keeps Git from starting: whatever moves now is the display alone.
    let release = h.barrier();
    h.stage("one.txt");
    let shown = file_rows(&mut h);
    assert!(shown.iter().any(|l| l == "Staged · Modified · one.txt"), "{shown:?}");
    assert!(!shown.iter().any(|l| l == "Unstaged · Modified · one.txt"), "{shown:?}");
    assert_eq!(h.editor.focused.as_ref().map(|e| (e.group, e.path.as_str())), Some((Group::Unstaged, "two.txt")));
    assert!(h.editor.real_context().unwrap().change(Group::Unstaged, "one.txt").is_some());
    // Another process holds the index lock for longer than Shovel waits, so `git add` fails
    // and Local Changes names the lock.
    let lock = h.editor.path.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    release.send(()).unwrap();
    h.until(|e| !e.busy);
    let shown = file_rows(&mut h);
    assert!(shown.iter().any(|l| l == "Unstaged · Modified · one.txt"), "{shown:?}");
    assert!(!shown.iter().any(|l| l == "Staged · Modified · one.txt"), "{shown:?}");
    let message = strings::format("IndexLocked", &["\u{1}"]);
    let (before, after) = message.split_once('\u{1}').unwrap();
    let status = h.editor.status.clone().unwrap();
    assert!(status.starts_with(before) && status.ends_with(after) && status.contains(r".git\index.lock"), "{status}");
    // Activity records the failure without opening its failure window.
    assert_eq!(h.activity.failure_path(), None);
    assert!(h.editor.verified.is_none() && h.editor.optimistic.is_empty());
    fs::remove_file(lock).unwrap();
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn rapid_stage_and_unstage_clicks_on_moved_rows_end_exactly_as_git_status() {
    let mut h = Harness::new();
    fs::write(h.editor.path.join("new.txt"), "new\n").unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.change(Group::Untracked, "new.txt").is_some()));
    let release = h.barrier();
    // Every click lands while Git has not run yet; the unstages act on rows only the display has.
    h.stage("one.txt");
    h.click("Staged · Modified · one.txt");
    h.click(&text("CommitUnstage"));
    h.click("Untracked · new.txt");
    h.click(&text("CommitStage"));
    h.stage("two.txt");
    h.click("Staged · Modified · two.txt");
    h.click(&text("CommitUnstage"));
    h.stage("two.txt");
    let shown = file_rows(&mut h);
    for expected in ["Unstaged · Modified · one.txt", "Staged · Added · new.txt", "Staged · Modified · two.txt"] {
        assert!(shown.iter().any(|l| l == expected), "{expected}: {shown:?}");
    }
    release.send(()).unwrap();
    h.until(|e| !e.busy && !e.loading && !e.refresh_pending);
    assert!(h.editor.status.as_deref() != Some(&text("ActionFailedShort")), "{:?}", h.editor.status);
    let fresh = h.editor.git.working_copy(&h.editor.path, &Cancellation::default()).unwrap();
    let rows = |entries: &[Change]| entries.iter().map(|e| (e.group, e.path.clone(), e.code)).collect::<Vec<_>>();
    assert_eq!(rows(&h.editor.context.as_ref().unwrap().entries), rows(&fresh.entries));
    assert_eq!(rows(&fresh.entries), [
        (Group::Staged, "new.txt".into(), 'A'),
        (Group::Staged, "two.txt".into(), 'M'),
        (Group::Unstaged, "one.txt".into(), 'M'),
    ]);
    assert!(h.editor.verified.is_none());
}

/// Whether the next frame paints `label`.
fn painted(h: &mut Harness, label: &str) -> bool {
    released(h.render(vec![])).shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == label))
}

/// A button's state in the next frame: `None` when it is not drawn, else whether it is disabled.
fn button_state(h: &mut Harness, label: &str) -> Option<bool> {
    let out = released(h.render(vec![]));
    let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
    nodes.iter()
        .find(|(_, n)| n.label() == Some(label) && n.role() == egui::Role::Button && n.bounds().is_some())
        .map(|(_, n)| n.is_disabled())
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn staging_the_focused_file_keeps_its_diff_until_the_next_one_arrives() {
    let mut h = Harness::new();
    h.click("Unstaged · Modified · one.txt");
    h.until(|editor| editor.diff_current);
    let release = hold_index(&h);
    let staged = Instant::now();
    h.click(&text("CommitStage"));
    h.until(|e| e.path.join(".git/queue-entered").exists());
    // The focus moved on to two.txt, whose diff waits for the stage: one.txt's stays.
    assert_eq!(h.editor.focused.as_ref().map(|entry| entry.path.as_str()), Some("two.txt"));
    assert!(h.editor.diff.as_ref().is_some_and(|diff| diff.lines.iter().any(|line| line.text == "one")));
    assert!(!painted(&mut h, &text("DiffLoading")));
    assert!(!painted(&mut h, &text("CommitDiffPrevious")) || staged.elapsed() >= crate::recovery_ui::CHECKING_DELAY);
    drop(release);
    h.until(|e| !e.has_working_queue() && e.diff_current);
    assert!(h.editor.diff.as_ref().is_some_and(|diff| diff.lines.iter().any(|line| line.text == "two")));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_stage_during_a_paused_merge_keeps_continue_drawn_and_still_refuses_it() {
    let mut h = Harness::new();
    h.git(&["switch", "-c", "side"]);
    fs::write(h.editor.path.join("side"), "side\n").unwrap();
    h.git(&["add", "side"]);
    h.git(&["commit", "-m", "side"]);
    h.git(&["switch", "main"]);
    h.git(&["merge", "--no-ff", "--no-commit", "side"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.context.as_ref().unwrap().repository.operations == ["merge"]);
    let label = crate::recovery_ui::continue_label(shovel_core::recovery::Kind::Merge);
    let checking = text("RecoveryStatusChecking");
    assert_eq!(button_state(&mut h, &label), Some(false));

    let release = hold_index(&h);
    let staged = Instant::now();
    h.stage("one.txt");
    h.until(|e| e.path.join(".git/queue-entered").exists());
    // Drawn but disabled while Local Changes is read again, and Continue is refused.
    assert_eq!(button_state(&mut h, &label), Some(true));
    assert!(!painted(&mut h, &checking) || staged.elapsed() >= crate::recovery_ui::CHECKING_DELAY);
    h.editor.request_primary_action(false, &h.ctx);
    assert!(h.editor.take_continue_request().is_none());
    // A longer wait shows the checking text beside the button, which stays.
    thread::sleep(crate::recovery_ui::CHECKING_DELAY);
    assert!(painted(&mut h, &checking));
    assert_eq!(button_state(&mut h, &label), Some(true));
    drop(release);
    h.until(|e| !e.has_working_queue() && !e.loading && !e.refresh_pending);
    assert_eq!(button_state(&mut h, &label), Some(false));
    assert!(!painted(&mut h, &checking));
}
