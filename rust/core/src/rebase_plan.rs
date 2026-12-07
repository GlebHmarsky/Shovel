//! Interactive rebase plans. Shovel writes the whole todo and every message it
//! changes; `git rebase -i` runs with editors that only copy those files, so
//! hooks, signing and Git's own edit and conflict stops stay native.
use crate::{
    branches::{Context, Progress, Stage},
    git::Git,
    operation::{Completed, Error, Transcript},
    process::{Cancellation, Lifetime, Request},
    working::MutationGate,
};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    path::Path,
};

const LIMIT: usize = 1024 * 1024;
/// Replaces the todo Git generated with Shovel's. `$1` is Git's todo file.
const SEQUENCE_EDITOR: &str = "shovel_todo() { cat \"$SHOVEL_REBASE_TODO\" > \"$1\"; }; shovel_todo";
/// Supplies the message Shovel prepared for the step Git is running: the last
/// line of `rebase-merge/done` names it. Any other message stays as Git wrote it.
const MESSAGE_EDITOR: &str = "shovel_message() { h=$(sed -n '$s/^[a-z]* \\([0-9a-f]*\\).*$/\\1/p' \"$SHOVEL_REBASE_DONE\" 2>/dev/null); if test -n \"$h\" && test -f \"$SHOVEL_REBASE_MESSAGES/$h\"; then cat \"$SHOVEL_REBASE_MESSAGES/$h\" > \"$1\"; fi; }; shovel_message";
/// Messages for steps a stopped rebase has not run yet. Git deletes the whole
/// `rebase-merge` directory when the rebase finishes or is aborted.
const KEPT_MESSAGES: &str = "rebase-merge/shovel-messages";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
}
impl Step {
    pub const ALL: [Step; 6] = [
        Self::Pick,
        Self::Reword,
        Self::Edit,
        Self::Squash,
        Self::Fixup,
        Self::Drop,
    ];
    /// The todo command, which is also the first letter its key uses.
    pub fn command(self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Reword => "reword",
            Self::Edit => "edit",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }
    /// Squash and fixup fold the commit into the one before it.
    pub fn folds(self) -> bool {
        matches!(self, Self::Squash | Self::Fixup)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub commit: String,
    pub step: Step,
    /// The message Git receives when it asks at this step: a reword's new
    /// message, or the combined message at the last step of a squash chain.
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub branch: String,
    pub head: String,
    /// The parent of the oldest commit; `None` rebases from the root commit.
    pub base: Option<String>,
    /// Oldest first, in the order the rebase applies them.
    pub entries: Vec<Entry>,
    /// Stash local changes first and restore them when the rebase ends.
    pub autostash: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The first commit kept is a squash or fixup with nothing before it.
    FoldsFirst,
    /// A reword or combined message is empty.
    EmptyMessage,
}
impl Problem {
    pub fn code(self) -> &'static str {
        match self {
            Self::FoldsFirst => "RebasePlanFoldsFirst",
            Self::EmptyMessage => "RebasePlanEmptyMessage",
        }
    }
}

/// A run of kept commits that ends in one commit: its first step and every
/// squash or fixup folded into it. Dropped commits belong to no chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    pub members: Vec<usize>,
}
impl Chain {
    /// Git asks for a combined message when any member is a squash.
    pub fn combines(&self, steps: &[Step]) -> bool {
        self.members.iter().any(|&index| steps[index] == Step::Squash)
    }
    pub fn last(&self) -> usize {
        *self.members.last().expect("a chain has a first commit")
    }
}

pub fn chains(steps: &[Step]) -> Vec<Chain> {
    let mut chains: Vec<Chain> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        match step {
            Step::Drop => {}
            step if step.folds() && !chains.is_empty() => {
                chains.last_mut().expect("checked").members.push(index)
            }
            _ => chains.push(Chain {
                members: vec![index],
            }),
        }
    }
    chains
}

/// The first problem that makes the plan impossible to run, if any.
pub fn problem<'a>(steps: &[Step], messages: impl IntoIterator<Item = Option<&'a str>>) -> Option<Problem> {
    if steps
        .iter()
        .find(|step| **step != Step::Drop)
        .is_some_and(|step| step.folds())
    {
        return Some(Problem::FoldsFirst);
    }
    steps
        .iter()
        .zip(messages)
        .any(|(step, message)| match message {
            Some(message) => message.trim().is_empty(),
            None => *step == Step::Reword,
        })
        .then_some(Problem::EmptyMessage)
}

