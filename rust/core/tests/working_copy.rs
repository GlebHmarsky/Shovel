#![cfg(windows)]
use shovel_core::{
    git::Git,
    process::{self, Cancellation, Lifetime},
    working::{Action, Error, Group, MutationGate},
};
use std::{fs, path::Path, sync::OnceLock};
fn command(git: &Git, root: &Path, args: &[&str]) -> String {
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
    assert!(result.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}
/// The Git executable probe runs once per test process.
fn discovered() -> Git {
    static GIT: OnceLock<Git> = OnceLock::new();
    GIT.get_or_init(|| Git::discover(None, &Cancellation::default()).unwrap())
        .clone()
}
fn fixture() -> (tempfile::TempDir, Git) {
    let temp = tempfile::tempdir().unwrap();
    let mut git = discovered();
    let config = temp.path().join("isolated.gitconfig");
    fs::write(
        &config,
        "[user]\nname = Fixture\nemail = fixture@example.invalid\n[commit]\ngpgsign = false\n",
    )
    .unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    command(&git, temp.path(), &["init", "--initial-branch=main"]);
    (temp, git)
}

#[test]
#[ignore = "opt-in three-sample Local Changes latency fixture with 256 MiB of assets"]
fn measure_stage_unstage_rows_and_selected_diff() {
    use std::time::{Duration, Instant, SystemTime};
    let (temp, git) = fixture();
    let root = temp.path();
    command(&git, root, &["config", "core.autocrlf", "false"]);
    for index in 0..2000 {
        fs::write(root.join(format!("file-{index}.txt")), b"baseline\n").unwrap();
    }
    let mut state = 17_u32;
    let mut asset = vec![0; 4 * 1024 * 1024];
    for block in asset.as_chunks_mut::<4>().0 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        block.copy_from_slice(&state.to_le_bytes());
    }
    asset[0] = 0;
    let assets: Vec<_> = (0..64)
        .map(|index| root.join(format!("asset-{index}.uasset")))
        .collect();
    for path in &assets {
        fs::write(path, &asset).unwrap();
    }
    command(&git, root, &["add", "."]);
    command(&git, root, &["commit", "-m", "Fixture"]);
    let tip = command(&git, root, &["rev-parse", "HEAD"]);
    for index in 0..1000 {
        fs::write(root.join(format!(".git/refs/heads/fixture-{index}")), &tip).unwrap();
    }
    let cancel = Cancellation::default();
    let target = "file-0.txt";
    for sample in 1..=3 {
        let timestamp = SystemTime::now() + Duration::from_secs(sample + 1);
        for path in &assets {
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(timestamp)
                .unwrap();
        }
        fs::write(root.join(target), format!("changed {sample}\n")).unwrap();
        let mut context = git.working_copy(root, &cancel).unwrap();
        assert_eq!(
            context
                .repository
                .references
                .iter()
                .filter(|r| r.name.starts_with("refs/heads/"))
                .count(),
            1001
        );
        for (before, after) in [
            (Group::Unstaged, Group::Staged),
            (Group::Staged, Group::Unstaged),
        ] {
            let selection = vec![context.change(before, target).unwrap().clone()];
            let (name, action) = if before == Group::Unstaged {
                ("stage", Action::Stage(selection))
            } else {
                ("unstage", Action::Unstage(selection))
            };
            let started = Instant::now();
            let result = git
                .execute_working_for_editor(&context, &action, None)
                .unwrap();
            let command_ms = result.command.elapsed.as_secs_f64() * 1000.0;
            let validation_ms = result.validation_elapsed.as_secs_f64() * 1000.0;
            let reconciliation_ms = result.reconciliation_elapsed.as_secs_f64() * 1000.0;
            assert!(result.succeeded());
            assert!(result.needs_full_scan);
            context = result.updated.unwrap();
            let entry = context.change(after, target).unwrap();
            let rows_ms = started.elapsed().as_secs_f64() * 1000.0;
            let diff = git.file_diff_preview(&context, entry, &cancel).unwrap();
            assert!(diff.lines.iter().any(|line| line.text == format!("changed {sample}")));
            let diff_ms = started.elapsed().as_secs_f64() * 1000.0;
            let wider = Instant::now();
            let full = git.working_copy(root, &cancel).unwrap();
            let full_ms = wider.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(full.entries, context.entries);
            assert_eq!(full.index_stamp, context.index_stamp);
            println!(
                "sample={sample} action={name} validation_ms={validation_ms:.1} command_ms={command_ms:.1} reconciliation_ms={reconciliation_ms:.1} rows_ms={rows_ms:.1} diff_ms={diff_ms:.1} wider_ms={full_ms:.1}"
            );
        }
    }
    assert_eq!(fs::read(&assets[0]).unwrap(), asset);
    assert_eq!(command(&git, root, &["show", ":file-0.txt"]), "baseline\n");
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn targeted_index_actions_fall_back_when_a_native_hook_stages_a_file_or_moves_head() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    for file in ["chosen", "other"] {
        fs::write(root.join(file), "base\n").unwrap();
    }
    command(&git, root, &["add", "."]);
    command(&git, root, &["commit", "-m", "base"]);
    for file in ["chosen", "other"] {
        fs::write(root.join(file), "changed\n").unwrap();
    }
    let review = git.working_copy(root, &cancel).unwrap();
    let chosen = review.change(Group::Unstaged, "chosen").unwrap().clone();
    fs::write(
        root.join(".git/hooks/post-index-change"),
        "#!/bin/sh\nif test ! -f .git/ran-hook; then touch .git/ran-hook; git add -- other; fi\n",
    )
    .unwrap();
    let result = git
        .execute_working_for_editor(&review, &Action::Stage(vec![chosen]), None)
        .unwrap();
    assert!(result.succeeded() && !result.needs_full_scan);
    let updated = result.updated.unwrap();
    for file in ["chosen", "other"] {
        assert!(updated.change(Group::Staged, file).is_some());
    }
    assert_eq!(
        updated.entries,
        git.working_copy(root, &cancel).unwrap().entries
    );

    // A hook that moves HEAD leaves the index alone; the reconciling status's
    // branch header still refuses the path-limited result.
    let other = updated.change(Group::Staged, "other").unwrap().clone();
    fs::write(
        root.join(".git/hooks/post-index-change"),
        "#!/bin/sh\nif test ! -f .git/moved-head; then touch .git/moved-head; git update-ref HEAD \"$(git commit-tree 'HEAD^{tree}' -p HEAD -m hook)\"; fi\n",
    )
    .unwrap();
    let result = git
        .execute_working_for_editor(&updated, &Action::Unstage(vec![other]), None)
        .unwrap();
    assert!(root.join(".git/moved-head").exists());
    assert!(result.succeeded() && !result.needs_full_scan);
    let moved = result.updated.unwrap();
    assert_eq!(moved.repository.head.as_deref(), Some(command(&git, root, &["rev-parse", "HEAD"]).trim()));
    assert!(moved.change(Group::Unstaged, "other").is_some());

    // A path-limited result lends its directories to the full read that follows,
    // which still reads refs, configuration and status. A changed configuration
    // (here core.worktree) sends that read back through rev-parse.
    let chosen = moved.change(Group::Staged, "chosen").unwrap().clone();
    let result = git
        .execute_working_for_editor(&moved, &Action::Unstage(vec![chosen]), None)
        .unwrap();
    assert!(result.succeeded() && result.needs_full_scan);
    let partial = result.updated.unwrap();
    let follow_up = git.working_copy_after(root, Some(&partial), &cancel).unwrap();
    let fresh = git.working_copy(root, &cancel).unwrap();
    assert_eq!(follow_up.entries, fresh.entries);
    assert_eq!(follow_up.repository.head, fresh.repository.head);
    assert_eq!(follow_up.index_stamp, fresh.index_stamp);
    let elsewhere = root.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    command(&git, root, &["config", "core.worktree", elsewhere.to_str().unwrap()]);
    assert!(git.working_copy(root, &cancel).is_err());
    assert!(git.working_copy_after(root, Some(&partial), &cancel).is_err());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn initial_stage_unstage_commit_and_partial_staging_preserve_exact_content() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    let file = "-שלום [literal].txt";
    fs::write(root.join(file), "first\n").unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    let chosen = review
        .entries
        .iter()
        .find(|e| e.path == file)
        .unwrap()
        .clone();
    let staged = git
        .execute_working(&review, &Action::Stage(vec![chosen]), None)
        .unwrap();
    assert!(staged.command.success());
    let staged = staged.updated.unwrap();
    let row = staged
        .entries
        .iter()
        .find(|e| e.path == file && e.group == Group::Staged)
        .unwrap()
        .clone();
    let unstage = git
        .execute_working(&staged, &Action::Unstage(vec![row]), None)
        .unwrap();
    assert!(unstage.command.success());
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "first\n");
    let review = unstage.updated.unwrap();
    let selected = review
        .entries
        .iter()
        .filter(|e| e.path == file)
        .cloned()
        .collect();
    let stage = git
        .execute_working(&review, &Action::Stage(selected), None)
        .unwrap();
    assert!(stage.command.success());
    let review = stage.updated.unwrap();
    let result = git
        .execute_working(
            &review,
            &Action::Commit {
                message: "Initial שלום\n\nbody\n".into(),
                amend: false,
            },
            None,
        )
        .unwrap();
    assert!(result.command.success());
    assert!(result.commit.is_some());
    assert_eq!(
        command(&git, root, &["show", &format!("HEAD:{file}")]),
        "first\n"
    );
    fs::write(root.join(file), "staged\n").unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    let selected = review
        .entries
        .iter()
        .filter(|e| e.path == file)
        .cloned()
        .collect();
    let result = git
        .execute_working(&review, &Action::Stage(selected), None)
        .unwrap();
    assert!(result.command.success());
    fs::write(root.join(file), "working\n").unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    assert_eq!(review.entries.iter().filter(|e| e.path == file).count(), 2);
    assert!(
        git.working_diff(
            &review,
            review
                .entries
                .iter()
                .find(|e| e.path == file && e.group == Group::Staged)
                .unwrap(),
            &cancel
        )
        .unwrap()
        .contains("+staged")
    );
    let chosen = review
        .entries
        .iter()
        .find(|e| e.path == file && e.group == Group::Staged)
        .unwrap()
        .clone();
    let result = git
        .execute_working(&review, &Action::Unstage(vec![chosen]), None)
        .unwrap();
    assert!(result.command.success());
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "working\n");
    assert_eq!(
        command(&git, root, &["show", &format!(":{file}")]),
        "first\n"
    );
}
/// What hooks see reaches every repository that has one, and 0.91.1 shipped a leak of
/// Shovel's own environment into them. About 30 Git starts, so slow tier, but CI runs it on
/// every Beta (`.github/workflows/rust-windows.yml`).
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stage_and_commit_give_hooks_a_terminal_environment_and_keep_hash_lines() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    fs::write(root.join("[b].txt"), "selected\n").unwrap();
    fs::write(root.join("b.txt"), "a glob would match this\n").unwrap();
    fs::write(
        root.join(".git/hooks/pre-commit"),
        "#!/bin/sh\necho \"literal=${GIT_LITERAL_PATHSPECS-unset} index=${GIT_INDEX_FILE-unset}\" > .git/hook.log\ngit diff --cached --name-only -- '*.txt' >> .git/hook.log\n",
    )
    .unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    let row = review.entries.iter().find(|e| e.path == "[b].txt").unwrap().clone();
    let staged = git.execute_working(&review, &Action::Stage(vec![row]), None).unwrap();
    assert!(staged.command.success());
    // The path is literal: the glob `[b].txt` would also stage `b.txt`.
    assert_eq!(command(&git, root, &["diff", "--cached", "--name-only"]), "[b].txt\n");
    let message = "#123 Fix the parser\n\n# Heading\nbody";
    let result = git
        .execute_working(
            &staged.updated.unwrap(),
            &Action::Commit { message: message.into(), amend: false },
            None,
        )
        .unwrap();
    assert!(result.command.success(), "{}", String::from_utf8_lossy(&result.command.stderr));
    assert_eq!(command(&git, root, &["log", "-1", "--format=%B"]).trim_end(), message);
    let log = fs::read_to_string(root.join(".git/hook.log")).unwrap();
    let (environment, globbed) = log.split_once('\n').unwrap();
    assert!(environment.starts_with("literal=unset index=") && !environment.contains("shovel"), "{log}");
    assert_eq!(globbed, "[b].txt\n");
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_rejects_changed_index_but_accepts_stat_refresh() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    fs::write(root.join("a"), "one\n").unwrap();
    command(&git, root, &["add", "--", "a"]);
    let review = git.working_copy(root, &cancel).unwrap();
    command(&git, root, &["update-index", "--refresh"]);
    assert_eq!(
        review.index_stamp,
        git.semantic_index(&review.repository, &cancel).unwrap()
    );
    let result = git
        .execute_working(
            &review,
            &Action::Commit {
                message: "one".into(),
                amend: false,
            },
            None,
        )
        .unwrap();
    assert!(result.command.success());
    fs::write(root.join("a"), "two\n").unwrap();
    command(&git, root, &["add", "--", "a"]);
    let review = git.working_copy(root, &cancel).unwrap();
    fs::write(root.join("a"), "three\n").unwrap();
    command(&git, root, &["add", "--", "a"]);
    assert!(matches!(
        git.execute_working(
            &review,
            &Action::Commit {
                message: "must not commit".into(),
                amend: false
            },
            None
        ),
        Err(Error::Stale)
    ));
    assert_eq!(command(&git, root, &["show", ":a"]), "three\n");
    assert_eq!(
        command(&git, root, &["log", "-1", "--format=%s"]).trim(),
        "one"
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_native_hook_retains_index_and_reports_failure() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    fs::write(root.join("file"), "payload\n").unwrap();
    command(&git, root, &["add", "--", "file"]);
    fs::write(
        root.join(".git/hooks/pre-commit"),
        "#!/bin/sh\nprintf 'blocked by fixture\\n' >&2\nexit 1\n",
    )
    .unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    let result = git
        .execute_working(
            &review,
            &Action::Commit {
                message: "retained message".into(),
                amend: false,
            },
            None,
        )
        .unwrap();
    assert!(!result.command.success());
    assert!(
        String::from_utf8(result.command.stderr)
            .unwrap()
            .contains("blocked by fixture")
    );
    assert_eq!(review.index_stamp, result.updated.unwrap().index_stamp);
    assert!(result.commit.is_none());
    assert_eq!(command(&git, root, &["show", ":file"]), "payload\n");
}

