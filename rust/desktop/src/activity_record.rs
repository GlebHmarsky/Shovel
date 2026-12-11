//! What Activity keeps of a finished Git operation, built on its worker: a one-line result for
//! the list ("3 new commits", "Failed: authentication required") and a record that starts with
//! a summary line ("Pushed 15 of 15 objects, average 2.3 MB/s, succeeded"), then lists each
//! command with its output as a terminal would have shown it.
use crate::{
    git_progress::{self, Transfer},
    strings::{self, text},
};
use shovel_core::{
    git::{Git, Snapshot},
    network::{Action, Command, Completed},
    process::{self, Cancellation, Lifetime},
};
use std::{collections::HashMap, fmt::Write};

/// How an Activity entry ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    Succeeded,
    Failed,
    /// The user removed it before it started.
    Cancelled,
    /// Ended otherwise (options closed, merged into another request, waiting for recovery):
    /// its status says how.
    Other,
}

/// `key` with its count in the form the count needs ("1 new commit", "3 new commits").
fn counted(key: &str, count: u64) -> String {
    strings::plural(key, count, &[&count.to_string()])
}

/// One result line from its parts ("3 new commits, 1 new tag"), or "Already up to date".
fn joined(parts: Vec<String>) -> String {
    parts
        .into_iter()
        .reduce(|line, part| strings::format("ActivityResultParts", &[&line, &part]))
        .unwrap_or_else(|| text("ActivityUpToDate"))
}

/// What a fetch brought: "Already up to date", "3 new commits", "1 new commit, 1 new branch".
pub(crate) fn fetched(commits: u64, branches: u64, tags: u64) -> String {
    let parts: Vec<_> = [("ActivityNewCommits", commits), ("ActivityNewBranches", branches), ("ActivityNewTags", tags)]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(key, count)| counted(key, count))
        .collect();
    joined(parts)
}

/// What a Sync did: "Already up to date", "3 new commits", "Pushed 1 commit" or both counts.
pub(crate) fn synced(incoming: u64, outgoing: u64) -> String {
    match (incoming, outgoing) {
        (0, 0) => text("ActivityUpToDate"),
        (incoming, 0) => counted("ActivityNewCommits", incoming),
        (0, outgoing) => counted("ActivityPushedCommits", outgoing),
        (incoming, outgoing) => strings::format("ActivitySynced", &[&incoming.to_string(), &outgoing.to_string()]),
    }
}

/// What a Git LFS prune freed, from the store's size before and after it: "Freed 1.2 GB,
/// 40 objects" or "Nothing to prune".
pub(crate) fn lfs_pruned(before: shovel_core::lfs_prune::Size, after: shovel_core::lfs_prune::Size) -> String {
    let objects = before.files.saturating_sub(after.files);
    if objects == 0 {
        return text("ActivityLfsNothing");
    }
    let freed = crate::lfs_status::size(before.bytes.saturating_sub(after.bytes));
    strings::plural("ActivityLfsFreed", objects, &[&freed, &objects.to_string()])
}

/// What a push did, from `git push --porcelain`: "Pushed 3 commits", "1 new branch",
/// "Already up to date". `count` counts the commits of a range "old..new".
pub(crate) fn pushed(output: &str, mut count: impl FnMut(&str) -> Option<u64>) -> Option<String> {
    let (mut commits, mut branches, mut tags, mut deleted, mut seen) = (0, 0, 0, 0u64, false);
    for line in output.lines() {
        let mut fields = line.split('\t');
        let (Some(flag), Some(refs), Some(summary)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let Some((_, to)) = refs.split_once(':').filter(|_| flag.len() == 1) else {
            continue;
        };
        seen = true;
        match flag {
            " " | "+" => {
                let range = summary.split_whitespace().next().unwrap_or_default().replace("...", "..");
                commits += count(&range).unwrap_or(0);
            }
            "*" if to.starts_with("refs/tags/") => tags += 1,
            "*" => branches += 1,
            "-" => deleted += 1,
            _ => {}
        }
    }
    if !seen {
        return None;
    }
    let mut parts = Vec::new();
    if commits > 0 {
        parts.push(counted("ActivityPushedCommits", commits));
    }
    if branches > 0 {
        parts.push(counted("ActivityNewBranches", branches));
    }
    if tags > 0 {
        parts.push(counted("ActivityNewTags", tags));
    }
    if deleted > 0 {
        parts.push(counted("ActivityDeletedRefs", deleted));
    }
    Some(joined(parts))
}

/// A short reason for a failure in Git's output, or its first `fatal:` or `error:` line.
pub(crate) fn reason(output: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    let key = if has(&[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "invalid username or password",
        "returned error: 401",
        "returned error: 403",
    ]) {
        "ActivityReasonAuthentication"
    } else if has(&["(fetch first)", "(non-fast-forward)", "(stale info)"]) {
        "ActivityReasonRejected"
    } else if has(&["[remote rejected]", "hook declined"]) {
        "ActivityReasonRefused"
    } else if has(&["could not resolve host", "failed to connect", "connection timed out", "connection refused"]) {
        "ActivityReasonUnreachable"
    } else if has(&["repository not found", "does not appear to be a git repository", "returned error: 404"]) {
        "ActivityReasonNotFound"
    } else if has(&["conflict ("]) {
        "ActivityReasonConflicts"
    } else {
        return output
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("fatal:").or_else(|| line.strip_prefix("error:")))
            .map(|line| short(line.trim()));
    };
    Some(text(key))
}

