//! Historical file menus share immutable targets and repository-owned workers.
use crate::{file_history::Inspector, strings::text, workspace_style};
use eframe::egui;
use shovel_core::{
    git::{Commit, Git, Snapshot},
    historical::{Restore, Target, TreeEntry},
    operation::Error,
    process::{Cancellation, Lifetime},
    scheduler::{Lane, Outcome, Scheduler},
    working::{Change, Context},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};

enum Event {
    Done(Result<String, Error>),
    Review(Result<Restore, Error>),
    Inspect(Box<Result<(Context, Change, bool), Error>>),
    Tree(Target, Result<Vec<TreeEntry>, Error>),
}
#[derive(Clone, Copy)]
enum Command {
    Open,
    Explorer,
    Diff(bool),
    Restore(bool),
    Blame,
    History,
    Tree,
    Save,
    Separate,
    Reveal,
}
#[derive(Clone)]
struct MenuScope {
    snapshot: Snapshot,
    commit: Commit,
    entry: Change,
    parent: Option<String>,
    revision: bool,
}
pub struct Actions {
    menu_scope: Option<MenuScope>,
    pub snapshot: Option<Snapshot>,
    pub scheduler: Scheduler,
    pub reveal_sender: Option<Sender<crate::Event>>,
    git: Arc<Git>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    pub windows: Vec<Inspector>,
    review: Option<Restore>,
    pub busy: usize,
    pub status: Option<String>,
    tree: Option<(Target, Vec<TreeEntry>, bool)>,
    workers: crate::read_workers::Workers,
}
impl Actions {
    pub fn new(git: Arc<Git>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            menu_scope: None,
            git,
            sender,
            receiver,
            snapshot: None,
            scheduler: Scheduler::default(),
            reveal_sender: None,
            windows: vec![],
            review: None,
            busy: 0,
            status: None,
            tree: None,
            workers: Default::default(),
        }
    }
    pub fn modal(&self) -> bool {
        self.review.is_some()
    }
    pub fn configure(
        &mut self,
        snapshot: Snapshot,
        scheduler: Scheduler,
        sender: Option<Sender<crate::Event>>,
    ) {
        self.snapshot = Some(snapshot);
        self.scheduler = scheduler;
        self.reveal_sender = sender;
    }
    fn submit(
        &mut self,
        ctx: &egui::Context,
        target: &Target,
        lane: Lane,
        job: impl FnOnce() -> Event + Send + 'static,
    ) {
        let tx = self.sender.clone();
        let failed = tx.clone();
        let repaint = ctx.clone();
        let failed_ctx = ctx.clone();
        self.busy += 1;
        self.status = Some(text("HistoricalWorking"));
        self.scheduler.submit(
            target.repository.identity.fingerprint.clone(),
            shovel_core::case::path_key(&target.repository.common_directory),
            format!("historical-file:{}", uuid::Uuid::new_v4()),
            lane,
            move || {
                let event = job();
                let success = !matches!(
                    &event,
                    Event::Done(Err(_)) | Event::Review(Err(_)) | Event::Tree(_, Err(_))
                ) && !matches!(&event, Event::Inspect(r) if r.is_err());
                let _ = tx.send(event);
                repaint.request_repaint();
                if success {
                    Outcome::Succeeded
                } else {
                    Outcome::Failed
                }
            },
            move |_| {
                let _ = failed.send(Event::Done(Err(Error::Code("ActionWorkerFailed"))));
                failed_ctx.request_repaint();
            },
        );
    }
    pub fn target(
        &self,
        commit: &Commit,
        entry: &Change,
        parent: Option<&str>,
        before: bool,
    ) -> Option<Target> {
        Some(Target {
            repository: self.snapshot.clone()?,
            commit: if before {
                parent.map(str::to_owned)
            } else {
                Some(commit.hash.clone())
            },
            path: if before {
                entry.original.clone().unwrap_or_else(|| entry.path.clone())
            } else {
                entry.path.clone()
            },
        })
    }
    pub fn menu_response(
        &mut self,
        response: egui::Response,
        commit: &Commit,
        entry: &Change,
        parent: Option<&str>,
        revision: bool,
    ) {
        if (response.secondary_clicked() || self.menu_scope.is_none())
            && let Some(snapshot) = &self.snapshot
        {
            self.menu_scope = Some(MenuScope {
                snapshot: snapshot.clone(),
                commit: commit.clone(),
                entry: entry.clone(),
                parent: parent.map(str::to_owned),
                revision,
            });
        }
        response.context_menu(|ui| {
            if let Some(scope) = self.menu_scope.clone() {
                let current = self.snapshot.replace(scope.snapshot);
                self.menu(
                    ui,
                    &scope.commit,
                    &scope.entry,
                    scope.parent.as_deref(),
                    scope.revision,
                );
                self.snapshot = current;
            }
        });
    }
    fn menu(
        &mut self,
        ui: &mut egui::Ui,
        commit: &Commit,
        entry: &Change,
        parent: Option<&str>,
        revision: bool,
    ) {
        let Some(target) = self.target(commit, entry, parent, false) else {
            return;
        };
        let before = self.target(commit, entry, parent, true).unwrap();
        let mut command = None;
        if revision {
            if ui.button(text("HistoricalSeparate")).clicked() {
                command = Some(Command::Separate);
            }
            if ui.button(text("HistoricalReveal")).clicked() {
                command = Some(Command::Reveal);
            }
            ui.separator();
        }
        if ui
            .add_enabled(entry.code != 'D', egui::Button::new(text("FileMenuOpen")))
            .clicked()
        {
            command = Some(Command::Open);
        }
        if !revision {
            crate::workspace_style::submenu(ui, text("FileExternalDiff"), |ui| {
                if ui.button(text("HistoricalDiffPrevious")).clicked() {
                    command = Some(Command::Diff(false));
                }
                if ui.button(text("HistoricalDiffWorking")).clicked() {
                    command = Some(Command::Diff(true));
                }
            });
        }
        if ui.button(text("FileMenuExplorer")).clicked() {
            command = Some(Command::Explorer);
        }
        ui.separator();
        if revision {
            if ui.button(text("HistoricalRestoreAt")).clicked() {
                command = Some(Command::Restore(false));
            }
        } else {
            crate::workspace_style::submenu(ui, text("HistoricalRestore"), |ui| {
                if ui.button(text("HistoricalStateAt")).clicked() {
                    command = Some(Command::Restore(false));
                }
                if ui.button(text("HistoricalStateBefore")).clicked() {
                    command = Some(Command::Restore(true));
                }
            });
            ui.separator();
            if ui
                .add_enabled(entry.code != 'D', egui::Button::new(text("FileBlameMenu")))
                .clicked()
            {
                command = Some(Command::Blame);
            }
            if ui.button(text("FileHistoryMenu")).clicked() {
                command = Some(Command::History);
            }
            if ui.button(text("HistoricalTree")).clicked() {
                command = Some(Command::Tree);
            }
        }
        ui.separator();
        if ui
            .add_enabled(entry.code != 'D', egui::Button::new(text("HistoricalSave")))
            .clicked()
        {
            command = Some(Command::Save);
        }
        ui.separator();
        if revision {
            if ui.button(text("HistoryCopySha")).clicked() {
                ui.ctx().copy_text(commit.hash.clone());
                ui.close();
            }
            if ui.button(text("HistoryCopyInfo")).clicked() {
                ui.ctx().copy_text(format!(
                    "{}\n{} <{}>\n{}\n\n{}",
                    commit.hash, commit.author, commit.email, commit.committed, commit.message
                ));
                ui.close();
            }
        } else {
            if ui.button(text("FileMenuCopy")).clicked() {
                ui.ctx().copy_text(entry.path.clone());
                ui.close();
            }
            if ui.button(text("FileMenuCopyFull")).clicked() {
                ui.ctx().copy_text(
                    target
                        .repository
                        .worktree
                        .join(&entry.path)
                        .to_string_lossy()
                        .into_owned(),
                );
                ui.close();
            }
        }
        if let Some(command) = command {
            ui.close();
            self.invoke(command, target, before, entry.clone(), ui.ctx());
        }
    }
    fn invoke(
        &mut self,
        command: Command,
        target: Target,
        before: Target,
        entry: Change,
        ctx: &egui::Context,
    ) {
        let git = self.git.clone();
        let tool_notify = self.reveal_sender.clone();
        let captured = target.clone();
        match command {
            Command::Reveal => {
                if let Some(tx) = &self.reveal_sender {
                    let _ = tx.send(crate::Event::RevealFile(
                        target.repository.worktree,
                        target.commit.unwrap_or_default(),
                    ));
                }
            }
            Command::Restore(old) => {
                let source = if old { before } else { target.clone() };
                self.submit(ctx, &captured, Lane::Read, move || {
                    Event::Review(git.review_historical_restore(source, entry.path))
                });
            }
            Command::History | Command::Blame | Command::Separate => {
                self.submit(ctx, &captured, Lane::Read, move || {
                    Event::Inspect(Box::new((|| {
                        let mut context = git
                            .working_copy(&target.repository.worktree, &Cancellation::default())?;
                        if context.repository.identity != target.repository.identity {
                            return Err(Error::Code("ActionIdentityChanged"));
                        }
                        context.repository.head = target.commit;
                        let mut entry = entry;
                        if entry.code == 'D' {
                            context.repository.head = before.commit;
                            entry.path = before.path;
                        }
                        entry.original = None;
                        context.entries = vec![entry.clone()];
                        Ok((context, entry, matches!(command, Command::Blame)))
                    })()))
                });
            }
            Command::Tree => self.submit(ctx, &captured, Lane::Read, move || {
                let source = if entry.code == 'D' { before } else { target };
                let result = git.historical_tree(&source, &Cancellation::default());
                Event::Tree(source, result)
            }),
            Command::Save => {
                let picker = crate::file_picker::owned(
                    rfd::FileDialog::new()
                        .set_title(text("HistoricalSave"))
                        .set_file_name(entry.path.rsplit('/').next().unwrap_or(&entry.path)),
                );
                self.submit(ctx, &captured, Lane::Read, move || {
                    Event::Done((|| {
                        let Some(destination) = picker.save_file() else {
                            return Ok(text("ActionResultCancelled"));
                        };
                        git.export_historical(&target, &destination)?;
                        Ok(destination.to_string_lossy().into_owned())
                    })())
                });
            }
            Command::Open => self.submit(ctx, &captured, Lane::Read, move || {
                Event::Done((|| {
                    let directory = std::env::temp_dir()
                        .join("ShovelRustHistorical")
                        .join(uuid::Uuid::new_v4().to_string());
                    std::fs::create_dir_all(&directory)?;
                    let path = directory.join(
                        PathBuf::from(&target.path)
                            .file_name()
                            .ok_or(Error::Code("CommitInvalidPath"))?,
                    );
                    git.export_historical(&target, &path)?;
                    let mut permissions = std::fs::metadata(&path)?.permissions();
                    permissions.set_readonly(true);
                    std::fs::set_permissions(&path, permissions)?;
                    crate::file_shell::launch(&crate::file_shell::Target {
                        path: path.clone(),
                        select_in_explorer: false,
                        missing_file_folder: false,
                    })
                    .map_err(Error::Code)?;
                    if let Some(tx) = tool_notify {
                        let _ = tx.send(crate::Event::ToolFinished(Ok(())));
                    }
                    Ok(path.to_string_lossy().into_owned())
                })())
            }),
            Command::Explorer => self.submit(ctx, &captured, Lane::Read, move || {
                Event::Done((|| {
                    let shell = crate::file_shell::prepare(&target.repository, &target.path, true)
                        .map_err(Error::Code)?;
                    crate::file_shell::launch(&shell).map_err(Error::Code)?;
                    Ok(text("HistoricalDone"))
                })())
            }),
            Command::Diff(working) => self.submit(ctx, &captured, Lane::Read, move || {
                Event::Done((|| {
                    if shovel_core::identity::read(&target.repository.worktree)?
                        != target.repository.identity
                    {
                        return Err(Error::Code("ActionIdentityChanged"));
                    }
                    let commit = target
                        .commit
                        .as_deref()
                        .ok_or(Error::Code("HistoricalAbsent"))?;
                    let mut args = vec![
                        "--literal-pathspecs".to_owned(),
                        "difftool".into(),
                        "--no-prompt".into(),
                    ];
                    let mut configured = None;
                    for key in ["diff.guitool", "diff.tool", "merge.guitool", "merge.tool"] {
                        let result = shovel_core::process::run(
                            &git.request(
                                &target.repository.worktree,
                                ["config", "--get", key],
                                Lifetime::AcceptedCommand,
                                65536,
                            ),
                            &Cancellation::default(),
                            None,
                        )?;
                        if result.command_succeeded() {
                            configured =
                                Some(String::from_utf8_lossy(&result.stdout).trim().to_owned());
                            break;
                        }
                        if result.exit_code != 1 {
                            return Err(Error::Code("ActionReadFailed"));
                        }
                    }
                    let configured = configured
                        .filter(|s| {
                            !s.is_empty() && !s.starts_with('-') && !s.chars().any(char::is_control)
                        })
                        .ok_or(Error::Code("FileDiffToolMissing"))?;
                    args.push(format!("--tool={configured}"));
                    if working {
                        args.push(commit.into());
                    } else {
                        let parent = if let Some(parent) = before.commit {
                            parent
                        } else {
                            let result = git.read(
                                &target.repository.worktree,
                                ["mktree"],
                                &Cancellation::default(),
                                1024,
                            )?;
                            String::from_utf8_lossy(&result.stdout).trim().to_owned()
                        };
                        args.push(parent);
                        args.push(commit.into());
                    }
                    args.extend(["--".into(), target.path]);
                    if let Some(original) = entry.original {
                        args.push(original);
                    }
                    let result = shovel_core::process::run(
                        &git.request(
                            &target.repository.worktree,
                            args,
                            Lifetime::AcceptedCommand,
                            1024 * 1024,
                        ),
                        &Cancellation::default(),
                        None,
                    )?;
                    if !result.command_succeeded() {
                        return Err(shovel_core::git::Error::Command {
                            outcome: result.outcome,
                            code: result.exit_code,
                            output: format!(
                                "{}\n{}",
                                String::from_utf8_lossy(&result.stdout),
                                String::from_utf8_lossy(&result.stderr)
                            ),
                        }
                        .into());
                    }
                    if let Some(tx) = tool_notify {
                        let _ = tx.send(crate::Event::ToolFinished(Ok(())));
                    }
                    Ok(text("HistoricalDone"))
                })())
            }),
        }
    }
    pub fn poll(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            self.busy = self.busy.saturating_sub(1);
            match event {
                Event::Review(Ok(review)) => {
                    self.review = Some(review);
                    self.status = None;
                }
                Event::Inspect(result) => match *result {
                    Ok((context, entry, blame)) => {
                        let mut inspector =
                            Inspector::new(Arc::new(context), entry, self.git.clone(), blame)
                                .with_read_workers(self.workers.clone());
                        inspector.configure(self.scheduler.clone(), self.reveal_sender.clone());
                        self.windows.push(inspector);
                        self.status = None;
                    }
                    Err(e) => self.status = Some(crate::operations::error_log(&e)),
                },
                Event::Tree(target, Ok(entries)) => {
                    self.tree = Some((target, entries, true));
                    self.status = None;
                }
                Event::Done(Ok(message)) => self.status = Some(message),
                Event::Done(Err(e)) | Event::Review(Err(e)) | Event::Tree(_, Err(e)) => {
                    self.status = Some(crate::operations::error_log(&e))
                }
            }
        }
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        enabled: bool,
        workers: &crate::read_workers::Workers,
    ) {
        self.workers = workers.clone();
        self.poll();
        let owner = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
        for inspector in &mut self.windows {
            inspector.read_workers = workers.clone();
            inspector.configure(self.scheduler.clone(), self.reveal_sender.clone());
            inspector.show(ctx, owner, enabled && self.review.is_none());
        }
        self.windows.retain(|w| w.open);
        if let Some((target, entries, open)) = &mut self.tree {
            let target = target.clone();
            let mut next = None;
            let id = egui::ViewportId::from_hash_of((
                "historical_tree",
                &target.repository.worktree,
                &target.commit,
            ));
            crate::native_windows::show(
                ctx,
                id,
                egui::ViewportBuilder::default()
                    .with_title(text("HistoricalTree"))
                    .with_inner_size([850., 650.]),
                owner,
                enabled,
                |ui, _| {
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        *open = false;
                    }
                    ui.label(target.commit.as_deref().unwrap_or_default());
                    ui.label(&target.path);
                    egui::ScrollArea::both().show(ui, |ui| {
                        tree_rows(
                            ui,
                            &entries.iter().collect::<Vec<_>>(),
                            "",
                            &target.path,
                            &mut next,
                        );
                    });
                },
            );
            if let Some((path, open_file)) = next {
                let mut source = target.clone();
                source.path = path.clone();
                let entry = Change {
                    group: shovel_core::working::Group::Unstaged,
                    path,
                    original: None,
                    code: 'M',
                    submodule: "N...".into(),
                    head_object: String::new(),
                    index_object: String::new(),
                    head_mode: "100644".into(),
                    index_mode: "100644".into(),
                    worktree_mode: "100644".into(),
                };
                self.invoke(
                    if open_file {
                        Command::Open
                    } else {
                        Command::History
                    },
                    source.clone(),
                    source,
                    entry,
                    ctx,
                );
            }
        }
        if self.tree.as_ref().is_some_and(|(_, _, open)| !open) {
            self.tree = None;
        }
        if let Some(review) = self.review.clone() {
            let ((accept, cancel), close) = workspace_style::show_dialog(
                ctx,
                egui::Id::unique(("historical_restore", &review.destination)),
                &text("HistoricalRestore"),
                540.,
                enabled,
                true,
                |ui| {
                    ui.label(crate::strings::format(
                        "HistoricalRestoreQuestion",
                        &[&review.destination],
                    ));
                    ui.monospace(review.source.commit.as_deref().unwrap_or("∅"));
                    ui.label(text("HistoricalRestoreEffect"));
                    workspace_style::dialog_footer(ui, |ui| {
                        let accept = ui.button(text("HistoricalRestoreButton"));
                        let cancel = ui.button(text("ActionCancel"));
                        // Restoring overwrites the working file: start on Cancel.
                        workspace_style::dialog_initial_focus(ui, (), &[&cancel]);
                        (accept.clicked(), cancel.clicked())
                    })
                },
            );
            if close || cancel {
                self.review = None;
            }
            if accept {
                let captured = review.source.clone();
                let git = self.git.clone();
                self.review = None;
                if let Some(tx) = &self.reveal_sender {
                    let _ = tx.send(crate::Event::RestoreHistorical(Box::new(review)));
                    self.status = Some(text("HistoricalWorking"));
                } else {
                    self.submit(ctx, &captured, Lane::Exclusive, move || {
                        Event::Done(
                            git.restore_historical(&review)
                                .map(|()| text("HistoricalDone")),
                        )
                    });
                }
            }
        }
    }
}