#[test]
#[ignore = "opt-in native commit-signing acceptance using Git for Windows OpenSSH"]
fn commit_honors_configured_ssh_signing_and_preserves_the_index_on_failure() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    let signing = tempfile::tempdir().unwrap();
    let key = signing.path().join("fixture signing key");
    let ssh_keygen = git
        .executable
        .ancestors()
        .map(|path| path.join("usr/bin/ssh-keygen.exe"))
        .find(|path| path.is_file())
        .expect("Git for Windows OpenSSH signer");
    let keygen = process::Request::new(
        ssh_keygen.clone(),
        signing.path().into(),
        ["-q", "-t", "ed25519", "-N", "", "-f", key.to_str().unwrap()],
    );
    assert!(process::run(&keygen, &cancel, None).unwrap().success());
    let signers = signing.path().join("allowed signers");
    let public_key = fs::read_to_string(key.with_extension("pub")).unwrap();
    fs::write(&signers, format!("fixture@example.invalid {public_key}")).unwrap();
    for (name, value) in [
        ("commit.gpgSign", "true"),
        ("gpg.format", "ssh"),
        ("gpg.ssh.program", ssh_keygen.to_str().unwrap()),
        ("gpg.ssh.allowedSignersFile", signers.to_str().unwrap()),
        ("user.signingKey", key.to_str().unwrap()),
    ] {
        command(&git, root, &["config", "--local", name, value]);
    }
    let commit = |message: &str| {
        let review = git.working_copy(root, &cancel).unwrap();
        git.execute_working(
            &review,
            &Action::Commit {
                message: message.into(),
                amend: false,
            },
            None,
        )
        .unwrap()
    };
    fs::write(root.join("file"), "signed contents\n").unwrap();
    command(&git, root, &["add", "--", "file"]);
    let signed = commit("signed through Shovel");
    assert!(signed.command.success(), "{:?}", signed.command);
    let head = command(&git, root, &["rev-parse", "HEAD"]);
    assert_eq!(signed.commit.as_deref(), Some(head.trim()));
    command(&git, root, &["verify-commit", "HEAD"]);

    command(
        &git,
        root,
        &["config", "--local", "user.signingKey", "missing-fixture-key"],
    );
    fs::write(root.join("file"), "retain in index\n").unwrap();
    command(&git, root, &["add", "--", "file"]);
    let index = git.working_copy(root, &cancel).unwrap().index_stamp;
    let failed = commit("signing failure");
    assert!(!failed.command.success());
    assert!(failed.commit.is_none());
    assert_eq!(failed.updated.unwrap().index_stamp, index);
    assert_eq!(command(&git, root, &["rev-parse", "HEAD"]), head);
    assert_eq!(command(&git, root, &["show", ":file"]), "retain in index\n");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn commit_reports_the_created_object_when_a_post_commit_hook_moves_head() {
    let (temp, git) = fixture();
    let root = temp.path();
    command(&git, root, &["commit", "--allow-empty", "-m", "base"]);
    let before = command(&git, root, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    fs::write(root.join("change"), b"reviewed work").unwrap();
    command(&git, root, &["add", "change"]);
    fs::write(
        root.join(".git/hooks/post-commit"),
        "#!/bin/sh\ngit rev-parse HEAD > .git/fixture-created\ngit update-ref HEAD HEAD^ HEAD\n",
    )
    .unwrap();
    let review = git.working_copy(root, &Cancellation::default()).unwrap();
    let result = git
        .execute_working(
            &review,
            &Action::Commit {
                message: "reviewed commit".into(),
                amend: false,
            },
            None,
        )
        .unwrap();
    assert!(result.succeeded());
    let created = fs::read_to_string(root.join(".git/fixture-created")).unwrap();
    assert_ne!(before, created.trim());
    assert_eq!(result.commit.as_deref(), Some(created.trim()));
    assert_eq!(
        result.updated.unwrap().repository.head.as_deref(),
        Some(before.as_str())
    );
}
#[test]
fn linked_worktree_gate_conflicts_on_another_thread() {
    let (temp, git) = fixture();
    let root = temp.path();
    let snapshot = git.inspect(root, &Cancellation::default()).unwrap();
    let common = snapshot.common_directory;
    let guard = MutationGate::acquire(&common, false).unwrap();
    let other = std::thread::spawn(move || {
        matches!(
            MutationGate::acquire(&common, false),
            Err(Error::OtherInstance)
        )
    });
    assert!(other.join().unwrap());
    drop(guard);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn standard_lfs_status_hashes_hydrated_content_without_running_helpers() {
    use sha2::{Digest, Sha256};
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    let asset = b"hydrated asset content\n";
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{:x}\nsize {}\n",
        Sha256::digest(asset),
        asset.len()
    );
    fs::write(root.join("art.asset"), pointer).unwrap();
    fs::write(root.join(".gitattributes"), "*.asset filter=lfs\n").unwrap();
    command(&git, root, &["add", "--all"]);
    command(&git, root, &["commit", "-m", "pointer"]);
    fs::write(
        root.join(".git/fixture-lfs"),
        "[filter \"lfs\"]\nclean = git-lfs clean -- %f\nprocess = git-lfs filter-process\nrequired\n",
    )
    .unwrap();
    command(
        &git,
        root,
        &["config", "--add", "include.path", "fixture-lfs"],
    );
    fs::write(root.join("art.asset"), asset).unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    assert!(!review.entries.iter().any(|e| e.path == "art.asset"));
    assert_eq!(
        review.config_stamp,
        git.config_stamp(root, &cancel).unwrap()
    );
    assert!(
        !git.has_local_changes(root, Some(&review.repository.identity.fingerprint), &cancel)
            .unwrap()
    );
    let mut changed = asset.to_vec();
    changed[0] = b'X';
    fs::write(root.join("art.asset"), changed).unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    assert!(
        review
            .entries
            .iter()
            .any(|e| e.path == "art.asset" && e.group == Group::Unstaged)
    );
    // A custom clean transform must not be mistaken for standard LFS semantics.
    command(
        &git,
        root,
        &[
            "config",
            "filter.lfs.clean",
            "sh -c 'touch helper-ran; exit 1'",
        ],
    );
    fs::write(root.join("art.asset"), asset).unwrap();
    let review = git.working_copy(root, &cancel).unwrap();
    assert!(review.entries.iter().any(|e| e.path == "art.asset"));
    assert!(!root.join("helper-ran").exists());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn editor_stage_keeps_working_when_other_paths_change_or_a_selection_disappears() {
    let (temp, git) = fixture();
    let root = temp.path();
    fs::write(root.join("one"), b"base").unwrap();
    fs::write(root.join("other"), b"base").unwrap();
    command(&git, root, &["add", "--", "one", "other"]);
    command(&git, root, &["commit", "-m", "base"]);
    fs::write(root.join("one"), b"original change").unwrap();
    fs::write(root.join("vanishing"), b"untracked").unwrap();
    let cancel = Cancellation::default();
    let before = git.working_copy(root, &cancel).unwrap();
    let one = before.change(Group::Unstaged, "one").unwrap().clone();
    let gone = before.change(Group::Untracked, "vanishing").unwrap().clone();
    fs::remove_file(root.join("vanishing")).unwrap();
    fs::write(root.join("one"), b"latest change").unwrap();
    fs::write(root.join("other"), b"external stage").unwrap();
    command(&git, root, &["add", "--", "other"]);

    let result = git.execute_working_for_editor(&before, &Action::Stage(vec![one, gone.clone()]), None).unwrap();
    assert!(result.succeeded());
    assert_eq!(command(&git, root, &["show", ":one"]), "latest change");
    assert_eq!(command(&git, root, &["show", ":other"]), "external stage");
    assert!(matches!(
        git.execute_working_for_editor(&before, &Action::Stage(vec![gone]), None),
        Err(Error::SelectionGone)
    ));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn editor_stage_reconciles_a_split_index_through_git() {
    let (temp, git) = fixture();
    let root = temp.path();
    fs::write(root.join("file"), b"base").unwrap();
    command(&git, root, &["add", "--", "file"]);
    command(&git, root, &["commit", "-m", "base"]);
    command(&git, root, &["update-index", "--split-index"]);
    fs::write(root.join("file"), b"updated").unwrap();
    let cancel = Cancellation::default();
    let before = git.working_copy(root, &cancel).unwrap();
    let entry = before.change(Group::Unstaged, "file").unwrap().clone();
    let result = git.execute_working_for_editor(&before, &Action::Stage(vec![entry]), None).unwrap();
    assert!(result.succeeded());
    let updated = result.updated.unwrap();
    let full = git.working_copy(root, &cancel).unwrap();
    assert_eq!(updated.index_stamp, full.index_stamp);
    assert_eq!(updated.entries, full.entries);
    assert_eq!(command(&git, root, &["show", ":file"]), "updated");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn reused_directories_still_read_fresh_refs_and_reject_another_repository() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    fs::write(root.join("file"), b"base").unwrap();
    command(&git, root, &["add", "--", "file"]);
    command(&git, root, &["commit", "-m", "base"]);
    let verified = git.inspect(root, &cancel).unwrap();
    // Changed after the history read: the reused directories must not carry old refs.
    command(&git, root, &["commit", "--allow-empty", "-m", "later"]);
    fs::write(root.join("file"), b"changed").unwrap();
    let head = command(&git, root, &["rev-parse", "HEAD"]);
    let review = git.working_copy_verified(root, Some(&verified), None, &cancel).unwrap();
    assert_eq!(review.repository.head.as_deref(), Some(head.trim()));
    assert_eq!(review.entries, git.working_copy(root, &cancel).unwrap().entries);
    assert!(review.change(Group::Unstaged, "file").is_some());
    let (other, _) = fixture();
    command(&git, other.path(), &["commit", "--allow-empty", "-m", "other"]);
    let foreign = git.inspect(other.path(), &cancel).unwrap();
    let review = git.working_copy_verified(root, Some(&foreign), None, &cancel).unwrap();
    assert_eq!(review.repository.identity, verified.identity);
    assert_eq!(review.repository.head.as_deref(), Some(head.trim()));
}

#[test]
fn reading_named_paths_again_equals_a_full_read_or_asks_for_one() {
    let (temp, git) = fixture();
    let root = temp.path();
    for name in ["kept.txt", "edited.txt", "gone.txt", "staged.txt"] {
        fs::write(root.join(name), "base
").unwrap();
    }
    command(&git, root, &["add", "."]);
    command(&git, root, &["commit", "-qm", "base"]);
    fs::write(root.join("kept.txt"), "kept edit
").unwrap();
    fs::write(root.join("staged.txt"), "staged
").unwrap();
    command(&git, root, &["add", "staged.txt"]);
    let cancel = Cancellation::default();
    let context = git.working_copy(root, &cancel).unwrap();
    // Worktree-only changes: an edit, a deletion, a new file in a new folder.
    fs::write(root.join("edited.txt"), "edit
").unwrap();
    fs::remove_file(root.join("gone.txt")).unwrap();
    fs::create_dir(root.join("new")).unwrap();
    fs::write(root.join("new/file.txt"), "new
").unwrap();
    fs::write(root.join("staged.txt"), "staged, then edited
").unwrap();
    let paths = ["edited.txt", "gone.txt", "new", "staged.txt"].map(String::from).into();
    let targeted = git.refresh_paths(&context, &paths, &cancel).unwrap().unwrap();
    let full = git.working_copy(root, &cancel).unwrap();
    assert_eq!(targeted.entries, full.entries);
    assert!(full.entries.iter().any(|e| e.group == Group::Unstaged && e.path == "kept.txt"));
    // Only the index was written, with the bytes the context has: nothing to read.
    assert_eq!(git.refresh_paths(&full, &Default::default(), &cancel).unwrap().unwrap().entries, full.entries);
    // An ignore file, or an index another tool changed, needs the full read.
    let ignore = [".gitignore"].map(String::from).into();
    assert!(git.refresh_paths(&full, &ignore, &cancel).unwrap().is_none());
    command(&git, root, &["add", "edited.txt"]);
    assert!(git.refresh_paths(&full, &paths, &cancel).unwrap().is_none());
}

/// A HEAD message longer than Commit accepts is cut for Amend's prefill, on a character
/// boundary, and a MERGE_MSG that is not UTF-8 is read lossily: neither fails Local Changes.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn an_overlong_head_message_and_a_non_utf8_merge_message_still_read() {
    let (temp, git) = fixture();
    let root = temp.path();
    // The 65,536-byte cut lands inside a two-byte character.
    let message = format!("Subject\n\n{}", "é".repeat(35_000));
    fs::write(root.join(".git/long-message.txt"), &message).unwrap();
    command(&git, root, &["commit", "--quiet", "--allow-empty", "--cleanup=verbatim", "-F", ".git/long-message.txt"]);
    let cancel = Cancellation::default();
    let context = git.working_copy(root, &cancel).unwrap();
    assert_eq!(context.head_message.len(), 65_535);
    assert!(message.starts_with(&context.head_message));
    let head = command(&git, root, &["rev-parse", "HEAD"]);
    fs::write(root.join(".git/MERGE_HEAD"), head).unwrap();
    fs::write(root.join(".git/MERGE_MSG"), b"Merge \xff branch\n").unwrap();
    let context = git.working_copy(root, &cancel).unwrap();
    assert_eq!(context.repository.operations, ["merge"]);
    assert_eq!(context.merge_message, "Merge \u{fffd} branch\n");
}

/// Amend's Staged rows: the index against HEAD's first parent (the empty tree for a root
/// commit), so a file only in the last commit, a newly staged file and a file in both show
/// once each; Unstage there takes a file back to the parent's version, keeping the worktree.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn amend_view_merges_the_last_commit_with_staged_files_and_unstages_from_it() {
    let (temp, git) = fixture();
    let root = temp.path();
    let cancel = Cancellation::default();
    let paths = |view: &shovel_core::working::AmendView| {
        view.entries.iter().map(|e| (e.path.clone(), e.code)).collect::<Vec<_>>()
    };
    let unstage = |context: &shovel_core::working::Context, view: &shovel_core::working::AmendView, path: &[&str]| {
        let entries = view.entries.iter().filter(|e| path.contains(&e.path.as_str())).cloned().collect();
        let action = Action::AmendUnstage { entries, head: view.head.clone(), base: view.base.clone() };
        let done = git.execute_working(context, &action, None).unwrap();
        assert!(done.command.success(), "{:?}", done.command);
        done.updated.unwrap()
    };
    for (name, text) in [("both.txt", "one\n"), ("drop.txt", "drop\n")] {
        fs::write(root.join(name), text).unwrap();
    }
    command(&git, root, &["add", "both.txt", "drop.txt"]);
    command(&git, root, &["commit", "-m", "root"]);
    let context = git.working_copy(root, &cancel).unwrap();
    let view = git.amend_view(&context, &cancel).unwrap();
    assert_eq!(view.base, "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
    assert_eq!(paths(&view), [("both.txt".into(), 'A'), ("drop.txt".into(), 'A')]);
    let context = unstage(&context, &view, &["drop.txt"]);
    assert!(context.change(Group::Untracked, "drop.txt").is_some());

    fs::write(root.join("both.txt"), "two\n").unwrap();
    fs::write(root.join("last.txt"), "last\n").unwrap();
    command(&git, root, &["add", "both.txt", "last.txt"]);
    command(&git, root, &["commit", "-m", "last"]);
    fs::write(root.join("both.txt"), "three\n").unwrap();
    fs::write(root.join("new.txt"), "new\n").unwrap();
    command(&git, root, &["add", "both.txt", "new.txt"]);
    let context = git.working_copy(root, &cancel).unwrap();
    let view = git.amend_view(&context, &cancel).unwrap();
    assert_eq!(view.base, command(&git, root, &["rev-parse", "HEAD~1"]).trim());
    assert_eq!(paths(&view), [("both.txt".into(), 'M'), ("drop.txt".into(), 'D'), ("last.txt".into(), 'A'), ("new.txt".into(), 'A')]);
    assert!(!view.pushed);
    // The file in both shows the last commit's change and the staged one together.
    let mut shown = context.clone();
    shown.entries.retain(|e| e.group != Group::Staged);
    shown.entries.extend(view.entries.iter().cloned());
    shown.entries.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.path.cmp(&b.path)));
    let both = shown.change(Group::Staged, "both.txt").unwrap().clone();
    let diff = git.file_diff_preview_against(&shown, &both, &view.base, &cancel).unwrap();
    let text = diff.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>();
    assert!(text.contains(&"one") && text.contains(&"three") && !text.contains(&"two"), "{text:?}");
    // Any remote-tracking branch holding HEAD makes it pushed.
    command(&git, root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert!(git.amend_view(&context, &cancel).unwrap().pushed);

    let context = unstage(&context, &view, &["both.txt", "last.txt"]);
    assert_eq!(paths(&git.amend_view(&context, &cancel).unwrap()), [("drop.txt".into(), 'D'), ("new.txt".into(), 'A')]);
    assert_eq!(fs::read_to_string(root.join("both.txt")).unwrap(), "three\n");
    assert_eq!(command(&git, root, &["show", ":both.txt"]), "one\n");
    assert!(context.change(Group::Untracked, "last.txt").is_some());
    // A view read for another HEAD changes nothing.
    command(&git, root, &["commit", "--allow-empty", "-m", "moved"]);
    let moved = git.working_copy(root, &cancel).unwrap();
    let stale = Action::AmendUnstage { entries: view.entries.clone(), head: view.head.clone(), base: view.base.clone() };
    assert!(git.execute_working(&moved, &stale, None).is_err());
}