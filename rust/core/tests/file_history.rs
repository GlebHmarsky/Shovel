#![cfg(windows)]
use shovel_core::{
    file_history,
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::{Change, Context, Group},
};
use std::{fs, path::PathBuf};
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    git: Git,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config,"[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let f = Self { _temp: temp, root, git };
        f.cmd(&["init", "--initial-branch=main"], &[]);
        f
    }
    fn cmd(&self, args: &[&str], input: &[u8]) -> String {
        let mut request = self.git.request(
            &self.root,
            args.iter().copied(),
            Lifetime::AcceptedCommand,
            4 * 1024 * 1024,
        );
        request.input = input.to_vec();
        let result = process::run(&request, &Cancellation::default(), None).unwrap();
        assert!(result.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap().trim_end().into()
    }
    fn context(&self) -> Context {
        self.git
            .working_copy(&self.root, &Cancellation::default())
            .unwrap()
    }
}
fn selected(context: &Context, path: &str) -> Change {
    context
        .entries
        .iter()
        .find(|e| e.path == path)
        .unwrap()
        .clone()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn rename_history_streams_one_list_at_the_captured_tip_with_per_commit_paths_and_committed_blame() {
    let f = Fixture::new();
    let mut stream = String::new();
    for i in 1..=205 {
        let message = format!("Revision {i}\n\nfull body שלום\n");
        let content = format!("line {i}\n");
        stream.push_str(&format!("commit refs/heads/main\nmark :{i}\ncommitter Author <a@example.invalid> {} +0230\ndata {}\n{message}",1700000000+i,message.len()));
        if i > 1 {
            stream.push_str(&format!("from :{}\n", i - 1));
        }
        stream.push_str(&format!(
            "M 100644 inline old.txt\ndata {}\n{content}\n",
            content.len()
        ));
    }
    stream.push_str("done\n");
    f.cmd(&["fast-import", "--quiet"], stream.as_bytes());
    f.cmd(&["reset", "--hard", "HEAD"], &[]);
    f.cmd(&["mv", "old.txt", "new.txt"], &[]);
    f.cmd(&["commit", "-m", "rename"], &[]);
    fs::write(f.root.join("new.txt"), "uncommitted\n").unwrap();
    let c = f.context();
    let entry = selected(&c, "new.txt");
    let cancel = Cancellation::default();
    let index = fs::read(f.root.join(".git/index")).unwrap();
    // One listing, handed out in batches while Git lists.
    let mut batches = vec![];
    let end = f
        .git
        .file_history(&c, &entry, &cancel, |rows| batches.push(rows))
        .unwrap();
    assert_eq!(end, file_history::End::Complete);
    assert!(batches.iter().all(|batch| !batch.is_empty()));
    let rows = batches.concat();
    assert_eq!(rows.len(), 206);
    assert_eq!(&*rows[0].path, "new.txt");
    assert_eq!(rows[0].code, 'R');
    assert_eq!(rows[0].original.as_deref(), Some("old.txt"));
    assert!(rows[1..].iter().all(|e| &*e.path == "old.txt"));
    assert_eq!(
        rows.iter()
            .map(|e| &e.commit.hash)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        206
    );
    assert!(rows[200].commit.message.contains("full body שלום"));
    let blame = f.git.file_blame(&c, &entry, &cancel).unwrap();
    assert_eq!(blame[0].text, "line 205");
    assert_eq!(blame[0].email, "a@example.invalid");
    assert_eq!(blame[0].number, 1);
    assert_eq!(fs::read(f.root.join(".git/index")).unwrap(), index);
    f.cmd(&["commit", "-am", "later tip"], &[]);
    assert_eq!(history(&f, &c, &entry, &cancel).unwrap()[0].commit.hash, rows[0].commit.hash);
    assert_eq!(f.git.file_blame(&c, &entry, &cancel).unwrap(), blame);
    let message = f.git.file_history_message(&c, &rows[200].commit.hash, &cancel).unwrap();
    assert!(message.contains("full body שלום"));
}

fn history(
    f: &Fixture,
    c: &Context,
    entry: &Change,
    cancel: &Cancellation,
) -> Result<Vec<file_history::Entry>, shovel_core::operation::Error> {
    let mut rows = vec![];
    f.git.file_history(c, entry, cancel, |batch| rows.extend(batch))?;
    Ok(rows)
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn first_parent_merge_scope_and_staged_rename_blame_exclude_working_changes() {
    let f = Fixture::new();
    fs::write(f.root.join("file.txt"), "base\n").unwrap();
    fs::write(f.root.join("other.txt"), "base\n").unwrap();
    f.cmd(&["add", "file.txt", "other.txt"], &[]);
    f.cmd(&["commit", "-m", "root"], &[]);
    f.cmd(&["switch", "-c", "side"], &[]);
    fs::write(f.root.join("file.txt"), "side\n").unwrap();
    f.cmd(&["commit", "-am", "side change"], &[]);
    f.cmd(&["switch", "main"], &[]);
    fs::write(f.root.join("other.txt"), "main\n").unwrap();
    f.cmd(&["commit", "-am", "main change"], &[]);
    f.cmd(&["merge", "--no-ff", "side", "-m", "integration"], &[]);
    f.cmd(&["mv", "--", "file.txt", "-literal[1] שלום.txt"], &[]);
    let c = f.context();
    let entry = selected(&c, "-literal[1] שלום.txt");
    assert_eq!(entry.group, Group::Staged);
    assert_eq!(entry.code, 'R');
    let page = history(&f, &c, &entry, &Cancellation::default()).unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].commit.parents.len(), 2);
    assert!(
        !page.iter()
            .any(|e| e.commit.subject() == "side change")
    );
    let lines = f
        .git
        .file_blame(&c, &entry, &Cancellation::default())
        .unwrap();
    assert_eq!(lines[0].text, "side");
    assert_eq!(lines[0].summary, "side change");
    let cancelled = Cancellation::default();
    cancelled.cancel();
    assert_eq!(
        history(&f, &c, &entry, &cancelled).unwrap_err()
            .code(),
        "ActionResultCancelled"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn empty_untracked_unborn_and_binary_blame_states_are_explicit() {
    let f = Fixture::new();
    fs::write(f.root.join("new.txt"), "first").unwrap();
    let c = f.context();
    let entry = selected(&c, "new.txt");
    assert!(
        history(&f, &c, &entry, &Cancellation::default()).unwrap().is_empty()
    );
    assert_eq!(
        f.git
            .file_blame(&c, &entry, &Cancellation::default())
            .unwrap_err()
            .code(),
        "FileBlameNoHead"
    );
    f.cmd(&["add", "new.txt"], &[]);
    f.cmd(&["commit", "-m", "first"], &[]);
    fs::write(f.root.join("new.txt"), "working").unwrap();
    let c = f.context();
    let entry = selected(&c, "new.txt");
    assert_eq!(
        f.git
            .file_blame(&c, &entry, &Cancellation::default())
            .unwrap()[0]
            .text,
        "first"
    );
    fs::write(f.root.join("binary.dat"), [0, 1, 2, 3]).unwrap();
    f.cmd(&["add", "binary.dat"], &[]);
    f.cmd(&["commit", "-m", "binary"], &[]);
    fs::write(f.root.join("binary.dat"), [0, 4, 5]).unwrap();
    let c = f.context();
    let entry = selected(&c, "binary.dat");
    assert_eq!(
        f.git
            .file_blame(&c, &entry, &Cancellation::default())
            .unwrap_err()
            .code(),
        "FileBlameBinary"
    );
    fs::write(f.root.join("never.txt"), "new").unwrap();
    let c = f.context();
    let entry = selected(&c, "never.txt");
    assert!(
        history(&f, &c, &entry, &Cancellation::default()).unwrap().is_empty()
    );
    assert!(
        f.git
            .file_blame(&c, &entry, &Cancellation::default())
            .is_err()
    );
}

#[test]
fn blame_parser_rejects_binary_malformed_truncated_and_overlong_lines() {
    for bytes in [b"\0".as_slice(), &[255]] {
        assert_eq!(
            file_history::parse_blame(bytes).unwrap_err().code(),
            "FileBlameBinary"
        );
    }
    assert!(file_history::parse_blame(b"not a valid header\n").is_err());
    let prefix = format!(
        "{} 1 1 1\nauthor Name\nauthor-mail <a@example.invalid>\nauthor-time 1700000000\nsummary subject\n",
        "1".repeat(40)
    );
    assert!(file_history::parse_blame(prefix.as_bytes()).is_err());
    assert!(file_history::parse_blame((prefix.clone() + "\tmissing newline").as_bytes()).is_err());
    let lines = file_history::parse_blame((prefix.clone() + "\tשלום\r\n").as_bytes()).unwrap();
    assert_eq!(lines[0].text, "שלום\r");
    assert_eq!(
        file_history::parse_blame((prefix + "\t" + &"x".repeat(16384) + "\n").as_bytes())
            .unwrap_err()
            .code(),
        "GitErrorOutputLimit"
    );
    // `--porcelain` names a commit once: its later lines, adjacent or not, carry only the hash.
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    let porcelain = format!(
        "{a} 1 1 2\nauthor First\nauthor-mail <first@example.invalid>\nauthor-time 1700000000\nauthor-tz +0000\nsummary first\nfilename f\n\tone\n{a} 2 2\n\ttwo\n\
         {b} 2 3 1\nauthor Second\nauthor-mail <second@example.invalid>\nauthor-time 1700000100\nsummary second\nprevious {a} f\nfilename f\n\tthree\n\
         {a} 3 4 1\nfilename f\n\tfour\n"
    );
    let rows = file_history::parse_blame(porcelain.as_bytes()).unwrap();
    let shown = rows.iter().map(|r| (r.number, &*r.hash, &*r.author, &*r.email, r.date.timestamp(), &*r.summary, &*r.text)).collect::<Vec<_>>();
    assert_eq!(
        shown,
        [
            (1, &*a, "First", "first@example.invalid", 1700000000, "first", "one"),
            (2, &*a, "First", "first@example.invalid", 1700000000, "first", "two"),
            (3, &*b, "Second", "second@example.invalid", 1700000100, "second", "three"),
            (4, &*a, "First", "first@example.invalid", 1700000000, "first", "four"),
        ]
    );
    // A hash never named before has no author to take.
    assert!(file_history::parse_blame(format!("{} 1 1 1\nfilename f\n\tone\n", "c".repeat(40)).as_bytes()).is_err());
}

/// A 13,000-line file blames: `--line-porcelain` repeated each commit's header, about 360
/// bytes here, on every line and passed the 4 MiB read limit. The first commit's lines on
/// both sides of the second's keep its author.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_long_file_blames_with_each_commit_named_once() {
    let f = Fixture::new();
    let commit = |args: &[&str]| {
        let identity = ["-c", "user.name=Realistic Fixture Name", "-c", "user.email=realistic.fixture@example.invalid", "commit"];
        f.cmd(&[&identity[..], args].concat(), &[]);
        f.cmd(&["rev-parse", "HEAD"], &[])
    };
    let text = (1..=13_000).map(|n| format!("line {n}\n")).collect::<String>();
    fs::write(f.root.join("long.txt"), &text).unwrap();
    f.cmd(&["add", "long.txt"], &[]);
    let first = commit(&["-m", "Add the generated long file"]);
    fs::write(f.root.join("long.txt"), text.replacen("line 2\n", "second\n", 1)).unwrap();
    let second = commit(&["-am", "Change its second line"]);
    fs::write(f.root.join("long.txt"), "uncommitted\n").unwrap();
    let c = f.context();
    let lines = f.git.file_blame(&c, &selected(&c, "long.txt"), &Cancellation::default()).unwrap();
    assert_eq!(lines.len(), 13_000);
    assert!(lines.iter().enumerate().all(|(index, line)| line.number == index + 1));
    assert_eq!((&*lines[1].hash, &*lines[1].summary, &*lines[1].text), (&*second, "Change its second line", "second"));
    for line in [&lines[0], &lines[2], &lines[12_999]] {
        assert_eq!(
            (&*line.hash, &*line.summary, &*line.author, &*line.email),
            (&*first, "Add the generated long file", "Realistic Fixture Name", "realistic.fixture@example.invalid")
        );
    }
    assert_eq!(lines[12_999].text, "line 13000");
}
