//! Row models without Git: tree building, merging, sorting, filtering and collapse.
use super::*;

fn change(group: Group, path: &str) -> Change {
    Change {
        group,
        path: path.into(),
        original: None,
        code: if group == Group::Untracked { '?' } else { 'M' },
        submodule: String::new(),
        head_object: String::new(),
        index_object: String::new(),
        head_mode: String::new(),
        index_mode: String::new(),
        worktree_mode: String::new(),
    }
}

/// Snapshot order: by group, then path.
fn snapshot(rows: &[(Group, &str)]) -> Vec<Change> {
    let mut entries = rows.iter().map(|(group, path)| change(*group, path)).collect::<Vec<_>>();
    entries.sort_by(|a, b| (a.group, &a.path).cmp(&(b.group, &b.path)));
    entries
}

/// What each visible row shows, indented by depth: `>` a collapsed folder, `v` an open one.
fn lines(entries: &[Change], model: &PaneModel) -> Vec<String> {
    model.rows.iter().map(|row| {
        let indent = "  ".repeat(row.depth().into());
        match *row {
            Row::Heading(group, count) => format!("# {group:?} {count}"),
            Row::File { entry, partner, .. } => format!(
                "{indent}{}{}",
                file_name(&entries[entry].path),
                partner.map_or(String::new(), |p| format!(" +{:?}", entries[p].group)),
            ),
            Row::Folder { folder, expanded, .. } => {
                format!("{indent}{} {}", if expanded { 'v' } else { '>' }, model.folders[folder].label)
            }
        }
    }).collect()
}

#[test]
fn tree_merges_single_folder_chains_sorts_folders_first_and_collapses_by_path() {
    let entries = snapshot(&[
        (Group::Conflicted, "src/clash.rs"),
        (Group::Unstaged, "Content/MLW/Characters/Apparel/Female/coat.uasset"),
        (Group::Unstaged, "Content/MLW/Characters/Apparel/Female/Boots.uasset"),
        (Group::Untracked, "b.txt"),
        (Group::Unstaged, "A.txt"),
        (Group::Unstaged, "src/lib.rs"),
        (Group::Untracked, "src/zeta/new.rs"),
        (Group::Untracked, "src/Alpha/new.rs"),
        (Group::Untracked, "src/Alpha/old.rs"),
        (Group::Staged, "src/lib.rs"),
    ]);
    let mut panes = build(&entries, ViewMode::Tree, &|_| true);
    let unstaged = &mut panes[0];
    assert_eq!((unstaged.total, unstaged.shown), (9, 9));
    assert_eq!(lines(&entries, unstaged), [
        "# Conflicted 1",
        "v src",
        "  clash.rs",
        "v Content/MLW/Characters/Apparel/Female",
        "  Boots.uasset",
        "  coat.uasset",
        "v src",
        "  v Alpha",
        "    new.rs",
        "    old.rs",
        "  v zeta",
        "    new.rs",
        "  lib.rs",
        "A.txt",
        "b.txt",
    ]);
    // The folder row stands for every file under it, in display order.
    let src = unstaged.rows[6];
    let names = unstaged.entries(src).map(|e| entries[e].path.as_str()).collect::<Vec<_>>();
    assert_eq!(names, ["src/Alpha/new.rs", "src/Alpha/old.rs", "src/zeta/new.rs", "src/lib.rs"]);
    assert_eq!(unstaged.parent(8), Some(7));
    assert_eq!(unstaged.parent(7), Some(6));
    assert_eq!(unstaged.parent(13), None);

    // Collapsing is by section and path, so the conflicted `src` stays open.
    unstaged.flatten(&|section, path| section == 1 && path == "src");
    assert_eq!(lines(&entries, unstaged)[6..], ["> src", "A.txt", "b.txt"]);
    let hidden = entries.iter().position(|e| e.path == "src/zeta/new.rs").unwrap();
    assert_eq!(unstaged.position(hidden), Some(6), "a hidden file maps to its collapsed folder");
    assert_eq!(unstaged.files().count(), 9);

    // The filter keeps matching files with their ancestor folders.
    let panes = build(&entries, ViewMode::Tree, &|e| entries[e].path.to_lowercase().contains("alpha/n"));
    assert_eq!((panes[0].total, panes[0].shown), (9, 1));
    assert_eq!(lines(&entries, &panes[0]), ["v src/Alpha", "  new.rs"]);
    assert_eq!(lines(&entries, &panes[1]), Vec::<String>::new());
}

#[test]
fn combined_list_pairs_staged_and_working_sides_by_path() {
    let entries = snapshot(&[
        (Group::Conflicted, "clash.txt"),
        (Group::Staged, "both.txt"),
        (Group::Unstaged, "both.txt"),
        (Group::Staged, "index.txt"),
        (Group::Untracked, "new.txt"),
    ]);
    let panes = build(&entries, ViewMode::Combined, &|_| true);
    assert_eq!(panes.len(), 1);
    assert_eq!((panes[0].total, panes[0].shown), (4, 4));
    assert_eq!(lines(&entries, &panes[0]), [
        "# Conflicted 1",
        "clash.txt",
        "both.txt +Staged",
        "index.txt",
        "new.txt",
    ]);
    let list = build(&entries, ViewMode::List, &|_| true);
    assert_eq!(lines(&entries, &list[0]), ["# Conflicted 1", "clash.txt", "both.txt", "new.txt"]);
    assert_eq!(lines(&entries, &list[1]), ["both.txt", "index.txt"]);
}

#[test]
fn twenty_thousand_files_build_filter_and_flatten_quickly() {
    let mut rows = Vec::new();
    for index in 0..20_000 {
        let path = format!("Content/Area{:02}/Set{:03}/asset-{index:05}.uasset", index % 40, index % 400);
        rows.push((if index % 3 == 0 { Group::Staged } else { Group::Unstaged }, path));
    }
    let rows = rows.iter().map(|(g, p)| (*g, p.as_str())).collect::<Vec<_>>();
    let entries = snapshot(&rows);
    let lowered = entries.iter().map(|e| e.path.to_lowercase()).collect::<Vec<_>>();
    let started = std::time::Instant::now();
    let mut panes = build(&entries, ViewMode::Tree, &|_| true);
    let filtered = build(&entries, ViewMode::Tree, &|e| lowered[e].contains("set007/"));
    for _ in 0..10 {
        panes[0].flatten(&|_, path| path.ends_with("0"));
    }
    let combined = build(&entries, ViewMode::Combined, &|_| true);
    // A hang guard, not a benchmark: debug builds take a fraction of this.
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    assert_eq!(panes[0].files().count() + panes[1].files().count(), 20_000);
    assert_eq!(combined[0].shown, 20_000);
    // Content holds only Area folders, so it merges with none of them: 40 children.
    assert_eq!(panes[0].folders[0].label, "Content");
    // Set007 holds 50 files, 34 unstaged: one merged folder row and its files.
    assert_eq!((filtered[0].shown + filtered[1].shown, filtered[0].rows.len()), (50, 35));
}
