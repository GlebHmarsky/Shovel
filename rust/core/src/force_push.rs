//! Force push with lease. A push the remote refused because it has commits the
//! branch lacks can be replaced only after a review: a fresh fetch, then the remote
//! commits that would be lost and the local ones that replace them. The push itself
//! (`Action::ForcePush`) leases the exact remote commit the user reviewed and never
//! forces blindly; when the remote moved again Git refuses and nothing is retried.
use crate::{
    git::Git,
    network::{Error, PushTarget},
    process::Cancellation,
};
use std::path::Path;

/// At most this many commits are listed on each side of the review.
pub const SHOWN: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub hash: String,
    pub author: String,
    pub subject: String,
}

/// What a reviewed force push replaces. `target.commit` is the local commit pushed.
#[derive(Clone, Debug)]
pub struct Preview {
    pub target: PushTarget,
    /// The remote-tracking commit after the fresh fetch: the lease's expected value.
    pub expected: String,
    /// Remote commits the branch does not contain, newest first, and their count.
    pub overwritten: Vec<Entry>,
    pub overwritten_total: u64,
    /// Local commits the remote does not contain, newest first, and their count.
    pub replacing: Vec<Entry>,
    pub replacing_total: u64,
}

/// The `git push --porcelain` status of the line updating `refs/heads/<branch>`.
fn porcelain_status<'a>(output: &'a str, branch: &str) -> Option<&'a str> {
    let destination = format!(":refs/heads/{branch}");
    output.lines().find_map(|line| {
        let mut fields = line.trim_end_matches('\r').split('\t');
        let (flag, refs, summary) = (fields.next()?, fields.next()?, fields.next()?);
        (flag == "!" && refs.ends_with(&destination)).then_some(summary)
    })
}

/// The remote refused `branch` because it has commits the pushed one lacks.
pub fn rejected_for_new_commits(output: &str, branch: &str) -> bool {
    porcelain_status(output, branch).is_some_and(|summary| {
        summary.starts_with("[rejected]")
            && (summary.contains("(fetch first)") || summary.contains("(non-fast-forward)"))
    })
}

/// A lease refused because the remote no longer holds the expected commit.
pub fn lease_failed(output: &str, branch: &str) -> bool {
    porcelain_status(output, branch)
        .is_some_and(|summary| summary.starts_with("[rejected]") && summary.contains("(stale info)"))
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Git {
    /// Reads the review after the caller fetched `target`'s remote: the remote-tracking
    /// commit and the commits each side has that the other lacks. Runs on a worker.
    pub fn force_push_preview(
        &self,
        root: &Path,
        target: &PushTarget,
        cancel: &Cancellation,
    ) -> Result<Preview, Error> {
        self.network_branch(root, &target.source, cancel)?;
        self.network_branch(root, &target.destination.branch, cancel)?;
        let resolve = |reference: String, missing: &'static str| -> Result<String, Error> {
            let hash = self
                .network_read(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{reference}^{{commit}}")], cancel)
                .map_err(|_| Error::Code(missing))?;
            let hash = hash.trim_end().to_owned();
            if oid(&hash) { Ok(hash) } else { Err(Error::Code(missing)) }
        };
        let local = resolve(format!("refs/heads/{}", target.source), "ActionChanged")?;
        let expected = resolve(
            format!("refs/remotes/{}/{}", target.destination.remote, target.destination.branch),
            "ForcePushNoRemoteBranch",
        )?;
        let side = |range: String| -> Result<(Vec<Entry>, u64), Error> {
            let total = self.network_read(root, &["rev-list", "--count", &range, "--"], cancel)?;
            let total = total.trim_end().parse().map_err(|_| Error::Code("GitErrorInvalidOutput"))?;
            let listed = self.network_read(
                root,
                &["log", "--no-color", "--format=%H%x00%an%x00%s", &format!("--max-count={SHOWN}"), &range, "--"],
                cancel,
            )?;
            let entries = listed
                .lines()
                .filter_map(|line| {
                    let mut fields = line.splitn(3, '\0');
                    Some(Entry {
                        hash: fields.next()?.to_owned(),
                        author: fields.next()?.to_owned(),
                        subject: fields.next()?.to_owned(),
                    })
                })
                .collect();
            Ok((entries, total))
        };
        let (overwritten, overwritten_total) = side(format!("{local}..{expected}"))?;
        let (replacing, replacing_total) = side(format!("{expected}..{local}"))?;
        Ok(Preview {
            target: PushTarget {
                commit: Some(local),
                ..target.clone()
            },
            expected,
            overwritten,
            overwritten_total,
            replacing,
            replacing_total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_rejections_are_read_for_the_pushed_branch_only() {
        let output = "To C:/remote.git\n!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)\r\nDone\n";
        assert!(rejected_for_new_commits(output, "main"));
        assert!(!rejected_for_new_commits(output, "other"));
        assert!(rejected_for_new_commits("!\tabc:refs/heads/x\t[rejected] (non-fast-forward)\n", "x"));
        assert!(!rejected_for_new_commits("!\trefs/heads/x:refs/heads/x\t[remote rejected] (pre-receive hook declined)\n", "x"));
        assert!(!rejected_for_new_commits("=\trefs/heads/x:refs/heads/x\t[up to date]\n", "x"));
        let stale = "!\tabc:refs/heads/x\t[rejected] (stale info)\n";
        assert!(lease_failed(stale, "x") && !rejected_for_new_commits(stale, "x"));
    }
}
