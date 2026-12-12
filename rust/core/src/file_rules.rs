//! Ignore and attribute rule edits preserve existing bytes and never stage,
//! migrate, install filters or change configuration. Attributes go to the root
//! `.gitattributes`; ignore rules go to the root, a nested `.gitignore`,
//! `.git/info/exclude` or the global excludes file, whichever was chosen.
use crate::{
    files::{self, Completed},
    git::Git,
    network::captured_stream,
    operation::Error,
    process::{self, Cancellation, Lifetime},
    working::{Change, Context, Group, MutationGate},
};
use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
const LIMIT: usize = 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    IgnorePaths,
    IgnoreExtensions,
    LfsTrack,
    LfsUntrack,
}
impl Action {
    fn ignore(self) -> bool {
        matches!(self, Self::IgnorePaths | Self::IgnoreExtensions)
    }
}
/// Who an ignore rule file affects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The root `.gitignore`: shared once committed.
    Root,
    /// A `.gitignore` below the root, existing or created: shared once committed.
    Nested,
    /// `.git/info/exclude`: this clone only.
    Exclude,
    /// `core.excludesFile`, or Git's default: all of this user's repositories.
    Global,
}
/// One rule file the Ignore dialog offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub scope: Scope,
    pub file: PathBuf,
    /// The folder patterns are relative to, from the worktree root with `/`
    /// separators. Empty for the root, `info/exclude` and the global file,
    /// whose patterns Git matches from the worktree root.
    pub folder: String,
    /// Whether the file exists; a missing one is created.
    pub exists: bool,
}
impl Target {
    fn same(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.folder == other.folder
            && self.file.to_string_lossy().replace('/', "\\").to_lowercase()
                == other.file.to_string_lossy().replace('/', "\\").to_lowercase()
    }
}
/// The deepest folder holding every path, `/`-separated; empty at the root.
fn common_folder(paths: &[String]) -> String {
    let mut common: Option<Vec<&str>> = None;
    for path in paths {
        let parent: Vec<&str> = path
            .rsplit_once('/')
            .map_or(vec![], |(folder, _)| folder.split('/').collect());
        common = Some(match common {
            None => parent,
            Some(common) => common
                .iter()
                .zip(&parent)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| *a)
                .collect(),
        });
    }
    common.unwrap_or_default().join("/")
}
/// The patterns Ignore writes for `paths` into a rule file whose patterns are
/// relative to `folder` (see [`Target::folder`]).
pub fn ignore_rules(paths: &[String], action: Action, folder: &str) -> Result<Vec<String>, Error> {
    paths
        .iter()
        .map(|path| {
            let relative = if folder.is_empty() {
                path.as_str()
            } else {
                path.strip_prefix(folder)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .ok_or(Error::Code("FileIgnoreTargetChanged"))?
            };
            match action {
                Action::IgnorePaths => Ok(format!("/{}", escape_ignore(relative)?)),
                Action::IgnoreExtensions => Ok(format!(
                    "*{}",
                    escape_ignore(extension(path).ok_or(Error::Code("FileIgnoreNoExtension"))?)?
                )),
                Action::LfsTrack | Action::LfsUntrack => Err(Error::Code("FileActionUnsupported")),
            }
        })
        .collect()
}
/// Match System.IO.Path.GetExtension: a leading-dot name has an extension,
/// while a trailing dot or a dot only in the parent directory does not.
pub fn extension(path: &str) -> Option<&str> {
    let leaf = path.rsplit(['/', '\\']).next()?;
    let dot = leaf.rfind('.')?;
    (dot + 1 < leaf.len()).then_some(&leaf[dot..])
}
fn escape_ignore(value: &str) -> Result<String, Error> {
    if value.chars().any(char::is_control) {
        return Err(Error::Code("FileRulePathUnsupported"));
    }
    let mut out = String::new();
    for c in value.chars() {
        if "\\*?[]!# ".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    Ok(out)
}
fn attribute_pattern(value: &str) -> Result<String, Error> {
    if value.chars().any(char::is_control) {
        return Err(Error::Code("FileRulePathUnsupported"));
    }
    let mut pattern = String::from("/");
    for c in value.chars() {
        if "*?[]".contains(c) {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    Ok(format!(
        "\"{}\"",
        pattern.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}
fn append(path: &Path, rules: &[String], changed: &mut bool) -> Result<(), Error> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).share_mode(0);
    let mut file = match options.clone().create_new(true).open(path) {
        Ok(file) => {
            *changed = true;
            file
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => options.open(path)?,
        Err(e) => return Err(e.into()),
    };
    let size = file.metadata()?.len();
    if size > LIMIT as u64 {
        return Err(Error::Code("FileRulesTooLarge"));
    }
    let mut bytes = vec![];
    file.read_to_end(&mut bytes)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::Code("FileRulesEncoding"))?;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // A pattern already in force is skipped. One followed by a negation is not
    // in force, so it is appended again after that override. Never replace a
    // concurrent editor's existing text.
    let lines: Vec<&str> = text.split('\n').map(|line| line.trim_end_matches('\r')).collect();
    let negated = lines.iter().rposition(|line| line.starts_with('!'));
    let present = |rule: &str| {
        lines
            .iter()
            .rposition(|line| *line == rule)
            .is_some_and(|at| negated.is_none_or(|negation| at > negation))
    };
    let mut unique = BTreeSet::new();
    let additions = rules
        .iter()
        .filter(|s| unique.insert(s.as_str()) && !present(s))
        .map(String::as_str)
        .collect::<Vec<_>>();
    if additions.is_empty() {
        return Ok(());
    }
    let extra = format!(
        "{}{}{}",
        if !bytes.is_empty() && bytes.last() != Some(&b'\n') {
            newline
        } else {
            ""
        },
        additions.join(newline),
        newline
    );
    if bytes.len() + extra.len() > LIMIT {
        return Err(Error::Code("FileRulesTooLarge"));
    }
    let result = file.write_all(extra.as_bytes()).and_then(|_| file.flush());
    *changed |= file.metadata().is_ok_and(|m| m.len() != size);
    result.map_err(Error::from)
}
impl Git {
    /// The Ignore dialog's choices for `paths`, first the root `.gitignore`.
    /// Reads the filesystem and Git configuration, so it runs on a worker.
    pub fn ignore_targets(
        &self,
        context: &Context,
        paths: &[String],
        cancel: &Cancellation,
    ) -> Result<Vec<Target>, Error> {
        let root = &context.repository.worktree;
        let file = files::regular(root, ".gitignore")?;
        let mut targets = vec![Target {
            scope: Scope::Root,
            exists: file.is_file(),
            file,
            folder: String::new(),
        }];
        let folder = common_folder(paths);
        if !folder.is_empty() {
            // The nearest existing .gitignore below the root, in the folder or a parent.
            let mut current = folder.clone();
            let nearest = loop {
                if let Ok(file) = files::regular(root, &format!("{current}/.gitignore"))
                    && file.is_file()
                {
                    break Some(Target {
                        scope: Scope::Nested,
                        file,
                        folder: current,
                        exists: true,
                    });
                }
                match current.rfind('/') {
                    Some(at) => current.truncate(at),
                    None => break None,
                }
            };
            let own = nearest.as_ref().is_some_and(|target| target.folder == folder);
            targets.extend(nearest);
            if !own && let Ok(file) = files::regular(root, &format!("{folder}/.gitignore")) {
                targets.push(Target {
                    scope: Scope::Nested,
                    file,
                    folder,
                    exists: false,
                });
            }
        }
        let path = |output: process::Result| -> Result<PathBuf, Error> {
            let text = std::str::from_utf8(&output.stdout)
                .map_err(|_| Error::Code("GitErrorInvalidOutput"))?
                .trim_end_matches(['\r', '\n']);
            let path = PathBuf::from(text);
            Ok(if path.is_absolute() { path } else { root.join(path) })
        };
        let exclude = path(self.read(
            root,
            ["rev-parse", "--path-format=absolute", "--git-path", "info/exclude"],
            cancel,
            32768,
        )?)?;
        targets.push(Target {
            scope: Scope::Exclude,
            exists: exclude.is_file(),
            file: exclude,
            folder: String::new(),
        });
        // Git's default when core.excludesFile is unset, expanded by Git itself.
        let xdg = self
            .environment
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case("XDG_CONFIG_HOME"))
            .map_or_else(|| std::env::var_os("XDG_CONFIG_HOME"), |(_, value)| value.clone())
            .filter(|value| !value.is_empty());
        let default = match xdg {
            Some(xdg) => format!("{}/git/ignore", xdg.to_string_lossy()),
            None => "~/.config/git/ignore".into(),
        };
        let output = self.read(
            root,
            ["config", "--type=path", "--default", &default, "--get", "core.excludesFile"],
            cancel,
            32768,
        )?;
        if !output.stdout.trim_ascii().is_empty() {
            let global = path(output)?;
            targets.push(Target {
                scope: Scope::Global,
                exists: global.is_file(),
                file: global,
                folder: String::new(),
            });
        }
        Ok(targets)
    }
    /// Writes ignore rules for untracked `entries` into the chosen `target`.
    pub fn edit_ignore_rules(
        &self,
        context: &Context,
        entries: &[Change],
        action: Action,
        target: &Target,
    ) -> Result<Completed, Error> {
        if !action.ignore() {
            return Err(Error::Code("FileActionUnsupported"));
        }
        self.edit_rules(context, entries, action, Some(target))
    }
    pub fn edit_file_rules(
        &self,
        context: &Context,
        entries: &[Change],
        action: Action,
    ) -> Result<Completed, Error> {
        self.edit_rules(context, entries, action, None)
    }
    fn edit_rules(
        &self,
        context: &Context,
        entries: &[Change],
        action: Action,
        target: Option<&Target>,
    ) -> Result<Completed, Error> {
        if entries.is_empty() || entries.iter().any(|e| !context.entries.contains(e)) {
            return Err(Error::Code("CommitStale"));
        }
        if !files::supported(entries) {
            return Err(Error::Code("FileActionUnsupported"));
        }
        let paths = files::paths(entries);
        if paths.len() > 128
            || paths
                .iter()
                .map(|p| p.encode_utf16().count() + if action.ignore() { 3 } else { 8 })
                .sum::<usize>()
                >= 16000
        {
            return Err(Error::Code("FileActionSelectionLimit"));
        }
        if action.ignore() && entries.iter().any(|e| e.group != Group::Untracked) {
            return Err(Error::Code("FileIgnoreTracked"));
        }
        let folder = target.map_or("", |target| target.folder.as_str());
        let rules = paths
            .iter()
            .map(|path| match action {
                Action::IgnorePaths | Action::IgnoreExtensions => {
                    Ok(ignore_rules(std::slice::from_ref(path), action, folder)?.remove(0))
                }
                Action::LfsTrack | Action::LfsUntrack => Ok(format!(
                    "{}{}",
                    attribute_pattern(path)?,
                    if action == Action::LfsTrack {
                        " filter=lfs diff=lfs merge=lfs -text"
                    } else {
                        " !filter !diff !merge !text"
                    }
                )),
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let _gate = MutationGate::acquire(&context.repository.common_directory, false)?;
        let cancel = Cancellation::default();
        self.validate_file_selection(context, entries, &cancel)?;
        let root = &context.repository.worktree;
        let file = match target {
            None => files::regular(root, if action.ignore() { ".gitignore" } else { ".gitattributes" })?,
            Some(target) => {
                // Write only to the file the dialog showed, still offered for this selection.
                if !self
                    .ignore_targets(context, &paths, &cancel)?
                    .iter()
                    .any(|fresh| fresh.same(target))
                {
                    return Err(Error::Code("FileIgnoreTargetChanged"));
                }
                target.file.clone()
            }
        };
        if action == Action::LfsTrack {
            let version = process::run(
                &self.request(root, ["lfs", "version"], Lifetime::Read, 65536),
                &cancel,
                None,
            )?;
            if !version.success() {
                return Err(Error::Code("FileLfsMissing"));
            }
            let filters = process::run(
                &self.request(
                    root,
                    ["config", "--get-regexp", r"^filter\.lfs\.(clean|process)$"],
                    Lifetime::Read,
                    65536,
                ),
                &cancel,
                None,
            )?;
            if !filters.success() || filters.stdout.is_empty() {
                return Err(Error::Code("FileLfsSetup"));
            }
        }
        let mut changed = false;
        let mut warning = None;
        let mut output = String::new();
        let mut output_truncated = false;
        let result = (|| -> Result<(), Error> {
            if let Some(parent) = file.parent()
                && target.is_some_and(|target| matches!(target.scope, Scope::Exclude | Scope::Global))
            {
                // .git/info or the user's Git configuration folder may not exist yet.
                std::fs::create_dir_all(parent).map_err(|_| Error::Code("RustFileRulesWriteFailed"))?;
            }
            append(&file, &rules, &mut changed).map_err(|e| match e {
                Error::Io(_) => Error::Code("RustFileRulesWriteFailed"),
                other => other,
            })?;
            let args = if action.ignore() {
                vec!["check-ignore", "--stdin", "-z"]
            } else {
                vec![
                    "--literal-pathspecs",
                    "check-attr",
                    "--stdin",
                    "-z",
                    "filter",
                ]
            };
            let mut request = self.request(root, args, Lifetime::Read, LIMIT);
            request.input = files::input(&paths)?;
            let result = process::run(&request, &cancel, None);
            let matches = match result {
                Ok(r) => {
                    output = captured_stream(&r.stderr, r.outcome);
                    output_truncated = r.outcome == process::Outcome::OutputLimit;
                    if r.outcome != process::Outcome::Exited
                        || r.exit_code > u32::from(action.ignore())
                    {
                        false
                    } else if let Ok(text) = std::str::from_utf8(&r.stdout) {
                        if action.ignore() {
                            let matched = text.split_terminator('\0').collect::<BTreeSet<_>>();
                            text.ends_with('\0')
                                && paths.iter().all(|p| matched.contains(p.as_str()))
                        } else {
                            let fields = text.split_terminator('\0').collect::<Vec<_>>();
                            text.ends_with('\0')
                                && fields.len() == paths.len() * 3
                                && fields.as_chunks::<3>().0.iter().zip(&paths).all(|(f, p)| {
                                    f[0] == p
                                        && f[1] == "filter"
                                        && (f[2] == "lfs") == (action == Action::LfsTrack)
                                })
                        }
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            if !matches {
                warning = Some(if action.ignore() {
                    "FileIgnoreInherited"
                } else {
                    "FileLfsInherited"
                });
            }
            Ok(())
        })();
        Ok(Completed {
            commands: vec![],
            output,
            output_truncated,
            message: result.err().map(|e| e.code()),
            warning,
            saved_stash: None,
            filesystem_changes: usize::from(changed),
            needs_full_scan: false,
            lfs_prefetch: None,
            updated: self.working_copy(root, &cancel),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extensions_and_control_character_rejection_match_rule_contract() {
        assert_eq!(extension("folder.name/no-extension"), None);
        assert_eq!(extension("folder/.hidden"), Some(".hidden"));
        assert_eq!(extension("folder/file."), None);
        assert_eq!(extension("folder/file.tar.gz"), Some(".gz"));
        assert_eq!(
            escape_ignore("!#space [x].dat").unwrap(),
            "\\!\\#space\\ \\[x\\].dat"
        );
        assert_eq!(
            attribute_pattern("space [x].dat").unwrap(),
            "\"/space \\\\[x\\\\].dat\""
        );
        assert!(matches!(
            escape_ignore("bad\npath"),
            Err(Error::Code("FileRulePathUnsupported"))
        ));
        assert!(matches!(
            attribute_pattern("bad\tpath"),
            Err(Error::Code("FileRulePathUnsupported"))
        ));
    }
    #[test]
    fn ignore_patterns_are_relative_to_the_common_folder_and_skip_rules_in_force() {
        let paths = |list: &[&str]| list.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        assert_eq!(common_folder(&paths(&["a/b/c.tmp", "a/b/d/e.tmp"])), "a/b");
        assert_eq!(common_folder(&paths(&["a/b/c.tmp", "a/x.tmp"])), "a");
        assert_eq!(common_folder(&paths(&["a/b/c.tmp", "root.tmp"])), "");
        assert_eq!(
            ignore_rules(&paths(&["a/b/c d.tmp"]), Action::IgnorePaths, "a").unwrap(),
            ["/b/c\\ d.tmp"]
        );
        assert_eq!(ignore_rules(&paths(&["a/b.tmp"]), Action::IgnoreExtensions, "a").unwrap(), ["*.tmp"]);
        assert!(ignore_rules(&paths(&["other/b.tmp"]), Action::IgnorePaths, "a").is_err());
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("rules");
        let rules = paths(&["/kept", "/new"]);
        for (before, after) in [
            // In force: skipped. Overridden by a later negation: appended again.
            ("# x\r\n/kept\r\n", "# x\r\n/kept\r\n/new\r\n"),
            ("/kept\n!/kept", "/kept\n!/kept\n/kept\n/new\n"),
            ("/new\n/kept\n", "/new\n/kept\n"),
        ] {
            std::fs::write(&file, before).unwrap();
            let mut changed = false;
            append(&file, &rules, &mut changed).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
            assert_eq!(changed, before != after);
        }
    }
}
