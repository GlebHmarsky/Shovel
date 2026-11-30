//! Native cloning, with accepted-command lifetime and retained partial results.
use crate::{
    authentication,
    git::Git,
    initialization::{self, Completed},
    network::captured_output,
    operation::Error,
    process::{self, Cancellation, Lifetime, OutputCallback},
};
use std::{
    ffi::OsString,
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
};
/// One clone request. The Clone dialog starts from `Default` each time it
/// opens: options are never remembered, so a shallow, single-branch or bare
/// clone is always a fresh, deliberate choice.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub source: String,
    pub directory: PathBuf,
    /// `--branch`: a branch or tag to check out; blank uses the remote default.
    pub branch: String,
    /// `--depth`; `None` clones full history. `git fetch --deepen` or
    /// `--unshallow` extends it later.
    pub depth: Option<NonZeroU32>,
    /// `--single-branch`: only `branch`, or the remote default when blank.
    pub single_branch: bool,
    /// `--recurse-submodules`. A bare clone has no working tree for them.
    pub recurse_submodules: bool,
    /// `--bare`: Git data only, with no working tree.
    pub bare: bool,
}
impl Options {
    pub fn valid(&self) -> bool {
        valid_source(&self.source)
            && initialization::destination(&self.directory).is_ok()
            && !self.branch.starts_with('-')
            && !self.branch.chars().any(char::is_control)
            && !(self.bare && self.recurse_submodules)
    }
}
fn valid_source(source: &str) -> bool {
    if source.is_empty()
        || source.encode_utf16().count() > 32767
        || source.chars().any(char::is_control)
    {
        return false;
    }
    if Path::new(source).is_absolute() {
        return true;
    }
    if let Ok(url) = url::Url::parse(source) {
        if matches!(url.scheme(), "http" | "https") {
            return url.password().is_none() && url.query().is_none();
        }
        if matches!(url.scheme(), "ssh" | "git" | "file") {
            return true;
        }
    }
    // Git's scp-style user@host:path form; never accept a drive-relative path.
    let Some((host, path)) = source.split_once(':') else {
        return false;
    };
    if path.is_empty() || host.len() == 1 && host.as_bytes()[0].is_ascii_alphabetic() {
        return false;
    }
    let mut pieces = host.split('@');
    let first = pieces.next().unwrap();
    let valid = |part: &str| {
        !part.is_empty()
            && !part
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '@' | '/' | ':'))
    };
    valid(first) && pieces.next().is_none_or(valid) && pieces.next().is_none()
}
impl Git {
    pub fn clone_repository(
        &self,
        options: &Options,
        auth: Option<&authentication::Session>,
        progress: Option<OutputCallback>,
    ) -> Result<Completed, Error> {
        if !options.valid() {
            return Err(Error::Code("CloneInvalid"));
        }
        let target = initialization::destination(&options.directory)?;
        let destination = initialization::DestinationGuard::acquire(&target)?;
        let parent = destination.parent;
        if target.is_dir() && fs::read_dir(&target)?.next().transpose()?.is_some() {
            return Err(Error::Code("CloneNotEmpty"));
        }
        let cancel = Cancellation::default();
        let environment = self.network_environment(&parent, auth, &cancel)?;
        if !initialization::same(&parent, &initialization::validate(&target)?) {
            return Err(Error::Code("InitDestinationChanged"));
        }
        let mut args: Vec<OsString> = [
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.file.allow=always",
            "-c",
            "protocol.https.allow=always",
            "-c",
            "protocol.http.allow=always",
            "-c",
            "protocol.ssh.allow=always",
            "-c",
            "protocol.git.allow=always",
            "clone",
            "--progress",
            "--origin=origin",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        if !options.branch.is_empty() {
            args.push(format!("--branch={}", options.branch).into());
        }
        if options.bare {
            args.push("--bare".into());
        }
        if let Some(depth) = options.depth {
            // Git ignores --depth for a plain local path; --no-local uses the
            // regular transport so the depth applies there too. --depth alone
            // implies --single-branch, which stays a separate choice.
            args.push(format!("--depth={depth}").into());
            args.push("--no-local".into());
            if !options.single_branch {
                args.push("--no-single-branch".into());
            }
        }
        if options.single_branch {
            args.push("--single-branch".into());
        }
        if options.recurse_submodules {
            args.push("--recurse-submodules".into());
        }
        args.push("--".into());
        args.push(options.source.clone().into());
        args.push(target.as_os_str().to_owned());
        let mut request = self.request(&parent, args, Lifetime::AcceptedCommand, 1024 * 1024);
        request.environment.extend(environment);
        let result = process::run(&request, &cancel, progress)?;
        let mut completed = Completed {
            repository: None,
            succeeded: result.command_succeeded(),
            message: match (
                result.command_succeeded(),
                result.outcome == process::Outcome::OutputLimit,
            ) {
                (true, false) => "CloneSucceeded",
                (true, true) => "CloneSucceededOutputLimit",
                (false, true) => "CloneOutputLimit",
                (false, false) => "CloneIncomplete",
            },
            output: captured_output(&result),
        };
        if options.bare {
            // A bare result has no worktree to inspect or open in a tab.
            if completed.succeeded {
                completed.message =
                    if target.is_dir() && crate::identity::bare_repository(&target) {
                        "CloneBareSucceeded"
                    } else {
                        "CloneUnverified"
                    };
            }
        } else {
            if target.is_dir()
                && initialization::validate(&target).is_ok()
                && let Ok(repository) = self.inspect(&target, &cancel)
                && initialization::same(&repository.worktree, &target)
            {
                completed.repository = Some(repository);
            }
            if completed.succeeded && completed.repository.is_none() {
                completed.message = "CloneUnverified";
            }
        }
        if let Some(failure) = auth.and_then(authentication::Session::failure) {
            completed.succeeded = false;
            completed.message = match failure {
                authentication::Failure::Unavailable => "RustAuthUnavailable",
                authentication::Failure::TimedOut => "RustAuthTimedOut",
                authentication::Failure::PromptLimit => "RustAuthPromptLimit",
            };
        }
        Ok(completed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn options_follow_literal_baseline_source_and_branch_rules_without_preparation() {
        for source in [
            "https://example.invalid/repo.git",
            "ssh://git@example.invalid/repo",
            "git@example.invalid:path.git",
            "host:path",
            r"C:\absolute path\repo",
            "file:///C:/repo",
        ] {
            assert!(valid_source(source), "{source}");
        }
        for (branch, expected) in [
            ("", true),
            ("feature/topic", true),
            ("v1", true),
            ("--help", false),
            ("line\nfeed", false),
        ] {
            assert_eq!(
                Options {
                    source: "https://example.invalid/repo.git".into(),
                    directory: PathBuf::from(r"C:\fixtures\not-created"),
                    branch: branch.into(),
                    ..Default::default()
                }
                .valid(),
                expected
            );
        }
        // A bare clone has no working tree to check submodules out in.
        let bare = |recurse_submodules| Options {
            source: "https://example.invalid/repo.git".into(),
            directory: PathBuf::from(r"C:\fixtures\not-created"),
            bare: true,
            recurse_submodules,
            ..Default::default()
        };
        assert!(bare(false).valid());
        assert!(!bare(true).valid());
        for source in [
            "",
            "relative/path",
            "C:relative",
            "--upload-pack=bad",
            "https://user:secret@example.invalid/repo",
            "https://example.invalid/repo?token=x",
            "host:\npath",
            "@host:path",
            "user@@host:path",
        ] {
            assert!(!valid_source(source), "{source}");
        }
    }
}
