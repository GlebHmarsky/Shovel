#![cfg(windows)]
use shovel_core::{
    diff::{HunkAvailability, Kind, LineKind, Options},
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::{Action, Error, Group},
};
use std::{fs, path::Path};
fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let output = process::run(
        &git.request(
            root,
            args.iter().copied(),
            Lifetime::AcceptedCommand,
            1024 * 1024,
        ),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(output.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}
/// One `fast-import` commit `:mark` on main after `:mark - 1`, setting `files`
/// and deleting `deleted`.
fn commit(mark: u32, message: &str, files: &[(&str, &[u8])], deleted: &[&str]) -> Vec<u8> {
    let mut stream = format!(
        "commit refs/heads/main\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> now\ndata {}\n{message}\n",
        message.len() + 1
    )
    .into_bytes();
    if mark > 1 {
        stream.extend(format!("from :{}\n", mark - 1).bytes());
    }
    for path in deleted {
        stream.extend(format!("D {path}\n").bytes());
    }
    for (path, contents) in files {
        stream.extend(format!("M 100644 inline {path}\ndata {}\n", contents.len()).bytes());
        stream.extend_from_slice(contents);
        stream.push(b'\n');
    }
    stream
}
fn fixture() -> (tempfile::TempDir, Git, String) {
    let (temp, git, original, _) = fixture_with(|_| Vec::new(), 1);
    (temp, git, original)
}
/// The temporary directory is the repository: `base` (mark `:1`) commits
/// `file.txt` with 60 CRLF lines, then `extra(original)` adds fast-import
/// commits from `:2`. One fast-import writes the history and `read-tree`
/// checks out the tip. Returns the hashes of marks `:1..=marks`.
fn fixture_with(
    extra: impl FnOnce(&str) -> Vec<u8>,
    marks: u32,
) -> (tempfile::TempDir, Git, String, Vec<String>) {
    let temp = tempfile::tempdir().unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    let config = temp.path().join("isolated.config");
    fs::write(&config,"[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = false\n[commit]\ngpgsign = false\n").unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, temp.path(), &["init", "--initial-branch=main"]);
    let original = (1..=60)
        .map(|n| format!("line {n}\r\n"))
        .collect::<String>();
    let mut stream = commit(1, "base", &[("file.txt", original.as_bytes())], &[]);
    stream.extend(extra(&original));
    for mark in 1..=marks {
        stream.extend(format!("get-mark :{mark}\n").bytes());
    }
    stream.extend(b"done\n");
    let mut request = git.request(
        temp.path(),
        ["fast-import", "--quiet", "--done", "--date-format=now"],
        Lifetime::AcceptedCommand,
        1024 * 1024,
    );
    request.input = stream;
    let imported = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(imported.success(), "{imported:?}");
    let hashes: Vec<String> = String::from_utf8(imported.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(hashes.len(), marks as usize);
    command(&git, temp.path(), &["read-tree", "-u", "--reset", "HEAD"]);
    (temp, git, original, hashes)
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn selected_crlf_hunks_stage_and_unstage_without_touching_other_changes() {
    let (temp, git, original) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    let modified = original
        .replace("line 3\r\n", "first addition\r\nsecond addition\r\n")
        .replace("line 30\r\n", "middle changed\r\n")
        .replace("line 60\r\n", "last without newline");
    fs::write(root.join("file.txt"), &modified).unwrap();
    let context = git.working_copy(root, &cancel).unwrap();
    let entry = context
        .entries
        .iter()
        .find(|e| e.path == "file.txt" && e.group == Group::Unstaged)
        .unwrap();
    let diff = git
        .file_diff(&context, entry, Options::default(), &cancel)
        .unwrap();
    assert_eq!(diff.availability, HunkAvailability::Available);
    let read_only = git.file_diff_preview(&context, entry, &cancel).unwrap();
    assert_eq!(read_only.lines, diff.lines);
    assert_eq!((read_only.added, read_only.removed), (diff.added, diff.removed));
    assert!(read_only.hunks.is_none());
    let preview = diff.hunks.unwrap();
    assert_eq!(preview.hunks().len(), 3);
    let result = git
        .execute_working_for_editor(
            &context,
            &Action::Hunks {
                preview,
                ids: vec![0, 2],
            },
            None,
        )
        .unwrap();
    assert!(result.succeeded());
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), modified);
    let staged = command(&git, root, &["show", ":file.txt"]);
    assert!(staged.contains("first addition\r\n"));
    assert!(staged.contains("line 30\r\n"));
    assert!(staged.ends_with("last without newline"));
    let context = result.updated.unwrap();
    let entry = context
        .entries
        .iter()
        .find(|e| e.path == "file.txt" && e.group == Group::Staged)
        .unwrap();
    let preview = git
        .file_diff(&context, entry, Options::default(), &cancel)
        .unwrap()
        .hunks
        .unwrap();
    assert_eq!(preview.hunks().len(), 2);
    let result = git
        .execute_working_for_editor(
            &context,
            &Action::Hunks {
                preview,
                ids: vec![0],
            },
            None,
        )
        .unwrap();
    assert!(result.succeeded());
    let staged = command(&git, root, &["show", ":file.txt"]);
    assert!(staged.contains("line 3\r\n"));
    assert!(staged.ends_with("last without newline"));
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), modified);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stale_bytes_attributes_and_preview_options_never_apply_a_patch() {
    let (temp, git, original) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    let modified = original.replace("line 3", "new 03");
    fs::write(root.join("file.txt"), &modified).unwrap();
    let context = git.working_copy(root, &cancel).unwrap();
    let entry = context
        .entries
        .iter()
        .find(|e| e.path == "file.txt")
        .unwrap();
    let diff = git
        .file_diff(
            &context,
            entry,
            Options {
                ignore_whitespace: true,
                whole_file: false,
            },
            &cancel,
        )
        .unwrap();
    assert_eq!(diff.availability, HunkAvailability::PreviewOptions);
    assert!(diff.hunks.is_none());
    let preview = git
        .file_diff(&context, entry, Options::default(), &cancel)
        .unwrap()
        .hunks
        .unwrap();
    fs::write(root.join("file.txt"), modified.replace("new 03", "new 04")).unwrap();
    assert!(matches!(
        git.execute_working(
            &context,
            &Action::Hunks {
                preview,
                ids: vec![0]
            },
            None
        ),
        Err(Error::HunkStale)
    ));
    assert_eq!(command(&git, root, &["show", ":file.txt"]), original);
    fs::write(root.join("file.txt"), &modified).unwrap();
    let preview = git
        .file_diff(&context, entry, Options::default(), &cancel)
        .unwrap()
        .hunks
        .unwrap();
    fs::write(root.join(".gitattributes"), "file.txt ident\n").unwrap();
    assert!(matches!(
        git.execute_working(
            &context,
            &Action::Hunks {
                preview,
                ids: vec![0]
            },
            None
        ),
        Err(Error::HunkStale)
    ));
    assert_eq!(command(&git, root, &["show", ":file.txt"]), original);
    let diff = git
        .file_diff(&context, entry, Options::default(), &cancel)
        .unwrap();
    assert_eq!(diff.availability, HunkAvailability::Filtered);
    assert!(diff.hunks.is_none());
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn binary_and_lfs_sizes_are_local_and_absent_is_distinct_from_empty() {
    let (temp, git, _) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    fs::write(root.join("binary.dat"), [1, 0, 2, 3]).unwrap();
    fs::write(root.join("empty.dat"), []).unwrap();
    fs::write(
        root.join("pointer.asset"),
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 987654321\n",
            "a".repeat(64)
        ),
    )
    .unwrap();
    let context = git.working_copy(root, &cancel).unwrap();
    for name in ["binary.dat", "empty.dat", "pointer.asset"] {
        let entry = context.entries.iter().find(|e| e.path == name).unwrap();
        let diff = git
            .file_diff(&context, entry, Options::default(), &cancel)
            .unwrap();
        assert!(diff.old.absent);
        assert!(!diff.new.absent);
        match name {
            "binary.dat" => {
                assert_eq!(diff.kind, Kind::Binary);
                assert_eq!(diff.new.bytes, Some(4));
            }
            "empty.dat" => assert_eq!(diff.new.bytes, Some(0)),
            _ => {
                assert_eq!(diff.kind, Kind::Binary);
                assert!(diff.new.lfs);
                assert_eq!(diff.new.bytes, Some(987654321));
                assert!(diff.lines.is_empty());
            }
        }
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn new_worktree_and_staged_previews_identify_added_text_and_local_lfs() {
    let (temp, git, _) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    fs::write(root.join("new.cpp"), "int answer() {\n    return 42;\n}").unwrap();
    fs::write(
        root.join(".gitattributes"),
        "*.uasset filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    fs::write(root.join("New.uasset"), [0, 1, 2, 3]).unwrap();
    let context = git.working_copy(root, &cancel).unwrap();
    let entry = context.change(Group::Untracked, "New.uasset").unwrap();
    let asset = git.file_diff_preview(&context, entry, &cancel).unwrap();
    assert_eq!(asset.kind, Kind::Binary);
    assert!(asset.old.absent && asset.new.lfs);
    assert_eq!(asset.new.bytes, Some(4));
    assert_eq!(asset.new_extension.as_deref(), Some(".uasset"));

    for group in [Group::Untracked, Group::Staged] {
        if group == Group::Staged {
            command(&git, root, &["add", "--", "new.cpp"]);
        }
        let context = git.working_copy(root, &cancel).unwrap();
        let entry = context.change(group, "new.cpp").unwrap();
        let diff = git.file_diff_preview(&context, entry, &cancel).unwrap();
        assert_eq!(diff.kind, Kind::Text);
        assert!(diff.old.absent && !diff.new.absent);
        assert_eq!((diff.added, diff.removed), (3, 0));
        let lines = diff
            .lines
            .iter()
            .filter(|line| line.kind == LineKind::Added);
        assert_eq!(
            lines
                .map(|line| (line.new, line.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (Some(1), "int answer() {"),
                (Some(2), "    return 42;"),
                (Some(3), "}"),
            ]
        );
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn historical_comparison_uses_immutable_parent_and_commit_objects() {
    // `rename` moves file.txt to renamed.txt and changes line 10.
    let (temp, git, _, marks) = fixture_with(
        |original| {
            let changed = original.replace("line 10", "renamed content");
            commit(2, "rename", &[("renamed.txt", changed.as_bytes())], &["file.txt"])
        },
        2,
    );
    let root = temp.path();
    let cancel = Cancellation::default();
    let (parent, commit) = (marks[0].clone(), marks[1].clone());
    let comparison = git
        .commit_files(root, &commit, Some(&parent), &cancel)
        .unwrap();
    assert_eq!(comparison.entries.len(), 1);
    let row = &comparison.entries[0];
    assert_eq!(row.original.as_deref(), Some("file.txt"));
    assert_eq!(row.path, "renamed.txt");
    fs::write(root.join("renamed.txt"), "unrelated worktree bytes\n").unwrap();
    command(&git, root, &["add", "--all"]);
    let diff = git
        .commit_file_diff(root, &comparison, row, &cancel)
        .unwrap();
    assert_eq!(diff.kind, Kind::Text);
    assert!(
        diff.lines
            .iter()
            .any(|l| l.text.contains("renamed content"))
    );
    assert!(
        !diff
            .lines
            .iter()
            .any(|l| l.text.contains("unrelated worktree"))
    );
    assert!(diff.hunks.is_none());
    assert!(git.commit_files(root, &commit, None, &cancel).is_err());
    let initial = git.commit_files(root, &parent, None, &cancel).unwrap();
    assert_eq!(initial.entries.len(), 1);
    assert_eq!(initial.entries[0].code, 'A');
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_diffs_keep_sizes_binary_and_lfs_from_batched_blob_reads() {
    let pointer = |size: u32| format!("version https://git-lfs.github.com/spec/v1
oid sha256:{}
size {size}
", "a".repeat(64));
    // `assets` adds an LFS pointer and a small binary; `change` changes both,
    // makes file.txt large and adds new.txt.
    let (temp, git, original, marks) = fixture_with(
        |original| {
            let mut stream = commit(
                2,
                "assets",
                &[
                    ("asset.bin", pointer(1000).as_bytes()),
                    ("small.dat", b"ab\0cd"),
                ],
                &[],
            );
            stream.extend(commit(
                3,
                "change",
                &[
                    ("asset.bin", pointer(2000).as_bytes()),
                    ("small.dat", b"ab\0ce"),
                    ("file.txt", original.repeat(20).as_bytes()),
                    ("new.txt", b"one\ntwo\n"),
                ],
                &[],
            ));
            stream
        },
        3,
    );
    let root = temp.path();
    let cancel = Cancellation::default();
    let large = original.repeat(20);
    let (parent, commit) = (marks[1].clone(), marks[2].clone());
    let comparison = git.commit_files(root, &commit, Some(&parent), &cancel).unwrap();
    let diff = |path: &str| {
        let entry = comparison.entries.iter().find(|e| e.path == path).unwrap();
        git.commit_file_diff(root, &comparison, entry, &cancel).unwrap()
    };
    let lfs = diff("asset.bin");
    assert_eq!(lfs.kind, Kind::Binary);
    assert!(lfs.old.lfs && lfs.new.lfs && lfs.lines.is_empty());
    assert_eq!((lfs.old.bytes, lfs.new.bytes), (Some(1000), Some(2000)), "LFS shows the logical size");
    let binary = diff("small.dat");
    assert_eq!(binary.kind, Kind::Binary);
    assert!(binary.old.binary && binary.new.binary && !binary.new.lfs);
    assert_eq!(binary.new.bytes, Some(5));
    let text = diff("file.txt");
    assert_eq!(text.kind, Kind::Text);
    assert_eq!((text.old.bytes, text.new.bytes), (Some(original.len() as u64), Some(large.len() as u64)));
    assert!(!text.new.binary && !text.new.lfs);
    let added = diff("new.txt");
    assert!(added.old.absent && !added.new.absent);
    assert_eq!((added.new.bytes, added.added), (Some(8), 2));
}
