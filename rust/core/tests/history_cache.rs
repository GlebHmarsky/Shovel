#![cfg(windows)]
use chrono::Utc;
use shovel_core::{
    git::{Commit, Snapshot},
    history_cache::{MAX_BYTES, PREVIEW_SCHEMA, Preview, Store},
    history_index::HistoryIndex,
    identity::Identity,
};
use std::{fs, fs::OpenOptions, os::windows::fs::OpenOptionsExt};
fn commit(message: &str, index: usize) -> Commit {
    let now = Utc::now();
    Commit {
        hash: format!("{index:08x}{}", "b".repeat(32)),
        parents: vec![],
        author: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        authored: now.fixed_offset(),
        committer: "Fixture".into(),
        committer_email: "fixture@example.invalid".into(),
        committed: now.fixed_offset(),
        message: message.into(),
    }
}
fn rows(message: &str) -> HistoryIndex {
    HistoryIndex::from_commits(&[commit(message, 0xb)], &[]).unwrap()
}
fn preview(root: &std::path::Path) -> Preview {
    let identity: Identity = serde_json::from_value(serde_json::json!({
        "root": root, "git": root.join(".git"), "common": root.join(".git"),
        "fingerprint": "A".repeat(64)
    }))
    .unwrap();
    let now = Utc::now();
    Preview {
        schema: PREVIEW_SCHEMA,
        directory: root.into(),
        identity: identity.fingerprint.clone(),
        repository: Snapshot {
            identity,
            worktree: root.into(),
            git_directory: root.join(".git"),
            common_directory: root.join(".git"),
            branch: Some("main".into()),
            head: Some("b".repeat(40)),
            upstream: None,
            upstream_target: None,
            upstream_by_name: false,
            remotes: vec![],
            operations: vec![],
            recovery: None,
            shallow: false,
            fingerprint: "c".repeat(64),
            references: vec![],
            remote_defaults: vec![],
            superproject: None,
        },
        rows: rows("Unicode שלום 日本語\ncomplete message"),
        selected: Some(format!("{:08x}{}", 0xb, "b".repeat(32))),
        vertical: 52.,
        horizontal: 27.,
        saved_at: now,
    }
}
#[test]
fn selected_cache_roundtrip_replaces_atomically_and_preserves_unrelated_profile_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store {
        directory: temp.path().join("profile"),
    };
    let mut value = preview(temp.path());
    store.save(Some(&value));
    fs::write(store.directory.join("settings.json"), "untouched").unwrap();
    let first = store.read(temp.path(), &value.identity).unwrap();
    assert_eq!(first.vertical, 52.);
    assert_eq!(first.horizontal, 27.);
    assert_eq!(first.selected, value.selected);
    assert_eq!(first.rows.commit(0).message, value.rows.commit(0).message);
    assert_eq!(first.rows.position(value.selected.as_ref().unwrap()), Some(0));
    let original = fs::read(store.path()).unwrap();
    let held = OpenOptions::new()
        .read(true)
        .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
        .open(store.path())
        .unwrap();
    value.rows = rows("replacement");
    store.save(Some(&value)); // Windows sharing failure cannot destroy the last complete cache.
    assert_eq!(fs::read(store.path()).unwrap(), original);
    assert_eq!(fs::read_dir(&store.directory).unwrap().count(), 2);
    drop(held);
    store.save(Some(&value));
    assert_eq!(store.read(temp.path(), &value.identity).unwrap().rows.commit(0).message, "replacement");
    store.save(None);
    assert!(!store.path().exists());
    assert_eq!(
        fs::read_to_string(store.directory.join("settings.json")).unwrap(),
        "untouched"
    );
}
#[test]
fn cache_validation_rejects_malformed_paths_identity_rows_and_counts() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store {
        directory: temp.path().join("profile"),
    };
    let valid = preview(temp.path());
    store.save(Some(&valid));
    assert!(store.read(temp.path(), &"D".repeat(64)).is_none());
    assert!(
        store
            .read(&temp.path().join("different"), &valid.identity)
            .is_none()
    );
    for index in 0..10 {
        let mut bad = valid.clone();
        match index {
            0 => bad.schema = 3,
            1 => bad.repository.worktree = temp.path().join("elsewhere"),
            6 => {
                let commits = (1..=201).rev().map(|n| commit("row", n)).collect::<Vec<_>>();
                let mut commits = commits;
                for n in 0..200 {
                    commits[n].parents = vec![commits[n + 1].hash.clone()];
                }
                bad.rows = HistoryIndex::from_commits(&commits, &[]).unwrap();
            }
            7 => bad.vertical = -1.,
            8 => bad.repository.identity.fingerprint = "E".repeat(64),
            _ => {}
        }
        let mut stored = serde_json::to_value(&bad).unwrap();
        // Rows whose arrays disagree, as a damaged file would have them.
        match index {
            2 => stored["rows"]["hash_len"] = 5.into(),
            3 => stored["rows"]["parent_end"] = serde_json::json!([99]),
            4 => stored["rows"]["checkpoints"] = serde_json::json!([]),
            5 => stored["rows"]["authors"] = serde_json::json!([7]),
            9 => stored["rows"]["subject_end"] = serde_json::json!([9]),
            _ => {}
        }
        fs::write(store.path(), serde_json::to_vec(&stored).unwrap()).unwrap();
        assert!(
            store.read(temp.path(), &valid.identity).is_none(),
            "case {index}"
        );
    }
    for bytes in [
        b"{".as_slice(),
        b"null",
        b"{}",
        b"{\"schema\":1,\"rows\":null}",
    ] {
        fs::write(store.path(), bytes).unwrap();
        assert!(store.read(temp.path(), &valid.identity).is_none());
        assert_eq!(fs::read(store.path()).unwrap(), bytes);
    }
    let mut bad = valid.clone();
    bad.horizontal = f32::NAN;
    assert!(!bad.valid(temp.path(), &valid.identity));
}
#[test]
fn cache_read_and_serialization_are_bounded_and_unwritable_store_is_disposable() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store {
        directory: temp.path().join("profile"),
    };
    let mut value = preview(temp.path());
    store.save(Some(&value));
    fs::OpenOptions::new()
        .write(true)
        .open(store.path())
        .unwrap()
        .set_len(MAX_BYTES as u64 + 1)
        .unwrap();
    assert!(store.read(temp.path(), &value.identity).is_none());
    value.rows = rows(&"x".repeat(MAX_BYTES));
    store.save(Some(&value));
    assert!(!store.path().exists());
    assert_eq!(fs::read_dir(&store.directory).unwrap().count(), 0);
    let blocked = temp.path().join("file-not-directory");
    fs::write(&blocked, b"keep").unwrap();
    let blocked_store = Store {
        directory: blocked.clone(),
    };
    value.rows = rows("small");
    blocked_store.save(Some(&value));
    assert!(blocked_store.read(temp.path(), &value.identity).is_none());
    assert_eq!(fs::read(blocked).unwrap(), b"keep");
}