fn short(line: &str) -> String {
    const LIMIT: usize = 200;
    if line.len() <= LIMIT {
        return line.to_owned();
    }
    format!("{}…", &line[..line.floor_char_boundary(LIMIT)])
}

/// `key`'s text; the messages about a file another program held open name that file.
fn message_text(result: &Completed, key: &str) -> String {
    match &result.file_in_use {
        Some(file) if key.starts_with("FileInUse") => strings::format(key, &[file]),
        _ => text(key),
    }
}

/// "Failed: <reason>" for an operation that ended with only an error message.
pub(crate) fn failed_line(error: &str) -> String {
    let reason = reason(error).unwrap_or_else(|| short(error.lines().next().unwrap_or_default().trim()));
    strings::format("ActivityFailed", &[&reason])
}

/// "Pushed 15 of 15 objects, average 2.3 MB/s".
pub(crate) fn transfer_text(transfer: &Transfer) -> String {
    let key = if transfer.sent { "ActivityTransferSent" } else { "ActivityTransferReceived" };
    let counts = strings::plural(key, transfer.total, &[&transfer.done.to_string(), &transfer.total.to_string()]);
    match &transfer.rate {
        Some(rate) => strings::format("ActivityTransferAverage", &[&counts, rate]),
        None => counts,
    }
}

/// The record's first line: the transfer and how it ended ("Pushed 10 of 15 objects, average
/// 1.1 MB/s, failed: authentication required"), or the result line when nothing was transferred.
pub(crate) fn summary(transfer: Option<&Transfer>, result: &str, ending: Ending, reason: &str) -> String {
    let Some(transfer) = transfer else {
        return result.to_owned();
    };
    let ending = match ending {
        Ending::Succeeded => text("ActivityEndSucceeded"),
        Ending::Cancelled => text("ActivityEndCancelled"),
        Ending::Failed => strings::format("ActivityEndFailed", &[reason]),
        Ending::Other => return strings::format("ActivitySummary", &[&transfer_text(transfer), result]),
    };
    strings::format("ActivitySummary", &[&transfer_text(transfer), &ending])
}

/// The first line worth showing of a successful command's output ("Switched to branch 'main'").
fn first_line(output: &str) -> Option<String> {
    git_progress::collapse(output)
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty()
                && git_progress::parse_progress(line).is_none()
                && !["hint:", "remote:", "warning:", "To ", "From ", "Done"].iter().any(|prefix| line.starts_with(prefix))
        })
        .map(short)
}

fn failure_reason(result: &Completed) -> String {
    if result.has_conflicts {
        return text("ActivityReasonConflicts");
    }
    if let Some(message) = &result.message {
        return message_text(result, message);
    }
    if let Some(reason) = reason(&result.output) {
        return reason;
    }
    if let Some(failure) = result.authentication_failure {
        return text(crate::operations::authentication_error(failure));
    }
    if let Err(error) = &result.updated {
        return text(&error.code());
    }
    match result.commands.iter().find(|command| !command.succeeded()) {
        Some(command) => strings::format("ActivityExitCode", &[&command.exit_code.to_string()]),
        None => text("ActionFailedShort"),
    }
}

