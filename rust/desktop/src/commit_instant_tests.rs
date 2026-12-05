//! Instant Commit, the Commit hand-off and rows held by Shovel's own stash push.
use super::*;
use crate::commit::pending;

/// A job of Shovel's in the scheduler, as Activity submits a stash push or a branch switch:
/// it waits for the returned sender, then runs `work`.
fn own_job(h: &Harness, key: &str, work: impl FnOnce() -> Outcome + Send + 'static) -> mpsc::Sender<()> {
    let context = h.editor.context.as_ref().unwrap();
    let (tx, rx) = mpsc::channel();
    h.editor.scheduler.submit(
        context.repository.identity.fingerprint.clone(),
        shovel_core::case::path_key(&context.repository.common_directory),
        key.into(),
        Lane::WorkingCopy,
        move || {
            let _ = rx.recv();
            work()
        },
        |_| {},
    );
    tx
}

fn row_labels(h: &mut Harness) -> Vec<(String, bool)> {
    let frame = released(h.render(vec![]));
    frame
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.is_disabled())))
        .collect()
}

fn recent_messages(h: &Harness) -> String {
    fs::read_dir(&h.editor.store.directory)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.to_string_lossy().ends_with(".recent.json"))
        .map(|path| fs::read_to_string(path).unwrap())
        .collect()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_commit_shows_at_once_and_a_refused_one_gives_back_its_files_and_message() {
    let mut h = Harness::new();
    let path = h.editor.path.clone();
    let head = h.git(&["rev-parse", "HEAD"]);
    fs::write(path.join(".git/hooks/pre-commit"), "#!/bin/sh\necho hook-refused >&2\nexit 1\n").unwrap();
    h.stage("one.txt");
    h.until(|e| !e.busy && e.context.as_ref().is_some_and(|c| !c.group(Group::Staged).is_empty()));
    // Accepted behind another job: the staged file and the message leave at once, and
    // History gets its temporary row above HEAD.
    let barrier = h.barrier();
    h.submit_commit("Refused subject");
    assert!(h.editor.context.as_ref().unwrap().group(Group::Staged).is_empty());
    assert!(h.editor.draft.is_empty());
    let row = pending::find(&path, &head).expect("History's temporary row");
    assert_eq!((row.subject.as_str(), row.created.as_deref()), ("Refused subject", None));
    assert_eq!(h.editor.commit_waiting_for(), Some(text("CommitWaitingOther")));
    drop(barrier);
    // Refused by the hook: the file, the message and the error come back; the row goes.
    h.until(|e| !e.busy && e.read_workers.idle());
    assert_eq!(h.editor.draft.subject, "Refused subject");
    assert!(h.editor.context.as_ref().unwrap().change(Group::Staged, "one.txt").is_some());
    assert!(h.editor.operation_error.is_some() && h.editor.operation_output.contains("hook-refused"));
    assert!(pending::find(&path, &head).is_none());
    // Refused again after a new message was typed: that stays, the refused one is recent.
    h.editor.open = true;
    let barrier = h.barrier();
    h.submit_commit("Refused again");
    h.editor.draft.subject = "Typed meanwhile".into();
    h.editor.edited();
    drop(barrier);
    h.until(|e| !e.busy && e.read_workers.idle() && !e.draft_saving);
    assert_eq!(h.editor.draft.subject, "Typed meanwhile");
    assert!(recent_messages(&h).contains("Refused again"));
    // Accepted: the row fills in with the commit Git created.
    fs::remove_file(path.join(".git/hooks/pre-commit")).unwrap();
    h.editor.open = true;
    h.editor.draft = drafts::Text::default();
    h.submit_commit("Created subject");
    h.until(|e| !e.busy);
    let created = h.git(&["rev-parse", "HEAD"]);
    assert_eq!(pending::find(&path, &head).and_then(|row| row.created), Some(created));
    assert!(h.editor.operation_error.is_none());
    assert!(h.editor.context.as_ref().unwrap().group(Group::Staged).is_empty());
    h.until(|e| e.read_workers.idle());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_queued_commit_follows_shovels_own_branch_switch_but_not_an_outside_one() {
    let mut h = Harness::new();
    let root = h.editor.path.clone();
    h.stage("one.txt");
    h.until(|e| !e.busy && e.context.as_ref().is_some_and(|c| !c.group(Group::Staged).is_empty()));
    let reviewed = h.editor.context.as_ref().unwrap().repository.clone();
    let fingerprint = reviewed.identity.fingerprint.clone();
    // Shovel's own "switch to a new branch" runs first and hands its result on.
    let (git, handoffs, at) = (h.editor.git.clone(), h.editor.scheduler.handoffs(), root.clone());
    let key = fingerprint.clone();
    let release = own_job(&h, "checkout:fixture", move || {
        let before = git.inspect(&at, &Cancellation::default()).unwrap();
        command(&git, &at, &["switch", "--quiet", "-c", "topic"]);
        handoffs.record(&key, &before, &git.inspect(&at, &Cancellation::default()).unwrap());
        Outcome::Succeeded
    });
    h.submit_commit("On the new branch");
    drop(release);
    h.until(|e| !e.busy);
    assert!(!h.editor.failed_commit, "{:?}", h.editor.status);
    assert_eq!(h.git(&["log", "-1", "--format=%s", "topic"]), "On the new branch");
    assert_eq!(h.git(&["log", "-1", "--format=%s", "main"]), "base");
    // The commit handed its own result on, from the state the user reviewed.
    let handed = h.editor.scheduler.handoffs().reviewed(&fingerprint, &reviewed, false);
    assert_eq!(handed.and_then(|snapshot| snapshot.head), Some(h.git(&["rev-parse", "HEAD"])));
    // A switch made outside Shovel is still refused.
    h.editor.open = true;
    h.stage("two.txt");
    h.until(|e| !e.busy && e.context.as_ref().is_some_and(|c| c.change(Group::Staged, "two.txt").is_some()));
    let (git, at) = (h.editor.git.clone(), root.clone());
    let release = own_job(&h, "fixture-outside", move || {
        command(&git, &at, &["switch", "--quiet", "-c", "elsewhere"]);
        Outcome::Succeeded
    });
    h.submit_commit("Refused after an outside switch");
    drop(release);
    h.until(|e| !e.busy);
    assert!(h.editor.failed_commit);
    assert_eq!(h.git(&["log", "-1", "--format=%s", "elsewhere"]), "On the new branch");
    h.until(|e| e.read_workers.idle());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn rows_a_stash_takes_stay_marked_until_it_ends_and_come_back_when_it_fails() {
    let mut h = Harness::new();
    let root = h.editor.path.clone();
    h.git(&["add", "one.txt"]);
    fs::write(root.join("new.txt"), "untracked\n").unwrap();
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| c.change(Group::Untracked, "new.txt").is_some()));
    let stashed = |name: &str| strings::format("CommitBeingStashedRow", &[name]);
    let staged = stashed(&strings::format("CommitChangeRow", &[&text("ChangesStaged"), &text("ChangeCodeM"), "one.txt"]));
    let untracked = strings::format("CommitUntrackedRow", &[&text("ChangesUntracked"), "new.txt"]);
    let key = "stash:Create { message: \"fixture\", include_untracked: false }";
    // A stash that succeeds: its rows stay marked while it runs, then leave.
    let git = h.editor.git.clone();
    let at = root.clone();
    let release = own_job(&h, key, move || {
        command(&git, &at, &["stash", "push", "--quiet", "-m", "fixture"]);
        Outcome::Succeeded
    });
    let labels = row_labels(&mut h);
    assert!(labels.contains(&(staged.clone(), true)), "{labels:?}");
    assert!(labels.contains(&(untracked.clone(), false)), "an untracked file the stash leaves stays editable");
    assert_eq!(h.editor.commit_reason(false), Some("CommitStashRunning"));
    drop(release);
    h.until(|e| !e.stash_holding() && !e.loading);
    let context = h.editor.context.clone().unwrap();
    assert!(context.group(Group::Staged).is_empty() && context.group(Group::Unstaged).is_empty());
    assert!(h.editor.operation_error.is_none());
    // A stash that fails before saving: the rows are editable again, with the error.
    h.git(&["stash", "pop", "--quiet", "--index"]);
    h.refresh();
    h.until(|e| !e.loading && e.context.as_ref().is_some_and(|c| !c.group(Group::Staged).is_empty()));
    let release = own_job(&h, key, || Outcome::Failed);
    assert!(row_labels(&mut h).contains(&(staged.clone(), true)));
    drop(release);
    h.until(|e| !e.stash_holding() && !e.loading);
    assert_eq!(h.editor.operation_error, Some(text("CommitStashFailed")));
    assert!(!row_labels(&mut h).iter().any(|(label, _)| label == &staged));
    // Saved, but a file was left behind: the real state, with the warning.
    let (git, at) = (h.editor.git.clone(), root.clone());
    let release = own_job(&h, key, move || {
        command(&git, &at, &["stash", "push", "--quiet", "-m", "partial"]);
        fs::write(at.join("two.txt"), "left behind\n").unwrap();
        Outcome::Failed
    });
    h.until(|e| e.stash_holding());
    drop(release);
    h.until(|e| !e.stash_holding() && !e.loading);
    assert_eq!(h.editor.operation_error, Some(text("CommitStashPartial")));
    assert!(h.editor.context.as_ref().unwrap().change(Group::Unstaged, "two.txt").is_some());
}
