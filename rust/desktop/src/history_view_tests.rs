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

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn restored_tab_prewarms_after_the_active_history_and_keeps_its_page_when_selected() {
    let first = Fixture::new();
    let second = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = first.app(&ctx);
    let active = app.tabs[app.selected].id;
    let index = app.ensure_tab(second.root.clone());
    app.tabs[index].view.prewarm = true;
    let (started, release) = crate::history_cache::tests::hold_read(second.root.clone());
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        app.receive(&ctx);
        if started.try_recv().is_ok() { break; }
        assert!(Instant::now() < deadline, "restored history read did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.tabs[app.selected].id, active);
    assert!(app.tabs[app.selected].history.is_some());
    assert!(app.tabs[index].loading && app.tabs[index].page.is_none());
    release.send(()).unwrap();
    loop {
        app.receive(&ctx);
        if app.tabs[index].comparison.as_ref().is_some_and(|pane| !pane.is_loading()) { break; }
        assert!(Instant::now() < deadline, "restored comparison did not warm");
        std::thread::sleep(Duration::from_millis(5));
    }
    let foreground = app.tabs[index].page.as_ref().unwrap().entries.as_ptr();
    let switched = Instant::now();
    app.select_tab(index, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[index].page.as_ref().unwrap().entries.as_ptr(), foreground);
    println!("warm restored-tab first layout after selection: {:?}", switched.elapsed());
}

// Run with --ignored --nocapture and SHOVEL_NAVIGATION_FIXTURES pointing to a
// disposable parent containing Small and Merge-20k repositories and gitconfig.
#[test]
#[ignore = "requires disposable Windows navigation benchmark repositories"]
fn measure_repository_navigation() {
    let fixtures = PathBuf::from(std::env::var_os("SHOVEL_NAVIGATION_FIXTURES").unwrap());
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert(
        "GIT_CONFIG_GLOBAL".into(),
        Some(fixtures.join("gitconfig").into_os_string()),
    );
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let git = Arc::new(git);
    let ctx = egui::Context::default();
    let mut measurements = Vec::new();
    let samples = std::env::var("SHOVEL_NAVIGATION_SAMPLES").ok().and_then(|n| n.parse().ok()).unwrap_or(7);
    for name in ["Small", "Merge-20k"] {
        for sample in 0..samples {
            let mut app = workspace();
            app.tabs.clear();
            app.git = Some(git.clone());
            app.settings
                .set("AutoFetchEnabled", serde_json::json!(false));
            app.initialized = false;
            // Time and Git processes since `start`.
            let mut record = |event: &str, start: (Instant, usize)| {
                if std::env::var_os("SHOVEL_TRACE_PROCESSES").is_some() {
                    eprintln!("MARK {name} sample {sample} {event} {:?}", start.0.elapsed());
                }
                measurements.push(serde_json::json!({
                    "repository": name,
                    "sample": sample,
                    "event": event,
                    "milliseconds": start.0.elapsed().as_secs_f64() * 1000.,
                    "processes": shovel_core::process::started() - start.1,
                }));
            };
            let now = || (Instant::now(), shovel_core::process::started());
            let root = fixtures.join(name);
            let start = now();
            app.open(root.clone(), &ctx);
            // What the user sees first: rows, possibly before the final validation.
            while app.tabs[0].page.is_none() {
                app.receive(&ctx);
                assert!(start.0.elapsed() < Duration::from_secs(25), "no first rows");
                thread::sleep(Duration::from_millis(1));
            }
            paint(&mut app, &ctx, vec![]);
            record("first_rows_frame", start);
            wait(&mut app, &ctx);
            assert_eq!(app.tabs[0].page.as_ref().unwrap().entries.len(), 200);
            paint(&mut app, &ctx, vec![]);
            record("cold_history_frame", start);

            let start = now();
            app.refresh(&ctx);
            wait(&mut app, &ctx);
            assert!(app.tabs[0].error.is_none());
            record("unchanged_history_refresh", start);

            let other = app.ensure_tab(fixtures.join("Repository-C"));
            app.select_tab(other, &ctx);
            wait(&mut app, &ctx);
            let start = now();
            app.select_tab(0, &ctx);
            assert!(app.tabs[0].page.is_some());
            paint(&mut app, &ctx, vec![]);
            record("cached_tab_frame", start);
            wait(&mut app, &ctx);
            record("cached_tab_validated", start);

            let id = app.tabs[0].id;
            app.close_tab(id, &ctx);
            let start = now();
            app.open(root, &ctx);
            assert!(app.tabs[app.selected].page.is_some());
            paint(&mut app, &ctx, vec![]);
            record("closed_tab_reopen_frame", start);
            wait(&mut app, &ctx);
            record("closed_tab_reopen_validated", start);
        }
    }
    println!("{}", serde_json::to_string(&measurements).unwrap());
}

#[test]
#[ignore = "requires disposable Windows navigation benchmark repositories"]
fn measure_local_changes() {
    let fixtures = PathBuf::from(std::env::var_os("SHOVEL_NAVIGATION_FIXTURES").unwrap());
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment.insert(
        "GIT_CONFIG_GLOBAL".into(),
        Some(fixtures.join("gitconfig").into_os_string()),
    );
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let git = Arc::new(git);
    let ctx = egui::Context::default();
    let mut measurements = Vec::new();
    for name in ["Small", "Merge-20k"] {
        for sample in 0..5 {
            let profile = tempfile::tempdir().unwrap();
            let mut app = workspace();
            app.tabs.clear();
            app.git = Some(git.clone());
            app.initialized = false;
            app.settings
                .set("AutoFetchEnabled", serde_json::json!(false));
            app.settings
                .set("CommitInWorkspace", serde_json::json!(true));
            app.draft_store = Some(shovel_core::drafts::Store {
                directory: profile.path().join("drafts"),
            });
            let root = fixtures.join(name);
            app.open(root.clone(), &ctx);
            wait(&mut app, &ctx);
            let until = |app: &mut Workspace, ready: &dyn Fn(&Workspace) -> bool| {
                let started = Instant::now();
                loop {
                    app.receive(&ctx);
                    if ready(app) {
                        break;
                    }
                    assert!(started.elapsed() < Duration::from_secs(20));
                    thread::sleep(Duration::from_millis(5));
                }
            };
            until(&mut app, &|app| app.read_workers.idle());
            let started = Instant::now();
            app.open_commit();
            paint(&mut app, &ctx, vec![]);
            let layout = started.elapsed();
            until(&mut app, &|app| app.editors[0].current_context().is_some());
            paint(&mut app, &ctx, vec![]);
            let ready = started.elapsed();
            let first = app.editors[0].context.clone().unwrap();

            let started = Instant::now();
            app.refresh(&ctx);
            until(&mut app, &|app| {
                app.editors[0].context.as_ref().is_some_and(|fresh| !Arc::ptr_eq(fresh, &first))
            });
            paint(&mut app, &ctx, vec![]);
            let refreshed = app.editors[0].context.as_ref().unwrap();
            assert_eq!(refreshed.entries, first.entries);
            assert_eq!(refreshed.index_stamp, first.index_stamp);
            assert_eq!(refreshed.config_stamp, first.config_stamp);
            assert_eq!(refreshed.repository.head, first.repository.head);
            measurements.push(serde_json::json!({
                "repository": name,
                "sample": sample,
                "layout_ms": layout.as_secs_f64() * 1000.,
                "first_status_ms": ready.as_secs_f64() * 1000.,
                "refresh_ms": started.elapsed().as_secs_f64() * 1000.,
                "changes": first.entries.len(),
            }));
        }
    }
    println!("{}", serde_json::to_string(&measurements).unwrap());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn interrupted_page_and_locate_keep_the_visible_history_available() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let visible = app.tabs[0].page.as_ref().unwrap().entries[0].commit.hash.clone();
    let target = fixture.command(&["rev-parse", "HEAD~400"], &[]);
    let (started, fail) = crate::history_cache::tests::hold_failed_read(fixture.root.clone());
    app.page(true, &ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    fail.send(()).unwrap();
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.stale);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().entries[0].commit.hash, visible);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("RustHistoryWorkerFailed").as_str()));

    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.stale);
    let (started, fail) = crate::history_cache::tests::hold_failed_read(fixture.root.clone());
    app.locate(target.clone(), &ctx);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    fail.send(()).unwrap();
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().entries[0].commit.hash, visible);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("RustHistoryWorkerFailed").as_str()));
    app.locate(target.clone(), &ctx);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].selected.as_deref(), Some(target.as_str()));
    assert!(app.tabs[0].error.is_none());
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

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn home_returns_focused_history_to_the_newest_row() {
    use eframe::App;
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let latest = app.tabs[0].selected.clone();
    let focus_visible_row = |app: &mut Workspace| {
        let hash = app.tabs[0].selected.clone().unwrap();
        let out = frame(&ctx, app, vec![]);
        let label = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                node.label().filter(|label| {
                    node.role() == egui::Role::Button
                        && node.bounds().is_some()
                        && label.contains(&hash)
                })
            })
            .map(str::to_owned);
        out.drop_without_applying_deltas();
        let label = label.unwrap_or_else(|| panic!("missing visible commit {hash}"));
        click_label(app, &ctx, &label);
    };
    let home = |pressed| egui::Event::Key {
        key: egui::Key::Home,
        physical_key: Some(egui::Key::Home),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for older in [false, true] {
        if older {
            page(&mut app, &ctx, true);
            assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
        }
        position(&mut app, &ctx, 42, egui::vec2(0., 920.));
        focus_visible_row(&mut app);
        position(&mut app, &ctx, 42, egui::vec2(0., 1800.));
        paint(&mut app, &ctx, vec![home(true)]);
        wait(&mut app, &ctx);
        paint(&mut app, &ctx, vec![home(false)]);
        assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
        assert_eq!(app.tabs[0].view.offset.y, 0.);
        assert_eq!(app.tabs[0].selected, latest);
    }

    position(&mut app, &ctx, 18, egui::vec2(0., 400.));
    let mut field = String::from("body");
    let search = egui::Id::unique("outside-history");
    for events in [vec![], vec![home(true), egui::Event::Text("*".into())]] {
        let focus = events.is_empty();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("outside-history").show(ui, |ui| {
                    let edit = egui::TextEdit::singleline(&mut field).id(search).show(ui);
                    if focus {
                        edit.response.request_focus();
                    }
                });
                app.ui(ui, &mut eframe::Frame::_new_kittest());
            },
        )
        .drop_without_applying_deltas();
    }
    assert_eq!(field, "*body");
    assert!(app.tabs[0].view.offset.y > 300.);
    assert_ne!(app.tabs[0].selected, latest);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn history_arrows_activate_commits_and_keep_focus_between_repositories() {
    use eframe::App;
    let first = Fixture::new();
    let second = Fixture::new();
    second.command(
        &["commit", "--allow-empty", "-m", "Second repository tip"],
        &[],
    );
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = first.app(&ctx);
    let second_tab = app.ensure_tab(second.root.clone());
    let key = |key, pressed, repeat| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat,
        modifiers: egui::Modifiers::NONE,
    };
    let arrow = |app: &mut Workspace, key_code| {
        paint(app, &ctx, vec![key(key_code, true, false)]);
        paint(app, &ctx, vec![key(key_code, false, false)]);
    };
    let selected = |app: &Workspace| {
        let tab = &app.tabs[app.selected];
        tab.page
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .position(|entry| Some(&entry.commit.hash) == tab.selected.as_ref())
            .unwrap()
    };
    paint(&mut app, &ctx, vec![]);
    assert_eq!(selected(&app), 0);
    arrow(&mut app, egui::Key::ArrowDown);
    assert_eq!(selected(&app), 1);
    assert_eq!(
        app.tabs[0].comparison.as_ref().unwrap().selected_hash(),
        app.tabs[0].selected.as_deref(),
    );
    arrow(&mut app, egui::Key::ArrowUp);
    assert_eq!(selected(&app), 0);
    paint(
        &mut app,
        &ctx,
        (0..34)
            .map(|i| key(egui::Key::ArrowDown, true, i > 0))
            .collect(),
    );
    paint(
        &mut app,
        &ctx,
        vec![key(egui::Key::ArrowDown, false, false)],
    );
    assert_eq!(selected(&app), 34);
    let first_offset = app.tabs[0].view.offset;
    assert!(first_offset.y > 300.);

    arrow(&mut app, egui::Key::ArrowRight);
    assert_eq!(app.selected, second_tab);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(selected(&app), 0);
    arrow(&mut app, egui::Key::ArrowRight);
    assert_eq!(app.selected, second_tab);
    arrow(&mut app, egui::Key::ArrowDown);
    assert_eq!(selected(&app), 1);
    arrow(&mut app, egui::Key::ArrowLeft);
    assert_eq!(app.selected, 0);
    assert_eq!(selected(&app), 34);
    assert_eq!(app.tabs[0].view.offset, first_offset);
    arrow(&mut app, egui::Key::ArrowUp);
    assert_eq!(selected(&app), 33);

    let mut field = String::from("ab");
    for events in [
        vec![],
        vec![
            key(egui::Key::ArrowLeft, true, false),
            egui::Event::Text("*".into()),
        ],
    ] {
        let focus = events.is_empty();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("history-arrow-text").show(ui, |ui| {
                    let mut edit = egui::TextEdit::singleline(&mut field).show(ui);
                    if focus {
                        edit.response.request_focus();
                        let end = egui::text::CCursor::new(2);
                        edit.state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(end)));
                        edit.state.store(ui.ctx(), edit.response.id);
                    }
                });
                app.ui(ui, &mut eframe::Frame::_new_kittest());
            },
        )
        .drop_without_applying_deltas();
    }
    assert_eq!(field, "a*b");
    assert_eq!(app.selected, 0);
    assert_eq!(selected(&app), 33);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn scrolling_across_page_edges_returns_to_the_first_history_page() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let wheel = |delta| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0., delta),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    position(&mut app, &ctx, 199, egui::vec2(0., 4600.));
    paint(&mut app, &ctx, vec![egui::Event::PointerMoved(egui::pos2(600., 260.))]);
    paint(&mut app, &ctx, vec![wheel(-1.)]);
    assert!(app.tabs[0].loading, "scrolling past the last row requests an older page");
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    assert!(app.tabs[0].view.offset.y < 40., "the next page opens near its first row");

    paint(&mut app, &ctx, vec![wheel(4.)]);
    assert!(app.tabs[0].loading, "scrolling above row 201 requests the first page");
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
    assert!(app.tabs[0].view.offset.y > 3000.);

    page(&mut app, &ctx, true);
    position(&mut app, &ctx, 0, egui::Vec2::ZERO);
    app.tabs[0].view.stale = true;
    paint(&mut app, &ctx, vec![wheel(1.)]);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refresh_and_keyboard_pages_preserve_real_selection_scroll_and_row_allocation() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let config = fs::read(fixture.root.join(".git/config")).unwrap();
    let head = fixture.command(&["rev-parse", "HEAD"], &[]);
    assert!(!fixture.root.join(".git/index").exists());
    app.settings.set("SidebarWidth", serde_json::json!(420.));
    app.settings
        .set("RustSidebarRatio", serde_json::json!(0.46));
    paint(&mut app, &ctx, vec![]);
    let first = position(&mut app, &ctx, 34, egui::vec2(20., 700.));
    page(&mut app, &ctx, true);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    let second = position(&mut app, &ctx, 52, egui::vec2(30., 1100.));
    assert!(second.1.y > 1000., "{second:?}");
    assert!(
        first.1.x > 0. && second.1.x > 0.,
        "horizontal offsets: {first:?}, {second:?}"
    );
    let allocation = app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize;
    paint(
        &mut app,
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::F5,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(app.tabs[0].loading);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize,
        allocation
    );
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        second
    );
    assert_eq!(app.tabs[0].previous.len(), 1);
    page(&mut app, &ctx, true);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 400);
    page(&mut app, &ctx, false);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        second
    );
    page(&mut app, &ctx, false);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        first
    );
    page(&mut app, &ctx, true);
    click_label(&mut app, &ctx, "View");
    // The menu item's accessible name includes its shortcut text.
    let first_page = format!("{} {}", strings::text("FirstHistoryPage"), strings::text("HistoryFirstShortcut"));
    click_label(&mut app, &ctx, &first_page);
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 0);
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        first
    );
    assert_eq!(fs::read(fixture.root.join(".git/config")).unwrap(), config);
    assert_eq!(fixture.command(&["rev-parse", "HEAD"], &[]), head);
    assert!(!fixture.root.join(".git/index").exists());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn changed_boundary_failed_refresh_and_retry_keep_useful_rows_until_validated() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    page(&mut app, &ctx, true);
    let before = position(&mut app, &ctx, 21, egui::vec2(0., 480.));
    let allocation = app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize;
    // Exercise the paging/error path when filesystem notifications are unavailable.
    app.tabs[0].view.watch = None;
    fixture.command(&["commit", "--allow-empty", "-m", "external change"], &[]);
    app.page(true, &ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].error.is_some());
    assert!(app.tabs[0].view.stale);
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize,
        allocation
    );
    assert_eq!(
        (
            app.tabs[0].selected.clone().unwrap(),
            app.tabs[0].view.offset
        ),
        before
    );
    let generation = app.tabs[0].view.generation;
    app.page(true, &ctx);
    assert_eq!(app.tabs[0].view.generation, generation);
    let mut unavailable = fixture.git.clone();
    unavailable.executable = fixture.root.join("missing-git.exe");
    app.git = Some(Arc::new(unavailable));
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.stale);
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize,
        allocation
    );
    app.git = Some(Arc::new(fixture.git.clone()));
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.stale);
    assert!(app.tabs[0].error.is_none());
    assert_eq!(app.tabs[0].page.as_ref().unwrap().cursor.offset, 200);
    assert_eq!(app.tabs[0].selected.as_ref(), Some(&before.0));
    assert_eq!(app.tabs[0].view.offset.y, before.1.y + history_row::HEIGHT);
    assert_eq!(app.tabs[0].previous.len(), 1);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn replaced_identity_clears_presentation_and_requires_explicit_reopen() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    // Retain the original .git in the fixture; never delete or move user data.
    fs::rename(fixture.root.join(".git"), fixture.root.join("original.git")).unwrap();
    fixture.command(&["init", "--initial-branch=replaced"], &[]);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].page.is_none() && app.tabs[0].history.is_none());
    assert_eq!(
        app.tabs[0].error.as_deref(),
        Some(strings::text("IdentityChanged").as_str())
    );
    app.refresh(&ctx);
    assert!(!app.tabs[0].loading);
    app.open(fixture.root.clone(), &ctx);
    wait(&mut app, &ctx);
    assert!(!app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].page.as_ref().unwrap().entries.is_empty());
    assert_eq!(
        app.tabs[0]
            .history
            .as_ref()
            .unwrap()
            .snapshot
            .branch
            .as_deref(),
        Some("replaced")
    );
}

