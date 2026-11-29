use super::*;
use crate::workspace_interaction_tests::{frame, workspace};
use shovel_core::process::{self, Lifetime};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// Git found once per test process; every fixture configures its own copy.
pub(crate) fn discovered_git() -> Git {
    static GIT: std::sync::OnceLock<Git> = std::sync::OnceLock::new();
    GIT.get_or_init(|| Git::discover(None, &Cancellation::default()).unwrap())
        .clone()
}

/// Runs fixture Git in `directory` and returns its trimmed standard output.
pub(crate) fn run_git(git: &Git, directory: &Path, args: &[&str], input: &[u8]) -> String {
    let mut request = git.request(
        directory,
        args.iter().copied(),
        Lifetime::AcceptedCommand,
        4 * 1024 * 1024,
    );
    request.input = input.to_vec();
    let output = process::run(&request, &Cancellation::default(), None).unwrap();
    assert!(output.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

/// Names the directory a template was built in, inside the template.
const TEMPLATE_SOURCE: &str = ".template-source";

/// Fills `destination` with a copy of the fixture files `build` wrote into an empty
/// directory, so a test starts no Git process for its common starting state.
///
/// The slow tier runs every test in its own process, so the template is kept on disk
/// for as long as that build of the test binary exists: the first process builds it in
/// a scratch directory and renames it into place, later ones only copy it. It lives in
/// the temporary directory, as fixtures do, because paths under `target` are too long
/// for Git. File times are kept, so a copied index still matches its work tree, and
/// the build directory's path in any Git `config` file (such as a local remote's URL)
/// becomes `destination`.
pub(crate) fn from_template(name: &str, destination: &Path, build: impl FnOnce(&Path)) {
    use sha2::{Digest, Sha256};
    let exe = std::env::current_exe().unwrap();
    let stamp = fs::metadata(&exe)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let binary = format!("{:x}", Sha256::digest(exe.to_string_lossy().to_uppercase()));
    let binary = &binary[..12];
    let parent = std::env::temp_dir().join("shovel-test-fixtures");
    let build_root = parent.join(format!("{binary}-{stamp}"));
    let template = build_root.join(name);
    let mut source = template.clone();
    if !template.join(TEMPLATE_SOURCE).is_file() {
        fs::create_dir_all(&build_root).unwrap();
        let scratch = tempfile::Builder::new()
            .prefix(".")
            .tempdir_in(&build_root)
            .unwrap()
            .keep();
        build(&scratch);
        fs::write(scratch.join(TEMPLATE_SOURCE), scratch.to_str().unwrap()).unwrap();
        if fs::rename(&scratch, &template).is_err() {
            if template.join(TEMPLATE_SOURCE).is_file() {
                // Another test process installed the same template first.
                let _ = fs::remove_dir_all(&scratch);
            } else {
                source = scratch;
            }
        }
        // Drop templates of earlier builds of this binary, and any left for a week.
        let week = std::time::Duration::from_secs(7 * 24 * 60 * 60);
        for entry in fs::read_dir(&parent).into_iter().flatten().flatten() {
            let earlier = entry.file_name().to_string_lossy().starts_with(binary);
            let old = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > week));
            if (earlier || old) && entry.path() != build_root {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    let built = PathBuf::from(fs::read_to_string(source.join(TEMPLATE_SOURCE)).unwrap());
    copy_template(&source, destination, (&built, destination));
}
fn copy_template(from: &Path, to: &Path, (built, destination): (&Path, &Path)) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().unwrap().is_dir() {
            copy_template(&source, &target, (built, destination));
            continue;
        }
        if entry.file_name() == TEMPLATE_SOURCE {
            continue;
        }
        if entry.file_name() == "config" {
            let (old, new) = (built.to_str().unwrap(), destination.to_str().unwrap());
            let mut text = fs::read_to_string(&source).unwrap();
            for (old, new) in [
                (old.replace('\\', "\\\\"), new.replace('\\', "\\\\")),
                (old.to_owned(), new.to_owned()),
                (old.replace('\\', "/"), new.replace('\\', "/")),
            ] {
                text = text.replace(&old, &new);
            }
            fs::write(&target, text).unwrap();
        } else {
            fs::copy(&source, &target).unwrap();
        }
        keep_times(&source, &target);
    }
    // Directories need their times too: with fresh ones, the first Git reads of
    // `.git/refs` and `.git/objects` raised change notifications that refreshed the
    // repository a test had just opened.
    keep_times(from, to);
}
/// Gives `target`, a file or directory, the times of `source`.
fn keep_times(source: &Path, target: &Path) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let metadata = fs::metadata(source).unwrap();
    let times = fs::FileTimes::new()
        .set_accessed(metadata.accessed().unwrap())
        .set_modified(metadata.modified().unwrap())
        .set_created(metadata.created().unwrap());
    fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(target)
        .unwrap()
        .set_times(times)
        .unwrap();
}

