//! Reflog pages: what Git recorded for HEAD or one local branch, newest first,
//! and whether each recorded commit is still reachable from a branch, remote
//! branch or tag. Unreachable ("lost") commits stay recoverable while the
//! reflog keeps them.
use crate::{
    git::{self, Commit, Git, Snapshot},
    identity,
    operation::Error,
    process::Cancellation,
};
use chrono::{DateTime, Utc};
use std::collections::HashSet;

/// Entries per page.
pub const PAGE: usize = 200;
/// Fields per record: `%gd`, `%gs`, then the nine commit fields of `git::log_options`.
const FIELDS: usize = 11;
const FORMAT: &str =
    "--format=tformat:%gd%x00%gs%x00%H%x00%P%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%B";

#[derive(Clone, Debug)]
pub struct Entry {
    /// Position in the reflog, as in `HEAD@{index}`.
    pub index: usize,
    /// When Git recorded the entry (not the commit date).
    pub date: DateTime<Utc>,
    /// Git's recorded message, such as `reset: moving to HEAD~1`.
    pub message: String,
    pub commit: Commit,
    /// False when no branch, remote branch or tag reaches the commit.
    pub reachable: bool,
}
impl Entry {
    /// The recorded action before the first `: `, such as `checkout`,
    /// `commit (amend)` or `rebase (finish)`.
    pub fn action(&self) -> &str {
        self.message
            .split_once(": ")
            .map_or(self.message.as_str(), |(action, _)| action)
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    /// `HEAD` or `refs/heads/<name>`.
    pub reference: String,
    /// Index of the first entry.
    pub offset: usize,
    pub entries: Vec<Entry>,
    /// Older entries follow this page.
    pub more: bool,
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `reference` names a reflog this reader shows.
pub fn valid_reference(reference: &str) -> bool {
    reference == "HEAD"
        || reference.strip_prefix("refs/heads/").is_some_and(|name| {
            !name.is_empty()
                && !name.starts_with('-')
                && !name.chars().any(|c| c.is_control() || c.is_whitespace())
        })
}

fn parse(bytes: &[u8], offset: usize) -> Result<Vec<Entry>, Error> {
    if bytes.is_empty() {
        return Ok(vec![]);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
    if !text.ends_with('\0') {
        return Err(Error::Code("GitErrorInvalidOutput"));
    }
    let fields = text.split_terminator('\0').collect::<Vec<_>>();
    if fields.len() % FIELDS != 0 {
        return Err(Error::Code("GitErrorInvalidOutput"));
    }
    let mut entries = vec![];
    for record in fields.as_chunks::<FIELDS>().0 {
        // With --date=unix the selector carries the entry's time: `HEAD@{1700000000}`.
        let date = record[0]
            .rsplit_once("@{")
            .and_then(|(_, rest)| rest.strip_suffix('}'))
            .and_then(|seconds| seconds.parse().ok())
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .ok_or(Error::Code("GitErrorInvalidOutput"))?;
        let mut commit = record[2..].join("\0");
        commit.push('\0');
        let mut commits = git::parse_commits(commit.as_bytes(), 1)?;
        if commits.len() != 1 {
            return Err(Error::Code("GitErrorInvalidOutput"));
        }
        entries.push(Entry {
            index: offset + entries.len(),
            date,
            message: record[1].to_owned(),
            commit: commits.remove(0),
            reachable: true,
        });
    }
    Ok(entries)
}

impl Git {
    /// Up to [`PAGE`] entries of `reference`'s reflog from `offset`, newest first.
    pub fn reflog(
        &self,
        expected: &Snapshot,
        reference: &str,
        offset: usize,
        cancel: &Cancellation,
    ) -> Result<Page, Error> {
        if !valid_reference(reference) {
            return Err(Error::Code("ReflogReferenceInvalid"));
        }
        let root = &expected.worktree;
        if identity::read(root)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let mut page = Page {
            reference: reference.to_owned(),
            offset,
            entries: vec![],
            more: false,
        };
        // An unborn HEAD has no reflog, and Git reports it as an unknown revision.
        if reference == "HEAD" && expected.head.is_none() {
            return Ok(page);
        }
        let mut args = vec!["log".to_owned(), "--walk-reflogs".into(), "--date=unix".into()];
        args.extend(
            git::log_options()
                .into_iter()
                .filter(|option| !option.starts_with("--format=")),
        );
        args.extend([
            FORMAT.into(),
            format!("--skip={offset}"),
            format!("--max-count={}", PAGE + 1),
            "--end-of-options".into(),
            reference.into(),
            "--".into(),
        ]);
        let output = self.read(root, args, cancel, 32 * 1024 * 1024)?;
        page.entries = parse(&output.stdout, offset)?;
        page.more = page.entries.len() > PAGE;
        page.entries.truncate(PAGE);
        let mut hashes = page
            .entries
            .iter()
            .map(|entry| entry.commit.hash.as_str())
            .collect::<Vec<_>>();
        hashes.sort_unstable();
        hashes.dedup();
        if !hashes.is_empty() {
            if !hashes.iter().all(|hash| oid(hash)) {
                return Err(Error::Code("GitErrorInvalidOutput"));
            }
            // Prints each listed commit that no branch, remote branch or tag reaches,
            // with its equally lost ancestors.
            let mut args = vec!["rev-list"];
            args.extend(hashes.iter().copied());
            args.extend(["--not", "--branches", "--tags", "--remotes"]);
            let output = self.read(root, args, cancel, 64 * 1024 * 1024)?;
            let text = std::str::from_utf8(&output.stdout)
                .map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
            let lost = text.lines().collect::<HashSet<_>>();
            for entry in &mut page.entries {
                entry.reachable = !lost.contains(entry.commit.hash.as_str());
            }
        }
        if identity::read(root)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{self, Lifetime};
    use std::fmt::Write;

    #[test]
    fn records_parse_with_entry_time_action_and_position() {
        let hash = "a".repeat(40);
        let record = |selector: &str, message: &str| {
            format!("{selector}\0{message}\0{hash}\0\0Ann\0a@x.invalid\02026-01-02T03:04:05+01:00\0Ann\0a@x.invalid\02026-01-02T03:04:05+01:00\0Subject\n\nBody\n\0")
        };
        let data = record("HEAD@{1700000000}", "reset: moving to HEAD~1")
            + &record("main@{1600000000}", "commit (amend): fix: typo");
        let entries = parse(data.as_bytes(), 400).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].index, entries[0].action()), (400, "reset"));
        assert_eq!((entries[1].index, entries[1].action()), (401, "commit (amend)"));
        assert_eq!(entries[1].date.timestamp(), 1_600_000_000);
        assert_eq!(entries[0].commit.subject(), "Subject");
        assert!(parse(b"HEAD@{1}\0x\0", 0).is_err());
        assert!(parse(record("HEAD@{2 hours ago}", "x").as_bytes(), 0).is_err());
        assert!(valid_reference("HEAD") && valid_reference("refs/heads/a/b"));
        assert!(!valid_reference("refs/heads/") && !valid_reference("refs/tags/v1") && !valid_reference("main"));
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn reflog_lists_recorded_actions_marks_lost_commits_and_pages() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        for (key, value) in [
            ("GIT_CONFIG_GLOBAL", "NUL"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_AUTHOR_NAME", "Fixture"),
            ("GIT_COMMITTER_NAME", "Fixture"),
            ("GIT_AUTHOR_EMAIL", "fixture@example.invalid"),
            ("GIT_COMMITTER_EMAIL", "fixture@example.invalid"),
        ] {
            git.environment.insert(key.into(), Some(value.into()));
        }
        let run = |args: &[&str]| {
            let request = git.request(&root, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            let output = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(output.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
        };
        let cancel = Cancellation::default();
        run(&["init", "--quiet", "--initial-branch=main"]);
        let unborn = git.inspect(&root, &cancel).unwrap();
        assert!(git.reflog(&unborn, "HEAD", 0, &cancel).unwrap().entries.is_empty());
        for message in ["one", "two"] {
            run(&["-c", "commit.gpgsign=false", "commit", "--quiet", "--allow-empty", "-m", message]);
        }
        run(&["switch", "--quiet", "-c", "feature"]);
        run(&["-c", "commit.gpgsign=false", "commit", "--quiet", "--allow-empty", "-m", "three"]);
        let three = run(&["rev-parse", "HEAD"]);
        run(&["reset", "--quiet", "--hard", "HEAD~1"]);
        run(&["switch", "--quiet", "main"]);
        let snapshot = git.inspect(&root, &cancel).unwrap();

        let head = git.reflog(&snapshot, "HEAD", 0, &cancel).unwrap();
        let actions = head.entries.iter().map(Entry::action).collect::<Vec<_>>();
        assert_eq!(actions, ["checkout", "reset", "commit", "checkout", "commit", "commit (initial)"]);
        assert_eq!(head.entries[2].commit.hash, three);
        assert_eq!(head.entries[2].commit.subject(), "three");
        assert_eq!(head.entries[2].index, 2);
        assert!(!head.more);
        let lost = head.entries.iter().filter(|e| !e.reachable).map(|e| e.commit.subject()).collect::<Vec<_>>();
        assert_eq!(lost, ["three"], "only the reset commit is lost");

        let feature = git.reflog(&snapshot, "refs/heads/feature", 0, &cancel).unwrap();
        let actions = feature.entries.iter().map(Entry::action).collect::<Vec<_>>();
        assert_eq!(actions, ["reset", "commit", "branch"]);
        assert!(git.reflog(&snapshot, "refs/heads/-x", 0, &cancel).is_err());

        run(&["tag", "kept", &three]);
        let head = git.reflog(&snapshot, "HEAD", 0, &cancel).unwrap();
        assert!(head.entries.iter().all(|e| e.reachable), "a tag reaches the commit again");

        // A reflog longer than one page, written directly instead of by 205 Git starts.
        run(&["branch", "long"]);
        let tip = run(&["rev-parse", "HEAD"]);
        let mut log = String::new();
        for index in 0..205 {
            let old = if index == 0 { "0".repeat(tip.len()) } else { tip.clone() };
            writeln!(log, "{old} {tip} Fixture <fixture@example.invalid> {} +0000\tupdate: step {index}", 1_700_000_000 + index).unwrap();
        }
        std::fs::write(root.join(".git/logs/refs/heads/long"), log).unwrap();
        let first = git.reflog(&snapshot, "refs/heads/long", 0, &cancel).unwrap();
        assert_eq!((first.entries.len(), first.more), (PAGE, true));
        assert_eq!(first.entries[0].message, "update: step 204");
        assert_eq!(first.entries[0].date.timestamp(), 1_700_000_204);
        let rest = git.reflog(&snapshot, "refs/heads/long", PAGE, &cancel).unwrap();
        assert_eq!((rest.entries.len(), rest.more, rest.entries[0].index), (5, false, PAGE));
        assert_eq!(rest.entries[4].message, "update: step 0");
    }
}