#[test]
fn initial_history_preserves_selection_on_validation_and_clears_on_failure() {
    let fixture = Fixture::new();
    let Read::Page(history, page) = read(&fixture.git, &fixture.root, None, false).unwrap() else {
        panic!("expected a first history page");
    };
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    app.selected = app.ensure_tab(fixture.root.clone());
    let tab = &mut app.tabs[0];
    tab.loading = true;
    let id = tab.id;
    let generation = tab.view.begin();
    app.sender
        .send(Event::InitialHistory(id, generation - 1, page.clone()))
        .unwrap();
    app.receive(&ctx);
    assert!(app.tabs[0].page.is_none());
    app.sender
        .send(Event::InitialHistory(id, generation, page.clone()))
        .unwrap();
    app.receive(&ctx);
    let tab = &app.tabs[0];
    assert!(tab.view.initial_history && tab.loading && tab.view.stale);
    assert!(tab.history.is_none() && tab.observed_snapshot().is_none());
    assert!(tab.page.as_ref().unwrap().next.is_none());
    app.sender
        .send(Event::Failed(id, generation, Failure::interrupted()))
        .unwrap();
    app.receive(&ctx);
    let tab = &mut app.tabs[0];
    assert!(tab.page.is_none() && tab.selected.is_none() && !tab.view.initial_history);
    tab.error = None;
    tab.loading = true;
    let generation = tab.view.begin();
    app.sender
        .send(Event::InitialHistory(id, generation, page.clone()))
        .unwrap();
    app.receive(&ctx);
    let selected = page.entries[50].commit.hash.clone();
    app.locate(selected.clone(), &ctx);
    let offset = egui::vec2(0., history_row::HEIGHT * 48.);
    app.tabs[0].view.offset = offset;
    app.sender
        .send(Event::Loaded(id, generation, Read::Page(history, page), false, Vec::new()))
        .unwrap();
    app.receive(&ctx);
    let tab = &app.tabs[0];
    assert_eq!(tab.selected.as_deref(), Some(selected.as_str()));
    assert_eq!(tab.view.offset, offset);
    assert!(!tab.loading && !tab.view.initial_history && !tab.view.stale);
    assert!(tab.observed_snapshot().is_some() && tab.page.as_ref().unwrap().next.is_some());
}