pub(crate) struct Fixture {
    pub(crate) _temp: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) git: Git,
}
impl Fixture {
    /// A 610-commit `main` without an index, beside its global `gitconfig`.
    pub(crate) fn new() -> Self {
        Self::from("history", |_, _| {})
    }
    /// [`Self::new`] with a bare clone beside it, `remote.git`, as `origin`.
    pub(crate) fn with_origin() -> Self {
        Self::from("history-bare-origin", |git, root| {
            let remote = root.parent().unwrap().join("remote.git");
            run_git(git, root, &["clone", "--bare", ".", remote.to_str().unwrap()], &[]);
            run_git(git, root, &["remote", "add", "origin", remote.to_str().unwrap()], &[]);
        })
    }
    /// [`Self::new`] then `extend(git, root)`, built once as template `name`.
    pub(crate) fn from(name: &str, extend: impl FnOnce(&Git, &Path)) -> Self {
        let temp = tempfile::tempdir().unwrap();
        from_template(name, temp.path(), |dir| {
            let config = dir.join("gitconfig");
            fs::write(
                &config,
                "[user]\nname=Fixture\nemail=fixture@example.invalid\n[commit]\ngpgsign=false\n",
            )
            .unwrap();
            let (root, git) = Self::configured(dir);
            fs::create_dir(&root).unwrap();
            run_git(&git, &root, &["init", "--initial-branch=main"], &[]);
            let mut stream = String::new();
            for index in 1..=610 {
                let message = format!("Commit {index}\n\nFull retained metadata");
                stream.push_str(&format!("commit refs/heads/main\nmark :{index}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{}\n\n",
                    1600000000 + index, message.len(), message));
            }
            stream.push_str("done\n");
            run_git(&git, &root, &["fast-import", "--quiet"], stream.as_bytes());
            extend(&git, &root);
        });
        let (root, git) = Self::configured(temp.path());
        Self {
            _temp: temp,
            root,
            git,
        }
    }
    fn configured(directory: &Path) -> (PathBuf, Git) {
        let mut git = discovered_git();
        git.environment.insert(
            "GIT_CONFIG_GLOBAL".into(),
            Some(directory.join("gitconfig").into_os_string()),
        );
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        (directory.join("history"), git)
    }
    pub(crate) fn command(&self, args: &[&str], input: &[u8]) -> String {
        run_git(&self.git, &self.root, args, input)
    }
    pub(crate) fn app(&self, ctx: &egui::Context) -> Workspace {
        let mut app = workspace();
        app.tabs.clear();
        app.settings
            .set("AutoFetchEnabled", serde_json::json!(false));
        app.settings
            .set("CheckUpdatesPeriodically", serde_json::json!(false));
        app.git = Some(Arc::new(self.git.clone()));
        app.open(self.root.clone(), ctx);
        wait(&mut app, ctx);
        assert!(app.tabs[0].error.is_none(), "{:?}", app.tabs[0].error);
        app
    }
}
pub(crate) fn wait(app: &mut Workspace, ctx: &egui::Context) {
    let start = Instant::now();
    while app
        .tabs
        .iter()
        .any(|t| t.loading || t.locating.is_some() || t.view.checking_identity)
    {
        app.receive(ctx);
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "history did not settle"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn paint(app: &mut Workspace, ctx: &egui::Context, events: Vec<egui::Event>) {
    frame(ctx, app, events).drop_without_applying_deltas();
}
pub(crate) fn page(app: &mut Workspace, ctx: &egui::Context, older: bool) {
    let key = if older {
        egui::Key::PageDown
    } else {
        egui::Key::PageUp
    };
    paint(
        app,
        ctx,
        vec![
            egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
        ],
    );
    wait(app, ctx);
    paint(
        app,
        ctx,
        vec![
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
}
pub(crate) fn position(
    app: &mut Workspace,
    ctx: &egui::Context,
    row: usize,
    offset: egui::Vec2,
) -> (String, egui::Vec2) {
    let tab = &mut app.tabs[0];
    tab.selected = Some(tab.page.as_ref().unwrap().entries[row].commit.hash.clone());
    tab.view.restore_offset = Some(offset);
    paint(app, ctx, vec![]);
    (
        app.tabs[0].selected.clone().unwrap(),
        app.tabs[0].view.offset,
    )
}
pub(crate) fn click_label(app: &mut Workspace, ctx: &egui::Context, label: &str) {
    let output = frame(ctx, app, vec![]);
    let bounds = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .and_then(|(_, n)| n.bounds());
    output.drop_without_applying_deltas();
    let bounds = bounds.unwrap_or_else(|| panic!("missing {label}"));
    let pos = egui::pos2(
        ((bounds.x0 + bounds.x1) / 2.) as f32,
        ((bounds.y0 + bounds.y1) / 2.) as f32,
    );
    paint(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        paint(
            app,
            ctx,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}