/// Git's default combined message without its comment lines: the first
/// commit's message, then each squash's. Fixup messages are left out.
pub fn combined_message<'a>(members: impl IntoIterator<Item = (Step, &'a str)>) -> String {
    members
        .into_iter()
        .enumerate()
        .filter(|(index, (step, _))| *index == 0 || *step != Step::Fixup)
        .map(|(_, (_, message))| message.trim_end())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Forward slashes without a verbatim prefix: one spelling both Git's shell
/// and Windows accept for any path, including spaces and non-ASCII names.
fn shell_path(path: &Path) -> OsString {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.replace('\\', "/").into()
}

/// Lets a continued or skipped rebase use the messages a Shovel plan kept for
/// its remaining steps. Returns false, changing nothing, for any other rebase.
pub(crate) fn kept_message_editor(request: &mut Request, git_directory: &Path) -> bool {
    let kept = git_directory.join(KEPT_MESSAGES);
    if !kept.is_dir() {
        return false;
    }
    message_editor(request, &kept, git_directory);
    true
}

/// Git's comment marker while Shovel supplies a rebase's messages. Git still strips its own
/// notes ("This is a combination of 2 commits", "Conflicts:"), written with this marker, but
/// keeps message lines that start with `#`, such as "#123 Fix the parser".
const COMMENT: &str = "core.commentString=;shovel;";

fn message_editor(request: &mut Request, messages: &Path, git_directory: &Path) {
    // A stopped Shovel rebase always keeps its messages directory, so Continue and Skip
    // use the marker its notes were written with.
    request.arguments.splice(0..0, ["-c".into(), COMMENT.into()]);
    let environment = [
        ("GIT_EDITOR", MESSAGE_EDITOR.into()),
        ("SHOVEL_REBASE_MESSAGES", shell_path(messages)),
        (
            "SHOVEL_REBASE_DONE",
            shell_path(&git_directory.join("rebase-merge/done")),
        ),
    ];
    for (name, value) in environment {
        request.environment.insert(name.into(), Some(value));
    }
}

impl Git {
    /// The plan's commits must be exactly the linear range from its base to
    /// HEAD, each listed once.
    fn verify_range(&self, root: &Path, plan: &Plan, cancel: &Cancellation) -> Result<(), Error> {
        let range = match &plan.base {
            Some(base) => format!("{base}..{}", plan.head),
            None => plan.head.clone(),
        };
        let listed = self.local_read(
            root,
            &["rev-list", "--reverse", "--parents", &range, "--"],
            cancel,
        )?;
        let mut previous = plan.base.clone();
        let mut commits = HashSet::new();
        for line in listed.lines() {
            let mut fields = line.split(' ');
            let commit = fields.next().unwrap_or_default();
            let parents: Vec<&str> = fields.collect();
            if parents.len() > 1 {
                return Err(Error::Code("RebasePlanMerge"));
            }
            if parents.first().map(|parent| parent.to_string()) != previous {
                return Err(Error::Code("RebasePlanChanged"));
            }
            commits.insert(commit.to_owned());
            previous = Some(commit.to_owned());
        }
        let planned: HashSet<String> = plan.entries.iter().map(|e| e.commit.clone()).collect();
        if previous.as_deref() != Some(plan.head.as_str())
            || planned.len() != plan.entries.len()
            || planned != commits
        {
            return Err(Error::Code("RebasePlanChanged"));
        }
        Ok(())
    }

    pub fn execute_rebase_plan(
        &self,
        context: &Context,
        plan: &Plan,
        progress: Option<Progress>,
    ) -> Result<Completed, Error> {
        let cancel = Cancellation::default();
        let stage = |s| {
            if let Some(callback) = &progress {
                callback(s);
            }
        };
        let steps: Vec<Step> = plan.entries.iter().map(|e| e.step).collect();
        if let Some(problem) = problem(&steps, plan.entries.iter().map(|e| e.message.as_deref())) {
            return Err(Error::Code(problem.code()));
        }
        if plan.entries.is_empty()
            || !oid(&plan.head)
            || plan.base.as_deref().is_some_and(|base| !oid(base))
            || plan.entries.iter().any(|e| !oid(&e.commit))
        {
            return Err(Error::Code("RebasePlanChanged"));
        }
        let _gate = MutationGate::acquire(&context.repository.common_directory, false)?;
        stage(Stage::Validating);
        // The reads below only look; the one validation after them, right before the
        // rebase, confirms that `context` (and so what they saw) still holds.
        self.validate_on_disk(context)?;
        let expected = &context.repository;
        if expected.branch.as_deref() != Some(plan.branch.as_str())
            || expected.head.as_deref() != Some(plan.head.as_str())
        {
            return Err(Error::Code("RebasePlanChanged"));
        }
        let root = &expected.worktree;
        self.verify_range(root, plan, &cancel)?;
        if !plan.autostash
            && !self
                .local_read(root, &["status", "--porcelain", "-z", "--untracked-files=no"], &cancel)?
                .is_empty()
        {
            return Err(Error::Code("RebasePlanLocalChanges"));
        }
        let files = tempfile::Builder::new().prefix("shovel-rebase-").tempdir()?;
        let messages = files.path().join("messages");
        fs::create_dir(&messages)?;
        let mut todo = String::new();
        for entry in &plan.entries {
            todo += &format!("{} {}\n", entry.step.command(), entry.commit);
            if let Some(message) = &entry.message {
                fs::write(messages.join(&entry.commit), format!("{}\n", message.trim_end()))?;
            }
        }
        let todo_path = files.path().join("todo");
        fs::write(&todo_path, todo)?;
        // Same HEAD and branch as `expected`, so they are still the plan's.
        let fresh = self.validate_local(context, true, &cancel)?;
        let root = &fresh.worktree;
        stage(Stage::RepositoryCommand);
        let mut request = self.request(
            root,
            [
                "-c",
                "core.fsmonitor=false",
                "-c",
                "submodule.recurse=false",
                "rebase",
                "--interactive",
                "--no-update-refs",
                "--no-rebase-merges",
                if plan.autostash { "--autostash" } else { "--no-autostash" },
            ],
            Lifetime::AcceptedCommand,
            LIMIT,
        );
        request.arguments.push(match &plan.base {
            Some(base) => base.into(),
            None => "--root".into(),
        });
        message_editor(&mut request, &messages, &fresh.git_directory);
        for (name, value) in [
            ("GIT_SEQUENCE_EDITOR", SEQUENCE_EDITOR.into()),
            ("SHOVEL_REBASE_TODO", shell_path(&todo_path)),
            ("GIT_MERGE_AUTOEDIT", "no".into()),
        ] {
            request.environment.insert(name.into(), Some(value));
        }
        let mut log = Transcript::default();
        let result = log.run(&request).map(|_| None);
        // A stopped rebase keeps the remaining messages for Continue and Skip.
        let kept = fresh.git_directory.join(KEPT_MESSAGES);
        let result = result.and_then(|warning| {
            if kept.parent().is_some_and(Path::is_dir) {
                fs::create_dir_all(&kept)?;
                for file in fs::read_dir(&messages)? {
                    let file = file?;
                    fs::copy(file.path(), kept.join(file.file_name()))?;
                }
            }
            Ok(warning)
        });
        stage(Stage::Reconciling);
        log.finish(self, root, Some(&fresh), result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::*;

    #[test]
    fn chains_fold_into_the_kept_commit_before_them_and_skip_drops() {
        let steps = [Pick, Squash, Drop, Fixup, Reword, Fixup, Edit];
        let chains = chains(&steps);
        assert_eq!(
            chains.iter().map(|c| c.members.clone()).collect::<Vec<_>>(),
            [vec![0, 1, 3], vec![4, 5], vec![6]]
        );
        assert!(chains[0].combines(&steps));
        assert!(!chains[1].combines(&steps));
        assert_eq!(problem(&[Drop, Fixup, Pick], [None, None, None]), Some(Problem::FoldsFirst));
        assert_eq!(problem(&[Pick, Reword], [None, Some(" \n")]), Some(Problem::EmptyMessage));
        assert_eq!(problem(&[Drop, Drop], [None, None]), None);
        assert_eq!(
            combined_message([(Pick, "one\n"), (Fixup, "gone"), (Squash, "two\n\nbody\n")]),
            "one\n\ntwo\n\nbody"
        );
    }
}