/// Each command as `$ git …`, then its output with progress folded to final lines: standard
/// error first, as Git writes its progress there before it reports the result on standard output.
fn transcript(result: &Completed, out: &mut String) {
    let output = &result.output;
    let block = |raw: &str, out: &mut String| {
        let text = git_progress::collapse(raw);
        let text = text.trim_matches('\n');
        if !text.trim().is_empty() {
            out.push_str(text);
            out.push('\n');
        }
    };
    let mut cursor = 0;
    for command in &result.commands {
        let range = command.output.clone();
        let own = cursor <= range.start
            && range.start <= range.end
            && output.get(range.clone()).is_some();
        if own {
            block(&output[cursor..range.start], out);
        }
        let _ = writeln!(out, "$ {}", command.line);
        if own {
            let mut stderr = (range.start + command.stdout).min(range.end);
            while !output.is_char_boundary(stderr) {
                stderr -= 1;
            }
            block(&output[stderr..range.end], out);
            block(&output[range.start..stderr], out);
            cursor = range.end;
        }
        if !command.succeeded() {
            let _ = writeln!(out, "{}", strings::format("ActivityExitCode", &[&command.exit_code.to_string()]));
        }
    }
    block(output.get(cursor..).unwrap_or_default(), out);
}

/// Puts `line` before the output while each command keeps pointing at its own part.
pub(crate) fn prepend(result: &mut Completed, line: &str) {
    let line = format!("{line}\n");
    result.output.insert_str(0, &line);
    for command in &mut result.commands {
        command.output = command.output.start + line.len()..command.output.end + line.len();
    }
}

/// Called on the Git worker: rewrites the output as Activity's record and returns the result
/// line for the list. `news` is what the operation changed, when the worker counted it. Failure
/// reasons and the summary come first, so they survive the display limit.
pub(crate) fn prepare_git(result: &mut Completed, news: Option<String>) -> String {
    use crate::{activity_output::{bounded, has_git_warning}, operations};
    if result.warning.is_none() && result.succeeded() && has_git_warning(&result.output) {
        result.warning = Some("RustActionWarning".into());
    }
    let succeeded = result.succeeded();
    let commands_succeeded = result.commands.iter().all(Command::succeeded);
    let pending = result.updated.as_ref().is_ok_and(|s| !s.operations.is_empty());
    let reason = failure_reason(result);
    let (line, ending) = if succeeded {
        let line = news.or_else(|| first_line(&result.output)).unwrap_or_else(|| text("ActivitySucceeded"));
        (line, Ending::Succeeded)
    } else if result.has_conflicts {
        (text("ActivityConflicts"), Ending::Failed)
    } else if pending && result.message.is_none() && commands_succeeded {
        (text("ActionConflictShort"), Ending::Other)
    } else if result.updated.is_err() && result.message.is_none() && commands_succeeded {
        (text("ActionRefreshFailedShort"), Ending::Failed)
    } else {
        (strings::format("ActivityFailed", &[&reason]), Ending::Failed)
    };
    let mut detail = summary(git_progress::transfer(&result.output).as_ref(), &line, ending, &reason);
    detail.push('\n');
    for key in [&result.message, &result.warning].into_iter().flatten() {
        let _ = writeln!(detail, "{}", message_text(result, key));
    }
    if let Some(file) = &result.file_in_use
        && !result.message.as_deref().is_some_and(|key| key.starts_with("FileInUse"))
    {
        let _ = writeln!(detail, "{}", strings::format("FileInUseStopped", &[file]));
    }
    if let Err(error) = &result.updated {
        let _ = writeln!(detail, "{}", operations::error_log(error));
    } else if pending {
        let _ = writeln!(detail, "{}", text("RecoveryPending"));
    }
    if let Some(failure) = result.authentication_failure {
        let _ = writeln!(detail, "{}", text(operations::authentication_error(failure)));
    }
    if result.output_truncated {
        let _ = writeln!(detail, "{}", text("ActivityOutputLimit"));
    }
    detail.push('\n');
    transcript(result, &mut detail);
    result.output = bounded(detail.trim_end().to_owned());
    line
}

/// Counts what a successful network action changed, on its worker: new commits and branches a
/// fetch or pull brought, commits a push sent. `before` is the repository as it was read just
/// before the action ran.
pub(crate) fn news(git: &Git, before: &Snapshot, action: &Action, result: &Completed) -> Option<String> {
    if !result.succeeded() {
        return None;
    }
    let root = &before.worktree;
    let cancel = Cancellation::default();
    let count = |range: &str| -> Option<u64> {
        let (old, new) = range.split_once("..")?;
        if ![old, new].iter().all(|hash| !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit())) {
            return None;
        }
        let read = git.read(root, ["rev-list", "--count", range, "--"], &cancel, 4096).ok()?;
        String::from_utf8_lossy(&read.stdout).trim().parse().ok()
    };
    match action {
        Action::Fetch { .. } => fetch_news(git, before, result.updated.as_ref().ok()?),
        Action::Pull { target, .. } => {
            // The upstream's commits the branch did not have; a rebase's rewritten copies of
            // the branch's own commits are not news.
            let after = result.updated.as_ref().ok()?;
            let target = target.as_ref().or(before.upstream_target.as_ref())?;
            let tracking = format!("refs/remotes/{}/{}", target.remote, target.branch);
            let tip = &after.references.iter().find(|r| r.name == tracking)?.hash;
            count(&format!("{}..{tip}", before.head.as_deref()?)).map(|commits| fetched(commits, 0, 0))
        }
        Action::Push { .. }
        | Action::ForcePush { .. }
        | Action::PushTag { .. }
        | Action::DeleteTag { .. }
        | Action::DeleteRemoteBranch { .. } => {
            pushed(&result.output, count)
        }
    }
}

