use super::*;
use shovel_core::stashes::{Action, Target};
use std::time::Duration;

fn reference(name: &str, hash: &str) -> Reference {
    Reference { name: name.into(), hash: hash.into(), upstream: None, date: 1 }
}

/// A rename of the current branch and a stash drop show at once in the sidebar, the header
/// and History labels; a success stays drawn until a read started after it is published,
/// and a failure drops what it drew at once.
#[test]
fn rename_and_stash_drop_show_at_once_until_a_later_read_or_a_failure() {
    let worktree = Path::new("C:/repo");
    let (a, s0, s1) = ("a".repeat(40), "0".repeat(40), "1".repeat(40));
    let real = vec![
        reference("refs/heads/main", &a),
        reference("stash@{0}", &s0),
        reference("stash@{1}", &s1),
    ];
    let drop = |hash: &str| Change::stash(&Action::Drop(Target { hash: hash.into(), selector: "stash@{0}".into(), list_stamp: None }));
    let mut store = Store::default();
    let before = Instant::now();
    store.begin(1, worktree, Change::Rename { from: "refs/heads/main".into(), to: "refs/heads/trunk".into() });
    store.begin(2, worktree, drop(&s0).unwrap());
    store.begin(3, worktree, Change::stash(&Action::Create { message: String::new(), include_untracked: false }).unwrap());

    let overlay = store.overlay(worktree, Some(before));
    let drawn = overlay.references(&real);
    let names: Vec<_> = drawn.references.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["refs/heads/trunk", "stash@{pending 3}", "stash@{1}"]);
    assert_eq!(drawn.note("refs/heads/trunk"), Some("RefRenaming"));
    assert_eq!(drawn.note("stash@{pending 3}"), Some("RefStashing"));
    assert_eq!(drawn.note("stash@{1}"), None, "real entries keep their menus");
    assert_eq!(overlay.branch(Some("main")).as_deref(), Some("trunk"), "the header follows the rename");
    assert!(store.overlay(Path::new("C:/other"), None).is_empty(), "only the repository it runs in");

    // History: the label moves to the new name and the dropped stash's label leaves.
    let mut rows = shovel_core::history_index::HistoryIndex::from_commits(
        &[shovel_core::git::Commit {
            hash: a.clone(),
            parents: vec![],
            author: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            authored: "2026-12-05T10:00:00+00:00".parse().unwrap(),
            committer: "Fixture".into(),
            committer_email: "fixture@example.invalid".into(),
            committed: "2026-12-05T10:00:00+00:00".parse().unwrap(),
            message: "base".into(),
        }],
        &real,
    )
    .unwrap()
    .entries(0..1);
    rows[0].references.push(reference("stash@{0}", &s0));
    let shown = overlay.entries(&rows);
    let labels: Vec<_> = shown[0].references.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(labels, ["refs/heads/trunk"]);

    // The rename succeeded: a read already running shows it drawn, a later one settles it.
    store.finish(1, true);
    std::thread::sleep(Duration::from_millis(2));
    assert_eq!(store.overlay(worktree, Some(before)).branch(Some("main")).as_deref(), Some("trunk"));
    let later = Instant::now();
    assert_eq!(store.overlay(worktree, Some(later)).branch(Some("main")).as_deref(), Some("main"));
    // The drop failed: its entry comes back at once.
    store.finish(2, false);
    let names: Vec<_> = store.overlay(worktree, Some(later)).references(&real).references.into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["refs/heads/main", "stash@{pending 3}", "stash@{0}", "stash@{1}"]);
}
