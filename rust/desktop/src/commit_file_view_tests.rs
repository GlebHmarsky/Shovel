//! Local Changes view modes and the path filter on a disposable repository: tree folders,
//! the combined list, filtering and the remembered mode. Row models without Git are
//! tested in `commit_file_tree_tests`.
use super::*;
use egui::accesskit::{Node, Toggled};

fn nodes(h: &mut Harness) -> Vec<Node> {
    let out = released(h.render(vec![]));
    out.platform_output.accesskit_update.unwrap().nodes.into_iter().map(|(_, node)| node).collect()
}
fn labels(h: &mut Harness) -> Vec<String> {
    nodes(h).iter().filter_map(|node| node.label().or(node.value()).map(str::to_owned)).collect()
}
fn node(h: &mut Harness, label: &str) -> Node {
    let all = nodes(h);
    let found = all.iter().find(|node| node.label() == Some(label) && node.bounds().is_some()).cloned();
    found.unwrap_or_else(|| panic!("missing {label}: {:?}", all.iter().filter_map(|n| n.label()).collect::<Vec<_>>()))
}
fn press(h: &mut Harness, at: egui::Pos2, times: usize) {
    h.render(vec![egui::Event::PointerMoved(at)]).drop_without_applying_deltas();
    for _ in 0..times {
        for pressed in [true, false] {
            h.render(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: h.modifiers }])
                .drop_without_applying_deltas();
        }
    }
}
fn center(node: &Node) -> egui::Pos2 {
    let r = node.bounds().unwrap();
    egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32)
}
fn tap(h: &mut Harness, key: egui::Key) {
    for pressed in [true, false] {
        h.render(vec![egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: h.modifiers }])
            .drop_without_applying_deltas();
    }
}
fn staged(h: &Harness) -> String {
    h.git(&["diff", "--cached", "--name-only"])
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn tree_folders_stage_and_unstage_as_one_and_follow_arrow_keys() {
    let mut h = Harness::new();
    fs::create_dir_all(h.editor.path.join("src/app")).unwrap();
    for file in ["src/app/a.txt", "src/app/b.txt", "src/lib.txt"] {
        fs::write(h.editor.path.join(file), "new\n").unwrap();
    }
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.group(Group::Untracked).len() == 3));

    // The menu switches to Tree and reports it for the workspace to save.
    let menu = node(&mut h, &strings::format("CommitViewMenu", &[&text("CommitViewList")]));
    press(&mut h, center(&menu), 1);
    let tree = node(&mut h, &text("CommitViewTree"));
    press(&mut h, center(&tree), 1);
    assert_eq!(h.editor.take_file_view_change(), Some("Tree"));
    assert_eq!(h.editor.take_file_view_change(), None);
    let mut settings = shovel_core::settings::Settings::default();
    settings.set(shovel_core::settings::COMMIT_FILE_VIEW, serde_json::json!("Tree"));
    let mut reopened = Editor::new(h.editor.path.clone(), h.editor.git.clone(), Scheduler::default(), h.editor.store.clone());
    reopened.apply_preferences(&settings);
    assert_eq!(reopened.file_view.mode, file_tree::ViewMode::Tree);

    // One click selects the folder's files; Stage takes them in one operation.
    let folder = node(&mut h, "Unstaged · Folder · src (3 files)");
    assert_eq!(folder.role(), egui::Role::TreeItem);
    assert_eq!(folder.is_expanded(), Some(true));
    assert_eq!((folder.is_selected(), folder.toggled()), (Some(false), None), "a tree row reports selection, not a toggle");
    press(&mut h, center(&folder), 1);
    assert_eq!(h.editor.selection.len(), 3);
    assert_eq!(node(&mut h, "Unstaged · Folder · src (3 files)").is_selected(), Some(true));
    h.click(&text("CommitStage"));
    h.until(|e| !e.action_busy() && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 3));
    assert_eq!(staged(&h), "src/app/a.txt\nsrc/app/b.txt\nsrc/lib.txt");
    // A double-click on the staged folder unstages all of it.
    let folder = node(&mut h, "Staged · Folder · src (3 files)");
    press(&mut h, center(&folder), 2);
    h.until(|e| !e.action_busy() && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).is_empty()));
    assert_eq!(staged(&h), "");

    // Rows: src, app, a, b, lib, one, two. Arrows move the selection and fold folders.
    let folder = node(&mut h, "Unstaged · Folder · src (3 files)");
    press(&mut h, center(&folder), 1);
    tap(&mut h, egui::Key::ArrowDown);
    assert_eq!(h.editor.selection.len(), 2, "Down selects the app folder");
    tap(&mut h, egui::Key::ArrowLeft);
    assert_eq!(node(&mut h, "Unstaged · Folder · src/app (2 files)").is_expanded(), Some(false));
    assert!(!labels(&mut h).iter().any(|label| label.ends_with("· src/app/a.txt")));
    tap(&mut h, egui::Key::ArrowLeft);
    assert_eq!(h.editor.selection.len(), 3, "Left on a closed folder selects its parent");
    tap(&mut h, egui::Key::ArrowRight);
    tap(&mut h, egui::Key::ArrowRight);
    assert_eq!(node(&mut h, "Unstaged · Folder · src/app (2 files)").is_expanded(), Some(true));
    tap(&mut h, egui::Key::ArrowDown);
    assert_eq!(h.editor.selection, BTreeSet::from([(Group::Untracked, "src/app/a.txt".into())]));
    h.modifiers.shift = true;
    tap(&mut h, egui::Key::ArrowDown);
    h.modifiers.shift = false;
    assert_eq!(h.editor.selection.len(), 2, "Shift+Down extends the selection");
    // Collapse state survives a refresh.
    let folder = node(&mut h, "Unstaged · Folder · src/app (2 files)");
    press(&mut h, egui::pos2(folder.bounds().unwrap().x0 as f32 + 24., center(&folder).y), 1);
    h.refresh();
    h.until(|e| !e.loading);
    assert_eq!(node(&mut h, "Unstaged · Folder · src/app (2 files)").is_expanded(), Some(false));
    assert!(!h.editor.scheduler.has_accepted_work());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn combined_list_marks_each_paths_staged_state_and_stages_from_its_check_box() {
    let mut h = Harness::new();
    h.git(&["add", "one.txt"]);
    fs::write(h.editor.path.join("one.txt"), "one again\n").unwrap();
    fs::write(h.editor.path.join("other.txt"), "other\n").unwrap();
    h.git(&["add", "other.txt"]);
    h.editor.file_view.mode = file_tree::ViewMode::Combined;
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 2));
    let all = labels(&mut h);
    assert!(all.contains(&"Changes (3)".into()), "{all:?}");
    for (label, state) in [
        ("Partially staged · Modified · one.txt", Toggled::Mixed),
        ("Unstaged · Modified · two.txt", Toggled::False),
        ("Staged · Modified · other.txt", Toggled::True),
    ] {
        assert_eq!(node(&mut h, label).toggled(), Some(state), "{label}");
    }
    // The check box stages its row alone; the selection stays as it was.
    let two = node(&mut h, "Unstaged · Modified · two.txt");
    press(&mut h, egui::pos2(two.bounds().unwrap().x0 as f32 + 11., center(&two).y), 1);
    h.until(|e| !e.action_busy() && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 3));
    assert!(h.editor.selection.is_empty());
    assert_eq!(node(&mut h, "Staged · Modified · two.txt").toggled(), Some(Toggled::True));
    // Selecting the partly staged row takes both sides, so Unstage applies to it.
    h.click("Partially staged · Modified · one.txt");
    assert_eq!(h.editor.selection.len(), 2);
    h.click(&text("CommitUnstage"));
    h.until(|e| !e.action_busy() && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 2));
    assert_eq!(staged(&h), "other.txt\ntwo.txt");
    assert_eq!(node(&mut h, "Unstaged · Modified · one.txt").toggled(), Some(Toggled::False));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn filter_counts_matches_drops_hidden_files_from_selection_and_clears_on_escape() {
    crate::header_status::REDUCED_MOTION.with(|reduced| reduced.set(Some(true)));
    let mut h = Harness::new();
    fs::write(h.editor.path.join("new.txt"), "new\n").unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.group(Group::Untracked).len() == 1));
    h.click("Unstaged · Modified · one.txt");
    h.modifiers.ctrl = true;
    h.click("Unstaged · Modified · two.txt");
    h.modifiers.ctrl = false;
    assert_eq!(h.editor.selection.len(), 2);
    let header = |h: &mut Harness| {
        let out = released(h.render(vec![]));
        out.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("Unstaged (") => Some(text.pos.y),
            _ => None,
        }).unwrap()
    };
    h.click(&text("CommitFilterOpen"));
    let before = header(&mut h);

    let field = node(&mut h, &text("CommitFilterName"));
    assert_eq!(field.role(), egui::Role::TextInput);
    press(&mut h, center(&field), 1);
    h.render(vec![egui::Event::Text("ONE".into())]).drop_without_applying_deltas();
    let all = labels(&mut h);
    assert!(all.contains(&"Unstaged (1 of 3)".into()), "{all:?}");
    assert!(!all.iter().any(|label| label.ends_with("· two.txt")), "{all:?}");
    assert_eq!(h.editor.selection, BTreeSet::from([(Group::Unstaged, "one.txt".into())]), "hidden files leave the selection");
    assert_eq!(header(&mut h), before, "the header keeps its height");
    // Shift+Stage All takes only the files the filter shows.
    h.modifiers.shift = true;
    h.click(&text("CommitStageAll"));
    h.modifiers.shift = false;
    h.until(|e| !e.action_busy() && e.context.as_ref().is_some_and(|c| c.group(Group::Staged).len() == 1));
    assert_eq!(staged(&h), "one.txt");
    assert!(labels(&mut h).contains(&"Staged (1 of 1)".into()));

    // Esc in the box clears it and leaves the window open.
    let field = node(&mut h, &text("CommitFilterName"));
    press(&mut h, center(&field), 1);
    tap(&mut h, egui::Key::Escape);
    assert!(h.editor.file_view.filter.is_empty());
    assert!(h.editor.open);
    let all = labels(&mut h);
    assert!(all.contains(&"Unstaged (2)".into()) && all.contains(&"Staged (1)".into()), "{all:?}");
}

