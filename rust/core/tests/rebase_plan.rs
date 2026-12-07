#![cfg(windows)]
//! Interactive rebase plans against disposable repositories with isolated configuration.
use shovel_core::{
    git::{Git, Snapshot},
    operation::{Completed, Error},
    process::{self, Cancellation, Lifetime},
    rebase_plan::{Entry, Plan, Step},
    recovery,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let request = git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1024 * 1024);
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{args:?}: {result:?}");
    String::from_utf8(result.stdout).unwrap().trim_end().into()
}

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    git: Git,
    /// The base commit, then one commit per `(message, path, contents)`.
    hashes: Vec<String>,
}
impl Fixture {
    fn new(commits: &[(&str, &str, &str)]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("rebase plan");
        fs::create_dir(&root).unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config, "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        command(&git, &root, &["init", "--initial-branch=main"]);
        let mut stream = String::new();
        let all = [&[("base", "file", "base\n")][..], commits].concat();
        for (index, (message, path, contents)) in all.iter().enumerate() {
            let mark = index + 1;
            stream += &format!(
                "commit refs/heads/main\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> now\ndata {}\n{message}\n",
                message.len() + 1
            );
            if mark > 1 {
                stream += &format!("from :{}\n", mark - 1);
            }
            stream += &format!("M 100644 inline {path}\ndata {}\n{contents}\n", contents.len());
        }
        for mark in 1..=all.len() {
            stream += &format!("get-mark :{mark}\n");
        }
        stream += "done\n";
        let mut request = git.request(&root, ["fast-import", "--quiet", "--done", "--date-format=now"], Lifetime::AcceptedCommand, 1024 * 1024);
        request.input = stream.into_bytes();
        let imported = process::run(&request, &Cancellation::default(), None).unwrap();
        assert!(imported.success(), "{imported:?}");
        let hashes = String::from_utf8(imported.stdout).unwrap().lines().map(str::to_owned).collect();
        command(&git, &root, &["read-tree", "-u", "--reset", "HEAD"]);
        Self { _temp: temp, root, git, hashes }
    }
    fn snapshot(&self) -> Snapshot {
        self.git.inspect(&self.root, &Cancellation::default()).unwrap()
    }
    fn cmd(&self, args: &[&str]) -> String {
        command(&self.git, &self.root, args)
    }
    /// Runs `steps`, one per fixture commit after the base, in the listed order.
    fn rebase(&self, steps: &[(usize, Step, Option<&str>)], autostash: bool) -> Result<Completed, Error> {
        let snapshot = self.snapshot();
        let plan = Plan {
            branch: "main".into(),
            head: self.hashes.last().unwrap().clone(),
            base: Some(self.hashes[0].clone()),
            entries: steps
                .iter()
                .map(|(commit, step, message)| Entry {
                    commit: self.hashes[*commit].clone(),
                    step: *step,
                    message: message.map(str::to_owned),
                })
                .collect(),
            autostash,
        };
        let context = self.git.prepare_local(&snapshot, true, &Cancellation::default())?;
        self.git.execute_rebase_plan(&context, &plan, None)
    }
    fn recover(&self, action: recovery::Action) -> Completed {
        self.git.execute_recovery(&self.snapshot(), action, None).unwrap()
    }
    fn messages(&self) -> Vec<String> {
        self.cmd(&["log", "--format=%B%x00", "main"])
            .split('\0')
            .map(|message| message.trim().replace("\r\n", "\n"))
            .filter(|message| !message.is_empty())
            .collect()
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interactive_rebase_reorders_rewords_squashes_with_its_message_fixes_up_and_drops() {
    use Step::*;
    let f = Fixture::new(&[
        ("one", "a", "a\n"),
        ("two", "b", "b\n"),
        ("three", "c", "c\n"),
        ("four", "d", "d\n"),
        ("five", "e", "e\n"),
    ]);
    // A commit-msg hook sees each message Git commits with an editor.
    fs::write(f.root.join(".git/hooks/commit-msg"), "#!/bin/sh\necho Hooked: yes >> \"$1\"\n").unwrap();
    let result = f
        .rebase(
            &[
                (1, Reword, Some("#1 one reworded\n\nwith a body")),
                (3, Pick, None),
                (2, Squash, None),
                (4, Fixup, Some("combined\n\nkept body")),
                (5, Drop, None),
            ],
            false,
        )
        .unwrap();
    assert!(result.succeeded(), "{} {:?}", result.output, result.message);
    assert_eq!(
        f.messages(),
        ["combined\n\nkept body", "#1 one reworded\n\nwith a body\nHooked: yes", "base"]
    );
    assert_eq!(f.cmd(&["ls-tree", "--name-only", "HEAD"]), "a\nb\nc\nd\nfile");
    assert!(f.snapshot().operations.is_empty());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interactive_rebase_edit_stops_for_amending_and_continue_uses_the_planned_messages() {
    use Step::*;
    let f = Fixture::new(&[("one", "a", "a\n"), ("two", "b", "b\n"), ("three", "c", "c\n")]);
    let result = f
        .rebase(&[(1, Edit, None), (2, Reword, Some("#2 two reworded")), (3, Pick, None)], false)
        .unwrap();
    assert!(!result.succeeded() && !result.has_conflicts, "{}", result.output);
    let state = f.snapshot().recovery.expect("the rebase is paused");
    assert!(state.editing && state.current == f.hashes[1], "{state:?}");
    fs::write(f.root.join("a"), "amended\n").unwrap();
    f.cmd(&["commit", "--amend", "--no-edit", "--all"]);
    let continued = f.recover(recovery::Action::Continue);
    assert!(continued.succeeded(), "{} {:?}", continued.output, continued.message);
    // Lines starting with `#` are message text, not comments.
    assert_eq!(f.messages(), ["three", "#2 two reworded", "one", "base"]);
    assert_eq!(f.cmd(&["show", "HEAD~2:a"]), "amended");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interactive_rebase_conflict_stops_and_abort_restores_the_branch_and_stashed_changes() {
    use Step::*;
    let f = Fixture::new(&[("one", "file", "one\n"), ("two", "file", "two\n"), ("side", "other", "x\n")]);
    let head = f.hashes[3].clone();
    fs::write(f.root.join("other"), "local\n").unwrap();
    let order = [(2, Pick, None), (1, Pick, None), (3, Pick, None)];
    assert!(
        matches!(f.rebase(&order, false), Err(Error::Code("RebasePlanLocalChanges"))),
        "tracked changes need Stash and rebase"
    );
    let stopped = f.rebase(&order, true).unwrap();
    assert!(stopped.has_conflicts && !stopped.succeeded(), "{}", stopped.output);
    assert!(f.snapshot().recovery.is_some_and(|state| !state.editing));
    let aborted = f.recover(recovery::Action::Abort);
    assert!(aborted.succeeded(), "{} {:?}", aborted.output, aborted.message);
    assert_eq!(f.cmd(&["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read_to_string(f.root.join("other")).unwrap(), "local\n");
}