fn tree_rows(
    ui: &mut egui::Ui,
    entries: &[&TreeEntry],
    prefix: &str,
    selected: &str,
    next: &mut Option<(String, bool)>,
) {
    let mut folders = std::collections::BTreeMap::<String, Vec<&TreeEntry>>::new();
    for entry in entries {
        let relative = entry.path.strip_prefix(prefix).unwrap_or(&entry.path);
        if let Some((folder, _)) = relative.split_once('/') {
            folders.entry(folder.into()).or_default().push(entry);
        } else {
            let response = ui
                .selectable_label(entry.path == selected, relative)
                .on_hover_text(format!("{}\n{}", entry.path, entry.mode));
            response.context_menu(|ui| {
                if ui.button(text("FileHistoryMenu")).clicked() {
                    *next = Some((entry.path.clone(), false));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        matches!(entry.mode.as_str(), "100644" | "100755"),
                        egui::Button::new(text("HistoricalOpen")),
                    )
                    .clicked()
                {
                    *next = Some((entry.path.clone(), true));
                    ui.close();
                }
            });
            if response.double_clicked() && matches!(entry.mode.as_str(), "100644" | "100755") {
                *next = Some((entry.path.clone(), true));
            }
        }
    }
    for (folder, children) in folders {
        let nested = format!("{prefix}{folder}/");
        crate::workspace_style::collapsing_header(folder)
            .id_salt(&nested)
            .default_open(selected.starts_with(&nested))
            .show(ui, |ui| tree_rows(ui, &children, &nested, selected, next));
    }
}
