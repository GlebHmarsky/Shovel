use super::*;
use std::path::Path;
fn command(h: &Harness, path: &Path, args: &[&str]) {
    let result = shovel_core::process::run(
        &h.app.git.as_ref().unwrap().request(
            path,
            args.iter().copied(),
            shovel_core::process::Lifetime::AcceptedCommand,
            65536,
        ),
        &Cancellation::default(),
        None,
    )
    .unwrap();
    assert!(result.success(), "{result:?}");
}
fn configure(h: &Harness, key: &str, value: &str) {
    command(
        h,
        h.temp.path(),
        &[
            "config",
            "--file",
            h.temp.path().join("isolated.config").to_str().unwrap(),
            key,
            value,
        ],
    );
}
fn source(h: &Harness) -> PathBuf {
    let source = h.temp.path().join("-source 日本語");
    h.app
        .git
        .as_ref()
        .unwrap()
        .initialize_repository(&Options {
            directory: source.clone(),
            initial_branch: "main".into(),
        })
        .unwrap();
    fs::write(source.join("file.txt"), b"base\n").unwrap();
    command(h, &source, &["add", "."]);
    command(h, &source, &["commit", "-m", "base"]);
    source
}
fn options(h: &mut Harness, source: &str, target: &Path) {
    h.app.operations.set_authentication_helper(
        crate::test_askpass(),
    );
    h.click(&text("FileMenu"));
    h.click(&text("ActionTitleClone"));
    let form = h.app.initialization.form.as_mut().unwrap();
    form.source = source.into();
    form.directory = target.to_string_lossy().into_owned();
}
#[test]
fn clone_options_cancel_without_git_or_destination_work() {
    let mut h = Harness::new();
    let target = h.temp.path().join("never-created");
    let mut missing = h.app.git.as_ref().unwrap().as_ref().clone();
    missing.executable = h.temp.path().join("missing-git.exe");
    h.app.git = Some(Arc::new(missing));
    options(&mut h, "https://example.invalid/repo.git", &target);
    h.click(&text("ActionCancel"));
    assert!(!target.exists());
    assert!(h.app.scheduler.records().is_empty());
    assert!(!h.app.initialization.is_open());
}
#[test]
fn clone_options_start_collapsed_follow_keyboard_order_and_refuse_impossible_choices() {
    use crate::dialog_keyboard_tests::{assert_keyboard_path, tap};
    use egui::{Key, Modifiers};
    let mut h = Harness::new();
    let target = h.temp.path().join("never-created");
    let mut missing = h.app.git.as_ref().unwrap().as_ref().clone();
    missing.executable = h.temp.path().join("missing-git.exe");
    h.app.git = Some(Arc::new(missing));
    options(&mut h, "https://example.invalid/repo.git", &target);
    let labelled = |h: &mut Harness, key: &str| {
        let label = text(key);
        h.tree(vec![]).nodes.iter().find(|(_, n)| n.label().or(n.value()) == Some(label.as_str())).map(|(_, n)| (n.is_disabled(), n.is_expanded()))
    };
    // Collapsed by default: only the Options button shows, closed.
    assert_eq!(labelled(&mut h, "CloneOptions"), Some((false, Some(false))));
    assert_eq!(labelled(&mut h, "CloneBare"), None);
    let collapsed = ["WindowClose", "CloneSource", "CloneDirectory", "InitBrowse", "CloneBranch", "CloneOptions", "CloneSubmit", "ActionCancel"].map(text);
    let expanded = ["WindowClose", "CloneSource", "CloneDirectory", "InitBrowse", "CloneBranch", "CloneOptions", "CloneDepth", "CloneSingleBranch", "CloneRecursive", "CloneBare", "CloneSubmit", "ActionCancel"].map(text);
    let mut render = |e| h.render(e);
    assert_keyboard_path(&mut render, &collapsed[1], &collapsed.each_ref().map(String::as_str));
    // Keyboard only: Tab to Options, Enter opens it, Tab reaches the depth field.
    for _ in 0..4 {
        tap(&mut render, Key::Tab, Modifiers::NONE);
    }
    tap(&mut render, Key::Enter, Modifiers::NONE);
    assert_keyboard_path(&mut render, &expanded[5], &expanded.each_ref().map(String::as_str));
    tap(&mut render, Key::Tab, Modifiers::NONE);
    // Only digits can be typed, and 0 keeps Clone disabled.
    render(vec![egui::Event::Text("x0".into())]).drop_without_applying_deltas();
    drop(render);
    assert_eq!(h.app.initialization.form.as_ref().unwrap().depth, "0");
    assert_eq!(labelled(&mut h, "CloneSubmit"), Some((true, None)));
    assert!(labelled(&mut h, "CloneDepthInvalid").is_some());
    let mut render = |e| h.render(e);
    render(vec![egui::Event::Text("3".into())]).drop_without_applying_deltas();
    // Space checks Single branch, Recursive and Bare in turn; Bare turns
    // Recursive off and keeps it off.
    for _ in 0..3 {
        tap(&mut render, Key::Tab, Modifiers::NONE);
        tap(&mut render, Key::Space, Modifiers::NONE);
    }
    drop(render);
    assert_eq!(labelled(&mut h, "CloneRecursive"), Some((true, None)));
    let request = h.app.initialization.form.as_ref().unwrap().clone_options().unwrap();
    assert_eq!(request.depth.map(|d| d.get()), Some(3));
    assert!(request.single_branch && request.bare && !request.recurse_submodules);
    // Options are not remembered: the next Clone dialog starts collapsed and empty.
    h.click(&text("ActionCancel"));
    options(&mut h, "https://example.invalid/repo.git", &target);
    let form = h.app.initialization.form.as_ref().unwrap();
    assert!(!form.options_open && form.depth.is_empty() && !form.single_branch && !form.bare);
    h.click(&text("ActionCancel"));
    assert!(!target.exists());
    assert!(h.app.scheduler.records().is_empty());
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn bare_clone_opens_no_tab_and_explains_the_missing_working_tree() {
    let mut h = Harness::new();
    let source = source(&h);
    let remote = h.temp.path().join("remote.git");
    command(&h, h.temp.path(), &["clone", "--bare", source.to_str().unwrap(), remote.to_str().unwrap()]);
    let url = format!("file:///{}", remote.to_string_lossy().replace('\\', "/"));
    let target = h.temp.path().join("bare-clone");
    options(&mut h, &url, &target);
    h.click(&text("CloneOptions"));
    // The checkbox may be scrolled below the footer in this small viewport,
    // so reach it from the Options button by keyboard.
    let mut render = |e| h.render(e);
    for _ in 0..4 {
        crate::dialog_keyboard_tests::tap(&mut render, egui::Key::Tab, egui::Modifiers::NONE);
    }
    crate::dialog_keyboard_tests::tap(&mut render, egui::Key::Space, egui::Modifiers::NONE);
    drop(render);
    assert!(h.app.initialization.form.as_ref().unwrap().clone_options().unwrap().bare);
    h.click(&text("CloneSubmit"));
    h.until(|a| !a.initialization.busy);
    assert!(h.app.tabs.is_empty(), "a bare clone is never opened as a tab");
    assert_eq!(
        h.app.errors.current(),
        Some(format!("{}\n\n{}", text("CloneBareSucceeded"), text("IdentityBareRepository")).as_str())
    );
    assert!(shovel_core::identity::bare_repository(&target));
    assert!(h.app.operations.failure_path().is_none(), "a bare clone is a successful run");
    assert!(h.app.operations.summary(&target).unwrap().contains(&text("CloneBareSucceeded")));
}
struct Release(PathBuf);
impl Drop for Release {
    fn drop(&mut self) {
        let _ = fs::write(&self.0, b"finish");
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn clone_finishes_after_tab_closure_and_opens_history_with_native_hook_result() {
    let mut h = Harness::new();
    let source = source(&h);
    h.app.open(source.clone(), &h.ctx);
    h.until(|a| !a.tabs[0].loading);
    let hooks = h.temp.path().join("hooks");
    fs::create_dir(&hooks).unwrap();
    let release = Release(h.temp.path().join("release"));
    let quoted = release
        .0
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', "'\\''");
    fs::write(hooks.join("post-checkout"), format!("#!/bin/sh\nprintf 'ran\\n' > hook-ran\nwhile ! test -e '{quoted}'; do sleep 0.1; done\nprintf '%1049000s\\n' 'done'\n")).unwrap();
    configure(&h, "core.hooksPath", hooks.to_str().unwrap());
    let target = h.temp.path().join("clone");
    options(&mut h, source.to_str().unwrap(), &target);
    h.click(&text("CloneSubmit"));
    h.until(|_| target.join("hook-ran").exists());
    assert!(h.app.scheduler.has_accepted_work());
    h.app.close(&h.ctx);
    assert!(!h.app.closing);
    assert_eq!(h.app.notice, Some(text("AppCommandRunningClose")));
    h.app.close_tab(h.app.tabs[0].id, &h.ctx);
    assert!(h.app.tabs.is_empty());
    assert!(h.app.initialization.busy);
    drop(release);
    h.until(|a| !a.initialization.busy && a.tabs.first().is_some_and(|t| !t.loading));
    assert_eq!(h.app.tabs[h.app.selected].path, target);
    assert_eq!(
        h.app.tabs[h.app.selected].rows.as_ref().unwrap().index.subject(0),
        "base"
    );
    assert_eq!(fs::read(target.join("file.txt")).unwrap(), b"base\n");
    assert_eq!(fs::read(target.join("hook-ran")).unwrap(), b"ran\n");
    assert!(
        h.app
            .operations
            .summary(&target)
            .unwrap()
            .contains(&text("CloneSucceededOutputLimit"))
    );
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn clone_native_failure_opens_partial_repository_and_retains_actual_error() {
    let mut h = Harness::new();
    let source = source(&h);
    let hooks = h.temp.path().join("hooks");
    fs::create_dir(&hooks).unwrap();
    fs::write(
        hooks.join("post-checkout"),
        b"#!/bin/sh\nprintf 'ran\\n' > hook-ran\nexit 1\n",
    )
    .unwrap();
    configure(&h, "core.hooksPath", hooks.to_str().unwrap());
    let target = h.temp.path().join("partial");
    options(&mut h, source.to_str().unwrap(), &target);
    h.click(&text("CloneSubmit"));
    h.until(|a| !a.initialization.busy && a.tabs.first().is_some_and(|t| !t.loading));
    assert_eq!(h.app.tabs[h.app.selected].path, target);
    // Said once, by the failure dialog.
    assert!(!h.app.errors.is_open());
    assert_eq!(h.app.operations.failure_path(), Some(target.as_path()));
    assert!(
        h.app
            .operations
            .summary(&target)
            .unwrap()
            .contains(&text("CloneIncomplete"))
    );
    assert_eq!(fs::read(target.join("hook-ran")).unwrap(), b"ran\n");
    assert_eq!(fs::read(target.join("file.txt")).unwrap(), b"base\n");
}

struct HttpChallenge {
    address: std::net::SocketAddr,
    stop: Arc<std::sync::atomic::AtomicBool>,
    authenticated: Arc<std::sync::atomic::AtomicUsize>,
    worker: Option<thread::JoinHandle<()>>,
}
impl HttpChallenge {
    fn new() -> Self {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let authenticated = Arc::new(AtomicUsize::new(0));
        let stopped = stop.clone();
        let count = authenticated.clone();
        let worker = thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(stream) => stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => return,
                };
                // Winsock accepts inherit the listening socket's nonblocking mode.
                // An early WouldBlock is not a complete unauthenticated request.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                let mut bytes = [0; 1024];
                while request.len() < 16384 && !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&bytes[..n]),
                    }
                }
                if !request.ends_with(b"\r\n\r\n") {
                    continue;
                }
                let has_auth = String::from_utf8_lossy(&request)
                    .to_ascii_lowercase()
                    .contains("\r\nauthorization: basic ");
                let response = if has_auth {
                    count.fetch_add(1, Ordering::AcqRel);
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .as_slice()
                } else {
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()
                };
                // Synthetic credential bytes remain transient and are never logged.
                let _ = stream.write_all(response);
            }
        });
        Self {
            address,
            stop,
            authenticated,
            worker: Some(worker),
        }
    }
}
impl Drop for HttpChallenge {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn native_clone_uses_rust_authentication_ui_and_decline_does_not_cancel_the_process() {
    for decline in [false, true] {
        let server = HttpChallenge::new();
        let mut h = Harness::new();
        let target = h.temp.path().join("authenticated");
        options(
            &mut h,
            &format!("http://{}/fixture.git", server.address),
            &target,
        );
        h.click(&text("CloneSubmit"));
        h.until(|a| a.operations.modal_open());
        assert!(h.app.scheduler.has_accepted_work());
        h.app.close(&h.ctx);
        assert!(!h.app.closing);
        if decline {
            h.click(&text("RustAuthDecline"));
        } else {
            for reply in ["fixture-user", "fixture-password"] {
                h.until(|a| a.operations.modal_open());
                let tree = h.tree(vec![egui::Event::Text(reply.into())]);
                let (id, field) = tree.nodes.iter()
                    .find(|(_, node)| node.role() == egui::Role::PasswordInput)
                    .expect("active response field");
                assert_eq!(tree.focus, *id, "typing must reach the active Git question");
                assert_eq!(field.value().unwrap_or_default().chars().count(), reply.len(), "the masked input must contain the whole synthetic reply");
                h.click(&text("AuthSubmit"));
            }
        }
        h.until(|a| !a.initialization.busy && !a.operations.modal_open());
        assert!(h.app.tabs.is_empty());
        assert!(!h.app.errors.is_open());
        assert!(h.app.operations.summary(&target).unwrap().contains(&text("CloneIncomplete")));
        assert_eq!(
            server
                .authenticated
                .load(std::sync::atomic::Ordering::Acquire)
                > 0,
            !decline
        );
        assert!(!h.app.initialization.output.contains("fixture-password"));
    }
}
