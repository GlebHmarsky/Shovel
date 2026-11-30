#![cfg(windows)]
use sha2::{Digest, Sha256};
use shovel_core::{
    diff::Kind,
    git::Git,
    image_bytes::{Content, MAX_BYTES, Side},
    process::{self, Cancellation, Lifetime},
    working::Group,
};
use std::{fs, path::Path};

fn command(git: &Git, root: &Path, args: &[&str], input: &[u8]) -> String {
    let mut request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1024 * 1024);
    request.input = input.to_vec();
    let output = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(output.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn file(path: &str, contents: &[u8]) -> Vec<u8> {
    let mut stream = format!("M 100644 inline {path}\ndata {}\n", contents.len()).into_bytes();
    stream.extend_from_slice(contents);
    stream.push(b'\n');
    stream
}

fn pointer(content: &[u8]) -> (String, Vec<u8>) {
    let oid = format!("{:x}", Sha256::digest(content));
    let text = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n", content.len());
    (oid, text.into_bytes())
}

/// One commit adds images; the next modifies, deletes and adds them, including LFS pointers with
/// and without a local object. Then the index and working file of `a.png` change once more.
/// Every side reads the exact bytes its comparison names, without running a filter.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn image_sides_read_old_and_new_bytes_for_commits_and_local_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cancel = Cancellation::default();
    let mut git = Git::discover(None, &cancel).unwrap();
    let settings = tempfile::tempdir().unwrap();
    let config = settings.path().join("isolated.config");
    fs::write(&config, "[core]\nautocrlf = false\n").unwrap();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, root, &["init", "--initial-branch=main"], b"");
    let image = |name: &str| format!("\u{89}PNG\0{name}").into_bytes();
    let (stored_oid, stored_pointer) = pointer(&image("stored"));
    let (_, missing_pointer) = pointer(&image("missing"));
    let header = |mark: u32| {
        format!("commit refs/heads/main\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> now\ndata 2\nc\n").into_bytes()
    };
    let mut stream = header(1);
    stream.extend(file("a.png", &image("a1")));
    stream.extend(file("gone.png", &image("gone")));
    stream.extend(header(2));
    stream.extend(b"from :1\nD gone.png\n");
    stream.extend(file("a.png", &image("a2")));
    stream.extend(file("new.png", &image("new")));
    stream.extend(file("stored.png", &stored_pointer));
    stream.extend(file("missing.png", &missing_pointer));
    stream.extend(b"get-mark :1\nget-mark :2\ndone\n");
    let marks = command(&git, root, &["fast-import", "--quiet", "--done", "--date-format=now"], &stream);
    let [first, second] = [0, 1].map(|i| marks.lines().nth(i).unwrap().to_owned());
    let store = root.join(".git/lfs/objects").join(&stored_oid[..2]).join(&stored_oid[2..4]);
    fs::create_dir_all(&store).unwrap();
    fs::write(store.join(&stored_oid), image("stored")).unwrap();

    let comparison = git.commit_files(root, &second, Some(&first), &cancel).unwrap();
    let read = |side: &Side| git.image_content(root, side, &cancel).unwrap();
    let bytes = |data: &[u8]| Content::Bytes { data: data.to_vec(), lfs: false };
    for entry in &comparison.entries {
        let diff = git.commit_file_diff(root, &comparison, entry, &cancel).unwrap();
        assert_eq!(diff.kind, Kind::Binary, "{}", entry.path);
        let sources = diff.image.unwrap_or_else(|| panic!("{} has image sides", entry.path));
        let (old, new) = (&sources.old, &sources.new);
        match entry.path.as_str() {
            "a.png" => assert_eq!((read(old), read(new)), (bytes(&image("a1")), bytes(&image("a2")))),
            "gone.png" => assert_eq!((read(old), new), (bytes(&image("gone")), &Side::Absent)),
            "new.png" => assert_eq!((old, read(new)), (&Side::Absent, bytes(&image("new")))),
            "stored.png" => assert_eq!(read(new), Content::Bytes { data: image("stored"), lfs: true }),
            "missing.png" => assert_eq!(read(new), Content::LfsMissing(String::from_utf8(missing_pointer.clone()).unwrap())),
            other => panic!("unexpected {other}"),
        }
    }
    assert_eq!(comparison.entries.len(), 5);

    // Staged compares HEAD with the index; unstaged compares the index with the working file.
    command(&git, root, &["read-tree", "-u", "--reset", "HEAD"], b"");
    fs::write(root.join("a.png"), image("a3")).unwrap();
    command(&git, root, &["add", "a.png"], b"");
    fs::write(root.join("a.png"), image("a4")).unwrap();
    let context = git.working_copy(root, &cancel).unwrap();
    for (group, expected) in [(Group::Staged, ["a2", "a3"]), (Group::Unstaged, ["a3", "a4"])] {
        let entry = context.change(group, "a.png").unwrap();
        let sources = git.file_diff_preview(&context, entry, &cancel).unwrap().image.unwrap();
        assert_eq!([read(&sources.old), read(&sources.new)], expected.map(|name| bytes(&image(name))));
    }

    // A working side over the cap reports its size without reading it.
    let big = fs::File::create(root.join("big.png")).unwrap();
    big.set_len(MAX_BYTES + 1).unwrap();
    drop(big);
    let side = Side::Worktree { path: "big.png".into(), stamp: None };
    assert_eq!(read(&side), Content::TooLarge(MAX_BYTES + 1));
}