/// The bar starts compact with a magnifier; the magnifier or Ctrl+F opens the field with
/// focus, Esc or leaving it empty folds it, and a typed filter keeps it open.
#[test]
fn filter_bar_opens_from_the_magnifier_or_ctrl_f_and_folds_when_left_empty() {
    crate::header_status::REDUCED_MOTION.with(|reduced| reduced.set(Some(true)));
    let mut h = Harness::new();
    let header = |h: &mut Harness| {
        let out = released(h.render(vec![]));
        out.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("Unstaged (") => Some(text.pos.y),
            _ => None,
        }).unwrap()
    };
    let field_shown = |h: &mut Harness| labels(h).contains(&text("CommitFilterName"));
    let compact = header(&mut h);
    assert!(!field_shown(&mut h), "no field by default");
    h.click(&text("CommitFilterOpen"));
    assert!(field_shown(&mut h) && h.editor.file_view.search_focused, "the magnifier opens and focuses the field");
    assert_eq!(header(&mut h) - compact, file_filter::BAR_HEIGHT - file_filter::COMPACT_HEIGHT);
    tap(&mut h, egui::Key::Escape);
    assert!(!field_shown(&mut h) && h.editor.open, "Esc folds the field and keeps the window");
    assert_eq!(header(&mut h), compact);

    h.modifiers.ctrl = true;
    tap(&mut h, egui::Key::F);
    h.modifiers.ctrl = false;
    assert!(field_shown(&mut h) && h.editor.file_view.search_focused, "Ctrl+F opens and focuses the field");
    h.render(vec![egui::Event::Text("one".into())]).drop_without_applying_deltas();
    h.click("Unstaged · Modified · one.txt");
    assert!(field_shown(&mut h) && !h.editor.file_view.search_focused, "a typed filter keeps the field");
    h.click(&text("CommitFilterClear"));
    assert!(field_shown(&mut h) && h.editor.file_view.filter.is_empty() && h.editor.file_view.search_focused, "Clear keeps the field focused");
    h.click("Unstaged · Modified · two.txt");
    assert!(!field_shown(&mut h), "leaving the empty field folds it");

    // The small mode button lists each mode, the current one selected.
    h.click(&strings::format("CommitViewMenu", &[&text("CommitViewList")]));
    assert_eq!(node(&mut h, &text("CommitViewList")).toggled(), Some(Toggled::True));
    assert_eq!(node(&mut h, &text("CommitViewCombined")).toggled(), Some(Toggled::False));
    let combined = node(&mut h, &text("CommitViewCombined"));
    press(&mut h, center(&combined), 1);
    assert_eq!(h.editor.take_file_view_change(), Some("Combined"));
    assert!(labels(&mut h).iter().any(|label| label.starts_with("Changes (")));
}

