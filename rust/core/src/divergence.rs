//! Local-only comparison of immutable tips from a published history snapshot.
use crate::{
    git::{Error, Git, Snapshot},
    identity,
    process::{self, Cancellation, Lifetime},
};
use std::collections::HashSet;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Pending,
    Available {
        ahead: u64,
        behind: u64,
    },
    NoUpstream,
    MissingUpstream,
    Detached,
    Unborn,
    Shallow,
    Failed,
}
fn parse(bytes: &[u8]) -> Result<State, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    let values = text
        .trim_end_matches(['\r', '\n'])
        .split('\t')
        .collect::<Vec<_>>();
    if values.len() != 2 {
        return Err(Error::Invalid);
    }
    let number = |value: &str| {
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Invalid);
        }
        value
            .parse::<u64>()
            .ok()
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or(Error::Invalid)
    };
    Ok(State::Available {
        ahead: number(values[0])?,
        behind: number(values[1])?,
    })
}
impl Git {
    pub fn divergence(&self, snapshot: &Snapshot, cancel: &Cancellation) -> Result<State, Error> {
        self.compare_upstream(snapshot, cancel, false)
            .map(|(state, _)| state)
    }

    pub fn divergence_with_incoming(
        &self,
        snapshot: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<(State, HashSet<String>), Error> {
        self.compare_upstream(snapshot, cancel, true)
    }

    /// Which steps a Sync may run when a shallow cutoff prevents exact counts:
    /// `(pull, push)`, or None when the two sides share no downloaded commit.
    /// A side with no commits of its own here has none in the full history either.
    pub(crate) fn shallow_steps(
        &self,
        snapshot: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<Option<(bool, bool)>, Error> {
        let upstream = snapshot
            .upstream
            .as_ref()
            .and_then(|name| snapshot.references.iter().find(|r| &r.name == name));
        let (Some(head), Some(upstream)) = (&snapshot.head, upstream) else {
            return Err(Error::Invalid);
        };
        let range = format!("{head}...{}", upstream.hash);
        let output = self.read(
            &snapshot.worktree,
            ["rev-list", "--left-right", "--count", &range, "--"],
            cancel,
            4096,
        )?;
        let State::Available { ahead, behind } = parse(&output.stdout)? else {
            return Err(Error::Invalid);
        };
        if ahead > 0 && behind > 0 {
            let base = process::run(
                &self.request(
                    &snapshot.worktree,
                    ["merge-base", head, &upstream.hash],
                    Lifetime::Read,
                    4096,
                ),
                cancel,
                None,
            )?;
            if !base.success() {
                return Ok(None);
            }
        }
        Ok(Some((behind > 0, ahead > 0)))
    }

    fn compare_upstream(
        &self,
        snapshot: &Snapshot,
        cancel: &Cancellation,
        include_incoming: bool,
    ) -> Result<(State, HashSet<String>), Error> {
        let unavailable = |state| Ok((state, HashSet::new()));
        let Some(head) = &snapshot.head else {
            return unavailable(State::Unborn);
        };
        if snapshot.branch.is_none() {
            return unavailable(State::Detached);
        }
        let Some(upstream) = &snapshot.upstream else {
            return unavailable(State::NoUpstream);
        };
        let Some(upstream) = snapshot.references.iter().find(|r| &r.name == upstream) else {
            return unavailable(State::MissingUpstream);
        };
        if [head, &upstream.hash]
            .iter()
            .any(|h| !matches!(h.len(), 40 | 64) || !h.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(Error::Invalid);
        }
        if identity::read(&snapshot.worktree)? != snapshot.identity {
            return Err(Error::Changed);
        }
        let range = format!("{head}...{}", upstream.hash);
        // A shallow clone's cutoff commits read as parentless. Counts are claimed only
        // when no parentless commit is on one side alone, where history may be missing.
        if snapshot.shallow && head != &upstream.hash {
            let cutoff = self.read(
                &snapshot.worktree,
                ["rev-list", "--max-parents=0", "--max-count=1", &range, "--"],
                cancel,
                4096,
            )?;
            if !cutoff.stdout.is_empty() {
                return unavailable(State::Shallow);
            }
        }
        let output = self.read(
            &snapshot.worktree,
            ["rev-list", "--left-right", "--count", &range, "--"],
            cancel,
            4096,
        )?;
        let state = parse(&output.stdout)?;
        let incoming = if include_incoming && matches!(state, State::Available { behind: 1.., .. })
        {
            // Compare against the checked-out branch, even when another local
            // branch already contains an incoming commit.
            let mut request = self.request(
                &snapshot.worktree,
                ["rev-list", "--stdin", "--"],
                Lifetime::Read,
                4 * 1024 * 1024,
            );
            request.input.extend_from_slice(upstream.hash.as_bytes());
            request.input.push(b'\n');
            request.input.push(b'^');
            request.input.extend_from_slice(head.as_bytes());
            request.input.push(b'\n');
            process::run(&request, cancel, None)
                .ok()
                .filter(|result| result.success())
                .and_then(|result| {
                    let text = std::str::from_utf8(&result.stdout).ok()?;
                    let hashes = text.lines().map(str::to_owned).collect::<HashSet<_>>();
                    let State::Available { behind, .. } = state else {
                        return None;
                    };
                    (hashes.len() as u64 <= behind
                        && hashes.iter().all(|hash| {
                            hash.len() == head.len()
                                && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                        }))
                    .then_some(hashes)
                })
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        if identity::read(&snapshot.worktree)? != snapshot.identity {
            return Err(Error::Changed);
        }
        Ok((state, incoming))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_distinguish_real_zero_and_reject_malformed_or_overflowed_output() {
        assert_eq!(
            parse(b"0\t0\n").unwrap(),
            State::Available {
                ahead: 0,
                behind: 0
            }
        );
        assert_eq!(
            parse(b"12\t34\r\n").unwrap(),
            State::Available {
                ahead: 12,
                behind: 34
            }
        );
        for value in [
            b"-1\t0".as_slice(),
            b"+1\t0",
            b"1 2",
            b"1\t2\t3",
            b"\t0",
            b"9223372036854775808\t0",
        ] {
            assert!(parse(value).is_err());
        }
    }
}
