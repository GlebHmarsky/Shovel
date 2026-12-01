//! Captured-tip History/Blame window. Construction is preparation-free; the
//! first visible layout starts cancellable reads with retained prior results.
use crate::{
    comparison,
    strings::{self, text},
};
use eframe::egui;
use shovel_core::{
    file_history::{BlameLine, Cursor, Page},
    git::Git,
    operation::Error,
    process::{Cancellation, Outcome},
    working::{Change, Context},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};
/// A revision row: author and date, subject, then the path at that revision.
const ROW_HEIGHT: f32 = 76.;
/// The author keeps at least this much room before a row's date gives up its short hash.
const MIN_AUTHOR_WIDTH: f32 = 72.;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    History,
    Blame,
}
enum ResultData {
    History(Page),
    Blame(Vec<BlameLine>),
}
struct Event {
    generation: u64,
    mode: Mode,
    result: Result<ResultData, Error>,
}
pub struct Inspector {
    pub(super) read_workers: crate::read_workers::Workers,
    pub open: bool,
    context: Arc<Context>,
    entry: Change,
    git: Arc<Git>,
    id: egui::ViewportId,
    mode: Mode,
    initialized: bool,
    generation: u64,
    cancel: Cancellation,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    pub(super) busy: bool,
    pub(super) status: String,
    output: String,
    pub(super) page: Option<Page>,
    pub(super) blame: Vec<BlameLine>,
    cursors: BTreeMap<usize, Option<Cursor>>,
    selected: Option<String>,
    comparison: comparison::Pane,
    pub(super) layout: crate::window_geometry::InspectorLayout,
}
impl Inspector {
    pub fn with_read_workers(mut self, workers: crate::read_workers::Workers) -> Self {
        self.read_workers = workers;
        self.comparison.read_workers = self.read_workers.clone();
        self
    }

