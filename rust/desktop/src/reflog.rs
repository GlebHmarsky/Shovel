//! The Reflog window (Repository > Reflog…): what Git recorded for HEAD or one
//! branch, 200 entries per page, with commits no branch, remote branch or tag
//! reaches marked "Lost". A lost commit is recovered with a new branch at it or a
//! detached checkout; both run as accepted work with Activity entries.
use crate::{
    branches, comparison, operations,
    strings::{self, text},
    workspace_style::{self, Palette},
};
use eframe::egui;
use shovel_core::{
    git::{Commit, Git, Snapshot},
    operation,
    process::Cancellation,
    reflog::{Entry, PAGE, Page},
    repository_actions::Action,
    scheduler::Scheduler,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

const ROW_HEIGHT: f32 = 24.;

/// A page read with the repository state it was read against.
type Read = Result<(Snapshot, Page), String>;
struct Loaded(u64, Box<Read>);

/// The "Create Branch Here" form. It never changes HEAD, so it starts on its field.
struct CreateBranch {
    commit: Commit,
    name: String,
}

pub struct View {
    pub(super) read_workers: crate::read_workers::Workers,
    pub path: PathBuf,
    pub open: bool,
    snapshot: Snapshot,
    git: Arc<Git>,
    viewport: egui::ViewportId,
    pub(super) layout: crate::window_geometry::InspectorLayout,
    /// `HEAD` or `refs/heads/<name>`.
    reference: String,
    offset: usize,
    page: Option<Page>,
    selected: Option<usize>,
    status: String,
    failed: bool,
    reading: bool,
    refresh_needed: bool,
    generation: u64,
    cancel: Cancellation,
    sender: Sender<Loaded>,
    receiver: Receiver<Loaded>,
    pane: Option<comparison::Pane>,
    create: Option<CreateBranch>,
    /// The detached checkout review, the same one History uses.
    dialogs: branches::Dialogs,
    /// Accepted work was running at the last poll; the reflog reads again once it drains.
    work_seen: bool,
    /// The list's scroll offset and height, for keeping the selected row in view.
    scroll: (f32, f32),
    scroll_to: Option<f32>,
    /// One row's height with spacing, as last drawn.
    row_pitch: f32,
}

fn key(entry: &Entry) -> (&str, i64, &str) {
    (&entry.commit.hash, entry.date.timestamp(), &entry.message)
}

fn short(hash: &str) -> &str {
    hash.get(..8).unwrap_or(hash)
}

fn read(git: &Git, expected: &Snapshot, reference: &str, offset: usize, cancel: &Cancellation) -> Read {
    let fresh = git.inspect(&expected.worktree, cancel).map_err(crate::error_text)?;
    if fresh.identity != expected.identity {
        return Err(text("ActionIdentityChanged"));
    }
    // A deleted branch falls back to HEAD's reflog instead of failing.
    let reference = if reference == "HEAD" || fresh.references.iter().any(|r| r.name == reference) {
        reference
    } else {
        "HEAD"
    };
    let page = git
        .reflog(&fresh, reference, offset, cancel)
        .map_err(|error| match error {
            operation::Error::Git(error) => crate::error_text(error),
            other => text(&other.code()),
        })?;
    Ok((fresh, page))
}

impl View {
    pub fn new(snapshot: Snapshot, git: Arc<Git>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            read_workers: Default::default(),
            path: snapshot.worktree.clone(),
            open: true,
            snapshot,
            git,
            viewport: egui::ViewportId::from_hash_of(uuid::Uuid::new_v4()),
            layout: crate::window_geometry::InspectorLayout::new("ReflogWindow", egui::vec2(1200., 760.)),
            reference: "HEAD".into(),
            offset: 0,
            page: None,
            selected: None,
            status: text("ReflogLoading"),
            failed: false,
            reading: false,
            refresh_needed: true,
            generation: 0,
            cancel: Default::default(),
            sender,
            receiver,
            pane: None,
            create: None,
            dialogs: Default::default(),
            work_seen: false,
            scroll: (0., 0.),
            scroll_to: None,
            row_pitch: ROW_HEIGHT,
        }
    }

    pub fn with_read_workers(mut self, workers: crate::read_workers::Workers) -> Self {
        self.dialogs.read_workers = workers.clone();
        self.read_workers = workers;
        self
    }

    /// A review or form inside this window blocks the workspace behind it.
    pub fn confirming(&self) -> bool {
        self.open && (self.create.is_some() || self.dialogs.is_open())
    }

    pub fn native_modal_visible(&self, ctx: &egui::Context) -> bool {
        self.confirming() && !crate::native_windows::handle(ctx, self.viewport).is_null()
    }

    /// A page is shown and no read is running or due (screenshot scenes wait for it).
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.page.is_some() && !self.reading && !self.refresh_needed
    }
    pub fn can_retire(&self) -> bool {
        !self.open && !self.reading
    }

    pub fn activate(&mut self, snapshot: &Snapshot) {
        self.snapshot = snapshot.clone();
        self.open = true;
        self.refresh_needed = true;
    }

    pub fn observe(&mut self, snapshot: &Snapshot) {
        if self.open && self.snapshot.identity == snapshot.identity {
            self.snapshot = snapshot.clone();
        }
    }

    pub fn changed(&mut self) {
        self.refresh_needed = true;
    }

    fn entry(&self) -> Option<&Entry> {
        self.page.as_ref()?.entries.get(self.selected?)
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        self.cancel.cancel();
        self.cancel = Cancellation::default();
        self.generation += 1;
        self.reading = true;
        self.refresh_needed = false;
        self.status = text("ReflogLoading");
        let (git, expected, reference, offset, cancel, sender, ctx, generation) = (
            self.git.clone(),
            self.snapshot.clone(),
            self.reference.clone(),
            self.offset,
            self.cancel.clone(),
            self.sender.clone(),
            ctx.clone(),
            self.generation,
        );
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            let result = read(&git, &expected, &reference, offset, &cancel);
            let _ = sender.send(Loaded(generation, Box::new(result)));
            ctx.request_repaint();
        });
    }

    /// Shows the selected entry's commit in the details pane.
    fn show_selected(&mut self, ctx: &egui::Context) {
        let Some(commit) = self.entry().map(|entry| entry.commit.clone()) else {
            self.pane = None;
            return;
        };
        let pane = self.pane.get_or_insert_with(|| {
            comparison::Pane::new(self.path.clone(), self.git.clone())
                .with_read_workers(self.read_workers.clone())
        });
        pane.select(&commit, ctx);
    }

    fn range(page: &Page) -> String {
        if page.entries.is_empty() {
            return text("ReflogEmpty");
        }
        let first = (page.offset + 1).to_string();
        let last = (page.offset + page.entries.len()).to_string();
        let lost = page.entries.iter().filter(|e| !e.reachable).count();
        if lost == 0 {
            strings::format("ReflogRange", &[&first, &last])
        } else {
            strings::plural("ReflogRangeLost", lost as u64, &[&first, &last, &lost.to_string()])
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, scheduler: &Scheduler) {
        // Only work on this repository counts; the record list is read only while work runs.
        let busy = self.open
            && scheduler.has_accepted_work()
            && scheduler
                .active_records()
                .iter()
                .any(|record| record.repository == self.snapshot.identity.fingerprint);
        if self.work_seen && !busy {
            self.refresh_needed = true;
        }
        self.work_seen = busy;
        while let Ok(Loaded(generation, result)) = self.receiver.try_recv() {
            if !self.open || generation != self.generation {
                continue;
            }
            self.reading = false;
            match *result {
                Ok((snapshot, page)) => {
                    self.failed = false;
                    self.snapshot = snapshot;
                    if page.entries.is_empty() && page.offset > 0 {
                        // The reflog shrank below this page (expired or deleted entries).
                        self.offset = 0;
                        self.refresh_needed = true;
                        continue;
                    }
                    let same_list = self
                        .page
                        .as_ref()
                        .is_some_and(|old| old.reference == page.reference && old.offset == page.offset);
                    let kept = same_list
                        .then(|| self.entry().map(|e| (e.commit.hash.clone(), e.date.timestamp(), e.message.clone())))
                        .flatten();
                    self.selected = kept
                        .and_then(|(hash, date, message)| {
                            page.entries
                                .iter()
                                .position(|e| key(e) == (hash.as_str(), date, message.as_str()))
                        })
                        .or((!page.entries.is_empty()).then_some(0));
                    if !same_list {
                        self.scroll_to = Some(0.);
                    }
                    self.reference.clone_from(&page.reference);
                    self.status = Self::range(&page);
                    self.page = Some(page);
                    self.show_selected(ctx);
                }
                Err(error) => {
                    self.failed = true;
                    self.status = error;
                }
            }
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.cancel.cancel();
        self.generation += 1;
        self.reading = false;
        self.page = None;
        self.pane = None;
        self.selected = None;
        self.create = None;
        self.dialogs = branches::Dialogs::default();
        self.dialogs.read_workers = self.read_workers.clone();
        self.snapshot.references.clear();
    }

    fn select(&mut self, index: usize, ctx: &egui::Context) {
        let Some(count) = self.page.as_ref().map(|page| page.entries.len()) else {
            return;
        };
        if index >= count || self.selected == Some(index) {
            return;
        }
        self.selected = Some(index);
        let top = index as f32 * self.row_pitch;
        let (offset, height) = self.scroll;
        if top < offset {
            self.scroll_to = Some(top);
        } else if top + self.row_pitch > offset + height {
            self.scroll_to = Some(top + self.row_pitch - height);
        }
        self.show_selected(ctx);
    }

    /// Why the recovery actions are unavailable for the selected entry, if they are.
    fn action_problem(&self) -> Option<&'static str> {
        if self.entry().is_none() {
            Some("ReflogChooseEntry")
        } else if !self.snapshot.operations.is_empty() {
            Some("ActionSequence")
        } else {
            None
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        operations: &mut operations::Controller,
        scheduler: &Scheduler,
        enabled: bool,
    ) {
        if !self.open {
            return;
        }
        let git = self.git.clone();
        let mut visible = false;
        let mut close = false;
        let mut refresh = false;
        let mut select = None;
        let mut reference = None;
        let mut offset = None;
        let mut submission = None;
        let reviewing = self.dialogs.is_open();
        crate::native_windows::show(
            ctx,
            self.viewport,
            self.layout.builder(ctx).with_title(text("ReflogTitle")),
            std::ptr::null_mut(),
            enabled,
            |ui, class| {
                self.layout.observe(ui.ctx(), class);
                visible |= ui.is_visible();
                let child = ui.ctx().clone();
                let confirming = self.confirming();
                workspace_style::modal_focus(&child, confirming);
                if !enabled || confirming {
                    ui.disable();
                }
                let requested = child.input(|i| i.viewport().close_requested());
                if requested {
                    child.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                // An open picker or row menu takes Escape and the arrows first.
                let popup = egui::Popup::is_any_open(&child);
                let keys = enabled && !confirming && !popup && !child.text_edit_focused();
                let escape = workspace_style::escape_closes(&child);
                close |= enabled && !confirming && (requested || escape);
                if keys && let Some(current) = self.selected {
                    if child.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                        select = Some(current + 1);
                    } else if current > 0
                        && child.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp))
                    {
                        select = Some(current - 1);
                    }
                }
                egui::Panel::top("reflog-toolbar").show(ui, |ui| {
                    ui.heading(text("ReflogTitle"));
                    ui.add(egui::Label::new(self.path.to_string_lossy()).truncate());
                    ui.horizontal_wrapped(|ui| {
                        let label = ui.label(text("ReflogOf"));
                        let shown = |name: &str| {
                            name.strip_prefix("refs/heads/").map_or_else(|| text("ReflogHead"), str::to_owned)
                        };
                        egui::ComboBox::from_id_salt("reflog-reference").icon(crate::workspace_style::combo_caret)
                            .selected_text(shown(&self.reference))
                            .width(220.)
                            .show_ui(ui, |ui| {
                                let branches = self
                                    .snapshot
                                    .references
                                    .iter()
                                    .filter(|r| r.name.starts_with("refs/heads/"))
                                    .map(|r| r.name.as_str());
                                for name in std::iter::once("HEAD").chain(branches) {
                                    if ui.selectable_label(self.reference == name, shown(name)).clicked()
                                        && self.reference != name
                                    {
                                        reference = Some(name.to_owned());
                                    }
                                }
                            })
                            .response
                            .labelled_by(label.id);
                        refresh |= ui.button(text("CommitRefresh")).clicked();
                        if ui
                            .add_enabled(self.offset > 0, egui::Button::new(text("ReflogNewer")))
                            .clicked()
                        {
                            offset = Some(self.offset.saturating_sub(PAGE));
                        }
                        let more = self.page.as_ref().is_some_and(|page| page.more);
                        if ui.add_enabled(more, egui::Button::new(text("ReflogOlder"))).clicked() {
                            offset = Some(self.offset + PAGE);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let problem = self.action_problem();
                        let hint = text(problem.unwrap_or_default());
                        let create = ui
                            .add_enabled(problem.is_none(), egui::Button::new(text("ReflogCreateBranch")))
                            .on_hover_text(text("ReflogCreateBranchHelp"))
                            .on_disabled_hover_text(&hint);
                        let checkout = ui
                            .add_enabled(problem.is_none(), egui::Button::new(text("ReflogCheckout")))
                            .on_hover_text(text("ReflogCheckoutHelp"))
                            .on_disabled_hover_text(&hint);
                        let copy = ui
                            .add_enabled(self.entry().is_some(), egui::Button::new(text("HistoryCopySha")))
                            .on_disabled_hover_text(text("ReflogChooseEntry"));
                        if create.clicked() {
                            submission = Some(Request::Create);
                        } else if checkout.clicked() {
                            submission = Some(Request::Checkout);
                        } else if copy.clicked() {
                            submission = Some(Request::Copy);
                        }
                    });
                    let color = if self.failed {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.colored_label(color, &self.status);
                    operations.status(ui, Some(&self.path), scheduler);
                });
                egui::Panel::bottom("reflog-close").show(ui, |ui| {
                    if ui.button(text("ReflogClose")).clicked() {
                        close = true;
                    }
                });
                egui::Panel::left("reflog-list")
                    .default_size(620.)
                    .min_size(260.)
                    .resizable(true)
                    .show(ui, |ui| {
                        let Some(page) = &self.page else {
                            return;
                        };
                        let palette = Palette::current(ui);
                        let pitch = ROW_HEIGHT + ui.spacing().item_spacing.y;
                        self.row_pitch = pitch;
                        let mut area = egui::ScrollArea::vertical()
                            .id_salt("reflog-rows")
                            .auto_shrink([false, false]);
                        if let Some(top) = self.scroll_to.take() {
                            area = area.vertical_scroll_offset(top);
                        }
                        let output = area.show_rows(ui, ROW_HEIGHT, page.entries.len(), |ui, range| {
                            for index in range {
                                let entry = &page.entries[index];
                                let response = row(ui, entry, self.selected == Some(index), &palette);
                                if response.clicked() || response.secondary_clicked() {
                                    select = Some(index);
                                }
                                crate::context_menu::show(&response, |ui| {
                                    let writable = self.snapshot.operations.is_empty();
                                    for (key, request) in [
                                        ("ReflogCreateBranch", Request::Create),
                                        ("ReflogCheckout", Request::Checkout),
                                        ("HistoryCopySha", Request::Copy),
                                    ] {
                                        if matches!(request, Request::Copy) {
                                            crate::context_menu::separator(ui);
                                        }
                                        let available = matches!(request, Request::Copy) || writable;
                                        if crate::context_menu::item(ui, text(key), None, available)
                                            .on_disabled_hover_text(text("ActionSequence"))
                                            .clicked()
                                        {
                                            select = Some(index);
                                            submission = Some(request);
                                        }
                                    }
                                });
                            }
                        });
                        self.scroll = (output.state.clamped_offset().y, output.inner_rect.height());
                    });
                egui::CentralPanel::default().show(ui, |ui| match &mut self.pane {
                    Some(pane) => pane.show(ui),
                    None => {
                        ui.label(text("ReflogChooseEntry"));
                    }
                });
                if let Some(form) = &mut self.create
                    && enabled
                {
                    let snapshot = &self.snapshot;
                    let ((create, cancel), dismissed) = workspace_style::show_dialog(
                        &child,
                        egui::Id::unique("reflog-create-branch"),
                        &text("ReflogCreateBranchTitle"),
                        470.,
                        true,
                        true,
                        |ui| create_form(ui, form, snapshot),
                    );
                    if let Some(name) = create {
                        submission = Some(Request::Submit(name));
                    }
                    if cancel || dismissed {
                        self.create = None;
                    }
                }
                if self.dialogs.is_open() {
                    self.dialogs.show(&child, Some(&git), operations, scheduler, enabled);
                }
            },
        );
        if reviewing && !self.dialogs.is_open() {
            // A finished review may have started a checkout: read again once it drains.
            self.work_seen = true;
        }
        if close {
            self.close();
            return;
        }
        if let Some(index) = select {
            self.select(index, ctx);
        }
        match submission {
            Some(Request::Create) => {
                if let Some(entry) = self.entry() {
                    self.create = Some(CreateBranch {
                        commit: entry.commit.clone(),
                        name: String::new(),
                    });
                }
            }
            Some(Request::Checkout) => {
                if let Some(commit) = self.entry().map(|entry| entry.commit.clone()) {
                    self.dialogs.checkout_commit(&self.snapshot, commit);
                }
            }
            Some(Request::Copy) => {
                if let Some(entry) = self.entry() {
                    ctx.copy_text(entry.commit.hash.clone());
                }
            }
            Some(Request::Submit(name)) => {
                if let Some(form) = self.create.take() {
                    operations.submit_repository_action(
                        "ReflogCreateBranchTitle",
                        Action::BranchAt {
                            name,
                            target: form.commit.hash,
                        },
                        &self.snapshot,
                        self.git.clone(),
                        scheduler,
                        ctx,
                    );
                    self.work_seen = true;
                }
            }
            None => {}
        }
        if let Some(name) = reference {
            self.reference = name;
            self.offset = 0;
            refresh = true;
        }
        if let Some(value) = offset {
            self.offset = value;
            refresh = true;
        }
        self.refresh_needed |= refresh;
        if visible && self.refresh_needed && !self.reading {
            self.refresh(ctx);
        }
    }
}

enum Request {
    Create,
    Checkout,
    Copy,
    /// Create the form's branch with this name.
    Submit(String),
}

/// The name field, the commit it points at and Create/Cancel. Returns the name
/// to create when Create is clicked (or Enter pressed in the field), and whether Cancel was.
fn create_form(ui: &mut egui::Ui, form: &mut CreateBranch, snapshot: &Snapshot) -> (Option<String>, bool) {
    let (problem, entered) = workspace_style::dialog_body(ui, |ui| {
        let path = snapshot.worktree.to_string_lossy();
        ui.add(egui::Label::new(path.as_ref()).truncate());
        ui.label(text("ReflogCreateBranchHelp"));
        crate::history_review::commit_card(ui, &form.commit, snapshot);
        let label = ui.label(text("RepositoryBranchName"));
        let field = crate::workspace_style::text_field(
            ui,
            egui::TextEdit::singleline(&mut form.name)
                    .char_limit(1024)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        workspace_style::dialog_initial_focus(ui, (), &[&field]);
        let entered = workspace_style::field_entered(ui, &field);
        let name = form.name.trim();
        // Windows refs are case-insensitive, so "Main" would collide with "main".
        let exists = snapshot.references.iter().any(|r| {
            r.name
                .strip_prefix("refs/heads/")
                .is_some_and(|branch| branch.eq_ignore_ascii_case(name))
        });
        let problem = if name.is_empty() {
            Some(text("ActionEnterBranchName"))
        } else if exists {
            Some(strings::format("ReflogBranchExists", &[name]))
        } else {
            None
        };
        // One line is always reserved, so the hint never moves the footer.
        match &problem {
            Some(problem) => ui.label(problem),
            None => ui.label(strings::format("ReflogBranchTarget", &[name, short(&form.commit.hash)])),
        };
        (problem, entered)
    });
    workspace_style::dialog_footer(ui, |ui| {
        let create = ui.add_enabled(problem.is_none(), egui::Button::new(text("ReflogCreateBranchSubmit")));
        let cancel = ui.button(text("ActionCancel"));
        // Enter in the name field creates it too, once the name is valid.
        (
            (create.clicked() || entered && problem.is_none()).then(|| form.name.trim().to_owned()),
            cancel.clicked(),
        )
    })
}

/// One reflog row: when, the recorded action, the short SHA, a calm "Lost" badge
/// when nothing reaches the commit, and its subject.
fn row(ui: &mut egui::Ui, entry: &Entry, selected: bool, palette: &Palette) -> egui::Response {
    // The row fills the list; narrow lists clip the subject, then the other columns.
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
    let when = crate::dates::local(ui.ctx(), &entry.date);
    let empty = text("EmptyCommitSubject");
    let subject = Some(entry.commit.subject()).filter(|s| !s.is_empty()).unwrap_or(&empty);
    let hash = short(&entry.commit.hash);
    response.widget_info(|| {
        let mut description = strings::format("ReflogRowAccessible", &[&when, entry.action(), hash, subject]);
        if !entry.reachable {
            description = strings::format("ReflogRowLostAccessible", &[&description]);
        }
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &description)
    });
    // What Git recorded, which the action column only abbreviates.
    let mut hover = entry.message.trim().to_owned();
    if !entry.reachable {
        format!("{hover}\n{}", text("ReflogLostHelp")).trim().clone_into(&mut hover);
    }
    let response = if hover.is_empty() { response } else { response.on_hover_text(hover) };
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if selected {
        let fill = if response.has_focus() { palette.active_selection } else { palette.selected };
        crate::workspace_style::paint_row_selection(ui, rect, (false, false), fill);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0., palette.row_hover);
    }
    let painter = ui.painter_at(rect);
    let foreground = if selected { palette.selection_text } else { palette.text };
    let muted = if selected { palette.selection_text } else { palette.muted };
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let y = rect.center().y;
    let mut x = rect.left() + crate::workspace_style::SELECTION_INSET + 6.;
    for (value, width, font, color) in [
        (when.as_str(), 150., &body, muted),
        (entry.action(), 130., &body, foreground),
        (hash, 74., &mono, muted),
    ] {
        let column = egui::Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(x + width - 8., rect.bottom()));
        painter
            .with_clip_rect(column)
            .text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, value, font.clone(), color);
        x += width;
    }
    if !entry.reachable {
        // Calm and labelled: a blue outline, never the error red.
        let lost = if palette.high_contrast {
            palette.text
        } else if ui.visuals().dark_mode {
            egui::Color32::from_rgb(130, 170, 225)
        } else {
            egui::Color32::from_rgb(45, 95, 160)
        };
        let label = text("ReflogLost");
        let galley = painter.layout_no_wrap(label, body.clone(), if selected { foreground } else { lost });
        let badge = egui::Rect::from_min_size(
            egui::pos2(x, y - galley.size().y / 2. - 1.),
            galley.size() + egui::vec2(12., 2.),
        );
        painter.rect_stroke(badge, f32::from(crate::workspace_style::radius::SMALL), egui::Stroke::new(1., if selected { foreground } else { lost }), egui::StrokeKind::Inside);
        painter.galley(badge.min + egui::vec2(6., 1.), galley, lost);
        x = badge.right() + 8.;
    }
    let column = egui::Rect::from_min_max(egui::pos2(x, rect.top()), rect.right_bottom());
    painter
        .with_clip_rect(column)
        .text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, subject, body, foreground);
    response
}

