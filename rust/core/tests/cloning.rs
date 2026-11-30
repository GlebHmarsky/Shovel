#![cfg(windows)]
use shovel_core::{
    cloning::Options,
    git::Git,
    process::{self, Cancellation, Lifetime},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};
/// The Git executable probe runs once per test process.
fn discovered() -> Git {
    static GIT: OnceLock<Git> = OnceLock::new();
    GIT.get_or_init(|| Git::discover(None, &Cancellation::default()).unwrap())
        .clone()
}
/// main (base, then main), feature/topic (base, then feature) and tag v1 on base:
/// the commits `git add`/`git commit` make at the fixture dates, in one stream.
const SOURCE: &[u8] = b"commit refs/heads/main
mark :1
author Fixture <fixture@example.invalid> 1767225600 +0000
committer Fixture <fixture@example.invalid> 1767225600 +0000
data 5
base

M 100644 inline .gitattributes
data 21
*.dat filter=fixture

M 100644 inline asset.dat
data 4
\x00\xff\x01\x02
M 100644 inline file.txt
data 5
base

reset refs/tags/v1
from :1

commit refs/heads/feature/topic
author Fixture <fixture@example.invalid> 1767225600 +0000
committer Fixture <fixture@example.invalid> 1767225600 +0000
data 8
feature

from :1
M 100644 inline file.txt
data 8
feature

commit refs/heads/main
author Fixture <fixture@example.invalid> 1767225600 +0000
committer Fixture <fixture@example.invalid> 1767225600 +0000
data 5
main

from :1
M 100644 inline file.txt
data 5
main

