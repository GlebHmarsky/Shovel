#![cfg(windows)]
use shovel_core::{
    git::Git,
    historical::Target,
    process::{self, Cancellation, Lifetime},
};
use std::{fs, path::Path};
fn command(git: &Git, root: &Path, args: &[&str]) -> Vec<u8> {
    let result = process::run(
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
    assert!(result.command_succeeded(), "{result:?}");
    result.stdout
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn immutable_exports_and_reviewed_restore_preserve_index_and_reject_changed_work() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    fs::create_dir(&root).unwrap();
    let config = temp.path().join("gitconfig");
    fs::write(&config, "[user]\nname=Fixture\nemail=test@example.invalid\n[core]\nautocrlf=false\n[commit]\ngpgsign=false\n").unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, &root, &["init", "--initial-branch=main"]);
    let name = "-שלום file.txt";
    fs::write(root.join(name), "old\n").unwrap();
    fs::write(root.join("unrelated.txt"), "keep\n").unwrap();
    command(&git, &root, &["add", "--", name, "unrelated.txt"]);
    command(&git, &root, &["commit", "-m", "initial"]);
    let old = String::from_utf8(command(&git, &root, &["rev-parse", "HEAD"]))
        .unwrap()
        .trim()
        .to_owned();
    command(&git, &root, &["mv", "--", name, "renamed.txt"]);
    command(&git, &root, &["commit", "-m", "rename"]);
    fs::write(root.join("renamed.txt"), "staged\n").unwrap();
    command(&git, &root, &["add", "--", "renamed.txt"]);
    fs::write(root.join("renamed.txt"), "working\n").unwrap();
    let snapshot = git.inspect(&root, &Cancellation::default()).unwrap();
    let target = Target {
        repository: snapshot,
        commit: Some(old),
        path: name.into(),
    };
    let index = fs::read(root.join(".git/index")).unwrap();
    let destination = temp.path().join("saved.txt");
    git.export_historical(&target, &destination).unwrap();
    assert_eq!(fs::read(&destination).unwrap(), b"old\n");
    let review = git
        .review_historical_restore(target.clone(), "renamed.txt".into())
        .unwrap();
    fs::write(root.join("renamed.txt"), "changed after review\n").unwrap();
    assert!(git.restore_historical(&review).is_err());
    assert_eq!(
        fs::read(root.join("renamed.txt")).unwrap(),
        b"changed after review\n"
    );
    let review = git
        .review_historical_restore(target.clone(), "renamed.txt".into())
        .unwrap();
    git.restore_historical(&review).unwrap();
    assert_eq!(fs::read(root.join("renamed.txt")).unwrap(), b"old\n");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(root.join("unrelated.txt")).unwrap(), b"keep\n");
    let tree = git
        .historical_tree(&target, &Cancellation::default())
        .unwrap();
    assert!(tree.iter().any(|e| e.path == name));
    let absent = Target {
        commit: None,
        ..target.clone()
    };
    let review = git
        .review_historical_restore(absent, "renamed.txt".into())
        .unwrap();
    git.restore_historical(&review).unwrap();
    assert!(!root.join("renamed.txt").exists());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    let mut invalid = target;
    invalid.commit = Some("--help".into());
    assert!(git.export_historical(&invalid, &destination).is_err());
    assert_eq!(fs::read(&destination).unwrap(), b"old\n");
    // Over the former 64 MiB capture: written whole, never truncated.
    let big: Vec<u8> = (0..64 * 1024 * 1024 + 3).map(|i| (i % 251) as u8).collect();
    fs::write(root.join("big.bin"), &big).unwrap();
    command(&git, &root, &["add", "--", "big.bin"]);
    command(&git, &root, &["commit", "-m", "big"]);
    fs::write(root.join("big.bin"), b"small").unwrap();
    let snapshot = git.inspect(&root, &Cancellation::default()).unwrap();
    let big_target = Target {
        commit: snapshot.head.clone(),
        repository: snapshot,
        path: "big.bin".into(),
    };
    assert_eq!(git.export_historical(&big_target, &destination).unwrap(), big.len());
    assert!(fs::read(&destination).unwrap() == big);
    let review = git
        .review_historical_restore(big_target, "big.bin".into())
        .unwrap();
    git.restore_historical(&review).unwrap();
    assert!(fs::read(root.join("big.bin")).unwrap() == big);
    let leftovers = fs::read_dir(root.join(".git"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".shovel-"))
        .count();
    assert_eq!(leftovers, 0);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn export_runs_native_filters_and_preserves_existing_destination_on_failure() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    fs::create_dir(&root).unwrap();
    let config = temp.path().join("gitconfig");
    fs::write(&config, "[user]\nname=Fixture\nemail=test@example.invalid\n[core]\nautocrlf=false\n[commit]\ngpgsign=false\n").unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, &root, &["init", "--initial-branch=main"]);
    fs::write(root.join(".gitattributes"), "*.txt filter=fixture\n").unwrap();
    command(
        &git,
        &root,
        &["config", "filter.fixture.smudge", "git hash-object --stdin"],
    );
    command(
        &git,
        &root,
        &["config", "filter.fixture.clean", "git hash-object --stdin"],
    );
    command(&git, &root, &["config", "filter.fixture.required", "true"]);
    fs::write(root.join("file.txt"), "clean\n").unwrap();
    command(&git, &root, &["add", "."]);
    command(&git, &root, &["commit", "-m", "filtered"]);
    let snapshot = git.inspect(&root, &Cancellation::default()).unwrap();
    let target = Target {
        commit: snapshot.head.clone(),
        repository: snapshot,
        path: "file.txt".into(),
    };
    let filtered = command(&git, &root, &["rev-parse", "HEAD:file.txt"]);
    let destination = temp.path().join("saved.txt");
    git.export_historical(&target, &destination).unwrap();
    assert_eq!(fs::read(&destination).unwrap(), filtered);
    command(&git, &root, &["config", "filter.fixture.smudge", "false"]);
    assert!(git.export_historical(&target, &destination).is_err());
    assert_eq!(fs::read(&destination).unwrap(), filtered);
    assert!(
        git.export_historical(&target, &root.join(".git/config"))
            .is_err()
    );
}
