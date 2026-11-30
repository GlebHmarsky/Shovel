//! History filters as `git log` arguments. Filtering runs in Git, on the
//! caller's worker thread, one 200-row page at a time like unfiltered History.
//!
//! Graph lanes depend on what Git can tell about the hidden commits:
//! - A branch alone walks every ancestor of that ref, so lanes are exact.
//! - A path (with or without a branch) uses Git's parent rewriting
//!   (`--parents`): each listed commit links to the nearest listed ancestor,
//!   as in `git log --graph -- <path>`. Commit details keep the real parents,
//!   read with one extra `rev-list` per page.
//! - Author and message matching is commit limiting, which Git does not rewrite
//!   parents for, so links between listed commits cannot be known. Those pages
//!   draw a simplified graph: one column of dots without lines.
//!
//! Stashes are not listed while a filter is active.
use crate::git::{Commit, Error, Git};
use crate::process::Cancellation;
use std::collections::HashMap;
use std::path::Path;

/// What a filtered History lists. Empty fields do not narrow it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Filter {
    /// Full name of the ref to walk instead of all refs, e.g. `refs/heads/main`.
    pub reference: Option<String>,
    /// Part of the author's name or email, ignoring case.
    pub author: String,
    /// Part of the commit message, ignoring case.
    pub message: String,
    /// A file or folder, relative to the worktree root or absolute inside it.
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Graph {
    /// Real parents; every ancestor of the walked refs is listed.
    Full,
    /// Git's rewritten parents draw the lanes; commits keep their real parents.
    Rewritten,
    /// One column of unconnected dots.
    Simplified,
}

impl Filter {
    /// Whitespace-trimmed fields and a worktree-relative path with forward
    /// slashes. A path naming the worktree root itself does not narrow.
    pub fn normalized(&self, worktree: &Path) -> Self {
        Self {
            reference: self
                .reference
                .as_deref()
                .map(str::trim)
                .filter(|reference| !reference.is_empty())
                .map(str::to_owned),
            author: self.author.trim().to_owned(),
            message: self.message.trim().to_owned(),
            path: relative_path(&self.path, worktree),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.reference.is_none()
            && self.author.is_empty()
            && self.message.is_empty()
            && self.path.is_empty()
    }

    pub(crate) fn graph(&self) -> Graph {
        if !self.author.is_empty() || !self.message.is_empty() {
            Graph::Simplified
        } else if !self.path.is_empty() {
            Graph::Rewritten
        } else {
            Graph::Full
        }
    }

    /// Commit-limiting options. Each value is one argument, so it can never
    /// be read as another option; `--fixed-strings` keeps it a plain substring.
    pub(crate) fn options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if self.graph() == Graph::Rewritten {
            options.push("--parents".to_owned());
        }
        if !self.author.is_empty() {
            options.push(format!("--author={}", self.author));
        }
        if !self.message.is_empty() {
            options.push(format!("--grep={}", self.message));
        }
        if !self.author.is_empty() || !self.message.is_empty() {
            options.extend(["--regexp-ignore-case", "--fixed-strings"].map(str::to_owned));
        }
        options
    }

    /// The pathspec after `--`: literal (no wildcards or magic), ignoring ASCII
    /// case like Windows paths. A folder matches everything below it.
    pub(crate) fn pathspecs(&self) -> Vec<String> {
        if self.path.is_empty() {
            Vec::new()
        } else {
            vec![format!(":(literal,icase){}", self.path)]
        }
    }
}

fn relative_path(path: &str, worktree: &Path) -> String {
    let mut path = path.trim().replace('\\', "/");
    let root = worktree.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    if !root.is_empty()
        && path.get(..root.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(root))
        && matches!(path.as_bytes().get(root.len()), None | Some(b'/'))
    {
        path = path[root.len()..].to_owned();
    }
    let mut path = path.as_str();
    loop {
        let trimmed = path.trim_start_matches('/');
        let trimmed = trimmed.strip_prefix("./").unwrap_or(trimmed);
        if trimmed == path {
            break;
        }
        path = trimmed;
    }
    let path = path.trim_end_matches('/');
    if path == "." { String::new() } else { path.to_owned() }
}

