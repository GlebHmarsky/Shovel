//! Local-only remote configuration. Reviewed values are never silently flattened.
use crate::{
    branches::{Progress, Stage},
    git::{Git, Snapshot},
    identity,
    network::redact,
    operation::{Completed, Error, Transcript},
    process::Cancellation,
    working::{MutationGate, config_values},
};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub location: String,
    pub push_location: String,
    pub can_edit: bool,
}
#[derive(Clone, Debug)]
pub struct Configuration {
    pub remotes: Vec<Remote>,
    pub stamp: String,
}
#[derive(Clone, Debug)]
pub enum Action {
    Add {
        name: String,
        location: String,
    },
    Change {
        reviewed: Configuration,
        name: String,
        location: String,
        push_location: String,
        remove: bool,
    },
}
pub fn valid(name: &str, location: &str) -> bool {
    if !(1..=255).contains(&name.encode_utf16().count())
        || name.starts_with('-')
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
        || !(1..=32767).contains(&location.encode_utf16().count())
        || location.chars().any(char::is_control)
    {
        return false;
    }
    if let Ok(url) = url::Url::parse(location)
        && matches!(url.scheme(), "http" | "https")
        && (url.password().is_some() || url.query().is_some())
    {
        return false;
    }
    true
}
/// Each remote's `url` and `pushurl` values, in configuration order.
pub(crate) type Values = BTreeMap<String, (Vec<String>, Vec<String>)>;
const MAX_REMOTE_VALUES: usize = 1024 * 1024;

fn parse<'a>(records: impl IntoIterator<Item = &'a [u8]>) -> Result<Values, Error> {
    let mut values = Values::new();
    let mut size = 0;
    for record in records.into_iter().filter(|record| !record.is_empty()) {
        size += record.len() + 1;
        if size > MAX_REMOTE_VALUES {
            return Err(Error::Code("ActionReadFailed"));
        }
        let record = std::str::from_utf8(record)
            .map_err(|_| Error::Code("ActionUnsupportedRemote"))?;
        let (key, value) = record
            .split_once('\n')
            .ok_or(Error::Code("ActionUnsupportedRemote"))?;
        let (name, field) = key
            .strip_prefix("remote.")
            .and_then(|s| s.rsplit_once('.'))
            .filter(|(name, field)| !name.is_empty() && matches!(*field, "url" | "pushurl"))
            .ok_or(Error::Code("ActionUnsupportedRemote"))?;
        let lists = values.entry(name.to_owned()).or_default();
        if field == "url" {
            &mut lists.0
        } else {
            &mut lists.1
        }
        .push(value.to_owned());
    }
    Ok(values)
}

fn remote_location_record(record: &[u8]) -> bool {
    record
        .split(|byte| *byte == b'\n')
        .next()
        .and_then(|key| key.strip_prefix(b"remote."))
        .is_some_and(|key| key.ends_with(b".url") || key.ends_with(b".pushurl"))
}

/// The `config --local` records of a `config --null --list --show-origin --show-scope`
/// listing: local scope from the repository's own config file, not from its includes
/// (which `--local` does not follow) and not from `config.worktree`.
fn local_records<'a>(
    raw: &'a [u8],
    worktree: &Path,
    common_directory: &Path,
) -> Result<Vec<&'a [u8]>, Error> {
    let invalid = || Error::Code("ActionUnsupportedRemote");
    let fields = match raw.strip_suffix(b"\0") {
        Some(raw) => raw.split(|byte| *byte == 0).collect::<Vec<_>>(),
        None if raw.is_empty() => Vec::new(),
        None => return Err(invalid()),
    };
    if !fields.len().is_multiple_of(3) {
        return Err(invalid());
    }
    let own = std::fs::canonicalize(common_directory.join("config")).ok();
    let mut origins = BTreeMap::<&[u8], bool>::new();
    let mut local = Vec::new();
    for &[scope, origin, record] in fields.as_chunks::<3>().0 {
        if scope != b"local" || !remote_location_record(record) {
            continue;
        }
        let is_own = *origins.entry(origin).or_insert_with(|| {
            let file = origin
                .strip_prefix(b"file:")
                .and_then(|path| std::str::from_utf8(path).ok());
            own.is_some()
                && file.is_some_and(|file| {
                    std::fs::canonicalize(worktree.join(file)).ok() == own
                })
        });
        if is_own {
            local.push(record);
        }
    }
    Ok(local)
}