/// New commits on remote-tracking branches that moved (those no ref had before), plus new
/// branches and tags.
fn fetch_news(git: &Git, before: &Snapshot, after: &Snapshot) -> Option<String> {
    let old: HashMap<_, _> = before.references.iter().map(|r| (r.name.as_str(), r.hash.as_str())).collect();
    let (mut moved, mut branches, mut tags) = (Vec::new(), 0, 0);
    for reference in &after.references {
        let branch = reference.name.starts_with("refs/remotes/") && !reference.name.ends_with("/HEAD");
        let tag = reference.name.starts_with("refs/tags/");
        match old.get(reference.name.as_str()) {
            Some(hash) if *hash == reference.hash => {}
            Some(_) if branch => moved.push(reference.hash.as_str()),
            None if branch => branches += 1,
            None if tag => tags += 1,
            _ => {}
        }
    }
    let commits = if moved.is_empty() {
        0
    } else {
        let mut request = git.request(&before.worktree, ["rev-list", "--count", "--stdin"], Lifetime::Read, 4096);
        for hash in moved {
            request.input.extend_from_slice(format!("{hash}\n").as_bytes());
        }
        for hash in old.values() {
            request.input.extend_from_slice(format!("^{hash}\n").as_bytes());
        }
        let read = process::run(&request, &Cancellation::default(), None).ok()?;
        if !read.command_succeeded() {
            return None;
        }
        String::from_utf8_lossy(&read.stdout).trim().parse().ok()?
    };
    Some(fetched(commits, branches, tags))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_read_as_short_human_lines() {
        assert_eq!(fetched(0, 0, 0), "Already up to date");
        assert_eq!(fetched(3, 0, 0), "3 new commits");
        assert_eq!(fetched(1, 1, 0), "1 new commit, 1 new branch");
        let porcelain = "To C:/remote.git\n \trefs/heads/main:refs/heads/main\t1a2b3c4..5d6e7f8\n\
                         *\trefs/tags/v1:refs/tags/v1\t[new tag]\nDone\n";
        let mut ranges = Vec::new();
        let result = pushed(porcelain, |range| {
            ranges.push(range.to_owned());
            Some(3)
        });
        assert_eq!((result.as_deref(), ranges), (Some("Pushed 3 commits, 1 new tag"), vec!["1a2b3c4..5d6e7f8".to_owned()]));
        assert_eq!(pushed("=\trefs/heads/main:refs/heads/main\t[up to date]\n", |_| None).as_deref(), Some("Already up to date"));
        assert_eq!(pushed("Everything up-to-date\n", |_| None), None);
        let refused = "To https://host/r.git\n ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs";
        assert_eq!(failed_line(refused), "Failed: the remote has commits you do not have");
        assert_eq!(failed_line("fatal: could not read Username for 'https://host': terminal prompts disabled"), "Failed: authentication required");
        assert_eq!(failed_line("Something odd\nmore"), "Failed: Something odd");
        // A transfer leads the summary with Git's own average rate.
        let sent = Transfer { sent: true, done: 15, total: 15, rate: Some("2.3 MB/s".into()) };
        assert_eq!(summary(Some(&sent), "Pushed 2 commits", Ending::Succeeded, ""), "Pushed 15 of 15 objects, average 2.3 MB/s, succeeded");
        let partial = Transfer { done: 10, rate: Some("1.1 MB/s".into()), ..sent };
        assert_eq!(summary(Some(&partial), "", Ending::Cancelled, ""), "Pushed 10 of 15 objects, average 1.1 MB/s, cancelled by you");
        assert_eq!(
            summary(Some(&partial), "", Ending::Failed, "authentication required"),
            "Pushed 10 of 15 objects, average 1.1 MB/s, failed: authentication required"
        );
        assert_eq!(summary(None, "3 new commits", Ending::Succeeded, ""), "3 new commits");
    }
}