#[test]
fn staged_header_drags_the_split_within_limits_and_saves_it() {
    let mut h = Harness::new();
    // A point in the Staged header between its title and the Unstage button.
    let header = |h: &mut Harness| {
        let unstage = node(h, &text("CommitUnstage"));
        egui::pos2(unstage.bounds().unwrap().x0 as f32 - 40., center(&unstage).y)
    };
    let drag = |h: &mut Harness, from: egui::Pos2, by: f32| {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        h.render(vec![egui::Event::PointerMoved(from)]).drop_without_applying_deltas();
        h.render(vec![button(from, true)]).drop_without_applying_deltas();
        for step in 1..=2 {
            h.render(vec![egui::Event::PointerMoved(from + egui::vec2(0., by * step as f32 / 2.))]).drop_without_applying_deltas();
        }
        h.render(vec![button(from + egui::vec2(0., by), false)]).drop_without_applying_deltas();
    };
    let start = header(&mut h);
    assert_eq!(h.editor.unstaged_share, 0.5);
    // The header follows the pointer, so the Unstaged list grows by the distance dragged.
    drag(&mut h, start, 40.);
    let moved = header(&mut h);
    assert!((moved.y - start.y - 40.).abs() < 0.5, "{start:?} -> {moved:?}");
    let lists = 40. / (h.editor.unstaged_share - 0.5);
    // Far past either end, both lists keep their minimum height.
    drag(&mut h, moved, 5000.);
    assert!((h.editor.unstaged_share * lists - (lists - file_list::MIN_LIST_HEIGHT)).abs() < 0.5, "{}", h.editor.unstaged_share);
    let bottom = header(&mut h);
    drag(&mut h, bottom, -5000.);
    let share = h.editor.unstaged_share;
    assert!((share * lists - file_list::MIN_LIST_HEIGHT).abs() < 0.5, "{share}");
    let mut settings = shovel_core::settings::Settings::default();
    h.editor.save_layout(&mut settings);
    let mut reopened = Editor::new(h.editor.path.clone(), h.editor.git.clone(), Scheduler::default(), h.editor.store.clone());
    reopened.restore_layout(&settings);
    assert_eq!(reopened.unstaged_share, share);
}
