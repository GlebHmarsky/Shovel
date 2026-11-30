//! Local Changes view: message fields, splitter, diff cards, hunks, LFS and file selection.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_message_fields_accept_pointer_input_and_ctrl_enter_commits_without_an_upstream() {
    let mut h = Harness::new();
    h.stage("one.txt");
    h.until(|e| !e.action_busy());
    let legacy_subject = "S".repeat(82);
    h.editor.draft.subject = legacy_subject.clone();
    let out = h.render(vec![]);
    assert_eq!(h.editor.draft.subject, legacy_subject);
    assert!(out.shapes.iter().any(
        |shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-10")
    ));
    let tree = out.platform_output.accesskit_update.as_ref().unwrap();
    let bounds = |role| {
        tree.nodes
            .iter()
            .find_map(|(_, node)| (node.role() == role).then(|| node.bounds()).flatten())
            .unwrap()
    };
    let subject = bounds(egui::Role::TextInput);
    let description = bounds(egui::Role::MultilineTextInput);
    let amend = bounds(egui::Role::CheckBox);
    assert!(subject.y1 <= description.y0 && description.y1 <= amend.y0);
    let point = egui::pos2(
        (subject.x0 + 15.) as f32,
        ((subject.y0 + subject.y1) / 2.) as f32,
    );
    out.drop_without_applying_deltas();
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
    let out = h.render(vec![egui::Event::Text("S".repeat(82))]);
    assert_eq!(h.editor.draft.subject, "S".repeat(72));
    assert!(
        out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "0"))
    );
    out.drop_without_applying_deltas();
    h.select_all();
    h.render(vec![egui::Event::Paste("é".repeat(90))])
        .drop_without_applying_deltas();
    let title = "é".repeat(72);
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
    let out = h.render(vec![egui::Event::Text(first_line.clone())]);
    assert!(
        !out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "-21"))
    );
    out.drop_without_applying_deltas();
    let out = h.render(vec![egui::Event::Paste("\nTail".into())]);
    assert!(
        !out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Text(s) if s.galley.text() == "68"))
    );
    out.drop_without_applying_deltas();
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
    let frame = h.render(vec![]);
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
    frame.drop_without_applying_deltas();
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
fn inline_file_splitter_ends_at_the_fixed_commit_editor() {
    let mut h = Harness::new();
    h.editor.inline = true;
    for (size, zoom) in [(egui::vec2(1100., 680.), 1.), (egui::vec2(650., 310.), 2.)] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_zoom_factor(zoom);
        let render = |h: &mut Harness, events| {
            let mut output = ctx.run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            }, |ui| {
                h.editor.show_inline(ui, true);
            });
            output.textures_delta.clear();
            output
        };
        render(&mut h, vec![]).drop_without_applying_deltas();
        let output = render(&mut h, vec![]);
        // The editor is sized to its content: the Commit button ends within normal padding of its bottom.
        let editor = h.editor.message_height;
        assert!((100. ..200.).contains(&editor), "commit editor is {editor} px tall");
        let commit = output.platform_output.accesskit_update.as_ref().unwrap().nodes.iter()
            .find(|(_, node)| node.label() == Some(text("Commit").as_str()) && node.role() == egui::Role::Button)
            .and_then(|(_, node)| node.bounds()).expect("Commit button");
        let gap = size.y - commit.y1 as f32;
        assert!((0. ..=16.).contains(&gap), "{gap} px of empty space under the Commit button");
        let nodes = &output.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let mut splitters = nodes.iter().filter(|(_, node)| node.role() == egui::Role::Splitter);
        let bounds = splitters.next().unwrap().1.bounds().unwrap();
        assert!(splitters.next().is_none());
        let x = ((bounds.x0 + bounds.x1) / 2.) as f32;
        output.drop_without_applying_deltas();
        let mut render_at = |y| render(&mut h, vec![egui::Event::PointerMoved(egui::pos2(x, y))]);
        let boundary = size.y - editor;
        let above = render_at(boundary - 12.);
        assert_eq!(above.platform_output.cursor_icon, egui::CursorIcon::ResizeHorizontal);
        assert!(above.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::LineSegment { points, .. } if
                (points[0].x - x).abs() < 3. && points[0].x == points[1].x
                && points[1].y.min(shape.clip_rect.bottom()) <= boundary + 1.
                && points[1].y.min(shape.clip_rect.bottom()) >= boundary - 1.
        )));
        above.drop_without_applying_deltas();
        let below = render_at(boundary + 12.);
        assert_ne!(below.platform_output.cursor_icon, egui::CursorIcon::ResizeHorizontal);
        below.drop_without_applying_deltas();
        assert!(boundary > 0.);
    }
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

    let out = h.render(vec![]);
    let added_markers = out
        .shapes
        .iter()
        .filter(|shape| {
            matches!(&shape.shape,
                egui::Shape::Text(label) if label.galley.text() == "+"
            )
        })
        .count();
    assert_eq!(added_markers, 2);
    out.drop_without_applying_deltas();

    for (row, tiles) in [
        ("Untracked · new.uasset", 1),
        ("Unstaged · Modified · existing.uasset", 2),
    ] {
        h.click(row);
        h.until(|editor| editor.diff_current);
        let out = h.render(vec![]);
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
        out.drop_without_applying_deltas();
    }
    h.click("Staged · Added · new.cpp");
    h.until(|editor| editor.diff_current);
    let out = h.render(vec![]);
    assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(label) if label.galley.text().ends_with("+ return 42;")
    )));
    out.drop_without_applying_deltas();
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn diff_remains_visible_during_selection_refresh_and_after_the_file_becomes_clean() {
    let mut h = Harness::new();
    h.click("Unstaged · Modified · one.txt");
    h.until(|editor| editor.diff_current);
    let assert_visible = |h: &mut Harness, line: &str| {
        let output = h.render(vec![]);
        let expected = format!(" + {line}");
        let y = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(label) if label.galley.text().ends_with(&expected) => {
                Some(label.visual_bounding_rect().top())
            }
            _ => None,
        }).unwrap_or_else(|| panic!("missing diff line {line}"));
        output.drop_without_applying_deltas();
        y
    };
    let before_selection = assert_visible(&mut h, "one");
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.click("Unstaged · Modified · two.txt");
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!h.editor.diff_current);
    assert_eq!(assert_visible(&mut h, "one"), before_selection);
    release.send(()).unwrap();
    h.until(|editor| editor.diff_current);
    let before_refresh = assert_visible(&mut h, "two");

    fs::write(h.editor.path.join("two.txt"), "updated\n").unwrap();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.refresh();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(assert_visible(&mut h, "two"), before_refresh);
    release.send(()).unwrap();
    h.until(|editor| editor.diff_current && editor.diff.as_ref().is_some_and(|diff| {
        diff.lines.iter().any(|line| line.text == "updated")
    }));
    assert_visible(&mut h, "updated");

    fs::write(h.editor.path.join("two.txt"), "base\n").unwrap();
    h.refresh();
    h.until(|editor| editor.focused.is_none() && !editor.loading);
    assert!(!h.editor.diff_current);
    assert_visible(&mut h, "updated");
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
    let output = h.render(vec![]);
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
    output.drop_without_applying_deltas();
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
    let output = h.render(vec![]);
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
    output.drop_without_applying_deltas();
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
    let output = h.render(vec![]);
    let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(label) => Some((label.galley.text().to_owned(), egui::Rect::from_min_size(label.pos, label.galley.size()))),
        _ => None,
    }).collect::<Vec<_>>();
    output.drop_without_applying_deltas();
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

    // Shift replaces each staging button and operates on the whole group.
    h.click("Unstaged · Modified · one.txt");
    let normal = h.point(&text("CommitStage"));
    h.modifiers = egui::Modifiers::SHIFT;
    assert_eq!(h.point(&text("CommitStageAll")), normal);
    let output = h.render(vec![]);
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
    output.drop_without_applying_deltas();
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
    h.click(&text("CommitUnstageAll"));
    h.until(|editor| editor.working_ready() && !editor.busy);
    let context = h.editor.context.as_ref().unwrap();
    assert!(context.group(Group::Staged).is_empty());
    assert_eq!(context.group(Group::Unstaged).len(), 2);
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
        let output = h.render(vec![]);
        let found = ["@@ -2,", "@@ -117,", "@@ -237,"]
            .map(|header| output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(label) if label.galley.text().contains(header))
            }));
        output.drop_without_applying_deltas();
        found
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
        let output = h.render(vec![egui::Event::WindowFocused(focused)]);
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
        output.drop_without_applying_deltas();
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
