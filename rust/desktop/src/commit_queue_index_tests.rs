//! Stage, unstage and commit requests that own the index while views close or scans run.
use super::*;

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn stage_and_unstage_keep_the_focused_file_while_an_older_full_read_is_held() {
    let mut h = Harness::new();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.stage("one.txt");
    h.until(|e| !e.busy && e.loading);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    // Staging moves focus to the next Unstaged file, not into Staged.
    assert_eq!(
        h.editor.focused.as_ref().map(|e| (e.group, e.path.as_str())),
        Some((Group::Unstaged, "two.txt"))
    );
    let context = h.editor.current_context().unwrap();
    assert!(context.change(Group::Unstaged, "two.txt").is_some());
    let stale_generation = h.editor.generation;
    let stale = context.clone();
    h.click("Staged · Modified · one.txt");
    h.click(&text("CommitUnstage"));
    h.until(|e| {
        !e.busy
            && e.current_context()
                .is_some_and(|c| c.change(Group::Unstaged, "one.txt").is_some())
    });
    assert_eq!(h.git(&["show", ":one.txt"]), "base");
    // Staged is empty after the unstage, so the same file is selected in Unstaged.
    assert_eq!(
        h.editor.focused.as_ref().map(|e| (e.group, e.path.as_str())),
        Some((Group::Unstaged, "one.txt"))
    );
    assert!(h.editor.generation > stale_generation);
    // Both a successful stale event and the cancelled native read must be ignored.
    h.editor
        .sender
        .send(Event::Loaded(stale_generation, Box::new(Ok(stale)), None, None))
        .unwrap();
    release.send(()).unwrap();
    h.until(|e| !e.loading);
    assert!(h.editor.snapshot_error.is_none());
    assert!(
        h.editor
            .current_context()
            .unwrap()
            .change(Group::Staged, "one.txt")
            .is_none()
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_wider_scan_keeps_successful_target_rows_and_requires_a_fresh_read() {
    let mut h = Harness::new();
    let (started, release) = crate::history_cache::tests::hold_read(h.editor.path.clone());
    h.stage("one.txt");
    h.until(|e| !e.busy && e.loading);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let moved = h._temp.path().join("temporarily moved");
    fs::rename(&h.editor.path, &moved).unwrap();
    release.send(()).unwrap();
    h.until(|e| !e.loading && e.snapshot_error.is_some());
    assert!(
        h.editor
            .context
            .as_ref()
            .unwrap()
            .change(Group::Staged, "one.txt")
            .is_some()
    );
    assert!(!h.editor.working_ready());
    assert!(
        h.editor
            .scheduler
            .records()
            .iter()
            .any(|r| r.outcome == Some(Outcome::Succeeded))
    );
    fs::rename(&moved, &h.editor.path).unwrap();
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading && e.working_ready());
    assert_eq!(h.git(&["show", ":one.txt"]), "one");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn distinct_stage_requests_and_commit_use_owned_index_after_view_closes() {
    let mut h = Harness::new();
    let before = h.editor.context.as_ref().unwrap().repository.head.clone();
    let config = fs::read(h.editor.path.join(".git/config")).unwrap();
    let release = hold_index(&h);
    h.stage("one.txt");
    h.until(|e| e.path.join(".git/queue-entered").exists());
    h.stage("two.txt");
    // The same immutable request coalesces even while the first Stage is running.
    h.editor.stage(false, false, &h.ctx);
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        2
    );
    h.submit_commit("queued commit");
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        3
    );
    assert_eq!(h.git(&["rev-parse", "HEAD"]), before.unwrap());
    drop(release);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert_eq!(h.git(&["log", "-1", "--format=%s"]), "queued commit");
    assert_eq!(h.git(&["show", "HEAD:one.txt"]), "one");
    assert_eq!(h.git(&["show", "HEAD:two.txt"]), "two");
    assert_eq!(h.git(&["show", "HEAD:other.txt"]), "base");
    assert!(h.git(&["status", "--porcelain"]).is_empty());
    assert_eq!(fs::read(h.editor.path.join(".git/config")).unwrap(), config);
    assert!(h.editor.draft.is_empty());
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Succeeded))
            .count(),
        3
    );
    assert!(
        h.activity
            .summary(&h.editor.path)
            .unwrap()
            .contains(&strings::format(
                "CommitCreated",
                &[&h.git(&["rev-parse", "HEAD"])]
            ))
    );
    h.export("stage-commit");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn activity_removes_only_waiting_commit_and_preserves_accepted_stage_and_draft() {
    let mut h = Harness::new();
    let head = h.git(&["rev-parse", "HEAD"]);
    let release = hold_index(&h);
    h.stage("one.txt");
    h.until(|e| e.path.join(".git/queue-entered").exists());
    // Commit stays available while files stage, then greys out while its commit waits.
    h.submit_commit("preserve waiting draft");
    assert_eq!(h.editor.commit_reason(false), Some("CommitRunning"));
    h.show_activity = true;
    h.click(&text("CancelWaitingRequest"));
    h.until(|e| {
        e.scheduler
            .records()
            .iter()
            .any(|r| r.outcome == Some(Outcome::Removed))
    });
    assert!(h.editor.busy);
    // A removed commit gives Commit back.
    h.until(|e| !e.committing());
    assert!(h.editor.scheduler.has_accepted_work());
    drop(release);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(h.git(&["show", ":one.txt"]), "one");
    assert_eq!(h.git(&["show", ":two.txt"]), "base");
    assert_eq!(h.editor.draft.subject, "preserve waiting draft");
    let saved = h
        .editor
        .store
        .load(
            &identity::read(&h.editor.path).unwrap(),
            &Cancellation::default(),
        )
        .unwrap();
    assert_eq!(saved.text.subject, "preserve waiting draft");
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Succeeded))
            .count(),
        1
    );
    h.export("removed-commit");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn external_index_change_rejects_commit_and_stops_only_own_waiting_work() {
    let mut h = Harness::new();
    h.git(&["add", "one.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading);
    let head = h.git(&["rev-parse", "HEAD"]);
    let gate = h.barrier();
    h.submit_commit("must remain");
    // Queue another immutable request from this same retained owner.
    let entry = h
        .editor
        .context
        .as_ref()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.path == "two.txt")
        .unwrap()
        .clone();
    h.editor.submit(Action::Stage(vec![entry]), &h.ctx);
    h.git(&["add", "two.txt"]);
    let index = h.git(&["ls-files", "--stage", "-z"]);
    drop(gate);
    h.until(|e| !e.busy && !e.draft_dirty && !e.draft_saving);
    assert!(h.editor.failed_commit);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(h.git(&["ls-files", "--stage", "-z"]), index);
    assert_eq!(h.editor.draft.subject, "must remain");
    let records = h.editor.scheduler.records();
    assert_eq!(
        records
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Failed))
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r.outcome == Some(Outcome::StoppedAfterFailure))
            .count(),
        1
    );
    h.export("external-index");
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn distinct_unstage_requests_adopt_only_prior_owned_index() {
    let mut h = Harness::new();
    h.git(&["add", "one.txt", "two.txt"]);
    h.editor.refresh(&h.ctx);
    h.until(|e| !e.loading);
    let context = h.editor.context.clone().unwrap();
    let head = h.git(&["rev-parse", "HEAD"]);
    let gate = h.barrier();
    for name in ["one.txt", "two.txt"] {
        let entry = context
            .entries
            .iter()
            .find(|e| e.group == Group::Staged && e.path == name)
            .unwrap()
            .clone();
        h.editor.submit(Action::Unstage(vec![entry]), &h.ctx);
    }
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome.is_none())
            .count(),
        3
    );
    h.editor.open = false;
    drop(gate);
    h.until(|e| !e.busy);
    assert_eq!(h.git(&["rev-parse", "HEAD"]), head);
    assert!(h.git(&["diff", "--cached", "--name-only"]).is_empty());
    assert_eq!(
        fs::read_to_string(h.editor.path.join("one.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        fs::read_to_string(h.editor.path.join("two.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        h.editor
            .scheduler
            .records()
            .iter()
            .filter(|r| r.outcome == Some(Outcome::Succeeded))
            .count(),
        3
    );
    h.export("unstage");
}