    pub fn new(context: Arc<Context>, entry: Change, git: Arc<Git>, blame: bool) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut comparison = comparison::Pane::new(context.repository.worktree.clone(), git.clone());
        comparison.actions.snapshot = Some(context.repository.clone());
        Self {
            read_workers: Default::default(),
            context,
            entry,
            git,
            comparison,
            open: true,
            id: egui::ViewportId::from_hash_of(uuid::Uuid::new_v4()),
            mode: if blame { Mode::Blame } else { Mode::History },
            initialized: false,
            generation: 0,
            cancel: Cancellation::default(),
            sender,
            receiver,
            busy: false,
            status: text("FileHistoryLoading"),
            output: String::new(),
            page: None,
            blame: vec![],
            cursors: BTreeMap::from([(0, None)]),
            selected: None,
            layout: crate::window_geometry::InspectorLayout::new(
                "FileHistoryWindow",
                egui::vec2(1200., 800.),
            ),
        }
    }
    pub(super) fn configure(&mut self, scheduler: shovel_core::scheduler::Scheduler, sender: Option<Sender<crate::Event>>) {
        self.comparison.actions.configure(self.context.repository.clone(), scheduler, sender);
    }
    pub(super) fn take_windows(&mut self) -> Vec<Self> { std::mem::take(&mut self.comparison.actions.windows) }
    fn offset(&self) -> usize {
        self.page.as_ref().map_or(0, |p| p.offset)
    }
    fn load(&mut self, offset: usize, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        if !self.open {
            return;
        }
        let Some(cursor) = self.cursors.get(&offset).cloned() else {
            return;
        };
        self.cancel.cancel();
        self.cancel = Cancellation::default();
        self.generation += 1;
        self.busy = true;
        self.status = text("FileHistoryLoading");
        self.output.clear();
        let (generation, mode, cancel, git, context, entry, tx, ctx) = (
            self.generation,
            self.mode,
            self.cancel.clone(),
            self.git.clone(),
            self.context.clone(),
            self.entry.clone(),
            self.sender.clone(),
            ctx.clone(),
        );
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            let result = match mode {
                Mode::History => git
                    .file_history(&context, &entry, cursor.as_ref(), &cancel)
                    .map(ResultData::History),
                Mode::Blame => git
                    .file_blame(&context, &entry, &cancel)
                    .map(ResultData::Blame),
            };
            let _ = tx.send(Event {
                generation,
                mode,
                result,
            });
            ctx.request_repaint();
        });
    }
    fn select(&mut self, index: usize, ctx: &egui::Context) {
        let Some(entry) = self.page.as_ref().and_then(|p| p.entries.get(index)) else {
            return;
        };
        self.selected = Some(entry.commit.hash.clone());
        self.comparison.select_file(&entry.commit, &entry.path, ctx);
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.comparison.poll(ctx);
        while let Ok(event) = self.receiver.try_recv() {
            if !self.open
                || event.generation != self.generation
                || event.mode != self.mode
                || self.cancel.is_cancelled()
            {
                continue;
            }
            self.busy = false;
            match event.result {
                Ok(ResultData::History(page)) => {
                    if let Some(next) = &page.next {
                        self.cursors.insert(next.offset, Some(next.clone()));
                    }
                    while self.cursors.len() > 129 {
                        if let Some(key) = self
                            .cursors
                            .keys()
                            .copied()
                            .find(|k| *k != 0 && *k != page.offset)
                        {
                            self.cursors.remove(&key);
                        } else {
                            break;
                        }
                    }
                    let selected = page
                        .entries
                        .iter()
                        .position(|e| Some(&e.commit.hash) == self.selected.as_ref())
                        .unwrap_or(0);
                    // An empty history shows only the background; its list tells screen readers.
                    self.status = if page.entries.is_empty() {
                        String::new()
                    } else {
                        text(if page.next.is_some() { "FileHistoryMore" } else { "FileHistoryEnd" })
                    };
                    if page.entries.is_empty() {
                        self.selected = None;
                        self.comparison = comparison::Pane::new(
                            self.context.repository.worktree.clone(),
                            self.git.clone(),
                        )
                        .with_read_workers(self.read_workers.clone());
                    }
                    self.page = Some(page);
                    self.select(selected, ctx);
                }
                Ok(ResultData::Blame(lines)) => {
                    self.status = strings::format("FileBlameCount", &[&lines.len().to_string()]);
                    self.blame = lines;
                }
                Err(error) => {
                    self.status = text(error_code(&error));
                    if let Error::Git(shovel_core::git::Error::Command { output, .. }) = error {
                        self.output = shovel_core::network::redact(&output);
                    }
                }
            }
        }
    }
    fn cancel_reads(&mut self) {
        self.cancel.cancel();
        self.generation += 1;
        self.busy = false;
        self.comparison.cancel();
        self.status = text("ActionResultCancelled");
    }
    pub fn close(&mut self) {
        self.open = false;
        self.cancel_reads();
    }
    fn history(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut chosen = None;
        egui::Panel::top("file_history_timeline").show(ui, |ui| {
            let Some(page) = &self.page else { return; };
            let Some(first) = page.entries.first() else { return; };
            let last = page.entries.last().unwrap();
            let minimum = last.commit.committed.timestamp();
            let maximum = first.commit.committed.timestamp().max(minimum + 1);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.), egui::Sense::hover());
            let palette = crate::workspace_style::Palette::current(ui);
            ui.painter().line_segment([rect.left_center(), rect.right_center()], egui::Stroke::new(1., palette.muted));
            for (index, entry) in page.entries.iter().enumerate() {
                let fraction = ((entry.commit.committed.timestamp() - minimum) as f64 / (maximum - minimum) as f64).clamp(0., 1.) as f32;
                let x = egui::lerp((rect.left() + 6.)..=(rect.right() - 6.).max(rect.left() + 6.), fraction);
                let selected = self.selected.as_ref() == Some(&entry.commit.hash);
                let marker = egui::Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(8., 22.));
                ui.painter().line_segment([marker.center_top(), marker.center_bottom()], egui::Stroke::new(if selected { 3. } else { 1. }, if selected { palette.text } else { palette.muted }));
                let response = ui.interact(marker, ui.scope_id().with(("revision", index)), egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, entry.commit.subject()));
                if response.on_hover_text(format!("{}\n{}", crate::dates::local(ui.ctx(), &entry.commit.committed), entry.commit.subject())).clicked() { chosen = Some(index); }
            }
            ui.horizontal(|ui| {
                ui.label(crate::dates::local(ui.ctx(), &last.commit.committed));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.label(crate::dates::local(ui.ctx(), &first.commit.committed)); });
            });
        });
        egui::Panel::left("file_history_rows")
            .default_size(340.)
            .min_size(180.)
            .resizable(true)
            .show(ui, |ui| {
                let width = ui.available_width().max(100.);
                if let Some(page) = &self.page {
                    if page.entries.is_empty() {
                        crate::workspace_style::empty_state(ui, &text("FileHistoryEmpty"));
                    }
                    // Rows touch; the selected one is History's inset block.
                    ui.spacing_mut().item_spacing.y = 0.;
                    egui::ScrollArea::vertical().show_rows(ui, ROW_HEIGHT, page.entries.len(), |ui, range| {
                        for i in range {
                            let entry = &page.entries[i];
                            let commit = &entry.commit;
                            let selected = self.selected.as_ref() == Some(&commit.hash);
                            let (row, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
                            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, commit.subject()));
                            let palette = crate::workspace_style::Palette::current(ui);
                            let mut outline = (row, egui::CornerRadius::ZERO);
                            let color = if selected {
                                let fill = if response.has_focus() { palette.active_selection } else { palette.selected };
                                outline = crate::workspace_style::paint_row_selection(ui, row, (false, false), fill);
                                palette.selection_text
                            } else if response.hovered() {
                                ui.painter().rect_filled(row, 0., palette.row_hover);
                                palette.row_hover_text(palette.text)
                            } else {
                                palette.text
                            };
                            if response.has_focus() {
                                ui.painter().rect_stroke(outline.0, outline.1, egui::Stroke::new(1., palette.focus), egui::StrokeKind::Inside);
                            }
                            let rect = row.shrink2(egui::vec2(crate::workspace_style::SELECTION_INSET + 5., 6.));
                            let font = egui::FontId::proportional(crate::workspace_style::type_scale::SMALL);
                            let avatar = egui::Rect::from_min_size(rect.min, egui::vec2(19., 19.));
                            crate::history_row::paint_avatar(ui, avatar, commit, &palette, &self.context.repository.worktree);
                            // The date ends at the right edge and the author fills the rest. A narrow
                            // list drops the short hash first, then cuts both; neither reaches the avatar.
                            let day = crate::dates::date(ui.ctx(), &commit.committed);
                            let text_left = rect.left() + 24.;
                            let measure = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color).size().x;
                            let full = format!("{day}  {}", &commit.hash[..8]);
                            let stamp = if rect.right() - measure(&full) - text_left >= MIN_AUTHOR_WIDTH { full } else { day };
                            let date_left = (rect.right() - measure(&stamp)).max(text_left + (rect.right() - text_left) / 2.);
                            let author = egui::Rect::from_min_max(egui::pos2(text_left, rect.top()), egui::pos2(date_left - crate::workspace_style::spacing::ITEM.x, rect.top() + 20.));
                            crate::history_row::text(ui, author, &commit.author, font.clone(), color);
                            let date = egui::Rect::from_min_max(egui::pos2(date_left, rect.top()), egui::pos2(rect.right(), rect.top() + 20.));
                            crate::history_row::text(ui, date, &stamp, font.clone(), color);
                            let subject = egui::Rect::from_min_size(rect.min + egui::vec2(0., 22.), egui::vec2(rect.width(), 20.));
                            crate::history_row::text(ui, subject, commit.subject(), egui::FontId::proportional(crate::workspace_style::type_scale::BODY), color);
                            let badge = rect.min + egui::vec2(8., 54.);
                            crate::workspace_style::status_badge(ui, badge, entry.code, entry.code == 'U', ui.visuals().dark_mode);
                            let path = egui::Rect::from_min_size(rect.min + egui::vec2(22., 44.), egui::vec2((rect.width()-22.).max(0.), 20.));
                            crate::history_row::text(ui, path, &entry.path, font, color);
                            if response.clicked() { chosen = Some(i); }
                            // The row shows the subject; the hover adds the rest of the message.
                            let message = commit.message.trim();
                            let response = if message != commit.subject() { response.on_hover_text(message) } else { response };
                            let mut file = self.entry.clone(); file.path = entry.path.clone(); file.code = entry.code; file.original = entry.original.clone();
                            self.comparison.actions.menu_response(response, commit, &file, commit.parents.first().map(String::as_str), true);
                        }
                    });
                }
            });
        egui::Panel::bottom("file_history_paging").show(ui, |ui| {
            ui.horizontal(|ui| {
                let offset = self.offset();
                let count = self.page.as_ref().map_or(0, |p| p.entries.len());
                ui.label(strings::format(
                    "FileHistoryPage",
                    &[
                        &(offset + usize::from(count > 0)).to_string(),
                        &(offset + count).to_string(),
                    ],
                ));
                if ui
                    .add_enabled(
                        !self.busy && offset > 0,
                        egui::Button::new(text("FileHistoryFirst")),
                    )
                    .clicked()
                {
                    self.load(0, &ctx);
                }
                if ui
                    .add_enabled(
                        !self.busy && offset >= 200 && self.cursors.contains_key(&(offset - 200)),
                        egui::Button::new(text("FileHistoryNewer")),
                    )
                    .clicked()
                {
                    self.load(offset - 200, &ctx);
                }
                if ui
                    .add_enabled(
                        !self.busy && self.page.as_ref().is_some_and(|p| p.next.is_some()),
                        egui::Button::new(text("FileHistoryOlder")),
                    )
                    .clicked()
                {
                    self.load(offset + 200, &ctx);
                }
            });
        });
        if let Some(i) = chosen {
            self.select(i, &ctx);
        }
        egui::CentralPanel::default().show(ui, |ui| self.comparison.show_selected_diff(ui));
    }
    fn blame(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (key, width) in [
                ("FileBlameLine", 55.),
                ("HistoryHash", 85.),
                ("HistoryAuthor", 140.),
                ("HistoryDate", 170.),
                ("FileBlameText", 400.),
            ] {
                ui.add_sized([width, 23.], egui::Label::new(text(key)));
            }
        });
        egui::ScrollArea::both().show_rows(ui, 23., self.blame.len(), |ui, range| {
            for i in range {
                let line = &self.blame[i];
                ui.horizontal(|ui| {
                    ui.add_sized([55., 23.], egui::Label::new(line.number.to_string()));
                    ui.add_sized([85., 23.], egui::Label::new(&line.hash[..8]));
                    ui.add_sized([140., 23.], egui::Label::new(&line.author).truncate());
                    ui.add_sized(
                        [170., 23.],
                        egui::Label::new(crate::dates::local(ui.ctx(), &line.date)).truncate(),
                    );
                    ui.monospace(line.text.replace('\r', "␍").replace('\t', "    "));
                })
                .response
                .on_hover_text(&line.summary);
            }
        });
    }
    pub fn show(&mut self, ctx: &egui::Context, launcher: windows_sys::Win32::Foundation::HWND, enabled: bool) {
        self.poll(ctx);
        if !self.open {
            return;
        }
        let mut visible = false;
        crate::native_windows::show(
            ctx, self.id,
            self.layout
                .builder(ctx)
                .with_title(strings::format("FileHistoryTitle", &[&self.entry.path])),
            launcher,
            enabled,
            |ui, class| {
                visible = ui.is_visible();
                let ctx = ui.ctx().clone();
                self.layout.observe(&ctx, class);
                let had_review = self.comparison.actions.modal();
                self.comparison.actions.show(&ctx, enabled, &self.read_workers);
                if self.comparison.actions.modal() { ui.disable(); }
                if let Some(status) = &self.comparison.actions.status { ui.label(status); }
                let close = ctx.input(|i| i.viewport().close_requested());
                if close {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                if enabled && !had_review && !self.comparison.actions.modal() && self.comparison.actions.busy == 0 && (close || ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                    self.close();
                    return;
                }
                if !enabled {
                    ui.disable();
                }
                egui::Panel::top("file_history_scope").show(ui, |ui| {
                    ui.label(strings::format(
                        "FileHistoryScope",
                        &[self
                            .context
                            .repository
                            .head
                            .as_deref()
                            .unwrap_or(&text("NoBranch"))],
                    ));
                    let old = self.mode;
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.mode, Mode::History, text("FileHistoryTab"));
                        ui.selectable_value(&mut self.mode, Mode::Blame, text("FileBlameTab"));
                    });
                    if old != self.mode {
                        self.load(self.offset(), &ctx);
                    }
                });
                egui::Panel::bottom("file_history_status").show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.busy || self.comparison.is_loading(),
                                egui::Button::new(text("ActionCancel")),
                            )
                            .clicked()
                        {
                            self.cancel_reads();
                        }
                        if ui
                            .add_enabled(!self.busy, egui::Button::new(text("RefreshRepository")))
                            .clicked()
                        {
                            self.load(self.offset(), &ctx);
                        }
                        ui.label(&self.status);
                    });
                    if !self.output.is_empty() {
                        crate::workspace_style::collapsing_header(text("ActionOutput")).show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(100.)
                                .show(ui, |ui| {
                                    ui.monospace(&self.output);
                                });
                        });
                    }
                });
                match self.mode {
                    Mode::History => self.history(ui),
                    Mode::Blame => {
                        egui::CentralPanel::default().show(ui, |ui| self.blame(ui));
                    }
                }
            },
        );
        if visible && self.open && !self.initialized {
            self.initialized = true;
            self.load(0, ctx);
        }
    }
}
impl Drop for Inspector {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.comparison.cancel();
    }
}
fn error_code(error: &Error) -> &str {
    match error {
        Error::Code(code) => code,
        Error::Git(shovel_core::git::Error::Command { outcome, .. }) => match outcome {
            Outcome::Cancelled => "ActionResultCancelled",
            Outcome::TimedOut => "GitErrorTimedOut",
            Outcome::OutputLimit => "GitErrorOutputLimit",
            _ => "ActionReadFailed",
        },
        Error::Git(shovel_core::git::Error::Limit) => "GitErrorOutputLimit",
        Error::Git(shovel_core::git::Error::Invalid) => "GitErrorInvalidOutput",
        _ => "ActionReadFailed",
    }
}
#[cfg(test)]
#[path = "file_history_tests.rs"]
mod tests;
