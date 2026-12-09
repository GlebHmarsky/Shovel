//! Local repository creation owns its worker independently of any visible tab.
use crate::{activity_output::OutputStream, commit::OwnedActivity, strings::text};
use eframe::egui;
use sha2::{Digest, Sha256};
use shovel_core::{
    cloning,
    git::Git,
    initialization::{self, Options},
    operation::Error,
    scheduler::{Lane, Outcome, Scheduler},
};
use std::{
    num::NonZeroU32,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

enum Event {
    Picked(Option<PathBuf>),
    Started,
    Output(Arc<OutputStream>),
    Completed(Box<Result<initialization::Completed, Error>>),
    Removed,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Initialize,
    Clone,
}
impl Kind {
    fn title(self) -> &'static str {
        if self == Self::Clone {
            "ActionTitleClone"
        } else {
            "ActionTitleInit"
        }
    }
}
enum Request {
    Initialize(Options),
    Clone(cloning::Options),
}
impl Request {
    fn directory(&self) -> &std::path::Path {
        match self {
            Self::Initialize(o) => &o.directory,
            Self::Clone(o) => &o.directory,
        }
    }
}
/// A fresh form, with the clone options collapsed and empty, opens every time.
/// Clone options are deliberately not remembered: a shallow, single-branch or
/// bare clone must never silently carry over into the next clone.
#[derive(Default)]
struct Form {
    source: String,
    directory: String,
    branch: String,
    options_open: bool,
    /// Shallow depth as typed; digits only, blank for full history.
    depth: String,
    single_branch: bool,
    recurse_submodules: bool,
    bare: bool,
}
impl Form {
    /// The blank depth is full history; anything else must be 1 or more.
    fn depth(&self) -> Result<Option<NonZeroU32>, ()> {
        let depth = self.depth.trim();
        if depth.is_empty() {
            Ok(None)
        } else {
            depth.parse().map(Some).map_err(|_| ())
        }
    }
    /// The request the Clone button submits, or `None` while it is invalid.
    fn clone_options(&self) -> Option<cloning::Options> {
        let options = cloning::Options {
            source: self.source.trim().into(),
            directory: self.directory.trim().into(),
            branch: self.branch.trim().into(),
            depth: self.depth().ok()?,
            single_branch: self.single_branch,
            recurse_submodules: self.recurse_submodules,
            bare: self.bare,
        };
        options.valid().then_some(options)
    }
}
/// The collapsed Options area of the Clone dialog, after the branch field.
/// Each control has a one-line explanation; impossible choices cannot be made.
fn clone_options(ui: &mut egui::Ui, form: &mut Form) {
    disclosure(ui, &mut form.options_open, &text("CloneOptions"));
    if !form.options_open {
        return;
    }
    ui.indent("clone-options", |ui| {
        ui.horizontal(|ui| {
            let depth_label = ui.label(text("CloneDepth"));
            let depth = crate::workspace_style::text_field(ui, egui::TextEdit::singleline(&mut form.depth).desired_width(90.))
                .labelled_by(depth_label.id);
            if depth.changed() {
                // Only a whole number can be typed; 0 is refused by `Form::depth`.
                form.depth.retain(|c| c.is_ascii_digit());
            }
        });
        ui.label(text("CloneDepthHelp"));
        crate::workspace_style::dialog_checkbox(
            ui,
            &mut form.single_branch,
            text("CloneSingleBranch"),
        );
        ui.label(text("CloneSingleBranchHelp"));
        ui.add_enabled_ui(!form.bare, |ui| {
            crate::workspace_style::dialog_checkbox(
                ui,
                &mut form.recurse_submodules,
                text("CloneRecursive"),
            )
        });
        ui.label(text("CloneRecursiveHelp"));
        if crate::workspace_style::dialog_checkbox(ui, &mut form.bare, text("CloneBare")).changed()
            && form.bare
        {
            // A bare clone has no working tree to check submodules out in.
            form.recurse_submodules = false;
        }
        ui.label(text("CloneBareHelp"));
    });
}
/// A verified bare clone: no worktree, so no tab, yet a successful run.
fn bare_cloned(result: &initialization::Completed) -> bool {
    result.succeeded && result.message == "CloneBareSucceeded"
}
/// The clone options header. It opens without animation, so the dialog never
/// slides (style guide), and reports its expanded state to screen readers.
/// Collapsed by default because `Form::default` starts it closed.
fn disclosure(ui: &mut egui::Ui, open: &mut bool, label: &str) -> egui::Response {
    let palette = crate::workspace_style::Palette::current(ui);
    let enabled = ui.is_enabled();
    let color = if enabled { palette.text } else { palette.disabled };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        color,
    );
    let (rect, mut response) = ui.allocate_exact_size(
        egui::vec2(galley.size().x + 26., ui.spacing().interact_size.y.max(26.)),
        egui::Sense::click(),
    );
    if response.clicked() {
        response.request_focus();
        *open = !*open;
        response.mark_changed();
    }
    // A button with an expanded state: the standard disclosure pattern.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let expanded = *open;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_expanded(expanded));
    let painter = ui.painter();
    let caret = if expanded {
        crate::workspace_style::icon::CARET_DOWN
    } else {
        crate::workspace_style::icon::CARET_RIGHT
    };
    crate::workspace_style::paint_icon(ui, egui::pos2(rect.left() + 9., rect.center().y), caret, 12., color);
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            f32::from(crate::workspace_style::radius::SMALL),
            egui::Stroke::new(1.5, palette.focus),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(
        egui::pos2(rect.left() + 20., rect.center().y - galley.size().y / 2.),
        galley,
        color,
    );
    response
}
pub struct Controller {
    kind: Kind,
    output: String,
    form: Option<Form>,
    pub busy: bool,
    pub picking: bool,
    pub summary: Option<String>,
    activity: Option<OwnedActivity>,
    path: PathBuf,
    request_id: u64,
    origin: Option<u64>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    picker: Arc<dyn Fn(rfd::FileDialog) -> Option<PathBuf> + Send + Sync>,
}
pub struct Completion {
    pub path: Option<PathBuf>,
    pub origin: Option<u64>,
    pub notice: Option<String>,
}
impl Default for Controller {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            kind: Kind::Initialize,
            output: String::new(),
            form: None,
            busy: false,
            picking: false,
            summary: None,
            activity: None,
            path: PathBuf::new(),
            request_id: 0,
            origin: None,
            sender,
            receiver,
            picker: Arc::new(rfd::FileDialog::pick_folder),
        }
    }
}
impl Controller {
    pub fn is_open(&self) -> bool {
        self.form.is_some() || self.picking
    }
    pub fn open(&mut self) {
        self.open_kind(Kind::Initialize);
    }
    pub fn open_clone(&mut self) {
        self.open_kind(Kind::Clone);
    }
    fn open_kind(&mut self, kind: Kind) {
        if !self.busy {
            self.kind = kind;
            self.form = Some(Form::default());
        }
    }
    pub fn take_activity(&mut self) -> Option<(PathBuf, OwnedActivity)> {
        self.activity.take().map(|a| (self.path.clone(), a))
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Completion> {
        let mut completed = None;
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Picked(path) => {
                    self.picking = false;
                    if let (Some(form), Some(path)) = (&mut self.form, path) {
                        form.directory = path.to_string_lossy().into_owned();
                    }
                }
                Event::Started => {
                    self.summary = Some(text(self.kind.title()));
                    self.activity = Some(OwnedActivity {
                        request: self.request(),
                        label: self.kind.title(),
                        status: text(self.kind.title()),
                        output: String::new(),
                        done: false,
                        failed: false,
                        reopen_commit: None,
                        inline: false,
                    });
                }
                Event::Output(stream) => {
                    self.output.push_str(&stream.take_pending());
                    self.activity = Some(OwnedActivity {
                        request: self.request(),
                        label: self.kind.title(),
                        status: text(self.kind.title()),
                        output: self.output.clone(),
                        done: false,
                        failed: false,
                        reopen_commit: None,
                        inline: false,
                    });
                }
                Event::Completed(result) => {
                    self.busy = false;
                    let (path, status, output, notice, failed) = match *result {
                        Ok(result) => {
                            let status = text(result.message);
                            if bare_cloned(&result) {
                                // No tab: say what a bare repository is, as
                                // opening one would, and keep the run a success.
                                let notice = format!(
                                    "{status}\n\n{}",
                                    text("IdentityBareRepository")
                                );
                                (None, status, result.output, Some(notice), false)
                            } else {
                                let notice = (!result.succeeded
                                    || result.repository.is_none())
                                .then(|| status.clone());
                                let failed = notice.is_some();
                                (
                                    result.repository.map(|r| r.worktree),
                                    status,
                                    result.output,
                                    notice,
                                    failed,
                                )
                            }
                        }
                        Err(error) => {
                            let output = if let Error::Git(shovel_core::git::Error::Command {
                                output,
                                ..
                            }) = &error
                            {
                                shovel_core::network::redact(output)
                            } else {
                                String::new()
                            };
                            let status = text(&error.code());
                            (None, status.clone(), output, Some(status), true)
                        }
                    };
                    // Streaming fallback contains only complete, redacted lines.
                    let output = if output.is_empty() {
                        &self.output
                    } else {
                        &output
                    };
                    self.summary = Some(status.clone());
                    if let Some(activity) = &mut self.activity {
                        activity.done = true;
                        activity.failed = failed;
                        activity.status = status;
                        activity.output = output.chars().take(32768).collect();
                    } else {
                        // The pending record may already have been forwarded to Activity.
                        self.activity = Some(OwnedActivity {
                            request: self.request(),
                            label: self.kind.title(),
                            status,
                            output: output.chars().take(32768).collect(),
                            done: true,
                            failed,
                            reopen_commit: None,
                            inline: false,
                        });
                    }
                    completed = Some(Completion {
                        path,
                        origin: self.origin,
                        notice,
                    });
                }
                Event::Removed => {
                    self.busy = false;
                    self.summary = Some(text("QueuedRequestCancelled"));
                    self.activity = Some(OwnedActivity {
                        request: self.request(),
                        label: self.kind.title(),
                        status: text("QueuedRequestCancelled"),
                        output: String::new(),
                        done: true,
                        failed: false,
                        reopen_commit: None,
                        inline: false,
                    });
                }
            }
        }
        if self.busy || self.picking {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        completed
    }
    fn request(&self) -> u64 {
        self.request_id
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        git: Option<&Arc<Git>>,
        scheduler: &Scheduler,
        origin: Option<u64>,
        operations: &crate::operations::Controller,
    ) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        let mut close = false;
        let mut create = false;
        let ready = if self.kind == Kind::Clone {
            form.clone_options().is_some()
        } else {
            initialization::destination(&PathBuf::from(&form.directory)).is_ok()
        };
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx,
            egui::Id::unique("initialize_repository"),
            &text(self.kind.title()),
            490.,
            !self.picking,
            !self.picking,
            |ui| {
                crate::workspace_style::dialog_body(ui, |ui| {
                    ui.label(text(if self.kind == Kind::Clone {
                        "ActionExplainClone"
                    } else {
                        "ActionExplainInit"
                    }));
                    ui.separator();
                    if self.kind == Kind::Clone {
                        let source_label = ui.label(text("CloneSource"));
                        let source = ui
                            .add_enabled_ui(!self.picking, |ui| {
                                crate::workspace_style::text_field(ui, egui::TextEdit::singleline(&mut form.source).desired_width(f32::INFINITY))
                            })
                            .inner
                            .labelled_by(source_label.id);
                        crate::workspace_style::dialog_initial_focus(ui, (), &[&source]);
                    }
                    let directory_label = ui.label(text(if self.kind == Kind::Clone {
                        "CloneDirectory"
                    } else {
                        "InitDirectory"
                    }));
                    ui.horizontal(|ui| {
                        let directory = ui
                            .add_enabled_ui(!self.picking, |ui| {
                                let width = (ui.available_width() - 93.).max(45.);
                                crate::workspace_style::text_field(ui, egui::TextEdit::singleline(&mut form.directory).desired_width(width))
                            })
                            .inner
                            .labelled_by(directory_label.id);
                        crate::workspace_style::dialog_initial_focus(ui, (), &[&directory]);
                        if ui
                            .add_enabled(!self.picking, egui::Button::new(text("InitBrowse")))
                            .clicked()
                        {
                            self.picking = true;
                            let picker = self.picker.clone();
                            let dialog = crate::file_picker::owned(
                                rfd::FileDialog::new().set_title(text("InitChooseFolder")),
                            );
                            let tx = self.sender.clone();
                            let ctx = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(Event::Picked(picker(dialog)));
                                ctx.request_repaint();
                            });
                        }
                    });
                    let branch_label = ui.label(text(if self.kind == Kind::Clone {
                        "CloneBranch"
                    } else {
                        "InitBranch"
                    }));
                    ui.add_enabled_ui(!self.picking, |ui| {
                        crate::workspace_style::text_field(ui, egui::TextEdit::singleline(&mut form.branch).desired_width(f32::INFINITY))
                    })
                    .inner
                    .labelled_by(branch_label.id);
                    if self.kind == Kind::Initialize {
                        ui.label(text("InitBranchHelp"));
                    } else {
                        clone_options(ui, &mut form);
                    }
                    ui.label(text(match (self.kind, ready) {
                        (Kind::Initialize, true) => "InitReady",
                        (Kind::Initialize, false) => "InitEnterDirectory",
                        (Kind::Clone, true) => "CloneReady",
                        (Kind::Clone, false) if form.depth().is_err() => "CloneDepthInvalid",
                        (Kind::Clone, false) => "CloneInvalid",
                    }));
                });
                crate::workspace_style::dialog_footer(ui, |ui| {
                    create = ui
                        .add_enabled(
                            ready && !self.picking && git.is_some(),
                            egui::Button::new(text(if self.kind == Kind::Clone {
                                "CloneSubmit"
                            } else {
                                "InitCreate"
                            })),
                        )
                        .clicked();
                    close = ui.button(text("ActionCancel")).clicked();
                });
            },
        );
        let request = match self.kind {
            Kind::Clone => form.clone_options().map(Request::Clone),
            Kind::Initialize => Some(Request::Initialize(Options {
                directory: form.directory.clone().into(),
                initial_branch: form.branch.clone(),
            })),
        };
        if create
            && let Some(git) = git
            && let Some(request) = request
        {
            self.submit(
                request,
                origin,
                git.clone(),
                scheduler,
                ctx,
                operations,
            );
        } else if !close && (!dismissed || self.picking) {
            self.form = Some(form);
        }
    }
    fn submit(
        &mut self,
        options: Request,
        origin: Option<u64>,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
        operations: &crate::operations::Controller,
    ) {
        if self.busy {
            return;
        }
        let target = initialization::destination(options.directory())
            .unwrap_or_else(|_| options.directory().to_path_buf());
        let owner = format!(
            "init:{:x}",
            Sha256::digest(shovel_core::case::path_key(&target).as_bytes())
        );
        let tx = self.sender.clone();
        let drop_ctx = ctx.clone();
        let (request, accepted) = scheduler.reserve(
            owner.clone(),
            owner,
            "init".into(),
            Lane::Exclusive,
            move |_| {
                let _ = tx.send(Event::Removed);
                drop_ctx.request_repaint();
            },
        );
        if !accepted {
            return;
        }
        self.output.clear();
        self.request_id = request;
        self.path = target;
        self.origin = origin;
        self.busy = true;
        self.summary = Some(text("OperationWaiting"));
        self.activity = Some(OwnedActivity {
            request,
            label: self.kind.title(),
            status: text("OperationWaiting"),
            output: String::new(),
            done: false,
            failed: false,
            reopen_commit: None,
            inline: false,
        });
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        let authentication = operations.external_authentication();
        let board = operations.progress.clone();
        scheduler.activate(request, move || {
            let _ = tx.send(Event::Started);
            ctx.request_repaint();
            let key = crate::header_status::Key::Request(request);
            let result = match options {
                Request::Initialize(options) => git.initialize_repository(&options),
                Request::Clone(options) => {
                    let sender = tx.clone();
                    let repaint = ctx.clone();
                    let stream = Arc::new(OutputStream::default()).callback(move |stream| {
                        let _ = sender.send(Event::Output(stream));
                        repaint.request_repaint();
                    });
                    // The header's bar reads Git's progress from the same pipe.
                    let progress = board.observe(key.clone(), &ctx, Some(stream));
                    authentication
                        .start(request, options.directory.clone(), "ActionTitleClone", &ctx)
                        .and_then(|auth| {
                            git.clone_repository(&options, Some(&auth), Some(progress))
                        })
                }
            };
            board.forget(&key);
            let outcome = if result
                .as_ref()
                .is_ok_and(|r| r.succeeded && r.repository.is_some() || bare_cloned(r))
            {
                Outcome::Succeeded
            } else {
                Outcome::Failed
            };
            let _ = tx.send(Event::Completed(Box::new(result)));
            ctx.request_repaint();
            outcome
        });
    }
}

#[cfg(test)]
#[path = "repository_init_tests.rs"]
mod tests;