impl crate::Workspace {
    /// Repository > Reflog…: one window per repository, reused when open again.
    pub(super) fn open_reflog(&mut self) {
        let Some(git) = self.git.clone() else {
            return;
        };
        let Some(history) = self.tabs.get(self.selected).and_then(|t| t.history.as_ref()) else {
            return;
        };
        let snapshot = history.snapshot.clone();
        let view = if let Some(index) = self.reflog_views.iter().position(|v| v.path == snapshot.worktree) {
            let mut view = self.reflog_views.remove(index);
            view.activate(&snapshot);
            view
        } else {
            View::new(snapshot, git).with_read_workers(self.read_workers.clone())
        };
        self.reflog_views.push(view);
    }

    /// The Repository menu's Reflog… row.
    pub(super) fn repository_row_reflog(&mut self, ui: &mut egui::Ui) {
        let available = self.git.is_some()
            && self
                .tabs
                .get(self.selected)
                .is_some_and(|tab| tab.history.is_some() && !tab.view.identity_blocked);
        if crate::context_menu::item(ui, text("RepositoryReflog"), None, available)
            .on_hover_text(text("RepositoryReflogHelp"))
            .on_disabled_hover_text(text("RepositorySelectFirst"))
            .clicked()
        {
            self.open_reflog();
        }
    }

    /// Draws every open Reflog window. Returns whether one shows a native modal review.
    pub(super) fn show_reflog_views(&mut self, ctx: &egui::Context, input: bool, confirmation: bool) -> bool {
        let mut blocks = false;
        for view in &mut self.reflog_views {
            let enabled = input && (!confirmation || view.confirming());
            view.show(ctx, &mut self.operations, &self.scheduler, enabled);
            blocks |= enabled && view.native_modal_visible(ctx);
        }
        blocks
    }
}

#[cfg(test)]
#[path = "reflog_tests.rs"]
mod tests;
