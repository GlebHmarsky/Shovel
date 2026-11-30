#![cfg(windows)]
//! Staging, unstaging and discarding selected diff lines in disposable repositories.
use shovel_core::{
    diff::{FileDiff, LineKind},
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::{Action, Completed, Context, Error, Group, LineTarget},
};
use std::{fs, path::Path, sync::Arc};

fn command(git: &Git, root: &Path, args: &[&str]) -> String {
    let output = process::run(
        &git.request(root, args.iter().copied(), Lifetime::AcceptedCommand, 1024 * 1024),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(output.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}
/// A repository with `files` committed, under an isolated configuration.
fn fixture(autocrlf: bool, files: &[(&str, &str)]) -> (tempfile::TempDir, Git) {
    let temp = tempfile::tempdir().unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    let config = temp.path().join("isolated.config");
    fs::write(&config, format!("[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = {autocrlf}\n[commit]\ngpgsign = false\n")).unwrap();
    git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let root = temp.path().join("repo");
    fs::create_dir(&root).unwrap();
    command(&git, &root, &["init", "--initial-branch=main"]);
    for (name, contents) in files {
        fs::write(root.join(name), contents).unwrap();
    }
    command(&git, &root, &["add", "--all"]);
    command(&git, &root, &["commit", "-m", "base"]);
    (temp, git)
}
fn context(git: &Git, root: &Path) -> Context {
    git.working_copy(root, &Cancellation::default()).unwrap()
}
fn diff(git: &Git, context: &Context, group: Group, path: &str) -> FileDiff {
    let entry = context.change(group, path).unwrap_or_else(|| panic!("{group:?} {path}: {:?}", context.entries));
    git.file_diff_preview(context, entry, &Cancellation::default()).unwrap()
}
/// Runs `target` on the changed lines of `path`'s diff whose text is in `texts`.
fn lines(
    git: &Git,
    context: &Context,
    group: Group,
    path: &str,
    texts: &[(LineKind, &str)],
    target: LineTarget,
) -> Result<Completed, Error> {
    let shown = diff(git, context, group, path);
    let selected = texts
        .iter()
        .map(|(kind, text)| {
            shown.lines.iter().position(|line| line.kind == *kind && line.text == *text)
                .unwrap_or_else(|| panic!("{kind:?} {text:?} in {:?}", shown.lines))
        })
        .collect();
    let action = Action::Lines {
        change: context.change(group, path).unwrap().clone().into(),
        diff: Arc::new(shown),
        lines: selected,
        target,
    };
    git.execute_working_for_editor(context, &action, None)
}
fn applied(result: Result<Completed, Error>) -> Context {
    let result = result.unwrap();
    assert!(result.succeeded(), "{:?}", result.command);
    result.updated.unwrap()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn selected_crlf_lines_stage_unstage_and_discard_without_touching_the_rest() {
    let base = "one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n";
    let (temp, git) = fixture(false, &[("file.txt", base), ("other.txt", "other\n")]);
    let root = &temp.path().join("repo");
    let modified = "one\r\nadded A\r\nadded B\r\nTWO\r\nthree\r\nfive\r\nadded C\r\n";
    fs::write(root.join("file.txt"), modified).unwrap();
    use LineKind::{Added, Removed};

    // One added line of several, then one removed line on its own.
    let context = applied(lines(&git, &context(&git, root), Group::Unstaged, "file.txt", &[(Added, "added B\r")], LineTarget::Stage));
    assert_eq!(command(&git, root, &["show", ":file.txt"]), "one\r\ntwo\r\nadded B\r\nthree\r\nfour\r\nfive\r\n");
    let context = applied(lines(&git, &context, Group::Unstaged, "file.txt", &[(Removed, "four\r")], LineTarget::Stage));
    assert_eq!(command(&git, root, &["show", ":file.txt"]), "one\r\ntwo\r\nadded B\r\nthree\r\nfive\r\n");
    // A mixed selection in one hunk: a replacement pair and an addition from another hunk.
    let context = applied(lines(&git, &context, Group::Unstaged, "file.txt",
        &[(Removed, "two\r"), (Added, "TWO\r"), (Added, "added C\r")], LineTarget::Stage));
    assert_eq!(command(&git, root, &["show", ":file.txt"]), "one\r\nadded B\r\nTWO\r\nthree\r\nfive\r\nadded C\r\n");
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), modified, "staging never writes the worktree");

    // Unstaging selected lines returns them to the unstaged side only.
    let context = applied(lines(&git, &context, Group::Staged, "file.txt", &[(Added, "added B\r"), (Removed, "four\r")], LineTarget::Unstage));
    assert_eq!(command(&git, root, &["show", ":file.txt"]), "one\r\nTWO\r\nthree\r\nfour\r\nfive\r\nadded C\r\n");
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), modified);

    // Discarding selected lines rewrites only those lines of the worktree file.
    let context = applied(lines(&git, &context, Group::Unstaged, "file.txt", &[(Added, "added A\r"), (Removed, "four\r")], LineTarget::Discard));
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), "one\r\nadded B\r\nTWO\r\nthree\r\nfour\r\nfive\r\nadded C\r\n");
    assert_eq!(command(&git, root, &["show", ":file.txt"]), "one\r\nTWO\r\nthree\r\nfour\r\nfive\r\nadded C\r\n");

    // A diff shown before another program changed the index refuses instead of applying.
    let shown = diff(&git, &context, Group::Unstaged, "file.txt");
    fs::write(root.join("other.txt"), "changed elsewhere\n").unwrap();
    command(&git, root, &["add", "other.txt"]);
    let index = command(&git, root, &["ls-files", "--stage"]);
    let line = shown.lines.iter().position(|line| line.kind == Added).unwrap();
    let action = Action::Lines {
        change: context.change(Group::Unstaged, "file.txt").unwrap().clone().into(),
        diff: Arc::new(shown),
        lines: vec![line],
        target: LineTarget::Stage,
    };
    assert!(matches!(git.execute_working_for_editor(&context, &action, None), Err(Error::Stale | Error::LineStale)));
    assert_eq!(command(&git, root, &["ls-files", "--stage"]), index);
    // So does a worktree file that changed after its diff was shown.
    let context = self::context(&git, root);
    let shown = diff(&git, &context, Group::Unstaged, "file.txt");
    fs::write(root.join("file.txt"), "rewritten\r\n").unwrap();
    let action = Action::Lines {
        change: context.change(Group::Unstaged, "file.txt").unwrap().clone().into(),
        diff: Arc::new(shown),
        lines: vec![line],
        target: LineTarget::Discard,
    };
    assert!(matches!(git.execute_working_for_editor(&context, &action, None), Err(Error::Stale | Error::LineStale)));
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), "rewritten\r\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn new_files_missing_final_newlines_and_unsupported_content() {
    let (temp, git) = fixture(true, &[("tail.txt", "a\nb"), ("gone.txt", "x\ny\nz\n"), ("tracked.lfs", "plain\n"), ("data.bin", "x\0y")]);
    let root = &temp.path().join("repo");
    use LineKind::{Added, Removed};

    // Appending after a last line without a newline stages the new ending with it.
    fs::write(root.join("tail.txt"), "a\nb\nc\nd").unwrap();
    fs::remove_file(root.join("gone.txt")).unwrap();
    let context = applied(lines(&git, &context(&git, root), Group::Unstaged, "tail.txt", &[(Added, "c")], LineTarget::Stage));
    assert_eq!(command(&git, root, &["show", ":tail.txt"]), "a\nb\nc\n");
    // One line of a deleted file is staged as a modification; the file stays tracked.
    applied(lines(&git, &context, Group::Unstaged, "gone.txt", &[(Removed, "y")], LineTarget::Stage));
    assert_eq!(command(&git, root, &["show", ":gone.txt"]), "x\nz\n");

    // Part of a new CRLF file is staged in Git's normalized form, then partly unstaged.
    fs::write(root.join("new.txt"), "first\r\nsecond\r\nthird\r\n").unwrap();
    let context = applied(lines(&git, &self::context(&git, root), Group::Untracked, "new.txt",
        &[(Added, "first"), (Added, "third")], LineTarget::Stage));
    assert_eq!(command(&git, root, &["show", ":new.txt"]), "first\nthird\n");
    let context = applied(lines(&git, &context, Group::Staged, "new.txt", &[(Added, "third")], LineTarget::Unstage));
    assert_eq!(command(&git, root, &["show", ":new.txt"]), "first\n");
    // Discarding a new file's line keeps the worktree's line endings.
    applied(lines(&git, &context, Group::Unstaged, "new.txt", &[(Added, "second")], LineTarget::Discard));
    assert_eq!(fs::read_to_string(root.join("new.txt")).unwrap(), "first\r\nthird\r\n");

    // LFS-filtered and binary files refuse line staging and keep their index.
    fs::write(root.join(".gitattributes"), "*.lfs filter=lfs diff=lfs merge=lfs -text\n").unwrap();
    fs::write(root.join("tracked.lfs"), "plain\nmore\n").unwrap();
    fs::write(root.join("data.bin"), "x\0z").unwrap();
    let context = self::context(&git, root);
    let index = command(&git, root, &["ls-files", "--stage"]);
    let shown = diff(&git, &context, Group::Unstaged, "tracked.lfs");
    let added = shown.lines.iter().position(|line| line.kind == Added);
    let action = |path: &str, diff: FileDiff, lines: Vec<usize>| Action::Lines {
        change: context.change(Group::Unstaged, path).unwrap().clone().into(),
        diff: Arc::new(diff),
        lines,
        target: LineTarget::Stage,
    };
    let refused = git.execute_working_for_editor(&context, &action("tracked.lfs", shown.clone(), added.into_iter().collect()), None);
    assert!(matches!(refused, Err(Error::LineFiltered | Error::LineContent)), "{:?}", refused.map(|r| r.command));
    let binary = diff(&git, &context, Group::Unstaged, "data.bin");
    assert!(binary.lines.is_empty());
    let refused = git.execute_working_for_editor(&context, &action("data.bin", binary, vec![0]), None);
    assert!(matches!(refused, Err(Error::LineContent)), "{:?}", refused.map(|r| r.command));
    assert_eq!(command(&git, root, &["ls-files", "--stage"]), index);
}
