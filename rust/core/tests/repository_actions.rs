#![cfg(windows)]
use shovel_core::{
    git::{Git, Snapshot},
    process::{self, Cancellation, Lifetime},
    repository_actions::{Action, Bisect},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn command(git: &Git, root: &Path, arguments: &[&str]) -> Vec<u8> {
    command_with_input(git, root, arguments, Vec::new())
}

fn command_with_input(git: &Git, root: &Path, arguments: &[&str], input: Vec<u8>) -> Vec<u8> {
    let mut request = git.request(
        root,
        arguments.iter().copied(),
        Lifetime::AcceptedCommand,
        1024 * 1024,
    );
    request.input = input;
    let result = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(result.success(), "{result:?}");
    result.stdout
}

/// A repository on `main` whose `file.txt` went base, second, third in three
/// commits. One `fast-import` writes the history and `read-tree` checks it out,
/// so the scenarios below split cheaply.
struct Fixture {
    directory: tempfile::TempDir,
    root: PathBuf,
    git: Git,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("primary");
        fs::create_dir(&root).unwrap();
        let config = directory.path().join("gitconfig");
        fs::write(&config, "[user]\nname=Fixture\nemail=test@example.invalid\n[core]\nautocrlf=false\n[commit]\ngpgsign=false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        command(&git, &root, &["init", "--initial-branch=main"]);
        let mut stream = String::new();
        for (mark, (name, contents)) in [("base", "base\n"), ("second", "second\n"), ("third", "third\n")]
            .into_iter()
            .enumerate()
        {
            stream += &format!(
                "commit refs/heads/main\nmark :{}\ncommitter Fixture <test@example.invalid> now\ndata {}\n{name}\n",
                mark + 1,
                name.len() + 1
            );
            if mark > 0 {
                stream += &format!("from :{mark}\n");
            }
            stream += &format!("M 100644 inline file.txt\ndata {}\n{contents}\n", contents.len());
        }
        stream += "done\n";
        command_with_input(
            &git,
            &root,
            &["fast-import", "--quiet", "--done", "--date-format=now"],
            stream.into_bytes(),
        );
        command(&git, &root, &["read-tree", "-u", "--reset", "HEAD"]);
        Self {
            directory,
            root,
            git,
        }
    }
    fn git_command(&self, args: &[&str]) -> Vec<u8> {
        command(&self.git, &self.root, args)
    }
    fn invoke(&self, action: Action) -> Snapshot {
        let cancel = Cancellation::default();
        let snapshot = self.git.inspect(&self.root, &cancel).unwrap();
        let result = self
            .git
            .execute_repository_action(&snapshot, &action, None, None, None)
            .unwrap();
        assert!(
            result.succeeded(),
            "{:?}\n{}",
            result.message,
            result.output
        );
        result.updated.unwrap()
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn creates_tags_and_worktrees_and_applies_patches() {
    let f = Fixture::new();
    let tagged = f.invoke(Action::Tag {
        name: "menu-tag".into(),
        target: "HEAD~2".into(),
        message: "Annotated fixture tag".into(),
    });
    assert!(
        tagged
            .references
            .iter()
            .any(|reference| reference.name == "refs/tags/menu-tag")
    );
    let linked = f.directory.path().join("worktree with spaces");
    f.invoke(Action::Worktree {
        path: linked.clone(),
        branch: "menu-worktree".into(),
        target: "HEAD".into(),
    });
    assert_eq!(
        String::from_utf8_lossy(&command(&f.git, &linked, &["branch", "--show-current"])).trim(),
        "menu-worktree"
    );
    // A remote-tracking start becomes the new branch's upstream; `refs/heads/<branch>`
    // checks out that existing branch.
    f.git_command(&["remote", "add", "origin", "https://example.invalid/origin.git"]);
    f.git_command(&["update-ref", "refs/remotes/origin/topic", "HEAD~1"]);
    f.git_command(&["branch", "spare", "HEAD~1"]);
    for (branch, target) in [("topic", "refs/remotes/origin/topic"), ("spare", "refs/heads/spare")] {
        let linked = f.directory.path().join(branch);
        f.invoke(Action::Worktree { path: linked.clone(), branch: branch.into(), target: target.into() });
        assert_eq!(String::from_utf8_lossy(&command(&f.git, &linked, &["branch", "--show-current"])).trim(), branch);
    }
    assert_eq!(
        String::from_utf8_lossy(&f.git_command(&["rev-parse", "--abbrev-ref", "topic@{upstream}"])).trim(),
        "origin/topic"
    );
    let file = f.root.join("file.txt");
    fs::write(&file, "patched\n").unwrap();
    let patch = f.directory.path().join("reviewed patch.diff");
    fs::write(&patch, f.git_command(&["diff", "--binary", "--", "file.txt"])).unwrap();
    f.git_command(&["restore", "--", "file.txt"]);
    f.invoke(Action::Patch(patch));
    assert_eq!(fs::read_to_string(&file).unwrap(), "patched\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn runs_flow_features_and_bisect_back_to_the_started_branch() {
    let f = Fixture::new();
    let file = f.root.join("file.txt");
    f.invoke(Action::FlowInit {
        production: "main".into(),
        development: "develop".into(),
    });
    let feature = f.invoke(Action::Feature {
        name: "menu".into(),
        finish: false,
    });
    assert_eq!(feature.branch.as_deref(), Some("feature/menu"));
    fs::write(&file, "feature\n").unwrap();
    f.git_command(&["commit", "-m", "feature", "--", "file.txt"]);
    let merged = f.invoke(Action::Feature {
        name: "menu".into(),
        finish: true,
    });
    assert_eq!(merged.branch.as_deref(), Some("develop"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "feature\n");

    let state = f.invoke(Action::BisectStart {
        good: "main~2".into(),
        bad: "main".into(),
    });
    assert_eq!(state.operations, ["bisect"]);
    f.invoke(Action::Bisect(Bisect::Good));
    let restored = f.invoke(Action::Bisect(Bisect::Reset));
    assert_eq!(restored.branch.as_deref(), Some("develop"));
    assert!(restored.operations.is_empty());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn installs_lfs_and_tracks_and_untracks_patterns() {
    let f = Fixture::new();
    f.git_command(&["lfs", "version"]);
    f.invoke(Action::LfsInstall);
    assert_eq!(
        String::from_utf8_lossy(&f.git_command(&[
            "config",
            "--local",
            "--get",
            "filter.lfs.required"
        ]))
        .trim(),
        "true"
    );
    f.invoke(Action::LfsPattern {
        pattern: "*.asset".into(),
        track: true,
    });
    let attrs = f.root.join(".gitattributes");
    assert!(
        fs::read_to_string(&attrs)
            .unwrap()
            .contains("*.asset filter=lfs")
    );
    f.invoke(Action::LfsPattern {
        pattern: "*.asset".into(),
        track: false,
    });
    assert!(
        !fs::read_to_string(&attrs)
            .unwrap_or_default()
            .contains("*.asset filter=lfs")
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn tag_and_worktree_actions_refuse_targets_that_changed_since_review() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let rev = |value: &str| String::from_utf8_lossy(&f.git_command(&["rev-parse", value])).trim().to_owned();
    f.git_command(&["tag", "-a", "-m", "reviewed", "reviewed", "HEAD~1"]);
    let attempt = |action: Action| {
        let snapshot = f.git.inspect(&f.root, &cancel).unwrap();
        f.git.execute_repository_action(&snapshot, &action, None, None, None)
    };
    // The review showed another commit: the tag stays.
    let moved = attempt(Action::DeleteTag { name: "reviewed".into(), target: rev("HEAD") });
    assert!(matches!(moved, Err(shovel_core::operation::Error::Code("TagChanged"))));
    let tagged = f.invoke(Action::DeleteTag { name: "reviewed".into(), target: rev("HEAD~1") });
    assert!(!tagged.references.iter().any(|r| r.name == "refs/tags/reviewed"));

    let linked = f.directory.path().join("linked");
    f.git_command(&["worktree", "add", "-b", "linked", linked.to_str().unwrap()]);
    let listed = f.git.worktrees(&f.root, &cancel).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed[0].main && listed[1].branch.as_deref() == Some("refs/heads/linked"));
    let prune = attempt(Action::PruneWorktrees { expected: vec![linked.clone()] });
    assert!(matches!(prune, Err(shovel_core::operation::Error::Code("WorktreePruneChanged"))));
    let main = attempt(Action::RemoveWorktree { path: f.root.clone(), force: true });
    assert!(matches!(main, Err(shovel_core::operation::Error::Code("WorktreeRemoveCurrent"))));
    assert!(linked.join("file.txt").exists());
}