#[test]
fn obsolete_results_cannot_publish_or_invalidate_newer_history() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    let tab = &app.tabs[0];
    let id = tab.id;
    let old = tab.view.generation;
    let history = tab.history.clone().unwrap();
    let page = tab.page.clone().unwrap();
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    let allocation = app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize;
    app.sender
        .send(Event::Failed(id, old, identity_failure(true)))
        .unwrap();
    app.sender
        .send(Event::Loaded(
            id,
            old,
            Read::Page(Box::new(history), Box::new(page.clone())),
            false,
            Vec::new(),
        ))
        .unwrap();
    app.sender
        .send(Event::Page(id, old, Box::new(page), true, None))
        .unwrap();
    app.receive(&ctx);
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize,
        allocation
    );
    assert!(!app.tabs[0].view.stale && !app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].previous.is_empty());
    assert!(app.tabs[0].error.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refreshed_history_waits_for_the_context_menu_and_keeps_the_visible_commit_anchored() {
    use crate::workspace_interaction_tests::{sidebar_click, sidebar_point};
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = fixture.app(&ctx);
    let (selected, offset) = position(&mut app, &ctx, 5, egui::vec2(0., 49.));
    let row = crate::workspace_interaction_tests::visible_label(&ctx, &mut app, |node, label| {
        node.role() == egui::Role::Button && label.contains(&selected)
    })
    .unwrap();
    sidebar_click(&ctx, &mut app, &row, egui::PointerButton::Secondary);
    let copy = strings::text("HistoryCopySha");
    assert!(sidebar_point(&ctx, &mut app, &copy).is_some());
    assert_eq!(app.history_menu.as_ref().unwrap().commit.hash, selected);

    fixture.command(&["commit", "--allow-empty", "-m", "new tip"], &[]);
    app.refresh(&ctx);
    let deadline = Instant::now() + Duration::from_secs(60);
    while app.deferred_history.is_empty() {
        app.receive(&ctx);
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(sidebar_point(&ctx, &mut app, &copy).is_some());
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries[0]
            .commit
            .subject(),
        "Commit 610"
    );
    sidebar_click(&ctx, &mut app, &copy, egui::PointerButton::Primary);
    assert!(!egui::Popup::is_any_open(&ctx));
    wait(&mut app, &ctx);
    paint(&mut app, &ctx, vec![]);
    let tab = &app.tabs[0];
    assert_eq!(
        tab.page.as_ref().unwrap().entries[0].commit.subject(),
        "new tip"
    );
    assert_eq!(tab.selected.as_ref(), Some(&selected));
    assert_eq!(tab.view.offset.y, offset.y + history_row::HEIGHT);
}

#[test]
fn page_views_and_backward_cursors_are_bounded_without_total_history_ceiling() {
    let mut state = State::default();
    let mut cursors = Vec::new();
    for index in 0..140 {
        let cursor = Cursor {
            offset: index * 200,
            ..Default::default()
        };
        let page = Page {
            entries: vec![],
            cursor: cursor.clone(),
            next: None,
        };
        state.remember(Some(&page), &None);
        push_cursor(&mut cursors, cursor);
    }
    assert_eq!(cursors.len(), 128);
    assert_eq!(state.views.len(), 128);
    assert_eq!(cursors[0].offset, 12 * 200);
    assert_eq!(cursors.last().unwrap().offset, 139 * 200);
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn native_page_results_match_pinned_baseline_and_preserve_repository_bytes() {
    let fixture = Fixture::new();
    let config_before = fs::read(fixture.root.join(".git/config")).unwrap();
    let head_before = fixture.command(&["rev-parse", "HEAD"], &[]);
    let mut records = vec![];
    let mut record = |name: &str, page: &Page| {
        let config = fs::read(fixture.root.join(".git/config")).unwrap();
        assert_eq!(config, config_before);
        assert!(!fixture.root.join(".git/index").exists());
        records.push(serde_json::json!({
            "case": name, "offset": page.cursor.offset, "next": page.next.as_ref().map(|c| c.offset),
            "hashes": page.entries.iter().map(|e| e.commit.hash.as_str()).collect::<Vec<_>>().join("\n"),
            "head": fixture.command(&["rev-parse", "HEAD"], &[]),
            "config": config.iter().map(|b| format!("{b:02X}")).collect::<String>(),
            "indexExists": false, "status": fixture.command(&["status", "--porcelain", "-z"], &[]),
        }));
    };
    let Read::Page(mut history, first) = read(&fixture.git, &fixture.root, None, false).unwrap()
    else {
        panic!("first read must return a page");
    };
    record("first", &first);
    let second = read_page(
        &fixture.git,
        &history,
        first.next.as_ref().unwrap(),
        &Cancellation::default(),
    )
    .unwrap();
    record("older", &second);
    let Read::Unchanged(snapshot) = read(&fixture.git, &fixture.root, Some(&history), false).unwrap()
    else {
        panic!("unchanged refs must retain the current page");
    };
    history.snapshot = *snapshot;
    record("unchanged-refresh", &second);
    let mut last = second.clone();
    while let Some(next) = &last.next {
        last = read_page(&fixture.git, &history, next, &Cancellation::default()).unwrap();
    }
    record("end", &last);
    let newer = read_page(
        &fixture.git,
        &history,
        &first.cursor,
        &Cancellation::default(),
    )
    .unwrap();
    record("newer", &newer);
    assert_eq!(fixture.command(&["rev-parse", "HEAD"], &[]), head_before);
    fixture.command(
        &[
            "update-ref",
            "refs/heads/main",
            &first.entries[1].commit.hash,
        ],
        &[],
    );
    assert!(
        read_page(
            &fixture.git,
            &history,
            second.next.as_ref().unwrap(),
            &Cancellation::default()
        )
        .is_err()
    );
    let Read::Page(_, changed) = read(&fixture.git, &fixture.root, Some(&history), false).unwrap()
    else {
        panic!("changed refs must return a fresh page");
    };
    record("changed-refresh", &changed);
    if let Some(output) = std::env::var_os("SHOVEL_HISTORY_PARITY_OUTPUT") {
        fs::write(output, serde_json::to_vec_pretty(&records).unwrap()).unwrap();
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn fresh_activation_only_checks_identity_and_old_activation_refreshes_without_preload() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    app.ensure_tab(fixture.root.join("not-opened"));
    let page_allocation = app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize;
    let mut unavailable = fixture.git.clone();
    unavailable.executable = fixture.root.join("missing-git.exe");
    app.git = Some(Arc::new(unavailable));
    app.select_tab(0, &ctx);
    assert!(app.tabs[0].view.checking_identity);
    assert!(!app.tabs[0].loading);
    wait(&mut app, &ctx);
    assert!(
        app.tabs[0].error.is_none(),
        "fresh activation must not run Git"
    );
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries.as_ptr() as usize,
        page_allocation
    );
    assert!(app.tabs[1].history.is_none() && !app.tabs[1].loading);
    app.git = Some(Arc::new(fixture.git.clone()));
    fixture.command(
        &[
            "update-ref",
            "refs/heads/main",
            &app.tabs[0].page.as_ref().unwrap().entries[1]
                .commit
                .hash
                .clone(),
        ],
        &[],
    );
    app.tabs[0].view.validated = Some(Instant::now() - Duration::from_secs(31));
    paint(&mut app, &ctx, vec![egui::Event::WindowFocused(true)]);
    assert!(app.tabs[0].loading);
    wait(&mut app, &ctx);
    assert_eq!(
        app.tabs[0].page.as_ref().unwrap().entries[0]
            .commit
            .subject(),
        "Commit 609"
    );
    assert!(app.tabs[1].history.is_none() && !app.tabs[1].loading);
    fs::rename(fixture.root.join(".git"), fixture.root.join("saved.git")).unwrap();
    fixture.command(&["init", "--initial-branch=new"], &[]);
    app.select_tab(0, &ctx); // Fresh age still must reject directory replacement.
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.identity_blocked);
    assert!(app.tabs[0].page.is_none());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn refreshed_history_follows_new_tip_only_from_the_top() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut app = fixture.app(&ctx);
    app.tabs[0].view.watch = None;
    fixture.command(&["commit", "--allow-empty", "-m", "new at top"], &[]);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    assert_eq!(app.tabs[0].view.offset.y, 0.);
    assert_eq!(app.tabs[0].page.as_ref().unwrap().entries[0].commit.subject(), "new at top");

    page(&mut app, &ctx, true);
    let (selected, offset) = position(&mut app, &ctx, 4, egui::vec2(0., history_row::HEIGHT * 4. + 3.));
    fixture.command(&["commit", "--allow-empty", "-m", "new while reading older"], &[]);
    app.refresh(&ctx);
    wait(&mut app, &ctx);
    let tab = &app.tabs[0];
    assert_eq!(tab.page.as_ref().unwrap().cursor.offset, 200);
    assert_eq!(tab.selected.as_ref(), Some(&selected));
    assert_eq!(tab.view.offset.y, offset.y + history_row::HEIGHT);
    assert_eq!(tab.previous.len(), 1);
}

/// Idle CPU: with a repository open, a dirty working tree, the file watcher, automatic fetch
/// and a selected commit, a settled window asks for no repaint within a second.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_settled_repository_window_requests_no_repaints() {
    let fixture = Fixture::from("history-tracked-file", |git, root| {
        run_git(git, root, &["reset", "--hard"], &[]);
        fs::write(root.join("tracked.txt"), "one
").unwrap();
        run_git(git, root, &["add", "--all"], &[]);
        run_git(git, root, &["commit", "-m", "tracked"], &[]);
    });
    let ctx = egui::Context::default();
    fs::write(fixture.root.join("tracked.txt"), "two
").unwrap();
    fs::write(fixture.root.join("untracked.txt"), "new
").unwrap();
    let head = fixture.command(&["rev-parse", "HEAD"], &[]);
    let mut app = fixture.app(&ctx);
    app.settings.set("AutoFetchEnabled", serde_json::json!(true));
    app.locate(head, &ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.watch.as_ref().is_some_and(|watch| watch.available()));
    // Run the event loop as eframe does: draw again only when egui asks. One-off loads (sidebar,
    // remotes, commit files) finish first; then three seconds must pass without a repaint request.
    let start = Instant::now();
    let mut quiet_since = Instant::now();
    let mut eager = Vec::new();
    while quiet_since.elapsed() < Duration::from_secs(3) {
        app.receive(&ctx);
        let out = frame(&ctx, &mut app, vec![]);
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        out.drop_without_applying_deltas();
        if delay < Duration::from_secs(1) {
            quiet_since = Instant::now();
            eager.push(format!("{delay:?}: {:?}", ctx.repaint_causes()));
            eager.drain(..eager.len().saturating_sub(8));
        }
        assert!(start.elapsed() < Duration::from_secs(30), "idle window keeps repainting:
{}", eager.join("
"));
        thread::sleep(delay.clamp(Duration::from_millis(1), Duration::from_millis(500)));
    }
}

#[test]
fn bare_repository_tab_explains_that_there_is_no_working_tree() {
    let temp = tempfile::tempdir().unwrap();
    let mut git = Git::discover(None, &Cancellation::default()).unwrap();
    git.environment
        .insert("GIT_CONFIG_GLOBAL".into(), Some(temp.path().join("none").into_os_string()));
    git.environment
        .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
    let bare = temp.path().join("remote.git");
    let request = git.request(
        temp.path(),
        ["init", "--bare", "--initial-branch=main", bare.to_str().unwrap()],
        Lifetime::AcceptedCommand,
        65536,
    );
    assert!(process::run(&request, &Cancellation::default(), None).unwrap().success());
    let ctx = egui::Context::default();
    let mut app = workspace();
    app.tabs.clear();
    app.settings.set("AutoFetchEnabled", serde_json::json!(false));
    app.git = Some(Arc::new(git));
    app.open(bare.clone(), &ctx);
    wait(&mut app, &ctx);
    assert!(app.tabs[0].view.identity_blocked);
    assert_eq!(app.tabs[0].error.as_deref(), Some(strings::text("IdentityBareRepository").as_str()));
}
