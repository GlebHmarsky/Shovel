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
    Tree(Target, Result<Tree, Error>),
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
    /// The last action's result or error. While an action is prepared this
    /// stays empty for [`crate::comparison::LOADING_DELAY`], so actions that
    /// open a window or a dialog at once never show a status.
    pub status: Option<String>,
    /// When the oldest action still being prepared was submitted.
    working_since: Option<std::time::Instant>,
    tree: Option<TreeWindow>,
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
            working_since: None,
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
        self.status = None;
        self.working_since.get_or_insert_with(std::time::Instant::now);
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
        crate::context_menu::show(&response, |ui| {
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
        use crate::context_menu::{danger_item, item, separator, submenu};
        let mut command = None;
        let mut choose = |response: egui::Response, chosen: Command| {
            if response.clicked() {
                command = Some(chosen);
            }
        };
        // Order: open and inspect, save and copy, then Reset File last as the
        // destructive action (it replaces the working file after a review).
        let deleted = entry.code == 'D';
        if revision {
            choose(item(ui, text("HistoricalSeparate"), None, true), Command::Separate);
            choose(item(ui, text("HistoricalReveal"), None, true), Command::Reveal);
            separator(ui);
        }
        choose(
            item(ui, text("FileMenuOpen"), None, !deleted).on_disabled_hover_text(text("FileMenuDeleted")),
            Command::Open,
        );
        if !revision {
            submenu(ui, text("FileExternalDiff"), true, |ui| {
                choose(item(ui, text("HistoricalDiffPrevious"), None, true), Command::Diff(false));
                choose(item(ui, text("HistoricalDiffWorking"), None, true), Command::Diff(true));
            });
        }
        choose(item(ui, text("FileMenuExplorer"), None, true), Command::Explorer);
        if !revision {
            separator(ui);
            choose(item(ui, text("FileBlameMenu"), None, !deleted), Command::Blame);
            choose(item(ui, text("FileHistoryMenu"), None, true), Command::History);
            choose(item(ui, text("HistoricalTree"), None, true), Command::Tree);
        }
        separator(ui);
        choose(item(ui, text("HistoricalSave"), None, !deleted), Command::Save);
        if revision {
            if item(ui, text("HistoryCopySha"), None, true).clicked() {
                ui.ctx().copy_text(commit.hash.clone());
            }
            if item(ui, text("HistoryCopyInfo"), None, true).clicked() {
                ui.ctx().copy_text(format!(
                    "{}\n{} <{}>\n{}\n\n{}",
                    commit.hash, commit.author, commit.email, commit.committed, commit.message
                ));
            }
        } else {
            if item(ui, text("FileMenuCopy"), None, true).clicked() {
                ui.ctx().copy_text(entry.path.clone());
            }
            if item(ui, text("FileMenuCopyFull"), None, true).clicked() {
                ui.ctx().copy_text(
                    target
                        .repository
                        .worktree
                        .join(&entry.path)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        separator(ui);
        if revision {
            choose(danger_item(ui, text("HistoricalRestoreAt"), None, true), Command::Restore(false));
        } else {
            submenu(ui, text("HistoricalRestore"), true, |ui| {
                choose(danger_item(ui, text("HistoricalStateAt"), None, true), Command::Restore(false));
                choose(danger_item(ui, text("HistoricalStateBefore"), None, true), Command::Restore(true));
            });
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
                let result = git.historical_tree(&source, &Cancellation::default()).map(Tree::new);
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
            if self.busy == 0 {
                self.working_since = None;
            }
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
                Event::Tree(target, Ok(tree)) => {
                    self.tree = Some(TreeWindow { target, tree, open: true, focus: None });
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
        if self.status.is_none() && crate::comparison::waited(ctx, self.working_since) {
            self.status = Some(text("HistoricalWorking"));
        }
        let owner = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
        for inspector in &mut self.windows {
            inspector.read_workers = workers.clone();
            inspector.configure(self.scheduler.clone(), self.reveal_sender.clone());
            inspector.show(ctx, owner, enabled && self.review.is_none());
        }
        self.windows.retain(|w| w.open);
        if let Some(window) = &mut self.tree {
            let mut next = None;
            let id = egui::ViewportId::from_hash_of((
                "historical_tree",
                &window.target.repository.worktree,
                &window.target.commit,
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
                        window.open = false;
                    }
                    ui.label(window.target.commit.as_deref().unwrap_or_default());
                    ui.label(&window.target.path);
                    egui::ScrollArea::both().show(ui, |ui| window.rows(ui, &mut next));
                },
            );
            if let Some((path, open_file)) = next {
                let source = Target { path: path.clone(), ..window.target.clone() };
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
        if self.tree.as_ref().is_some_and(|window| !window.open) {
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
                        workspace_style::dialog_confirm_focus(ui, (), &accept, &cancel);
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
                    // The workspace runs the restore and shows its progress and result.
                    let _ = tx.send(crate::Event::RestoreHistorical(Box::new(review)));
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

/// A commit's whole tree, grouped into folders once by the worker that read it: a tree can
/// hold 100,000 entries, too many to group again on every frame.
struct Tree {
    entries: Vec<TreeEntry>,
    root: Folder,
}
/// A folder of a [`Tree`]: its files as indices into the entries, in ls-tree order, then its
/// subfolders by name.
struct Folder {
    name: String,
    /// The folder's path with a trailing slash; "" for the root.
    path: String,
    files: Vec<usize>,
    folders: Vec<Folder>,
}
impl Tree {
    fn new(entries: Vec<TreeEntry>) -> Self {
        #[derive(Default)]
        struct Node {
            files: Vec<usize>,
            folders: std::collections::BTreeMap<String, Node>,
        }
        fn finish(node: Node, name: String, path: String) -> Folder {
            let folders = node
                .folders
                .into_iter()
                .map(|(child, node)| {
                    let nested = format!("{path}{child}/");
                    finish(node, child, nested)
                })
                .collect();
            Folder { name, path, files: node.files, folders }
        }
        let mut root = Node::default();
        for (index, entry) in entries.iter().enumerate() {
            let (mut node, mut rest) = (&mut root, entry.path.as_str());
            while let Some((folder, tail)) = rest.split_once('/') {
                if !node.folders.contains_key(folder) {
                    node.folders.insert(folder.to_owned(), Node::default());
                }
                node = node.folders.get_mut(folder).expect("inserted above");
                rest = tail;
            }
            node.files.push(index);
        }
        Self { root: finish(root, String::new(), String::new()), entries }
    }
}

/// The historical files window's state.
struct TreeWindow {
    target: Target,
    tree: Tree,
    open: bool,
    /// The focused file row (its folder's path, index and widget), drawn with its neighbors
    /// even out of view, so it keeps focus and Tab moves from it as when every row was drawn.
    focus: Option<(String, usize, egui::Id)>,
}
impl TreeWindow {
    /// The folders and files, the chosen file's folders open; `next` gets the file to open
    /// (`true`) or to show the history of.
    fn rows(&mut self, ui: &mut egui::Ui, next: &mut Option<(String, bool)>) {
        if self.focus.as_ref().is_some_and(|(_, _, id)| ui.memory(|memory| memory.focused()) != Some(*id)) {
            self.focus = None;
        }
        let mut rows = Rows {
            entries: &self.tree.entries,
            selected: &self.target.path,
            focus: &mut self.focus,
            next,
        };
        rows.folder(ui, &self.tree.root);
    }
}
struct Rows<'a> {
    entries: &'a [TreeEntry],
    selected: &'a str,
    focus: &'a mut Option<(String, usize, egui::Id)>,
    next: &'a mut Option<(String, bool)>,
}
impl Rows<'_> {
    fn folder(&mut self, ui: &mut egui::Ui, folder: &Folder) {
        self.files(ui, folder);
        for child in &folder.folders {
            crate::workspace_style::collapsing_header(child.name.as_str())
                .id_salt(&child.path)
                .default_open(self.selected.starts_with(&child.path))
                .show(ui, |ui| self.folder(ui, child));
        }
    }
    /// The folder's files. Only the rows in view are drawn, as a folder can hold tens of
    /// thousands: the others become empty space of their height, and their widget ids are
    /// skipped so every row keeps the id it has when all are drawn. The first row is always
    /// drawn, as every row is one line of the same font and shares its height.
    fn files(&mut self, ui: &mut egui::Ui, folder: &Folder) {
        let count = folder.files.len();
        if count == 0 {
            return;
        }
        let stride = self.file(ui, folder, 0).height() + ui.spacing().item_spacing.y;
        let kept = self
            .focus
            .as_ref()
            .filter(|(path, ..)| *path == folder.path)
            .map(|(_, row, _)| row.saturating_sub(1)..row + 2);
        let mut index = 1;
        while index < count {
            // The next row to draw: the first in view, or the focused one or a neighbor.
            let (top, clip) = (ui.cursor().top(), ui.clip_rect());
            // Rows from this one to `y`, whole or begun (the clip may be unbounded).
            let rows = |y: f32, round: fn(f32) -> f32| index.saturating_add(round((y - top) / stride).max(0.) as usize).min(count);
            let visible = rows(clip.top(), f32::floor)..rows(clip.bottom(), f32::ceil);
            let from = |range: std::ops::Range<usize>| Some(range.start.max(index)).filter(|row| *row < range.end);
            let shown = [Some(visible), kept.clone()].into_iter().flatten().filter_map(from).min().unwrap_or(count).min(count);
            if shown > index {
                let skipped = shown - index;
                ui.skip_ahead_auto_ids(skipped - 1);
                ui.allocate_space(egui::vec2(0., skipped as f32 * stride - ui.spacing().item_spacing.y));
                index = shown;
            }
            if index < count {
                self.file(ui, folder, index);
                index += 1;
            }
        }
    }
    /// One file row; a focused one is remembered so it is drawn while out of view.
    fn file(&mut self, ui: &mut egui::Ui, folder: &Folder, index: usize) -> egui::Rect {
        let response = self.file_row(ui, folder, index);
        if response.has_focus() && self.focus.as_ref().is_none_or(|(_, _, id)| *id != response.id) {
            *self.focus = Some((folder.path.clone(), index, response.id));
        }
        response.rect
    }
    fn file_row(&mut self, ui: &mut egui::Ui, folder: &Folder, index: usize) -> egui::Response {
        let entry = &self.entries[folder.files[index]];
        let relative = entry.path.strip_prefix(folder.path.as_str()).unwrap_or(&entry.path);
        let response = ui.selectable_label(entry.path == self.selected, relative).on_hover_text(&entry.path);
        let file = matches!(entry.mode.as_str(), "100644" | "100755");
        // Open is what a double click does, so it comes first.
        crate::context_menu::show(&response, |ui| {
            if crate::context_menu::item(ui, text("HistoricalOpen"), None, file).clicked() {
                *self.next = Some((entry.path.clone(), true));
            }
            if crate::context_menu::item(ui, text("FileHistoryMenu"), None, true).clicked() {
                *self.next = Some((entry.path.clone(), false));
            }
        });
        if response.double_clicked() && file {
            *self.next = Some((entry.path.clone(), true));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A target in a repository that is never read: `path` at a made-up commit.
    fn fixture_target(path: &str) -> Target {
        let root = "C:/fixture";
        let snapshot: Snapshot = serde_json::from_value(serde_json::json!({
            "identity": {"root": root, "git": root, "common": root, "fingerprint": "fixture"},
            "worktree": root, "git_directory": root, "common_directory": root,
            "branch": null, "head": null, "upstream": null, "remotes": [], "operations": [],
            "shallow": false, "fingerprint": "fixture", "references": [],
        }))
        .unwrap();
        Target { repository: snapshot, commit: Some("a".repeat(40)), path: path.into() }
    }

    /// Actions that open a window or a dialog usually do so at once: no
    /// "Preparing file action…" line comes and goes for them. One that lasts
    /// is named after the loading delay, and its result replaces the name.
    #[test]
    fn a_file_action_names_its_preparation_only_once_it_lasts() {
        let target = fixture_target("a.txt");
        let mut actions = Actions::new(Arc::new(crate::history_view::tests::discovered_git()));
        let ctx = egui::Context::default();
        let workers = crate::read_workers::Workers::default();
        let (finish, finished) = mpsc::channel::<()>();
        actions.submit(&ctx, &target, Lane::Read, move || {
            let _ = finished.recv_timeout(Duration::from_secs(20));
            Event::Done(Ok("Saved".into()))
        });
        actions.show(&ctx, true, &workers);
        assert_eq!(actions.status, None, "nothing before the delay");
        actions.working_since = Some(Instant::now() - Duration::from_millis(400));
        actions.show(&ctx, true, &workers);
        assert_eq!(actions.status, Some(text("HistoricalWorking")));
        finish.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while actions.busy > 0 {
            actions.show(&ctx, true, &workers);
            assert!(Instant::now() < deadline, "the action did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((actions.status.as_deref(), actions.working_since), (Some("Saved"), None));
    }

    /// A large folder draws only its rows in view, each in the place and with the widget id it
    /// has when every row is drawn; a focused row keeps focus out of view, and Tab moves on to
    /// the next file.
    #[test]
    fn a_large_folder_draws_only_its_rows_in_view_in_their_usual_places() {
        let file = |path: String| TreeEntry { path, mode: "100644".into() };
        let mut entries = (0..300).map(|n| file(format!("dir/f{n:03}.txt"))).collect::<Vec<_>>();
        entries.extend((0..300).map(|n| file(format!("r{n:03}.txt"))));
        entries.push(file("zz/last.txt".into()));
        let mut window = TreeWindow { target: fixture_target("dir/f150.txt"), tree: Tree::new(entries), open: true, focus: None };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        // The rows in the accessibility tree by label, with their widget ids and places, and the
        // content height; `all` draws every row, as if each were in view.
        let frame = |window: &mut TreeWindow, offset: f32, all: bool, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 300.))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut height = 0.;
            let out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let scroll = egui::ScrollArea::both().vertical_scroll_offset(offset).show(ui, |ui| {
                        if all {
                            ui.set_clip_rect(egui::Rect::EVERYTHING);
                        }
                        window.rows(ui, &mut None);
                    });
                    height = scroll.content_size.y;
                });
            });
            let rows = out.platform_output.accesskit_update.as_ref().unwrap().nodes.iter().filter_map(|(id, node)| {
                let bounds = node.bounds()?;
                Some((node.label()?.to_owned(), (*id, [bounds.x0, bounds.y0, bounds.x1, bounds.y1])))
            });
            let rows = rows.collect::<std::collections::HashMap<_, _>>();
            out.drop_without_applying_deltas();
            (rows, height)
        };
        // Down in "dir", past the 300 files at the top and above the "zz" folder.
        let offset = 7000.;
        frame(&mut window, offset, false, vec![]);
        let (every, full) = frame(&mut window, offset, true, vec![]);
        let (shown, height) = frame(&mut window, offset, false, vec![]);
        assert_eq!(height, full, "rows out of view keep their height");
        assert!(every.len() > 600 && (5..40).contains(&shown.len()), "{} of {} rows drawn", shown.len(), every.len());
        assert!(shown.keys().any(|label| label.starts_with('f')), "{shown:?}");
        for (label, row) in &shown {
            assert_eq!(Some(row), every.get(label), "{label} keeps its id and place");
        }
        // A screen reader focuses the first file in view (the folder's first file is drawn
        // too, out of view, for its height).
        let focused = || ctx.memory(|memory| memory.focused()).map(|id| id.accesskit_id());
        let first = shown.keys().filter(|label| label.starts_with('f') && *label != "f000.txt").min().unwrap().clone();
        let request = egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Focus,
            target_node: shown[&first].0,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        };
        frame(&mut window, offset, false, vec![egui::Event::AccessKitActionRequest(request)]);
        frame(&mut window, offset, false, vec![]);
        assert_eq!(focused(), Some(shown[&first].0), "{first} has focus");
        frame(&mut window, 0., false, vec![]);
        frame(&mut window, 0., false, vec![]);
        assert_eq!(focused(), Some(shown[&first].0), "focus stays on a row scrolled out of view");
        let tab = |pressed| egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(&mut window, 0., false, vec![tab(true)]);
        frame(&mut window, 0., false, vec![tab(false)]);
        let after = format!("f{:03}.txt", first[1..4].parse::<usize>().unwrap() + 1);
        assert_eq!(focused(), Some(every[&after].0), "Tab moves on to {after}");
    }

    /// Times frames of the historical files window over about 100,000 entries while the
    /// pointer moves over its rows, as hovering repaints them: once with the chosen file in a
    /// folder of 20,000 files and once in a folder of 100. Prints the numbers (`--nocapture`);
    /// compare them between releases on one machine.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn frame_time_over_a_large_tree() {
        let file = |path: String| TreeEntry { path, mode: "100644".into() };
        let mut entries = (0..50).map(|n| file(format!("notes{n:02}.md"))).collect::<Vec<_>>();
        entries.extend((0..20_000).map(|n| file(format!("assets/icons/icon{n:05}.png"))));
        for module in 0..40 {
            for part in 0..20 {
                entries.extend((0..100).map(|item| file(format!("src/m{module:02}/s{part:02}/item{item:03}.rs"))));
            }
        }
        // ls-tree lists paths in order.
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let size = egui::vec2(1600., 1000.);
        let workers = crate::read_workers::Workers::default();
        let mut report = vec![];
        for (folder, path) in [("20,000", "assets/icons/icon10000.png"), ("100", "src/m07/s12/item042.rs")] {
            let ctx = egui::Context::default();
            crate::workspace_style::install_windows_font(&ctx);
            crate::workspace_style::apply(&ctx, false);
            let mut actions = Actions::new(Arc::new(crate::history_view::tests::discovered_git()));
            // The worker that reads the tree groups it.
            let began = Instant::now();
            let tree = Tree::new(entries.clone());
            let grouped = began.elapsed();
            actions.sender.send(Event::Tree(fixture_target(path), Ok(tree))).unwrap();
            let mut frames = crate::frame_probe::FrameTimes::default();
            let mut first = Duration::ZERO;
            for frame in 0..260 {
                let pointer = egui::pos2(120. + (frame % 5) as f32 * 40., 120. + (frame * 37 % 520) as f32);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    focused: true,
                    ..Default::default()
                };
                let took = frames.run(&ctx, input, |ui| actions.show(ui.ctx(), true, &workers));
                if frame == 0 {
                    first = took;
                }
                if frame == 59 {
                    frames.clear();
                }
            }
            assert!(actions.tree.is_some(), "the window stayed open");
            assert!(frames.shapes > 50, "the window was painted: {} shapes", frames.shapes);
            report.push(format!(
                "TREE-FRAME-TIME {} entries, chosen file in a folder of {folder}, 1600x1000 pt: grouped on the worker in {:.1} ms; first frame {:.1} ms; {}",
                entries.len(),
                grouped.as_secs_f64() * 1000.,
                first.as_secs_f64() * 1000.,
                frames.summary(2),
            ));
        }
        for line in report {
            println!("{line}");
        }
    }
}