/// Remote names as `git remote` lists them: every `remote.<name>.*` key of the
/// listing, in byte order. Legacy `.git/remotes` files are not listed by Git either.
pub(crate) fn names(listing: &[u8]) -> Vec<String> {
    let mut names = listing
        .split(|byte| *byte == 0)
        .skip(2)
        .step_by(3)
        .filter_map(|record| {
            let key = record.split(|byte| *byte == b'\n').next()?;
            let key = key.strip_prefix(b"remote.")?;
            let name = &key[..key.iter().rposition(|byte| *byte == b'.')?];
            (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
        })
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}

/// The effective `url` and `pushurl` values of every remote in a config listing.
pub(crate) fn locations(listing: &[u8]) -> Result<Values, Error> {
    parse(config_values(listing)?.filter(|record| remote_location_record(record)))
}

/// The remote configuration of one config listing, consistent by construction:
/// effective values, local values and the stamp all come from `listing`.
pub(crate) fn configuration(
    stamp: String,
    listing: &[u8],
    worktree: &Path,
    common_directory: &Path,
) -> Result<Configuration, Error> {
    let config = listing;
    let local = parse(local_records(config, worktree, common_directory)?)?;
    let effective = locations(config)?;
    if local.len() > 32 {
        return Err(Error::Code("ActionUnsupportedRemote"));
    }
    let mut remotes: Vec<_> = local
        .into_iter()
        .map(|(name, (fetch, push))| {
            let location = fetch.join("\n");
            let push_location = push.join("\n");
            let clean = redact(&location);
            let clean_push = redact(&push_location);
            let can_edit = fetch.len() == 1
                && push.len() <= 1
                && clean == location
                && clean_push == push_location
                && effective
                    .get(&name)
                    .is_some_and(|v| v.0.len() == fetch.len() && v.1.len() == push.len())
                && valid(&name, &location)
                && (push_location.is_empty() || valid(&name, &push_location));
            Remote {
                name,
                location: clean,
                push_location: clean_push,
                can_edit,
            }
        })
        .collect();
    // Order remotes by UTF-16 code units, like Windows ordinal comparison.
    remotes.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
    Ok(Configuration { remotes, stamp })
}

impl Git {
    pub fn remote_configuration(
        &self,
        expected: &Snapshot,
        cancel: &Cancellation,
    ) -> Result<Configuration, Error> {
        let path = &expected.worktree;
        if identity::read(path)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let (stamp, listing) = self.stamped_config(path, cancel)?;
        let configuration = configuration(stamp, &listing, path, &expected.common_directory)?;
        if identity::read(path)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        Ok(configuration)
    }
    pub fn execute_remote(
        &self,
        expected: &Snapshot,
        action: &Action,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        let path = &expected.worktree;
        let cancel = Cancellation::default();
        // Add has no pre-open I/O: prepare its digest only after submission. Edit
        // and remove keep the digest of the cached values the user reviewed.
        if identity::read(path)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let stamp = match action {
            Action::Add { .. } => self.config_stamp(path, &cancel)?,
            Action::Change { reviewed, .. } => reviewed.stamp.clone(),
        };
        let _gate = MutationGate::acquire(&expected.common_directory, false)?;
        if identity::read(path)? != expected.identity {
            return Err(Error::Code("ActionIdentityChanged"));
        }
        let mut commands: Vec<Vec<String>> = Vec::new();
        match action {
            Action::Add { name, location } => {
                if !valid(name, location) {
                    return Err(Error::Code("RemoteAddInvalid"));
                }
                self.local_read(
                    path,
                    &["check-ref-format", &format!("refs/remotes/{name}/probe")],
                    &cancel,
                )?;
                commands.push(
                    ["remote", "add", "--", name, location]
                        .map(str::to_owned)
                        .to_vec(),
                );
            }
            Action::Change {
                reviewed,
                name,
                location,
                push_location,
                remove,
            } => {
                let remote = reviewed
                    .remotes
                    .iter()
                    .find(|r| r.name == *name)
                    .ok_or(Error::Code("RemoteManageChanged"))?;
                if !valid(name, "placeholder") {
                    return Err(Error::Code("RemoteAddInvalid"));
                }
                if *remove {
                    commands.push(["remote", "remove", "--", name].map(str::to_owned).to_vec());
                } else {
                    if !remote.can_edit
                        || !valid(name, location)
                        || !push_location.is_empty() && !valid(name, push_location)
                    {
                        return Err(Error::Code("RemoteManageUnsupported"));
                    }
                    if location != &remote.location {
                        commands.push(
                            ["remote", "set-url", "--", name, location]
                                .map(str::to_owned)
                                .to_vec(),
                        );
                    }
                    if push_location != &remote.push_location {
                        commands.push(if push_location.is_empty() {
                            [
                                "config",
                                "--local",
                                "--unset-all",
                                "--",
                                &format!("remote.{name}.pushurl"),
                            ]
                            .map(str::to_owned)
                            .to_vec()
                        } else {
                            ["remote", "set-url", "--push", "--", name, push_location]
                                .map(str::to_owned)
                                .to_vec()
                        });
                    }
                }
            }
        }
        if stamp != self.config_stamp(path, &cancel)? {
            return Err(Error::Code(if matches!(action, Action::Add { .. }) {
                "BranchManageChanged"
            } else {
                "RemoteManageChanged"
            }));
        }
        let unchanged = commands.is_empty();
        let mut transcript = Transcript::default();
        let result = (|| {
            for command in commands {
                if let Some(progress) = &progress {
                    progress(Stage::UpdatingRemote);
                }
                if !transcript.write(self, path, command)? {
                    break;
                }
            }
            Ok(None)
        })();
        if let Some(progress) = &progress {
            progress(Stage::Reconciling);
        }
        let mut completed = transcript.finish(self, path, None, result)?;
        completed.preserves_worktree = true;
        completed.unchanged = unchanged;
        Ok(completed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{self, Lifetime};

    #[test]
    fn listing_names_and_local_values_match_git_remote_and_config_local() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repository");
        std::fs::create_dir(&root).unwrap();
        let global = temp.path().join("global.config");
        std::fs::write(&global, "[remote \"zglobal\"]\n\turl = ../global\n").unwrap();
        let included = temp.path().join("included.config");
        std::fs::write(&included, "[remote \"included\"]\n\turl = ../included\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(global.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |args: &[&str]| {
            let request = git.request(&root, args.iter().copied(), Lifetime::AcceptedCommand, 65536);
            let output = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(output.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        run(&["init", "--quiet"]);
        let config = root.join(".git").join("config");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "[remote \"Zeta\"]\n\turl = ../zeta\n[remote \"a.b\"]\n\turl = ../dotted\n\
             [remote \"fetch-only\"]\n\tfetch = +refs/heads/*:refs/remotes/fetch-only/*\n\
             [remote]\n\tpushDefault = Zeta\n[include]\n\tpath = {}\n",
            included.to_str().unwrap().replace('\\', "/")
        ));
        std::fs::write(&config, text).unwrap();
        let listing = run(&["config", "--null", "--list", "--show-origin", "--show-scope"]);
        let listed: Vec<_> = run(&["remote"]).lines().map(str::to_owned).collect();
        assert_eq!(names(listing.as_bytes()), listed);
        let local = parse(local_records(listing.as_bytes(), &root, &root.join(".git")).unwrap()).unwrap();
        assert_eq!(local.keys().collect::<Vec<_>>(), ["Zeta", "a.b"]);
    }
}