impl Git {
    /// Replace each commit's rewritten parents with its real ones and return
    /// the rewritten lists for the graph.
    pub(crate) fn restore_real_parents(
        &self,
        root: &Path,
        commits: &mut [Commit],
        cancel: &Cancellation,
    ) -> Result<Vec<Vec<String>>, Error> {
        if commits.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec!["rev-list".to_owned(), "--no-walk=unsorted".into(), "--parents".into()];
        args.extend(commits.iter().map(|commit| commit.hash.clone()));
        args.push("--".into());
        let output = self.read(root, args, cancel, 1024 * 1024)?.stdout;
        let real = String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| {
                let mut hashes = line.split_whitespace().map(str::to_owned);
                Some((hashes.next()?, hashes.collect::<Vec<_>>()))
            })
            .collect::<HashMap<_, _>>();
        commits
            .iter_mut()
            .map(|commit| {
                let parents = real.get(&commit.hash).ok_or(Error::Invalid)?.clone();
                Ok(std::mem::replace(&mut commit.parents, parents))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_worktree_relative_literal_pathspecs() {
        let root = Path::new(r"C:\Work\Repo");
        let path = |text: &str| Filter { path: text.into(), ..Filter::default() }.normalized(root).path;
        assert_eq!(path(r" src\dir ä\file b.txt "), "src/dir ä/file b.txt");
        assert_eq!(path(r"c:\work\repo\src\"), "src");
        assert_eq!(path("./src/"), "src");
        assert_eq!(path(r"C:\Work\Repository\x"), "C:/Work/Repository/x");
        assert_eq!(path(r"C:\Work\Repo"), "");
        assert_eq!(path("."), "");
        let filter = Filter { path: "a b".into(), ..Filter::default() };
        assert_eq!(filter.pathspecs(), [":(literal,icase)a b"]);
        assert_eq!(filter.graph(), Graph::Rewritten);
        assert_eq!(filter.options(), ["--parents"]);
    }

    #[test]
    fn author_and_message_are_fixed_case_insensitive_and_simplify_the_graph() {
        let filter = Filter {
            reference: Some("  ".into()),
            author: " -x ".into(),
            message: "a.b".into(),
            path: "src".into(),
        }
        .normalized(Path::new("C:/r"));
        assert_eq!(filter.reference, None);
        assert_eq!(filter.graph(), Graph::Simplified);
        assert_eq!(
            filter.options(),
            ["--author=-x", "--grep=a.b", "--regexp-ignore-case", "--fixed-strings"]
        );
        assert!(Filter::default().normalized(Path::new("C:/r")).is_empty());
        let branch = Filter { reference: Some("refs/heads/main".into()), ..Filter::default() };
        assert_eq!(branch.graph(), Graph::Full);
        assert!(branch.options().is_empty() && !branch.is_empty());
    }

    /// One fast-import commit; `change` rewrites that file.
    fn commit(branch: &str, mark: usize, author: &str, message: &str, parents: &[usize], change: Option<&str>) -> String {
        let time = 1_600_000_000 + mark;
        let mut text = format!(
            "commit refs/heads/{branch}\nmark :{mark}\nauthor {author} {time} +0000\n\
             committer Fixture <fixture@example.invalid> {time} +0000\ndata {}\n{message}\n",
            message.len()
        );
        if let Some((first, rest)) = parents.split_first() {
            text += &format!("from :{first}\n");
            for parent in rest {
                text += &format!("merge :{parent}\n");
            }
        }
        if let Some(path) = change {
            text += &format!("M 100644 inline {path}\ndata {}\n{mark}\n", mark.to_string().len());
        }
        text + "\n"
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn filtered_pages_narrow_in_git_page_on_and_keep_real_parents() {
        use crate::git::{Cursor, Page};
        use crate::process::{self, Lifetime};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some("NUL".into()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let run = |args: &[&str], input: &[u8]| {
            let mut request = git.request(&root, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 20);
            request.input = input.to_vec();
            let output = process::run(&request, &Cancellation::default(), None).unwrap();
            assert!(output.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let spaced = "dir ä/file b.txt";
        let fixture = "Fixture <fixture@example.invalid>";
        let (annie, bob) = ("Annie Writer <annie@example.invalid>", "Bob <bob@example.invalid>");
        let mut stream = String::new();
        for mark in 1..=250 {
            let parents = if mark == 1 { vec![] } else { vec![mark - 1] };
            stream += &commit("main", mark, fixture, &format!("Commit {mark}"), &parents, (mark == 1).then_some(spaced));
        }
        stream += &commit("main", 251, annie, "Touch spaced file", &[250], Some(spaced));
        stream += &commit("side", 252, bob, "Side work", &[251], Some("other.txt"));
        stream += &commit("side", 253, bob, "Side spaced FIX", &[252], Some(spaced));
        stream += &commit("main", 254, annie, "Main other", &[251], Some("other.txt"));
        stream += &commit("main", 255, fixture, "Merge side", &[254, 253], Some(spaced));
        run(&["init", "--quiet", "--initial-branch=main"], b"");
        run(&["fast-import", "--quiet"], (stream + "done\n").as_bytes());
        let hashes = run(&["log", "--all", "--format=%s%x09%H"], b"")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(subject, hash)| (subject.to_owned(), hash.to_owned()))
            .collect::<HashMap<_, _>>();
        let cancel = Cancellation::default();
        let history = git.history(git.inspect(&root, &cancel).unwrap(), &cancel).unwrap();
        let read = |filter: Filter, cursor: &Cursor| {
            git.filtered_page(&history, &filter.normalized(&root), cursor, &cancel).unwrap()
        };
        let subjects = |page: &Page| page.entries.iter().map(|e| e.commit.subject().to_owned()).collect::<Vec<_>>();
        let first = Cursor::default();

        let side = read(Filter { reference: Some("refs/heads/side".into()), ..Filter::default() }, &first);
        assert_eq!(subjects(&side)[..4], ["Side spaced FIX", "Side work", "Touch spaced file", "Commit 250"]);
        assert_eq!((side.entries.len(), side.entries[0].commit.parents.clone()), (200, vec![hashes["Side work"].clone()]));
        let rest = read(Filter { reference: Some("refs/heads/side".into()), ..Filter::default() }, side.next.as_ref().unwrap());
        assert_eq!((rest.entries.len(), rest.next.is_none()), (53, true));

        let author = read(Filter { author: "WRITER".into(), ..Filter::default() }, &first);
        assert_eq!(subjects(&author), ["Main other", "Touch spaced file"]);
        assert!(author.entries.iter().all(|e| e.graph.node == 0 && e.graph.lines.is_empty()));
        let message = read(Filter { message: "fix".into(), ..Filter::default() }, &first);
        assert_eq!(subjects(&message), ["Side spaced FIX"]);
        let paged = read(Filter { message: "commit".into(), ..Filter::default() }, &first);
        assert_eq!((paged.entries.len(), subjects(&paged)[199].as_str()), (200, "Commit 51"));
        let last = read(Filter { message: "commit".into(), ..Filter::default() }, paged.next.as_ref().unwrap());
        assert_eq!((last.cursor.offset, last.entries.len(), last.next.is_none()), (200, 50, true));
        assert_eq!(subjects(&last)[49], "Commit 1");

        // Git's rewritten parents draw the lanes; details keep the real parents.
        for path in [r"dir ä\file b.txt", "DIR ä/"] {
            let page = read(Filter { path: path.into(), ..Filter::default() }, &first);
            assert_eq!(subjects(&page), ["Merge side", "Side spaced FIX", "Touch spaced file", "Commit 1"]);
            let merge = &page.entries[0];
            assert!(merge.graph.is_merge && merge.graph.lines.len() == 2, "{:?}", merge.graph);
            assert_eq!(merge.commit.parents, [hashes["Main other"].clone(), hashes["Side spaced FIX"].clone()]);
            assert_eq!(page.entries[1].commit.parents, [hashes["Side work"].clone()]);
            assert!(page.entries[3].commit.parents.is_empty());
        }
        let both = Filter { author: "bob".into(), path: "other.txt".into(), ..Filter::default() };
        assert_eq!(subjects(&read(both, &first)), ["Side work"]);
        let branch_message = Filter { reference: Some("refs/heads/side".into()), message: "SIDE".into(), ..Filter::default() };
        assert_eq!(subjects(&read(branch_message, &first)), ["Side spaced FIX", "Side work"]);
        let none = read(Filter { message: "no such text".into(), ..Filter::default() }, &first);
        assert!(none.entries.is_empty() && none.next.is_none());
    }
}
