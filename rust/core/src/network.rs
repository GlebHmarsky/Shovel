//! Explicit native Git network actions. Preparation and execution belong to a
//! repository worker; menus use cached snapshots and never call these methods.
use crate::{
    authentication,
    git::{Git, Snapshot},
    identity,
    process::{self, Cancellation, Lifetime},
    working::MutationGate,
};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::{OsStr, OsString},
    path::Path,
    sync::Arc,
};

const LIMIT: usize = 1024 * 1024;
#[derive(Clone, Debug)]
pub struct Remote {
    pub name: String,
    pub fetch_address: String,
    pub push_address: String,
}
#[derive(Clone, Debug)]
pub struct Context {
    pub repository: Snapshot,
    pub remotes: Vec<Remote>,
    pub config_stamp: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Strategy {
    Rebase,
    Merge,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Target {
    pub remote: String,
    pub branch: String,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PushTarget {
    pub source: String,
    pub commit: Option<String>,
    pub destination: Target,
}
#[derive(Clone, Debug, serde::Serialize)]
pub enum Action {
    Fetch {
        remote: Option<String>,
        all: bool,
    },
    Pull {
        target: Option<Target>,
        strategy: Strategy,
        auto_stash: bool,
    },
    Push {
        target: Option<PushTarget>,
        all_tags: bool,
        set_upstream: bool,
    },
    /// Replaces the remote branch with `target.commit` only while the remote still
    /// holds `expected`, the commit the user reviewed (`force_push::Preview`).
    ForcePush {
        target: PushTarget,
        expected: String,
    },
    /// Pushes one local tag to the same name on `remote`. It never forces, so Git
    /// refuses when the remote already has a different tag of that name.
    PushTag {
        remote: String,
        tag: String,
    },
    /// Deletes `refs/tags/<tag>` on `remote`, then the local tag while it still
    /// points at `target`. A failed remote deletion keeps the local tag.
    DeleteTag {
        remote: String,
        tag: String,
        target: String,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Validating,
    Fetching,
    CheckingFetchedTip,
    Rebasing,
    Merging,
    Pushing,
    Reconciling,
    /// A Sync starts this step; the step's own stages follow.
    Syncing(crate::sync::Step),
}
pub type Progress = Arc<dyn Fn(Stage) + Send + Sync>;
pub use crate::operation::{Command, Completed, Error};
fn decode(bytes: &[u8]) -> Result<String, Error> {
    String::from_utf8(bytes.to_vec()).map_err(|_| Error::Code("GitErrorInvalidOutput"))
}
fn trim(value: &str) -> &str {
    value.trim_end_matches(['\r', '\n'])
}
fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn strip_ascii_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let start = text.get(..prefix.len())?;
    start
        .eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn secret_value_start(line: &str) -> Option<usize> {
    let value = line.trim_start();
    let header = value
        .split_once("=> Send header:")
        .or_else(|| value.split_once("<= Recv header:"))
        .map(|(_, header)| header.trim_start())
        .or_else(|| strip_ascii_prefix(value, "http.extraHeader=").map(str::trim_start))
        .unwrap_or(value);
    let value = [
        "authorization:",
        "proxy-authorization:",
        "cookie:",
        "set-cookie:",
    ]
    .iter()
    .find_map(|field| strip_ascii_prefix(header, field))
    .or_else(|| {
        ["password=", "credential=", "oauth_refresh_token="]
            .iter()
            .find_map(|field| strip_ascii_prefix(value, field))
    })?
    .trim_start();
    (!value.is_empty()).then_some(line.len() - value.len())
}

/// Mask explicit credential fields and Git transport URLs while retaining other diagnostics.
pub fn redact(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for part in text.split_inclusive(['\r', '\n']) {
        let line = part.trim_end_matches(['\r', '\n']);
        if let Some(start) = secret_value_start(line) {
            redact_urls(&line[..start], &mut result);
            result.push_str("[redacted]");
            result.push_str(&part[line.len()..]);
        } else {
            redact_urls(part, &mut result);
        }
    }
    result
}

fn redact_urls(text: &str, result: &mut String) {
    if !text.contains("://") {
        result.push_str(text);
        return;
    }
    for part in text.split_inclusive(char::is_whitespace) {
        let word = part.trim_end_matches(char::is_whitespace);
        let mut schemes = word
            .match_indices("://")
            .filter_map(|(colon, _)| {
                ["https", "http", "git+ssh", "ssh+git", "ssh", "git", "ftps", "ftp"]
                    .iter()
                    .find_map(|scheme| {
                        let start = colon.checked_sub(scheme.len())?;
                        if start > 0 {
                            let previous = word.as_bytes()[start - 1];
                            if previous.is_ascii_alphanumeric()
                                || matches!(previous, b'+' | b'.' | b'-')
                            {
                                return None;
                            }
                        }
                        let address = colon + 3;
                        let hide_user = matches!(*scheme, "http" | "https" | "ftp" | "ftps");
                        word.get(start..colon)?
                            .eq_ignore_ascii_case(scheme)
                            .then_some((start, address, hide_user))
                    })
            })
            .peekable();
        let mut cursor = 0;
        while let Some((_, authority, hide_user)) = schemes.next() {
            result.push_str(&word[cursor..authority]);
            let end = schemes.peek().map_or(word.len(), |&(next, _, _)| next);
            let url = &word[authority..end];
            let auth_end = url.find(['/', '?', '#']).unwrap_or(url.len());
            let tail = if let Some(at) = url[..auth_end]
                .rfind('@')
                .filter(|&at| hide_user || url[..at].contains(':'))
            {
                result.push_str("[redacted]@");
                &url[at + 1..]
            } else {
                url
            };
            if let Some(query) = tail.find(['?', '#']) {
                result.push_str(&tail[..query]);
                result.push_str("?[redacted]");
                cursor = word.len();
                break;
            }
            result.push_str(tail);
            cursor = end;
        }
        result.push_str(&part[cursor..]);
    }
}

// Truncation, timeout or cancellation can split a URL before its @ or query.
// Each pipe has independent boundaries. Keep complete lines from both.
pub(crate) fn captured_stream(bytes: &[u8], outcome: process::Outcome) -> String {
    let complete = if outcome == process::Outcome::Exited {
        bytes.len()
    } else {
        bytes
            .iter()
            .rposition(|b| matches!(b, b'\r' | b'\n'))
            .map_or(0, |i| i + 1)
    };
    redact(&String::from_utf8_lossy(&bytes[..complete]))
}

pub(crate) fn captured_output(result: &process::Result) -> String {
    captured_parts(result).0
}

/// Standard output then standard error, and where standard error starts.
pub(crate) fn captured_parts(result: &process::Result) -> (String, usize) {
    let mut output = captured_stream(&result.stdout, result.outcome);
    let stdout = output.len();
    output.push_str(&captured_stream(&result.stderr, result.outcome));
    (output, stdout)
}
fn append(output: &mut String, value: &str, truncated: &mut bool) {
    let mut available = LIMIT.saturating_sub(output.len()).min(value.len());
    while !value.is_char_boundary(available) {
        available -= 1;
    }
    output.push_str(&value[..available]);
    *truncated |= available < value.len();
}
fn overlap(existing: &[String], incoming: &[String]) -> bool {
    let existing = existing
        .iter()
        .map(|p| p.trim_end_matches('/').to_uppercase())
        .collect::<HashSet<_>>();
    let mut directories = HashSet::new();
    for path in &existing {
        for (index, _) in path.match_indices('/') {
            directories.insert(&path[..index]);
        }
    }
    incoming.iter().any(|path| {
        let path = path.to_uppercase();
        existing.contains(&path)
            || directories.contains(path.as_str())
            || path
                .match_indices('/')
                .any(|(index, _)| existing.contains(&path[..index]))
    })
}

impl Git {
    pub(crate) fn network_read(
        &self,
        root: &Path,
        args: &[&str],
        cancel: &Cancellation,
    ) -> Result<String, Error> {
        decode(&self.read(root, args.iter().copied(), cancel, LIMIT)?.stdout)
    }
    fn network_config(
        &self,
        root: &Path,
        key: &str,
        cancel: &Cancellation,
    ) -> Result<Option<String>, Error> {
        self.network_config_output(root, &["config", "--get-all", key], cancel)
    }

    fn network_config_output(
        &self,
        root: &Path,
        args: &[&str],
        cancel: &Cancellation,
    ) -> Result<Option<String>, Error> {
        let result = process::run(
            &self.request(root, args.iter().copied(), Lifetime::Read, LIMIT),
            cancel,
            None,
        )?;
        if result.outcome != process::Outcome::Exited || result.exit_code > 1 {
            return Err(Error::Code("ActionReadFailed"));
        }
        if result.exit_code == 1 {
            return Ok(None);
        }
        Ok(Some(trim(&decode(&result.stdout)?).to_owned()))
    }
    pub(crate) fn network_branch(&self, root: &Path, name: &str, cancel: &Cancellation) -> Result<(), Error> {
        if name.trim().is_empty()
            || name.starts_with('-')
            || name == "HEAD"
            || name.contains('@')
            || name.chars().any(char::is_control)
        {
            return Err(Error::Code("ActionBranchName"));
        }
        self.network_read(
            root,
            &["check-ref-format", &format!("refs/heads/{name}")],
            cancel,
        )
        .map_err(|_| Error::Code("ActionBranchName"))?;
        Ok(())
    }
    pub fn prepare_network(&self, root: &Path, cancel: &Cancellation) -> Result<Context, Error> {
        let stamp = self.config_stamp(root, cancel)?;
        let repository = self.inspect(root, cancel)?;
        let mut remotes = Vec::new();
        for name in &repository.remotes {
            if remotes.len() >= 32
                || name.is_empty()
                || name.starts_with('-')
                || name.chars().any(char::is_control)
            {
                return Err(Error::Code("ActionUnsupportedRemote"));
            }
            self.network_read(
                root,
                &["check-ref-format", &format!("refs/remotes/{name}/check")],
                cancel,
            )?;
            let fetch = self.network_read(root, &["remote", "get-url", "--all", name], cancel)?;
            let push = self.network_read(
                root,
                &["remote", "get-url", "--push", "--all", name],
                cancel,
            )?;
            let fetch = trim(&fetch);
            let push = trim(&push);
            if fetch.is_empty()
                || push.is_empty()
                || fetch.contains(['\n', '\r'])
                || push.contains(['\n', '\r'])
            {
                return Err(Error::Code("ActionUnsupportedRemote"));
            }
            remotes.push(Remote {
                name: name.clone(),
                fetch_address: redact(fetch),
                push_address: redact(push),
            });
        }
        if self.config_stamp(root, cancel)? != stamp || identity::read(root)? != repository.identity
        {
            return Err(Error::Code("ActionChanged"));
        }
        Ok(Context {
            repository,
            remotes,
            config_stamp: stamp,
        })
    }
    fn validate_network(
        &self,
        context: &Context,
        refs: bool,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        let root = &context.repository.worktree;
        if identity::read(root)? != context.repository.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let fresh = self.inspect(root, cancel)?;
        if fresh.branch != context.repository.branch
            || fresh.head != context.repository.head
            || refs && fresh.fingerprint != context.repository.fingerprint
            || self.config_stamp(root, cancel)? != context.config_stamp
        {
            return Err(Error::Code("ActionChanged"));
        }
        if !fresh.operations.is_empty() {
            return Err(Error::Code("ActionSequence"));
        }
        Ok(fresh)
    }
    fn network_tag(&self, root: &Path, name: &str, cancel: &Cancellation) -> Result<(), Error> {
        if name.trim().is_empty() || name.starts_with('-') || name.chars().any(char::is_control) {
            return Err(Error::Code("RepositoryRefInvalid"));
        }
        self.network_read(root, &["check-ref-format", &format!("refs/tags/{name}")], cancel)
            .map_err(|_| Error::Code("RepositoryRefInvalid"))?;
        Ok(())
    }
    fn require_remote(
        &self,
        context: &Context,
        name: &str,
        code: &'static str,
    ) -> Result<(), Error> {
        if context.remotes.iter().any(|r| r.name == name) {
            Ok(())
        } else {
            Err(Error::Code(code))
        }
    }
    pub fn default_fetch(&self, context: &Context, cancel: &Cancellation) -> Result<String, Error> {
        let configured = match &context.repository.branch {
            Some(branch) => self.network_config(
                &context.repository.worktree,
                &format!("branch.{branch}.remote"),
                cancel,
            )?,
            None => None,
        };
        let name = configured.unwrap_or_else(|| {
            if context.remotes.iter().any(|r| r.name == "origin") {
                "origin".into()
            } else if context.remotes.len() == 1 {
                context.remotes[0].name.clone()
            } else {
                String::new()
            }
        });
        self.require_remote(context, &name, "DefaultFetchNeedsTarget")?;
        Ok(name)
    }
    pub fn default_pull(&self, context: &Context, cancel: &Cancellation) -> Result<Target, Error> {
        let branch = context
            .repository
            .branch
            .as_ref()
            .ok_or(Error::Code("ActionPullNeedsBranch"))?;
        let local = format!("refs/heads/{branch}");
        let output = self.network_read(
            &context.repository.worktree,
            &[
                "for-each-ref",
                "--count=1",
                "--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)",
                "--",
                &local,
            ],
            cancel,
        )?;
        let fields = trim(&output).split('\0').collect::<Vec<_>>();
        if fields.len() != 3 || fields[0] != local {
            return Err(Error::Code("PullDefaultTargetChanged"));
        }
        self.require_remote(context, fields[1], "PullDefaultTargetChanged")?;
        let branch = fields[2]
            .strip_prefix("refs/heads/")
            .ok_or(Error::Code("PullDefaultTargetChanged"))?;
        Ok(Target {
            remote: fields[1].into(),
            branch: branch.into(),
        })
    }
    pub fn default_push(
        &self,
        context: &Context,
        cancel: &Cancellation,
    ) -> Result<PushTarget, Error> {
        let root = &context.repository.worktree;
        let branch = context
            .repository
            .branch
            .as_ref()
            .ok_or(Error::Code("DefaultPushNeedsTarget"))?;
        let local = format!("refs/heads/{branch}");
        let output = self.network_read(root, &["for-each-ref", "--count=1", "--format=%(refname)%00%(push:remotename)%00%(upstream:remotename)%00%(upstream:remoteref)", "--", &local], cancel)?;
        let fields = trim(&output).split('\0').collect::<Vec<_>>();
        if fields.len() != 4 || fields[0] != local {
            return Err(Error::Code("DefaultPushNeedsTarget"));
        }
        let mut remote = fields[1].to_owned();
        if remote.is_empty() {
            for key in [
                format!("branch.{branch}.pushRemote"),
                "remote.pushDefault".into(),
                format!("branch.{branch}.remote"),
            ] {
                if let Some(value) = self.network_config(root, &key, cancel)? {
                    remote = value;
                    break;
                }
            }
            if remote.is_empty() {
                remote = "origin".into();
            }
        }
        self.require_remote(context, &remote, "DefaultPushNeedsTarget")?;
        if self
            .network_config(root, &format!("remote.{remote}.push"), cancel)?
            .is_some()
        {
            return Err(Error::Code("DefaultPushNeedsTarget"));
        }
        let mode = self
            .network_config(root, "push.default", cancel)?
            .unwrap_or("simple".into());
        let destination = match mode.as_str() {
            "current" => &local,
            "upstream" | "tracking" if remote == fields[2] => fields[3],
            "simple" if !fields[2].is_empty() && remote != fields[2] => &local,
            "simple" if remote == fields[2] && fields[3] == local => &local,
            _ => "",
        };
        let destination = destination
            .strip_prefix("refs/heads/")
            .ok_or(Error::Code("DefaultPushNeedsTarget"))?;
        Ok(PushTarget {
            source: branch.clone(),
            commit: None,
            destination: Target {
                remote,
                branch: destination.into(),
            },
        })
    }
    pub fn network_environment(
        &self,
        root: &Path,
        auth: Option<&authentication::Session>,
        cancel: &Cancellation,
    ) -> Result<BTreeMap<OsString, Option<OsString>>, Error> {
        let mut environment = auth.map(|a| a.environment.clone()).unwrap_or_default();
        let gcm = if auth.is_some() {
            self.network_environment_value("GCM_INTERACTIVE")
        } else {
            Some("never".into())
        };
        environment.insert("GCM_INTERACTIVE".into(), gcm);
        environment.insert("GIT_MERGE_AUTOEDIT".into(), Some("no".into()));
        environment.insert("GIT_EDITOR".into(), Some("false".into()));
        if ["GIT_SSH_COMMAND", "GIT_SSH", "GIT_SSH_VARIANT"]
            .iter()
            .any(|key| self.network_environment_value(key).is_some())
            || self
                .network_config_output(
                    root,
                    &[
                        "config",
                        "--name-only",
                        "--get-regexp",
                        r"^(core\.sshcommand|ssh\.variant)$",
                    ],
                    cancel,
                )?
                .is_some()
        {
            // Git owns the configured SSH command and its variant. Its normal
            // transport selection also leaves local and HTTPS remotes usable.
            return Ok(environment);
        }
        let mut install = self
            .executable
            .parent()
            .and_then(Path::parent)
            .ok_or(Error::Code("ActionSshMissing"))?;
        if install.file_name().is_some_and(|name| {
            ["ucrt64", "mingw64", "mingw32"]
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
        }) {
            install = install.parent().ok_or(Error::Code("ActionSshMissing"))?;
        }
        let ssh = install.join("usr/bin/ssh.exe");
        if !ssh.is_file() {
            return Err(Error::Code("ActionSshMissing"));
        }
        let path = ssh
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        let options = if auth.is_some() {
            "-oBatchMode=no -oStrictHostKeyChecking=ask"
        } else {
            "-oBatchMode=yes -oStrictHostKeyChecking=yes"
        };
        environment.insert(
            "GIT_SSH_COMMAND".into(),
            Some(format!("'{path}' {options}").into()),
        );
        environment.insert("GIT_SSH_VARIANT".into(), Some("ssh".into()));
        Ok(environment)
    }

    /// This Git with `auth` given to its accepted commands the way network actions get it
    /// (the askpass broker, Git Credential Manager's own window, Shovel's SSH command), for
    /// local commands that may still reach a server: the Git LFS filter downloads objects
    /// while a checkout or discard writes files. Reads, hooks and filters are unchanged.
    pub fn authenticated_commands(
        &self,
        root: &Path,
        auth: &authentication::Session,
        cancel: &Cancellation,
    ) -> Result<Git, Error> {
        let mut environment = match self.network_environment(root, Some(auth), cancel) {
            Ok(environment) => environment,
            // Without Git's own ssh.exe an HTTPS LFS server can still ask for credentials.
            Err(Error::Code("ActionSshMissing")) => {
                let mut environment = auth.environment.clone();
                environment.insert(
                    "GCM_INTERACTIVE".into(),
                    self.network_environment_value("GCM_INTERACTIVE"),
                );
                environment
            }
            Err(error) => return Err(error),
        };
        // Each command keeps the editor its caller chose.
        environment.remove(OsStr::new("GIT_EDITOR"));
        environment.remove(OsStr::new("GIT_MERGE_AUTOEDIT"));
        Ok(self.clone().with_command_environment(environment))
    }

    fn network_environment_value(&self, key: &str) -> Option<OsString> {
        self.environment
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case(OsStr::new(key)))
            .map_or_else(|| std::env::var_os(key), |(_, value)| value.clone())
    }
    pub fn push_created_commit(
        &self,
        previous: &crate::working::Context,
        commit: &str,
        destination: &Target,
        auth: Option<&authentication::Session>,
    ) -> Result<Completed, Error> {
        let repository = &previous.repository;
        let branch = repository
            .branch
            .as_ref()
            .ok_or(Error::Code("CommitNoUpstream"))?;
        let current = self.prepare_network(&repository.worktree, &Cancellation::default())?;
        if !oid(commit)
            || repository.upstream_target.as_ref() != Some(destination)
            || current.repository.identity != repository.identity
            || current.repository.branch != repository.branch
            || current.repository.head.as_deref() != Some(commit)
            || current.repository.upstream_target.as_ref() != Some(destination)
            || current.config_stamp != previous.config_stamp
        {
            return Err(Error::Code("CommitStale"));
        }
        self.execute_network(
            &current,
            &Action::Push {
                target: Some(PushTarget {
                    source: branch.clone(),
                    commit: Some(commit.into()),
                    destination: destination.clone(),
                }),
                all_tags: false,
                set_upstream: false,
            },
            auth,
            None,
        )
    }
    pub fn execute_network(
        &self,
        context: &Context,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        self.execute_network_observed(context, action, auth, progress, None)
    }
    /// [`Self::execute_network`], handing Git's output to `output` as it arrives, so the
    /// header can show Git's progress (`--progress` makes Git report it to a pipe).
    pub fn execute_network_observed(
        &self,
        context: &Context,
        action: &Action,
        auth: Option<&authentication::Session>,
        progress: Option<Progress>,
        output: Option<process::OutputCallback>,
    ) -> Result<Completed, Error> {
        self.execute_network_inner(
            context,
            action,
            auth,
            (progress, output),
            &Cancellation::default(),
            Lifetime::AcceptedCommand,
        )
    }
    pub fn automatic_fetch(
        &self,
        context: &Context,
        cancel: &Cancellation,
        output: Option<process::OutputCallback>,
    ) -> Result<Completed, Error> {
        self.execute_network_inner(
            context,
            &Action::Fetch {
                remote: None,
                all: false,
            },
            None,
            (None, output),
            cancel,
            Lifetime::AutomaticFetch,
        )
    }
    fn execute_network_inner(
        &self,
        context: &Context,
        action: &Action,
        auth: Option<&authentication::Session>,
        (progress, observer): (Option<Progress>, Option<process::OutputCallback>),
        cancel: &Cancellation,
        lifetime: Lifetime,
    ) -> Result<Completed, Error> {
        let stage = |value| {
            if let Some(callback) = &progress {
                callback(value);
            }
        };
        stage(Stage::Validating);
        let _gate = MutationGate::acquire(
            &context.repository.common_directory,
            matches!(action, Action::Fetch { .. }),
        )?;
        let _fetch_gate = if matches!(action, Action::Pull { .. }) {
            Some(MutationGate::acquire(
                &context.repository.common_directory,
                true,
            )?)
        } else {
            None
        };
        self.validate_network(context, true, cancel)?;
        let root = &context.repository.worktree;
        let environment = self.network_environment(root, auth, cancel)?;
        let mut commands = Vec::new();
        let mut output = String::new();
        let mut output_truncated = false;
        let mut write = |args: Vec<String>| -> Result<bool, Error> {
            let mut request = self.request(
                root,
                [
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
                ],
                lifetime,
                LIMIT,
            );
            request
                .arguments
                .extend(args.into_iter().map(OsString::from));
            request.environment.extend(environment.clone());
            let result = process::run(&request, cancel, observer.clone())?;
            let mut command = Command::from_git(&request, &result);
            let succeeded = command.succeeded();
            output_truncated |= result.outcome == process::Outcome::OutputLimit;
            let start = output.len();
            let (captured, stdout) = captured_parts(&result);
            append(&mut output, &captured, &mut output_truncated);
            command.output = start..output.len();
            command.stdout = stdout;
            commands.push(command);
            Ok(succeeded)
        };
        let fetch = |remote: &str, reference: String| {
            [
                "fetch",
                "--progress",
                "--no-recurse-submodules",
                "--no-prune",
                "--no-prune-tags",
                "--no-auto-maintenance",
                "--refmap=",
                "--",
                remote,
                &reference,
            ]
            .map(str::to_owned)
            .to_vec()
        };
        let execution = (|| -> Result<(), Error> {
            match action {
                Action::Fetch { remote, all } => {
                    let selected = remote
                        .clone()
                        .map(Ok)
                        .unwrap_or_else(|| self.default_fetch(context, cancel))?;
                    self.require_remote(context, &selected, "ActionNoRemote")?;
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Fetching);
                    for remote in context
                        .remotes
                        .iter()
                        .filter(|r| *all || r.name == selected)
                    {
                        if !write(fetch(
                            &remote.name,
                            format!("+refs/heads/*:refs/remotes/{}/*", remote.name),
                        ))? {
                            break;
                        }
                    }
                }
                Action::Push {
                    target,
                    all_tags,
                    set_upstream,
                } => {
                    let target = target
                        .clone()
                        .map(Ok)
                        .unwrap_or_else(|| self.default_push(context, cancel))?;
                    self.require_remote(context, &target.destination.remote, "ActionNoRemote")?;
                    self.network_branch(root, &target.source, cancel)?;
                    self.network_branch(root, &target.destination.branch, cancel)?;
                    let local_ref = format!("refs/heads/{}", target.source);
                    let source_ref = context
                        .repository
                        .references
                        .iter()
                        .find(|r| r.name == local_ref)
                        .ok_or(Error::Code("ActionChanged"))?;
                    let source = match target.commit {
                        Some(commit)
                            if oid(&commit)
                                && commit == source_ref.hash
                                && !all_tags
                                && !set_upstream =>
                        {
                            commit
                        }
                        Some(_) => return Err(Error::Code("ActionChanged")),
                        None => local_ref,
                    };
                    let mut args = vec![
                        "-c".into(),
                        format!("remote.{}.mirror=false", target.destination.remote),
                    ];
                    args.extend(
                        [
                            "push",
                            "--porcelain",
                            "--progress",
                            "--no-force",
                            "--no-follow-tags",
                            "--recurse-submodules=no",
                        ]
                        .map(str::to_owned),
                    );
                    if *all_tags {
                        args.push("--tags".into());
                    }
                    if *set_upstream {
                        args.push("--set-upstream".into());
                    }
                    args.extend([
                        "--".into(),
                        target.destination.remote,
                        format!("{source}:refs/heads/{}", target.destination.branch),
                    ]);
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Pushing);
                    write(args)?;
                }
                Action::ForcePush { target, expected } => {
                    self.require_remote(context, &target.destination.remote, "ActionNoRemote")?;
                    self.network_branch(root, &target.source, cancel)?;
                    self.network_branch(root, &target.destination.branch, cancel)?;
                    let local_ref = format!("refs/heads/{}", target.source);
                    // The local commit the user reviewed: a branch that moved since is refused.
                    let commit = target
                        .commit
                        .as_ref()
                        .filter(|commit| {
                            oid(commit)
                                && context
                                    .repository
                                    .references
                                    .iter()
                                    .any(|r| r.name == local_ref && r.hash == **commit)
                        })
                        .ok_or(Error::Code("ActionChanged"))?;
                    if !oid(expected) {
                        return Err(Error::Code("ActionChanged"));
                    }
                    let destination = format!("refs/heads/{}", target.destination.branch);
                    let args = vec![
                        "-c".into(),
                        format!("remote.{}.mirror=false", target.destination.remote),
                        "push".into(),
                        "--porcelain".into(),
                        "--progress".into(),
                        // Never a bare --force: only while the remote holds `expected`.
                        format!("--force-with-lease={destination}:{expected}"),
                        "--no-follow-tags".into(),
                        "--recurse-submodules=no".into(),
                        "--".into(),
                        target.destination.remote.clone(),
                        format!("{commit}:{destination}"),
                    ];
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Pushing);
                    write(args)?;
                }
                Action::PushTag { remote, tag } | Action::DeleteTag { remote, tag, .. } => {
                    self.require_remote(context, remote, "ActionNoRemote")?;
                    self.network_tag(root, tag, cancel)?;
                    let reference = format!("refs/tags/{tag}");
                    let local = match action {
                        Action::DeleteTag { target, .. } => {
                            Some(self.tag_object(root, tag, target, cancel)?)
                        }
                        _ => {
                            self.network_read(root, &["rev-parse", "--verify", "--end-of-options", &reference], cancel)
                                .map_err(|_| Error::Code("TagChanged"))?;
                            None
                        }
                    };
                    let refspec = if local.is_some() {
                        format!(":{reference}")
                    } else {
                        format!("{reference}:{reference}")
                    };
                    let args = vec![
                        "-c".into(),
                        format!("remote.{remote}.mirror=false"),
                        "push".into(),
                        "--porcelain".into(),
                        "--progress".into(),
                        "--no-force".into(),
                        "--no-follow-tags".into(),
                        "--recurse-submodules=no".into(),
                        "--".into(),
                        remote.clone(),
                        refspec,
                    ];
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Pushing);
                    if write(args)?
                        && let Some(object) = local
                    {
                        write(vec!["update-ref".into(), "-d".into(), reference, object])?;
                    }
                }
                Action::Pull {
                    target,
                    strategy,
                    auto_stash,
                } => {
                    let target = target
                        .clone()
                        .map(Ok)
                        .unwrap_or_else(|| self.default_pull(context, cancel))?;
                    self.require_remote(context, &target.remote, "ActionNoRemote")?;
                    self.network_branch(root, &target.branch, cancel)?;
                    let branch = context
                        .repository
                        .branch
                        .as_ref()
                        .ok_or(Error::Code("ActionAttachedRequired"))?;
                    let head = context
                        .repository
                        .head
                        .as_ref()
                        .ok_or(Error::Code("ActionAttachedRequired"))?;
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Fetching);
                    if !write(fetch(
                        &target.remote,
                        format!(
                            "+refs/heads/{}:refs/remotes/{}/{}",
                            target.branch, target.remote, target.branch
                        ),
                    ))? {
                        return Ok(());
                    }
                    stage(Stage::CheckingFetchedTip);
                    self.validate_network(context, false, cancel)
                        .map_err(|_| Error::Code("ActionChangedAfterFetch"))?;
                    let tip = self.network_read(
                        root,
                        &["rev-parse", "--verify", "FETCH_HEAD^{commit}"],
                        cancel,
                    )?;
                    let tip = trim(&tip);
                    let tracking = self.network_read(
                        root,
                        &[
                            "rev-parse",
                            "--verify",
                            &format!(
                                "refs/remotes/{}/{}^{{commit}}",
                                target.remote, target.branch
                            ),
                        ],
                        cancel,
                    )?;
                    if !oid(tip) || tip != trim(&tracking) {
                        return Err(Error::Code("ActionChangedAfterFetch"));
                    }
                    let stash = if *auto_stash {
                        "--autostash"
                    } else {
                        "--no-autostash"
                    };
                    if *strategy == Strategy::Rebase {
                        let additions = self.network_read(
                            root,
                            &[
                                "diff",
                                "--no-ext-diff",
                                "--no-textconv",
                                "--no-renames",
                                "--name-only",
                                "--diff-filter=A",
                                "-z",
                                head,
                                tip,
                                "--",
                            ],
                            cancel,
                        )?;
                        let additions = additions
                            .split('\0')
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect::<Vec<_>>();
                        if !additions.is_empty() {
                            let ignored = self.network_read(
                                root,
                                &[
                                    "ls-files",
                                    "--others",
                                    "--ignored",
                                    "--exclude-standard",
                                    "--directory",
                                    "--no-empty-directory",
                                    "-z",
                                ],
                                cancel,
                            )?;
                            let ignored = ignored
                                .split('\0')
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect::<Vec<_>>();
                            if overlap(&ignored, &additions) {
                                return Err(Error::Code("ActionIgnoredCollision"));
                            }
                        }
                        stage(Stage::Rebasing);
                        write(
                            [
                                "-c",
                                "submodule.recurse=false",
                                "rebase",
                                "--merge",
                                "--no-fork-point",
                                "--no-update-refs",
                                "--no-rebase-merges",
                                stash,
                                tip,
                            ]
                            .map(str::to_owned)
                            .to_vec(),
                        )?;
                    } else {
                        stage(Stage::Merging);
                        write(
                            [
                                "-c",
                                "submodule.recurse=false",
                                "-c",
                                &format!("branch.{branch}.mergeOptions="),
                                "merge",
                                // "Updating files" and LFS "Filtering content" for the header
                                // and Activity. `git rebase` has no such option.
                                "--progress",
                                "--ff",
                                "--no-squash",
                                "--commit",
                                "--no-overwrite-ignore",
                                stash,
                                "--no-edit",
                                tip,
                            ]
                            .map(str::to_owned)
                            .to_vec(),
                        )?;
                    }
                }
            }
            Ok(())
        })();
        let message = match execution {
            Err(error) if commands.is_empty() => return Err(error),
            Err(error) => Some(error.code()),
            Ok(()) => None,
        };
        let message = message.or_else(|| match action {
            Action::ForcePush { target, .. }
                if crate::force_push::lease_failed(&output, &target.destination.branch) =>
            {
                Some("ForcePushLeaseFailed".into())
            }
            _ => None,
        });
        stage(Stage::Reconciling);
        // The validation before the first command confirmed the context's configuration
        // stamp, so its remote names and directories still stand.
        let (updated, unmerged) = crate::operation::reconcile(
            self,
            root,
            Some(&context.repository),
            &commands,
            cancel,
        );
        let message = message.or_else(|| unmerged.as_ref().err().map(Error::code));
        let has_conflicts = unmerged.is_ok_and(|unmerged| unmerged);
        Ok(Completed {
            commands,
            output,
            output_truncated,
            message,
            warning: None,
            has_conflicts,
            preserves_worktree: false,
            unchanged: false,
            updated,
            related: Vec::new(),
            authentication_failure: auth.and_then(authentication::Session::failure),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_queries_and_path_collisions() {
        assert_eq!(
            redact("fatal https://u:p@host/a?token=secret\nHTTP://u@other/x#secret\n"),
            "fatal https://[redacted]@host/a?[redacted]\nHTTP://[redacted]@other/x?[redacted]\n"
        );
        assert!(overlap(&["Build/".into()], &["build/a".into()]));
        assert!(overlap(&["build/a".into()], &["Build".into()]));
        assert!(!overlap(&["builder/a".into()], &["Build".into()]));
    }

    #[test]
    fn explicit_credentials_and_transport_headers_keep_their_diagnostic_context() {
        let input = concat!(
            "http.c:957 => Send header: aUtHoRiZaTiOn: Bearer fixture-access\r\n",
            "http.c:969 <= Recv header: Set-Cookie: session=fixture-cookie\n",
            "Proxy-Authorization: Basic fixture-proxy\n",
            "\tCookie: fixture-request-cookie\n",
            "http.extraHeader=Authorization: Bearer fixture-config\n",
            "password=fixture-password\n",
            "credential=fixture-credential\n",
            "oauth_refresh_token=fixture-refresh\n",
            "fatal: SSH failed for git+ssh://user:fixture-ssh@example.invalid/test\n",
            "remote: Authorization: server requires credentials\n",
            "X-Authorization-Info: normal diagnostic\n",
            "server URL: examplehttps://unrelated/untouched?reason=test\n",
            "fatal: git@example.invalid:path FETCH_HEAD was not updated\n",
            "fallback ssh://git@example.invalid/path\n",
        );
        let expected = concat!(
            "http.c:957 => Send header: aUtHoRiZaTiOn: [redacted]\r\n",
            "http.c:969 <= Recv header: Set-Cookie: [redacted]\n",
            "Proxy-Authorization: [redacted]\n",
            "\tCookie: [redacted]\n",
            "http.extraHeader=Authorization: [redacted]\n",
            "password=[redacted]\n",
            "credential=[redacted]\n",
            "oauth_refresh_token=[redacted]\n",
            "fatal: SSH failed for git+ssh://[redacted]@example.invalid/test\n",
            "remote: Authorization: server requires credentials\n",
            "X-Authorization-Info: normal diagnostic\n",
            "server URL: examplehttps://unrelated/untouched?reason=test\n",
            "fatal: git@example.invalid:path FETCH_HEAD was not updated\n",
            "fallback ssh://git@example.invalid/path\n",
        );
        assert_eq!(redact(input), expected);
        assert_eq!(redact(expected), expected);
    }

    #[test]
    fn adjacent_urls_dense_output_and_unicode_whitespace_keep_their_boundaries() {
        let input = "ח Thu\t(HTTPS://u:x@one/repo),(http://u:y@two/path?private)\u{2003}done\r\n";
        let expected = "ח Thu\t(HTTPS://[redacted]@one/repo),(http://[redacted]@two/path?[redacted]\u{2003}done\r\n";
        assert_eq!(redact(input), expected);
        assert_eq!(
            redact("https://one/?next=https://two/private"),
            "https://one/?[redacted]"
        );
        assert_eq!(
            redact("https://u:x@host/p ".repeat(10000).as_str()),
            "https://[redacted]@host/p ".repeat(10000)
        );
    }

    #[test]
    fn stopped_processes_keep_only_complete_lines_from_each_pipe() {
        use crate::git;
        for outcome in [
            process::Outcome::OutputLimit,
            process::Outcome::TimedOut,
            process::Outcome::Cancelled,
        ] {
            let result = process::Result {
                outcome,
                exit_code: 1,
                elapsed: Default::default(),
                stdout: b"progress\rhttps://fixture:incomplete".to_vec(),
                stderr: b"error https://fixture:pass@host/path?token\nhttps://fixture:cut".to_vec(),
            };
            assert_eq!(
                captured_output(&result),
                "progress\rerror https://[redacted]@host/path?[redacted]\n"
            );
            let git::Error::Command { output, .. } = git::require(result).unwrap_err() else {
                panic!("expected command failure")
            };
            assert_eq!(output, "error https://[redacted]@host/path?[redacted]\n");
        }
        assert_eq!(
            captured_stream(b"ordinary final line", process::Outcome::Exited),
            "ordinary final line"
        );
    }
}
