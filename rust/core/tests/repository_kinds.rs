#![cfg(windows)]
//! Shallow, partial and sparse repositories open and read like ordinary ones.
use shovel_core::{
    diff,
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::Group,
};
use std::{fs, path::Path};

fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let mut request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
    // Test setup clones with Git's defaults; a filtered clone fetches the
    // blobs of its checkout lazily.
    request.arguments.retain(|argument| argument != "--no-lazy-fetch");
    request.environment.remove(std::ffi::OsStr::new("GIT_NO_LAZY_FETCH"));
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}
/// An isolated Git configuration and a `source` repository with three commits.
fn source() -> (tempfile::TempDir, Git, String) {
    let temp = tempfile::tempdir().unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    let config = temp.path().join("isolated.gitconfig");
    fs::write(
        &config,
        "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n\
         [uploadpack]\nallowFilter = true\nallowAnySHA1InWant = true\n",
    )
    .unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let root = temp.path().join("source");
    fs::create_dir(&root).unwrap();
    command(&git, &root, &["init", "--initial-branch=main"]);
    fs::create_dir(root.join("inside")).unwrap();
    fs::create_dir(root.join("outside")).unwrap();
    for version in 1..=3 {
        fs::write(root.join("inside/a.txt"), format!("a{version}\n")).unwrap();
        fs::write(root.join("outside/b.txt"), format!("b{version}\n")).unwrap();
        command(&git, &root, &["add", "."]);
        command(&git, &root, &["commit", "-m", &format!("c{version}")]);
    }
    let url = format!("file:///{}", root.to_string_lossy().replace('\\', "/"));
    (temp, git, url)
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn shallow_history_ends_at_the_boundary_and_its_commit_details_read() {
    let (temp, git, url) = source();
    command(&git, temp.path(), &["clone", "--depth=2", &url, "shallow"]);
    let root = temp.path().join("shallow");
    let cancel = Cancellation::default();
    let snapshot = git.inspect(&root, &cancel).unwrap();
    assert!(snapshot.shallow);
    let history = git.history(snapshot, &cancel).unwrap();
    let rows = git.rows(&history, None, &cancel).unwrap();
    assert!(rows.complete());
    let entries = rows.entries(0..rows.len());
    let subjects = entries.iter().map(|e| e.commit.subject()).collect::<Vec<_>>();
    assert_eq!(subjects, ["c3", "c2"]);
    let boundary = &entries[1].commit;
    assert!(boundary.parents.is_empty(), "the boundary has no locally available parent");
    // Commit details compare the boundary with the empty tree, like a root commit.
    let files = git.commit_files(&root, &boundary.hash, None, &cancel).unwrap();
    assert_eq!(files.entries.len(), 2);
    assert!(files.entries.iter().all(|entry| entry.code == 'A'));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn partial_clone_fetches_missing_blobs_for_diffs_and_reports_local_changes() {
    let (temp, git, url) = source();
    command(&git, temp.path(), &["clone", "--filter=blob:none", &url, "partial"]);
    let root = temp.path().join("partial");
    let cancel = Cancellation::default();
    let history = git.history(git.inspect(&root, &cancel).unwrap(), &cancel).unwrap();
    let entries = git.rows(&history, None, &cancel).unwrap().entries(0..usize::MAX);
    assert_eq!(entries.len(), 3);
    // c2's blobs were never fetched; its diff needs them from the promisor remote.
    let c2 = &entries[1].commit;
    let files = git
        .commit_files(&root, &c2.hash, c2.parents.first().map(String::as_str), &cancel)
        .unwrap();
    let entry = files.entries.iter().find(|e| e.path == "inside/a.txt").unwrap();
    let file = git.commit_file_diff(&root, &files, entry, &cancel).unwrap();
    assert_eq!(file.kind, diff::Kind::Text);
    let changed = file
        .lines
        .iter()
        .filter(|line| matches!(line.kind, diff::LineKind::Added | diff::LineKind::Removed))
        .map(|line| (line.kind, line.text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(changed, [(diff::LineKind::Removed, "a1"), (diff::LineKind::Added, "a2")]);

    fs::write(root.join("inside/a.txt"), "edited\n").unwrap();
    let changes = git.working_copy(&root, &cancel).unwrap().entries;
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!((changes[0].group, changes[0].path.as_str()), (Group::Unstaged, "inside/a.txt"));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn sparse_checkout_lists_no_deletions_outside_its_cone() {
    let (temp, git, url) = source();
    command(&git, temp.path(), &["clone", &url, "sparse"]);
    let root = temp.path().join("sparse");
    command(&git, &root, &["sparse-checkout", "set", "--cone", "inside"]);
    assert!(!root.join("outside").exists());
    let cancel = Cancellation::default();
    assert!(git.working_copy(&root, &cancel).unwrap().entries.is_empty());
    fs::write(root.join("inside/a.txt"), "edited\n").unwrap();
    let changes = git.working_copy(&root, &cancel).unwrap().entries;
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!((changes[0].group, changes[0].path.as_str()), (Group::Unstaged, "inside/a.txt"));
}