done
";
struct Fixture {
    temp: tempfile::TempDir,
    git: Git,
    source: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("isolated.config");
        fs::write(&config, "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n[core]\nautocrlf=false\n[init]\ndefaultBranch=main\n").unwrap();
        let mut git = discovered();
        git.environment
            .insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        for key in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
            git.environment
                .insert(key.into(), Some("2026-01-01T00:00:00+00:00".into()));
        }
        let source = std::env::var_os("SHOVEL_CLONE_PARITY_SOURCE").map(PathBuf::from);
        let f = Self {
            source: source
                .clone()
                .unwrap_or_else(|| temp.path().join("-source 日本語")),
            temp,
            git,
        };
        if source.is_none() {
            fs::create_dir(&f.source).unwrap();
            f.command(&f.source, &["init", "--initial-branch=main"]);
            let mut import = f.git.request(
                &f.source,
                ["fast-import", "--quiet", "--done"],
                Lifetime::AcceptedCommand,
                65536,
            );
            import.input = SOURCE.to_vec();
            let imported = process::run(&import, &Cancellation::default(), None).unwrap();
            assert!(imported.success(), "{imported:?}");
            f.command(&f.source, &["reset", "--hard", "--quiet"]);
        }
        f
    }
    fn command(&self, root: &Path, args: &[&str]) -> String {
        let result = process::run(
            &self
                .git
                .request(root, args.iter().copied(), Lifetime::AcceptedCommand, 65536),
            &Cancellation::default(),
            None,
        )
        .unwrap();
        assert!(result.success(), "{result:?}");
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }
    fn configure(&self, key: &str, value: &str) {
        self.command(
            self.temp.path(),
            &[
                "config",
                "--file",
                self.temp.path().join("isolated.config").to_str().unwrap(),
                key,
                value,
            ],
        );
    }
    fn options(&self, name: &str, branch: &str) -> Options {
        Options {
            source: self.source.to_string_lossy().into_owned(),
            directory: self.temp.path().join(name),
            branch: branch.into(),
            ..Default::default()
        }
    }
    /// A bare `remote.git` made from the source, whose main gains a third
    /// commit adding the `sub` submodule. Returns its `file://` URL, which
    /// the clone options must work with.
    fn bare_remote_with_submodule(&self) -> String {
        let root = self.temp.path();
        let url = |path: &Path| format!("file:///{}", path.to_string_lossy().replace('\\', "/"));
        let sub = root.join("sub");
        self.command(root, &["init", "--initial-branch=main", sub.to_str().unwrap()]);
        fs::write(sub.join("inner.txt"), b"inner\n").unwrap();
        self.command(&sub, &["add", "."]);
        self.command(&sub, &["commit", "-m", "inner"]);
        let remote = root.join("remote.git");
        let work = root.join("work");
        self.command(root, &["clone", "--bare", self.source.to_str().unwrap(), remote.to_str().unwrap()]);
        self.command(root, &["clone", remote.to_str().unwrap(), work.to_str().unwrap()]);
        self.command(&work, &["-c", "protocol.file.allow=always", "submodule", "add", &url(&sub), "sub"]);
        self.command(&work, &["commit", "-m", "add sub"]);
        self.command(&work, &["push", "origin", "main"]);
        url(&remote)
    }
    fn export(&self, root: &Path, case: &str, message: &str) {
        let Some(output) = std::env::var_os("SHOVEL_CLONE_PARITY_OUTPUT") else {
            return;
        };
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
        let files = [".gitattributes", "asset.dat", "file.txt", "hook-ran"]
            .into_iter()
            .filter(|f| root.join(f).exists())
            .map(|f| (f, hex(&fs::read(root.join(f)).unwrap())))
            .collect::<std::collections::BTreeMap<_, _>>();
        let state = serde_json::json!({
            "message": message,
            "headFile": hex(&fs::read(root.join(".git/HEAD")).unwrap()),
            "head": self.command(root, &["rev-parse", "HEAD"]),
            "index": self.command(root, &["ls-files", "--stage", "-z"]),
            "status": self.command(root, &["status", "--porcelain", "-z"]),
            "config": hex(&fs::read(root.join(".git/config")).unwrap()),
            "worktree": files,
        });
        let output = PathBuf::from(output);
        fs::create_dir_all(&output).unwrap();
        fs::write(
            output.join(format!("{case}.json")),
            serde_json::to_vec_pretty(&state).unwrap(),
        )
        .unwrap();
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn native_clone_preserves_default_branch_explicit_branch_and_detached_tag() {
    let f = Fixture::new();
    for (case, branch, wanted, bytes) in [
        ("default", "", Some("main"), b"main\n".as_slice()),
        (
            "branch",
            "feature/topic",
            Some("feature/topic"),
            b"feature\n".as_slice(),
        ),
        ("tag", "v1", None, b"base\n".as_slice()),
    ] {
        let options = f.options(case, branch);
        let output = Arc::new(Mutex::new(Vec::new()));
        let captured = output.clone();
        let result = f
            .git
            .clone_repository(
                &options,
                None,
                Some(Arc::new(move |_, bytes| {
                    captured.lock().unwrap().extend_from_slice(bytes)
                })),
            )
            .unwrap();
        assert!(result.succeeded, "{}", result.output);
        assert_eq!(result.message, "CloneSucceeded");
        let repo = result.repository.unwrap();
        assert_eq!(repo.worktree, options.directory);
        assert_eq!(repo.branch.as_deref(), wanted);
        assert_eq!(fs::read(options.directory.join("file.txt")).unwrap(), bytes);
        assert_eq!(
            fs::read(options.directory.join("asset.dat")).unwrap(),
            [0, 255, 1, 2]
        );
        assert!(
            !output.lock().unwrap().is_empty(),
            "native progress is delivered"
        );
        assert_eq!(
            f.command(&options.directory, &["remote", "get-url", "origin"])
                .replace('/', "\\"),
            f.source.to_string_lossy().replace('/', "\\")
        );
        assert!(
            f.command(&options.directory, &["status", "--porcelain"])
                .is_empty()
        );
        f.export(&options.directory, case, result.message);
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn clone_options_apply_alone_and_together_against_a_file_url() {
    let f = Fixture::new();
    let source = f.bare_remote_with_submodule();
    let clone = |name: &str, change: &dyn Fn(&mut Options)| {
        let mut options = f.options(name, "");
        options.source = source.clone();
        change(&mut options);
        let result = f.git.clone_repository(&options, None, None).unwrap();
        assert!(result.succeeded, "{name}: {}", result.output);
        options.directory
    };
    let count = |root: &Path| f.command(root, &["rev-list", "--count", "HEAD"]);
    let remotes = |root: &Path| f.command(root, &["branch", "--remotes", "--format=%(refname:short)"]);
    // Shallow alone keeps every branch; only history is cut.
    let shallow = clone("shallow", &|o| o.depth = std::num::NonZeroU32::new(1));
    assert_eq!(count(&shallow), "1");
    assert!(remotes(&shallow).contains("origin/feature/topic"));
    assert!(!shallow.join("sub/inner.txt").exists(), "submodules stay unpopulated");
    // Single branch alone keeps full history of the remote default branch.
    let single = clone("single", &|o| o.single_branch = true);
    assert_eq!(count(&single), "3");
    assert!(!remotes(&single).contains("feature/topic"));
    assert!(!single.join(".git/shallow").exists());
    // Both together, on a named branch.
    let both = clone("both", &|o| {
        o.depth = std::num::NonZeroU32::new(1);
        o.single_branch = true;
        o.branch = "feature/topic".into();
    });
    assert_eq!(count(&both), "1");
    let both_remotes = remotes(&both);
    assert!(both_remotes.contains("origin/feature/topic") && !both_remotes.contains("origin/main"));
    assert_eq!(fs::read(both.join("file.txt")).unwrap(), b"feature\n");
    // Recursive populates the submodule.
    let recursive = clone("recursive", &|o| o.recurse_submodules = true);
    assert_eq!(fs::read(recursive.join("sub/inner.txt")).unwrap(), b"inner\n");
    // Bare: Git data only, verified, never offered as a worktree.
    let mut bare = f.options("bare", "");
    bare.source = source.clone();
    bare.bare = true;
    let result = f.git.clone_repository(&bare, None, None).unwrap();
    assert!(result.succeeded, "{}", result.output);
    assert_eq!(result.message, "CloneBareSucceeded");
    assert!(result.repository.is_none());
    assert!(shovel_core::identity::bare_repository(&bare.directory));
    assert!(!bare.directory.join("file.txt").exists());
    // A bare clone cannot also check out submodules; nothing is created.
    let mut refused = f.options("refused", "");
    refused.source = source;
    refused.bare = true;
    refused.recurse_submodules = true;
    assert_eq!(f.git.clone_repository(&refused, None, None).err().unwrap().code(), "CloneInvalid");
    assert!(!refused.directory.exists());
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn failed_native_checkout_hook_retains_repository_worktree_and_output() {
    let f = Fixture::new();
    let hooks = f.temp.path().join("hooks");
    fs::create_dir(&hooks).unwrap();
    fs::write(
        hooks.join("post-checkout"),
        b"#!/bin/sh\nprintf 'ran\\n' > hook-ran\nexit 1\n",
    )
    .unwrap();
    f.configure("core.hooksPath", hooks.to_str().unwrap());
    let options = f.options("hook-failure", "");
    let result = f.git.clone_repository(&options, None, None).unwrap();
    assert!(!result.succeeded);
    assert_eq!(result.message, "CloneIncomplete");
    assert!(result.repository.is_some());
    assert!(!result.output.is_empty());
    assert_eq!(
        fs::read(options.directory.join("hook-ran")).unwrap(),
        b"ran\n"
    );
    assert_eq!(
        fs::read(options.directory.join("file.txt")).unwrap(),
        b"main\n"
    );
    f.export(&options.directory, "hook-failure", result.message);
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn native_required_filter_failure_preserves_clone_without_retry_or_cleanup() {
    let f = Fixture::new();
    f.configure("filter.fixture.smudge", "exit 7");
    f.configure("filter.fixture.required", "true");
    let options = f.options("filter-failure", "");
    let result = f.git.clone_repository(&options, None, None).unwrap();
    assert!(!result.succeeded);
    assert!(result.repository.is_some());
    assert_eq!(result.message, "CloneIncomplete");
    assert!(options.directory.join(".git/HEAD").is_file());
    assert_eq!(
        f.command(&options.directory, &["rev-parse", "HEAD"]),
        f.command(&f.source, &["rev-parse", "HEAD"])
    );
    assert!(result.output.contains("smudge"));
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn existing_contents_and_invalid_sources_are_not_changed_and_empty_target_works() {
    let f = Fixture::new();
    let options = f.options("populated", "");
    fs::create_dir(&options.directory).unwrap();
    fs::write(options.directory.join("keep"), b"untouched").unwrap();
    assert_eq!(
        f.git
            .clone_repository(&options, None, None)
            .err()
            .unwrap()
            .code(),
        "CloneNotEmpty"
    );
    assert_eq!(
        fs::read(options.directory.join("keep")).unwrap(),
        b"untouched"
    );
    assert!(!options.directory.join(".git").exists());
    let mut invalid = f.options("invalid", "");
    invalid.source = "--upload-pack=bad".into();
    assert_eq!(
        f.git
            .clone_repository(&invalid, None, None)
            .err()
            .unwrap()
            .code(),
        "CloneInvalid"
    );
    assert!(!invalid.directory.exists());
    let options = f.options("empty", "");
    fs::create_dir(&options.directory).unwrap();
    assert!(
        f.git
            .clone_repository(&options, None, None)
            .unwrap()
            .succeeded
    );
    let missing = f.options("missing-branch", "no-such-branch");
    let failed = f.git.clone_repository(&missing, None, None).unwrap();
    assert!(!failed.succeeded);
    assert!(!failed.output.is_empty());
    assert!(failed.repository.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn clone_output_limit_keeps_the_accepted_hook_running_and_hides_partial_credentials() {
    let f = Fixture::new();
    let hooks = f.temp.path().join("hooks");
    fs::create_dir(&hooks).unwrap();
    f.configure("core.hooksPath", hooks.to_str().unwrap());
    for (exit, message) in [(0, "CloneSucceededOutputLimit"), (1, "CloneOutputLimit")] {
        let hook = format!(
            "#!/bin/sh\nprintf '%1048566s' ''\nprintf 'https://fixture-user:never-log-this@example.invalid/repo'\nprintf 'finished\\n' > hook-finished\nexit {exit}\n"
        );
        fs::write(hooks.join("post-checkout"), hook).unwrap();
        let options = f.options(&format!("output-limit-{exit}"), "");
        let result = f.git.clone_repository(&options, None, None).unwrap();
        assert_eq!(result.succeeded, exit == 0);
        assert_eq!(result.message, message);
        assert!(result.repository.is_some());
        assert_eq!(
            fs::read(options.directory.join("hook-finished")).unwrap(),
            b"finished\n"
        );
        assert!(!result.output.contains("fixture-user"));
        assert!(!result.output.contains("never-log-this"));
        assert_eq!(
            fs::read(options.directory.join("file.txt")).unwrap(),
            b"main\n"
        );
    }
}
