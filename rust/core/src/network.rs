//! Explicit native Git network actions. Preparation and execution belong to a
//! repository worker; menus use cached snapshots and never call these methods.
use crate::{
    authentication,
    git::{Git, Snapshot},
    identity,
    object_id,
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
/// The most bytes of added paths and their directories a rebase Pull holds while it looks
/// for ignored files the rebase would overwrite: far past any real commit's additions.
const ADDED_LIMIT: usize = 64 * 1024 * 1024;
/// The most bytes of configured fetch refspecs a Fetch puts on its command line.
const REFSPECS_LIMIT: usize = 16 * 1024;
#[derive(Clone, Debug)]
pub struct Remote {
    pub name: String,
    pub fetch_address: String,
    pub push_address: String,
    /// No URL, or several fetch or push URLs: every action that uses this remote is
    /// refused with `ActionUnsupportedRemote`, while the other remotes keep working.
    pub unsupported: bool,
    /// What Fetch downloads from this remote ([`fetch_refspecs`]).
    pub(crate) refspecs: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct Context {
    pub repository: Snapshot,
    pub remotes: Vec<Remote>,
    pub config_stamp: String,
    /// The configuration listing `config_stamp` hashes. While a validation finds the same
    /// stamp, its values are the configuration's: actions read them here, not from Git.
    pub(crate) listing: Listing,
}
/// A configuration listing, never printed: it may hold credentials (`http.extraHeader`).
#[derive(Clone, Default)]
pub(crate) struct Listing(Arc<Vec<u8>>);
impl std::fmt::Debug for Listing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Listing({} bytes)", self.0.len())
    }
}
impl Listing {
    /// The canonical key (section and variable in lowercase, as the listing writes them).
    fn canonical(key: &str) -> String {
        match (key.find('.'), key.rfind('.')) {
            (Some(first), Some(last)) if first < last => format!(
                "{}{}{}",
                key[..first].to_ascii_lowercase(),
                &key[first..last],
                key[last..].to_ascii_lowercase()
            ),
            _ => key.to_ascii_lowercase(),
        }
    }
    /// Every value of `key`, in order; a key without a value reads as empty.
    fn values(&self, key: &str) -> Result<Vec<&str>, Error> {
        let key = Self::canonical(key);
        let records =
            crate::working::config_values(&self.0).map_err(|_| Error::Code("ActionReadFailed"))?;
        let mut values = Vec::new();
        for record in records {
            let (name, value) = match record.iter().position(|byte| *byte == b'\n') {
                Some(at) => (&record[..at], &record[at + 1..]),
                None => (record, &record[record.len()..]),
            };
            if name == key.as_bytes() {
                values.push(
                    std::str::from_utf8(value).map_err(|_| Error::Code("GitErrorInvalidOutput"))?,
                );
            }
        }
        Ok(values)
    }
    /// `key` as `git config --get-all` prints it, trimmed: `None` when it is not set.
    fn get_all(&self, key: &str) -> Result<Option<String>, Error> {
        let values = self.values(key)?;
        Ok((!values.is_empty()).then(|| trim(&values.join("\n")).to_owned()))
    }
    /// Whether any of `keys` is set.
    fn has_any(&self, keys: &[&str]) -> Result<bool, Error> {
        for key in keys {
            if !self.values(key)?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// `url` rewritten by the longest matching `url.<base>.<kind>` prefix, as Git's
    /// `alias_url` does (`kind` is `insteadof` or `pushinsteadof`), or `None`.
    fn alias(&self, url: &str, kind: &str) -> Result<Option<String>, Error> {
        let records =
            crate::working::config_values(&self.0).map_err(|_| Error::Code("ActionReadFailed"))?;
        let suffix = format!(".{kind}");
        let unsupported = || Error::Code("ActionUnsupportedRemote");
        // Bases in the order they first appear, each with its prefixes, as Git keeps them.
        let mut rewrites: Vec<(&str, Vec<&str>)> = Vec::new();
        for record in records {
            let Some(rest) = record.strip_prefix(b"url.") else {
                continue;
            };
            let at = rest.iter().position(|byte| *byte == b'\n');
            let Some(base) = rest[..at.unwrap_or(rest.len())].strip_suffix(suffix.as_bytes())
            else {
                continue;
            };
            // Git refuses a rewrite without a value, and with it every remote command.
            let at = at.ok_or_else(unsupported)?;
            let base = std::str::from_utf8(base).map_err(|_| unsupported())?;
            let prefix = std::str::from_utf8(&rest[at + 1..]).map_err(|_| unsupported())?;
            match rewrites.iter_mut().find(|(known, _)| *known == base) {
                Some((_, prefixes)) => prefixes.push(prefix),
                None => rewrites.push((base, vec![prefix])),
            }
        }
        let mut best: Option<(&str, &str)> = None;
        for (base, prefixes) in rewrites {
            for prefix in prefixes {
                if url.starts_with(prefix) && best.is_none_or(|(_, longest)| prefix.len() > longest.len()) {
                    best = Some((base, prefix));
                }
            }
        }
        Ok(best.map(|(base, prefix)| format!("{base}{}", &url[prefix.len()..])))
    }
}

/// Whether `name` is a ref name `git check-ref-format` accepts (refs.c
/// `check_refname_format`, two or more components, no pattern), without starting Git.
pub(crate) fn ref_format(name: &str) -> bool {
    const FORBIDDEN: &[u8] = b" ~^:?*[\\";
    name != "@"
        && name.contains('/')
        && !name.ends_with('.')
        && name.split('/').all(|component| {
            !component.is_empty()
                && !component.starts_with('.')
                && !component.ends_with(".lock")
                && !component.contains("..")
                && !component.contains("@{")
                && !component
                    .bytes()
                    .any(|byte| byte < 0x20 || byte == 0x7f || FORBIDDEN.contains(&byte))
        })
}

/// What Fetch downloads from `remote`: its configured `remote.<name>.fetch` refspecs when
/// every one writes only under `refs/remotes/<name>/` (forced `+`, a `*` pattern and negative
/// `^` refspecs allowed), so a single-branch clone keeps fetching its one branch. Otherwise,
/// with none configured or one writing elsewhere (a mirror's `+refs/*:refs/*`), every branch
/// into `refs/remotes/<name>/*`, so a Fetch never overwrites a local branch or tag.
fn fetch_refspecs(listing: &Listing, remote: &str) -> Vec<String> {
    let tracking = format!("refs/remotes/{remote}/");
    let tracked = |refspec: &&str| match refspec.strip_prefix('^') {
        // A negative refspec only excludes; Git refuses one with a destination.
        Some(excluded) => !excluded.is_empty() && !excluded.contains(':'),
        // Git takes the destination after the last colon.
        None => refspec
            .strip_prefix('+')
            .unwrap_or(refspec)
            .rsplit_once(':')
            .is_some_and(|(_, destination)| {
                destination.starts_with(&tracking)
                    && destination.matches('*').count() <= 1
                    && ref_format(&destination.replacen('*', "x", 1))
            }),
    };
    match listing.values(&format!("remote.{remote}.fetch")) {
        Ok(configured)
            if configured.iter().any(|refspec| !refspec.starts_with('^'))
                && configured.iter().all(tracked)
                && configured.iter().map(|refspec| refspec.len() + 1).sum::<usize>() <= REFSPECS_LIMIT =>
        {
            configured.into_iter().map(str::to_owned).collect()
        }
        _ => vec![format!("+refs/heads/*:refs/remotes/{remote}/*")],
    }
}

/// The refspec that fetches `repository`'s upstream from `remote` into its tracking ref
/// `refs/remotes/<remote>/<branch>` when it comes from the branch configuration alone
/// ([`Snapshot::upstream_by_name`]) and `remote`'s refspecs do not already map it there.
fn upstream_by_name(repository: &Snapshot, remote: &Remote) -> Option<String> {
    let target = repository.upstream_target.as_ref().filter(|_| repository.upstream_by_name)?;
    let source = format!("refs/heads/{}", target.branch);
    let destination = format!("refs/remotes/{}/{}", target.remote, target.branch);
    let mapped = remote.refspecs.iter().any(|refspec| {
        let refspec = refspec.strip_prefix('+').unwrap_or(refspec);
        let Some((from, to)) = refspec.rsplit_once(':') else {
            return false;
        };
        match (from.split_once('*'), to.split_once('*')) {
            (None, None) => from == source && to == destination,
            (Some((prefix, suffix)), Some((to_prefix, to_suffix))) => source
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(suffix))
                .is_some_and(|matched| format!("{to_prefix}{matched}{to_suffix}") == destination),
            _ => false,
        }
    });
    (target.remote == remote.name && branch_name(&target.branch).is_ok() && ref_format(&destination) && !mapped)
        .then(|| format!("+{source}:{destination}"))
}

/// The tracking ref a push to `destination` leaves stale: Git updates only the ones the
/// fetch refspecs map, so after pushing the by-name upstream ([`upstream_by_name`]) Shovel
/// moves `refs/remotes/<remote>/<branch>` itself, as a fetch would.
fn pushed_by_name(repository: &Snapshot, remote: &Remote, destination: &Target) -> Option<String> {
    upstream_by_name(repository, remote)
        .filter(|_| repository.upstream_target.as_ref() == Some(destination))
        .map(|_| format!("refs/remotes/{}/{}", destination.remote, destination.branch))
}

/// A branch name for a network action: `refs/heads/<name>` is a valid ref name.
pub(crate) fn branch_name(name: &str) -> Result<(), Error> {
    if name.trim().is_empty()
        || name.starts_with('-')
        || name == "HEAD"
        || name.contains('@')
        || name.chars().any(char::is_control)
        || !ref_format(&format!("refs/heads/{name}"))
    {
        return Err(Error::Code("ActionBranchName"));
    }
    Ok(())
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
    /// Deletes `refs/heads/<branch>` on `remote` only while it still holds `expected`,
    /// the commit of the remote-tracking branch the user confirmed. Git then drops the
    /// remote-tracking branch too.
    DeleteRemoteBranch {
        remote: String,
        branch: String,
        expected: String,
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
/// The paths a rebase Pull adds and their directories, compared without case, to find an
/// ignored file the rebase would overwrite. Holds at most [`ADDED_LIMIT`] bytes of names.
#[derive(Default)]
struct Added {
    paths: HashSet<String>,
    directories: HashSet<String>,
    bytes: usize,
}
impl Added {
    fn insert(&mut self, path: &str) -> Result<(), Error> {
        let path = path.trim_end_matches('/').to_uppercase();
        // Deepest first: a known directory's parents are known too.
        for (index, _) in path.rmatch_indices('/') {
            if self.directories.contains(&path[..index]) {
                break;
            }
            self.bytes += index;
            self.directories.insert(path[..index].to_owned());
        }
        self.bytes += path.len();
        if self.bytes > ADDED_LIMIT {
            return Err(Error::Code("ActionReadFailed"));
        }
        self.paths.insert(path);
        Ok(())
    }
    /// Whether `ignored` (a directory ends with `/`) is an added path, holds one, or lies
    /// under one. Shallowest first, so a path outside every added directory costs one lookup.
    fn collides(&self, ignored: &str) -> bool {
        let path = ignored.trim_end_matches('/').to_uppercase();
        for (index, _) in path.match_indices('/') {
            let parent = &path[..index];
            if self.paths.contains(parent) {
                return true;
            }
            if !self.directories.contains(parent) {
                return false;
            }
        }
        self.paths.contains(&path) || self.directories.contains(&path)
    }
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
    /// Each path of a `-z` listing handed to `each` as Git writes it, so memory holds what
    /// `each` keeps rather than the listing, which has no size limit.
    fn stream_paths<S: Send + 'static>(
        &self,
        root: &Path,
        args: &[&str],
        cancel: &Cancellation,
        state: S,
        each: impl Fn(&mut S, &str) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Result<S, Error> {
        struct Paths<S> {
            state: S,
            partial: Vec<u8>,
            failed: Option<Error>,
        }
        let deliver = move |paths: &mut Paths<S>, path: &[u8]| {
            if paths.failed.is_none() && !path.is_empty() {
                paths.failed = std::str::from_utf8(path)
                    .map_err(|_| Error::Code("GitErrorInvalidOutput"))
                    .and_then(|path| each(&mut paths.state, path))
                    .err();
            }
        };
        let deliver = Arc::new(deliver);
        let consume = deliver.clone();
        let paths = Paths { state, partial: Vec::new(), failed: None };
        let mut paths = self.read_streamed(root, args.iter().copied(), cancel, paths, move |paths, bytes| {
            // A piece's last path may continue in the next piece.
            let mut pieces = bytes.split(|byte| *byte == 0);
            let rest = pieces.next_back().unwrap_or_default();
            for piece in pieces {
                if paths.partial.is_empty() {
                    consume(paths, piece);
                } else {
                    let mut path = std::mem::take(&mut paths.partial);
                    path.extend_from_slice(piece);
                    consume(paths, &path);
                }
            }
            paths.partial.extend_from_slice(rest);
            if paths.partial.len() > LIMIT {
                paths.partial = Vec::new();
                paths.failed.get_or_insert(Error::Code("GitErrorInvalidOutput"));
            }
        })?;
        let rest = std::mem::take(&mut paths.partial);
        deliver(&mut paths, &rest);
        match paths.failed {
            Some(error) => Err(error),
            None => Ok(paths.state),
        }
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
    /// The repository, its remotes and the configuration for a network action: four Git
    /// starts whatever the number of remotes. The configuration is read before `rev-parse`
    /// and again after it, so the stamp vouches for the directories it confirmed, and each
    /// remote's addresses come from that listing (`remote get-url` reads the same values).
    pub fn prepare_network(&self, root: &Path, cancel: &Cancellation) -> Result<Context, Error> {
        let stamp = self.config_stamp(root, cancel)?;
        let directories = self.inspect_directories(root, cancel)?;
        let (repository, after, listing) = self.refs_and_config(directories, cancel)?;
        if after != stamp || identity::read(root)? != repository.identity {
            return Err(Error::Code("ActionChanged"));
        }
        let listing = Listing(Arc::new(listing));
        let locations = crate::remotes::locations(&listing.0)?;
        let mut remotes = Vec::new();
        for name in &repository.remotes {
            if remotes.len() >= 32
                || name.is_empty()
                || name.starts_with('-')
                || name.chars().any(char::is_control)
                || !ref_format(&format!("refs/remotes/{name}/check"))
            {
                return Err(Error::Code("ActionUnsupportedRemote"));
            }
            // `remote get-url --all` and `--push --all`: the URLs with `insteadOf` applied;
            // without a push URL, the URLs with `pushInsteadOf` (or else `insteadOf`).
            let (urls, push_urls) = locations.get(name).cloned().unwrap_or_default();
            let rewrite = |url: &String, kind| listing.alias(url, kind).map(|alias| alias.unwrap_or_else(|| url.clone()));
            let fetch = urls.iter().map(|url| rewrite(url, "insteadof")).collect::<Result<Vec<_>, _>>()?;
            let push = if push_urls.is_empty() {
                let pushed = urls.iter().map(|url| listing.alias(url, "pushinsteadof")).collect::<Result<Vec<_>, _>>()?;
                match pushed.into_iter().flatten().collect::<Vec<_>>() {
                    pushed if pushed.is_empty() => fetch.clone(),
                    pushed => pushed,
                }
            } else {
                push_urls.iter().map(|url| rewrite(url, "insteadof")).collect::<Result<Vec<_>, _>>()?
            };
            let fetch = fetch.join("\n");
            let push = push.join("\n");
            let (fetch, push) = (trim(&fetch), trim(&push));
            // Only the actions that use this remote are refused ([`Self::require_remote`]).
            let unsupported = fetch.is_empty()
                || push.is_empty()
                || fetch.contains(['\n', '\r'])
                || push.contains(['\n', '\r']);
            remotes.push(Remote {
                name: name.clone(),
                fetch_address: redact(fetch),
                push_address: redact(push),
                unsupported,
                refspecs: fetch_refspecs(&listing, name),
            });
        }
        Ok(Context {
            repository,
            remotes,
            config_stamp: stamp,
            listing,
        })
    }
    /// `context` still holds: identity, HEAD, branch, configuration stamp (and so its
    /// listing), no operation in progress and, with `refs`, every ref. Two Git starts side
    /// by side; the context's directories stand in for `rev-parse`.
    fn validate_network(
        &self,
        context: &Context,
        refs: bool,
        cancel: &Cancellation,
    ) -> Result<Snapshot, Error> {
        let (fresh, stamp, _) = self.refs_and_config(context.repository.directories(), cancel)?;
        if fresh.branch != context.repository.branch
            || fresh.head != context.repository.head
            || refs && fresh.fingerprint != context.repository.fingerprint
            || stamp != context.config_stamp
        {
            return Err(Error::Code("ActionChanged"));
        }
        if !fresh.operations.is_empty() {
            return Err(Error::Code("ActionSequence"));
        }
        Ok(fresh)
    }
    fn network_tag(name: &str) -> Result<(), Error> {
        if name.trim().is_empty()
            || name.starts_with('-')
            || name.chars().any(char::is_control)
            || !ref_format(&format!("refs/tags/{name}"))
        {
            return Err(Error::Code("RepositoryRefInvalid"));
        }
        Ok(())
    }
    /// The remote `name` of `context`: `code` when there is none, and
    /// `ActionUnsupportedRemote` when its URLs cannot be used ([`Remote::unsupported`]).
    fn require_remote<'a>(
        &self,
        context: &'a Context,
        name: &str,
        code: &'static str,
    ) -> Result<&'a Remote, Error> {
        match context.remotes.iter().find(|r| r.name == name) {
            Some(remote) if remote.unsupported => Err(Error::Code("ActionUnsupportedRemote")),
            Some(remote) => Ok(remote),
            None => Err(Error::Code(code)),
        }
    }
    /// The remote Fetch uses by default, from `context`'s configuration (no Git start).
    pub fn default_fetch(&self, context: &Context, _cancel: &Cancellation) -> Result<String, Error> {
        let configured = match &context.repository.branch {
            Some(branch) => context.listing.get_all(&format!("branch.{branch}.remote"))?,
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
    /// The branch's upstream, which Pull uses by default. It comes from `context`'s refs
    /// read (the same `upstream:remotename` and `upstream:remoteref`), so no Git start:
    /// a validation that finds the same refs confirms it.
    pub fn default_pull(&self, context: &Context, _cancel: &Cancellation) -> Result<Target, Error> {
        if context.repository.branch.is_none() {
            return Err(Error::Code("ActionPullNeedsBranch"));
        }
        let target = context
            .repository
            .upstream_target
            .clone()
            .ok_or(Error::Code("PullDefaultTargetChanged"))?;
        self.require_remote(context, &target.remote, "PullDefaultTargetChanged")?;
        Ok(target)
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
        let mut fields = trim(&output).split('\0').map(str::to_owned).collect::<Vec<_>>();
        if fields.len() != 4 || fields[0] != local {
            return Err(Error::Code("DefaultPushNeedsTarget"));
        }
        // Git pushes to `branch.<name>.merge` even when no fetch refspec tracks it.
        if fields[2].is_empty()
            && context.repository.upstream_by_name
            && let Some(target) = &context.repository.upstream_target
        {
            fields[2].clone_from(&target.remote);
            fields[3] = format!("refs/heads/{}", target.branch);
        }
        // Configuration values come from `context`'s listing, which validations confirm.
        let config = &context.listing;
        let mut remote = fields[1].clone();
        if remote.is_empty() {
            for key in [
                format!("branch.{branch}.pushRemote"),
                "remote.pushDefault".into(),
                format!("branch.{branch}.remote"),
            ] {
                if let Some(value) = config.get_all(&key)? {
                    remote = value;
                    break;
                }
            }
            if remote.is_empty() {
                remote = "origin".into();
            }
        }
        self.require_remote(context, &remote, "DefaultPushNeedsTarget")?;
        if config.get_all(&format!("remote.{remote}.push"))?.is_some() {
            return Err(Error::Code("DefaultPushNeedsTarget"));
        }
        let mode = config.get_all("push.default")?.unwrap_or("simple".into());
        let destination = match mode.as_str() {
            "current" => &local,
            "upstream" | "tracking" if remote == fields[2] => &fields[3],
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
        self.network_environment_with(auth, || {
            Ok(self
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
                .is_some())
        })
    }

    /// [`Self::network_environment`] where `ssh_configured` says whether the configuration
    /// sets `core.sshCommand` or `ssh.variant` (asked only without such a variable).
    fn network_environment_with(
        &self,
        auth: Option<&authentication::Session>,
        ssh_configured: impl FnOnce() -> Result<bool, Error>,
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
            || ssh_configured()?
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
        if !object_id::is_full(commit)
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
    /// A cancellable fetch of `remote`, or of the default remote when `None`.
    pub fn automatic_fetch(
        &self,
        context: &Context,
        remote: Option<String>,
        cancel: &Cancellation,
        output: Option<process::OutputCallback>,
    ) -> Result<Completed, Error> {
        self.execute_network_inner(
            context,
            &Action::Fetch {
                remote,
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
        // Each action reads what it needs first and then validates `context` once, right
        // before its first command, which confirms what those reads saw. The environment's
        // SSH settings come from `context`'s listing, which that validation confirms too.
        let root = &context.repository.worktree;
        if identity::read(root)? != context.repository.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let environment = self.network_environment_with(auth, || {
            context.listing.has_any(&["core.sshCommand", "ssh.variant"])
        })?;
        let mut commands = Vec::new();
        let mut output = String::new();
        let mut output_truncated = false;
        let mut file_in_use = None;
        // The last command's output, for what it says after it failed.
        let last = std::cell::RefCell::new(String::new());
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
            last.replace(captured.clone());
            append(&mut output, &captured, &mut output_truncated);
            command.output = start..output.len();
            command.stdout = stdout;
            commands.push(command);
            Ok(succeeded)
        };
        // `--refmap=`: only `refspecs` update refs, never the configured ones on their own.
        let fetch = |remote: &str, refspecs: &[String]| {
            let mut args = [
                "fetch",
                "--progress",
                "--no-recurse-submodules",
                "--no-prune",
                "--no-prune-tags",
                "--no-auto-maintenance",
                "--refmap=",
                "--",
                remote,
            ]
            .map(str::to_owned)
            .to_vec();
            args.extend_from_slice(refspecs);
            args
        };
        let execution = (|| -> Result<(), Error> {
            match action {
                Action::Fetch { remote, all } => {
                    let selected = remote
                        .clone()
                        .map(Ok)
                        .unwrap_or_else(|| self.default_fetch(context, cancel))?;
                    self.require_remote(context, &selected, "ActionNoRemote")?;
                    let remotes = context
                        .remotes
                        .iter()
                        .filter(|r| *all || r.name == selected)
                        .collect::<Vec<_>>();
                    if remotes.iter().any(|r| r.unsupported) {
                        return Err(Error::Code("ActionUnsupportedRemote"));
                    }
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Fetching);
                    for remote in remotes {
                        let mut refspecs = remote.refspecs.clone();
                        // The branch's upstream outside the refspecs, by name. Not for the
                        // automatic fetch: a remote that deleted that branch fails the fetch.
                        if lifetime != Lifetime::AutomaticFetch
                            && let Some(refspec) = upstream_by_name(&context.repository, remote)
                        {
                            refspecs.push(refspec);
                        }
                        if !write(fetch(&remote.name, &refspecs))? {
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
                    let remote = self.require_remote(context, &target.destination.remote, "ActionNoRemote")?;
                    let tracking = pushed_by_name(&context.repository, remote, &target.destination);
                    branch_name(&target.source)?;
                    branch_name(&target.destination.branch)?;
                    let local_ref = format!("refs/heads/{}", target.source);
                    let source_ref = context
                        .repository
                        .references
                        .iter()
                        .find(|r| r.name == local_ref)
                        .ok_or(Error::Code("ActionChanged"))?;
                    let source = match target.commit {
                        Some(commit)
                            if object_id::is_full(&commit)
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
                    // The validation confirms every ref, so the branch still holds this commit.
                    let pushed = source_ref.hash.clone();
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Pushing);
                    if write(args)? && let Some(tracking) = tracking {
                        write(vec!["update-ref".into(), tracking, pushed])?;
                    }
                }
                Action::ForcePush { target, expected } => {
                    let remote = self.require_remote(context, &target.destination.remote, "ActionNoRemote")?;
                    let tracking = pushed_by_name(&context.repository, remote, &target.destination);
                    branch_name(&target.source)?;
                    branch_name(&target.destination.branch)?;
                    let local_ref = format!("refs/heads/{}", target.source);
                    // The local commit the user reviewed: a branch that moved since is refused.
                    let commit = target
                        .commit
                        .as_ref()
                        .filter(|commit| {
                            object_id::is_full(commit)
                                && context
                                    .repository
                                    .references
                                    .iter()
                                    .any(|r| r.name == local_ref && r.hash == **commit)
                        })
                        .ok_or(Error::Code("ActionChanged"))?;
                    if !object_id::is_full(expected) {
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
                    if write(args)? && let Some(tracking) = tracking {
                        write(vec!["update-ref".into(), tracking, commit.clone()])?;
                    }
                }
                Action::DeleteRemoteBranch { remote, branch, expected } => {
                    self.require_remote(context, remote, "ActionNoRemote")?;
                    branch_name(branch)?;
                    if !object_id::is_full(expected) {
                        return Err(Error::Code("ActionChanged"));
                    }
                    let destination = format!("refs/heads/{branch}");
                    let args = vec![
                        "-c".into(),
                        format!("remote.{remote}.mirror=false"),
                        "push".into(),
                        "--porcelain".into(),
                        "--progress".into(),
                        // The lease refuses the deletion when the branch moved since the
                        // user saw it, so a commit pushed meanwhile is never lost.
                        format!("--force-with-lease={destination}:{expected}"),
                        "--no-follow-tags".into(),
                        "--recurse-submodules=no".into(),
                        "--".into(),
                        remote.clone(),
                        format!(":{destination}"),
                    ];
                    self.validate_network(context, true, cancel)?;
                    stage(Stage::Pushing);
                    write(args)?;
                }
                Action::PushTag { remote, tag } | Action::DeleteTag { remote, tag, .. } => {
                    self.require_remote(context, remote, "ActionNoRemote")?;
                    Self::network_tag(tag)?;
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
                    branch_name(&target.branch)?;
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
                        &[format!(
                            "+refs/heads/{}:refs/remotes/{}/{}",
                            target.branch, target.remote, target.branch
                        )],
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
                    if !object_id::is_full(tip) || tip != trim(&tracking) {
                        return Err(Error::Code("ActionChangedAfterFetch"));
                    }
                    let stash = if *auto_stash {
                        "--autostash"
                    } else {
                        "--no-autostash"
                    };
                    let updated = if *strategy == Strategy::Rebase {
                        // Both listings stream: incoming commits can add any number of paths.
                        let added = self.stream_paths(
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
                            Added::default(),
                            |added, path| added.insert(path),
                        )?;
                        if !added.paths.is_empty() {
                            let (_, collision) = self.stream_paths(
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
                                (added, false),
                                |(added, collision), path| {
                                    *collision = *collision || added.collides(path);
                                    Ok(())
                                },
                            )?;
                            if collision {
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
                        )?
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
                        )?
                    };
                    // Another program held a file open and the user chose not to retry: end
                    // what Git left half done and put the branch and local changes back.
                    if !updated
                        && let Some(file) = auth.and_then(authentication::Session::declined_file)
                    {
                        let stopped = self.put_back(
                            root,
                            &context.repository.git_directory,
                            &crate::in_use::Start { branch, head, tip: Some(tip) },
                            &last.take(),
                            &mut |args| write(args),
                        )?;
                        file_in_use = Some(file);
                        return Err(Error::Code(stopped.code()));
                    }
                }
            }
            Ok(())
        })();
        // A retry declined at any other step: Git's own output says what stopped.
        let file_in_use = file_in_use.or_else(|| auth.and_then(authentication::Session::declined_file));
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
            Action::DeleteRemoteBranch { branch, .. }
                if crate::force_push::lease_failed(&output, branch) =>
            {
                Some("RemoteBranchDeleteChanged".into())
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
            file_in_use,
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
        let overlap = |ignored: &str, added: &[&str]| {
            let mut paths = Added::default();
            added.iter().for_each(|path| paths.insert(path).unwrap());
            paths.collides(ignored)
        };
        assert!(overlap("Build/", &["build/a"]));
        assert!(overlap("build/a", &["Build"]));
        assert!(overlap("x/Q/r/", &["x/q", "y"]));
        assert!(overlap("X/y", &["a/b", "x/y"]));
        assert!(!overlap("builder/a", &["Build"]));
        assert!(!overlap("x/y/z", &["x/q", "x/w/z"]));
        assert!(!overlap("a", &["ab/c"]));
    }

    /// Fetch writes only under `refs/remotes/<name>/`: the configured refspecs when all of
    /// them do (a single-branch clone's), otherwise every branch.
    #[test]
    fn fetch_uses_configured_refspecs_only_inside_the_remotes_own_tracking_refs() {
        let refspecs = |values: &[&str]| {
            let listing = values
                .iter()
                .map(|value| format!("local\0file:.git/config\0remote.Origin.fetch\n{value}\0"))
                .collect::<String>();
            fetch_refspecs(&Listing(Arc::new(listing.into_bytes())), "Origin")
        };
        let all = ["+refs/heads/*:refs/remotes/Origin/*"];
        for configured in [
            &["+refs/heads/main:refs/remotes/Origin/main"][..],
            &["refs/heads/a:refs/remotes/Origin/a", "+refs/heads/b/*:refs/remotes/Origin/b/*"],
            &["+refs/heads/*:refs/remotes/Origin/*", "^refs/heads/secret/*"],
        ] {
            assert_eq!(refspecs(configured), configured, "{configured:?}");
        }
        for configured in [
            &[][..],
            &["+refs/*:refs/*"],
            &["+refs/heads/main:refs/remotes/Origin/main", "+refs/tags/*:refs/tags/*"],
            &["+refs/heads/*:refs/remotes/other/*"],
            &["+refs/heads/*:refs/remotes/origin/*"],
            &["refs/heads/main"],
            &["refs/heads/main:"],
            &["^refs/heads/secret"],
            &["^refs/heads/a:refs/remotes/Origin/a"],
            &["+refs/heads/main:refs/remotes/Origin/../../heads/main"],
            &["+refs/heads/*/*:refs/remotes/Origin/*/*"],
            &["+refs/heads/main:refs/remotes/Origin/"],
        ] {
            assert_eq!(refspecs(configured), all, "{configured:?}");
        }
        let many = vec!["+refs/heads/main:refs/remotes/Origin/main"; REFSPECS_LIMIT / 40];
        assert_eq!(refspecs(&many), all);
    }

    /// Ref names as `git check-ref-format` judged them (Git 2.5x), and configuration values
    /// and URL rewrites as `git config --get-all` and `git remote get-url` report them.
    #[test]
    fn ref_names_configuration_values_and_url_rewrites_follow_git() {
        for (name, valid) in [
            ("refs/heads/main", true), ("refs/heads/a/b", true), ("refs/heads/a./b", true),
            ("refs/heads/@", true), ("refs/heads/a@b", true), ("refs/heads/{x}", true),
            ("refs/heads/a.lockx", true), ("refs/heads/-x", true), ("refs/heads/ünï", true),
            ("refs/remotes/x.y/check", true), ("@", false), ("main", false),
            ("refs/heads/.hidden", false), ("refs/heads/a..b", false), ("refs/heads/a.lock", false),
            ("refs/heads/a.lock/b", false), ("refs/heads/a.", false), ("refs/heads/a@{b", false),
            ("refs/heads/a b", false), ("refs/heads/a~", false), ("refs/heads/a^", false),
            ("refs/heads/a:b", false), ("refs/heads/a?", false), ("refs/heads/a*", false),
            ("refs/heads/a[b", false), ("refs/heads/a\\b", false), ("refs/heads//a", false),
            ("refs/heads/a/", false), ("refs/heads/a\tb", false), ("refs/heads/a\0b", false),
        ] {
            assert_eq!(ref_format(name), valid, "{name:?}");
        }
        let record = |key: &str, value: Option<&str>| {
            format!("local\0file:.git/config\0{key}{}\0", value.map(|v| format!("\n{v}")).unwrap_or_default())
        };
        let listing = Listing(Arc::new(
            [
                record("branch.Main.remote", Some("origin")),
                record("branch.Main.remote", Some("second")),
                record("push.default", Some("current")),
                record("core.sshcommand", None),
                record("url.https://long.example/.insteadof", Some("ex:")),
                record("url.https://short.example/.insteadof", Some("ex:long")),
                record("url.ssh://push.example/.pushinsteadof", Some("ex:")),
            ]
            .concat()
            .into_bytes(),
        ));
        assert_eq!(listing.get_all("branch.Main.remote").unwrap().as_deref(), Some("origin\nsecond"));
        assert_eq!(listing.get_all("BRANCH.Main.Remote").unwrap().as_deref(), Some("origin\nsecond"));
        assert_eq!(listing.get_all("branch.main.remote").unwrap(), None);
        assert_eq!(listing.get_all("Push.Default").unwrap().as_deref(), Some("current"));
        assert!(listing.has_any(&["ssh.variant", "core.sshCommand"]).unwrap());
        assert_eq!(listing.alias("ex:longer/repo", "insteadof").unwrap().as_deref(), Some("https://short.example/er/repo"));
        assert_eq!(listing.alias("ex:repo", "insteadof").unwrap().as_deref(), Some("https://long.example/repo"));
        assert_eq!(listing.alias("ex:repo", "pushinsteadof").unwrap().as_deref(), Some("ssh://push.example/repo"));
        assert_eq!(listing.alias("https://other/repo", "insteadof").unwrap(), None);
        assert_eq!(format!("{listing:?}"), format!("Listing({} bytes)", listing.0.len()));
    }

    /// A fetch from two remotes starts six Git processes before the first `git fetch` (it
    /// took twenty-one): preparation (`config`, `rev-parse`, then `config` beside
    /// `for-each-ref`; remote names, URLs and settings come from that listing) and one
    /// validation under the gate (`config` beside `for-each-ref`).
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn fetch_from_two_remotes_starts_six_git_processes_before_fetching() {
        use crate::process::started_on_this_thread;
        use std::sync::Mutex;
        let temp = tempfile::tempdir().unwrap();
        let (remote, root) = (temp.path().join("remote.git"), temp.path().join("local"));
        let config = temp.path().join("isolated.gitconfig");
        std::fs::write(&config, "[user]\nname = Fixture\nemail = fixture@example.invalid\n[core]\nautocrlf = false\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |directory: &Path, args: &[&str], input: &str| {
            let mut request = git.request(directory, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            request.input = input.as_bytes().to_vec();
            let result = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(result.success(), "{result:?}");
        };
        let commit = |mark: u32| {
            let from = if mark > 1 { "from refs/heads/main^0\n" } else { "" };
            format!("commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata 1\n.\n{from}M 100644 inline file\ndata 2\n{mark}\ndone\n", 1_600_000_000 + mark)
        };
        run(temp.path(), &["init", "--quiet", "--bare", "--initial-branch=main", remote.to_str().unwrap()], "");
        run(&remote, &["fast-import", "--quiet", "--done"], &commit(1));
        run(temp.path(), &["clone", "--quiet", remote.to_str().unwrap(), root.to_str().unwrap()], "");
        run(&root, &["remote", "add", "second", remote.to_str().unwrap()], "");
        run(&remote, &["fast-import", "--quiet", "--done"], &commit(2));

        let before = started_on_this_thread();
        let context = git.prepare_network(&root, &Cancellation::default()).unwrap();
        assert_eq!(context.remotes.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["origin", "second"]);
        let at_fetch = Arc::new(Mutex::new(None));
        let seen = at_fetch.clone();
        let progress: Progress = Arc::new(move |stage| {
            if stage == Stage::Fetching {
                *seen.lock().unwrap() = Some(started_on_this_thread());
            }
        });
        let action = Action::Fetch { remote: None, all: true };
        let fetched = git.execute_network(&context, &action, None, Some(progress)).unwrap();
        assert!(fetched.succeeded(), "{} {:?}", fetched.output, fetched.message);
        assert_eq!(at_fetch.lock().unwrap().map(|started| started - before), Some(6));
        assert_eq!(fetched.commands.len(), 2);
        let updated = fetched.updated.unwrap();
        let tip = |name: &str| updated.references.iter().find(|r| r.name == name).map(|r| r.hash.clone());
        assert!(tip("refs/remotes/origin/main").is_some_and(|hash| tip("refs/remotes/second/main") == Some(hash)));
        assert_ne!(tip("refs/remotes/origin/main"), updated.head);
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
