//! Captured-tip History/Blame window. Construction is preparation-free; the
//! first visible layout starts a cancellable read with retained prior results.
//! History is one continuous list: the file's revisions stream in on a read
//! worker and the list grows as they arrive, painting only the visible rows.
use crate::{
    comparison,
    strings::{self, text},
};
use eframe::egui;
use shovel_core::{
    file_history::{BlameLine, End, Entry, FULL_MESSAGES},
    git::Git,
    operation::Error,
    process::{Cancellation, Outcome},
    working::{Change, Context},
};
use std::{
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    History,
    Blame,
}
enum ResultData {
    /// The next rows of the running listing, older than those before them.
    Rows(Vec<Entry>),
    /// The listing finished.
    Listed(End),
    Blame(Vec<BlameLine>),
    /// The whole message of a selected row past [`FULL_MESSAGES`]: hash, message.
    Message(String, String),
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
    /// The file's revisions, newest first. Rows past [`FULL_MESSAGES`] keep
    /// only their subject; the core caps the list (`file_history::MAX_ROWS`).
    pub(super) rows: Vec<Entry>,
    /// How the last finished listing ended; `None` until one finishes.
    pub(super) end: Option<End>,
    /// The running listing replaces `rows` with its first batch, so a refresh
    /// keeps the rows it replaces until then, and keeps them when it fails.
    replacing: bool,
    /// Oldest and newest commit times among `rows`, for the timeline.
    range: Option<(i64, i64)>,
    pub(super) blame: Vec<BlameLine>,
    blame_read: bool,
    selected: Option<String>,
    /// Where `selected` is in `rows`, once listed.
    selected_index: Option<usize>,
    /// The deep row whose whole message was last asked for.
    message: Option<String>,
    message_cancel: Cancellation,
    /// A row the list scrolls into view on its next frame.
    reveal: Option<usize>,
    /// The list's scroll offset and height in the last frame.
    viewport: (f32, f32),
    /// A row of the list had keyboard focus in the last frame.
    row_focus: bool,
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
            rows: Vec::new(),
            end: None,
            replacing: false,
            range: None,
            blame: vec![],
            blame_read: false,
            selected: None,
            selected_index: None,
            message: None,
            message_cancel: Cancellation::default(),
            reveal: None,
            viewport: (0., 0.),
            row_focus: false,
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
    /// Starts the current mode's read, superseding any running one. Only the first
    /// visible layout, a tab choice and Refresh call this, never a repaint.
    fn load(&mut self, ctx: &egui::Context) {
        if self.read_workers.stopping() || !self.open {
            return;
        }
        self.cancel.cancel();
        self.cancel = Cancellation::default();
        self.generation += 1;
        self.busy = true;
        self.status = text("FileHistoryLoading");
        self.output.clear();
        self.replacing = self.mode == Mode::History;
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
            let send = |result| {
                let _ = tx.send(Event { generation, mode, result });
                ctx.request_repaint();
            };
            let result = match mode {
                Mode::History => git
                    .file_history(&context, &entry, &cancel, |rows| send(Ok(ResultData::Rows(rows))))
                    .map(ResultData::Listed),
                Mode::Blame => git
                    .file_blame(&context, &entry, &cancel)
                    .map(ResultData::Blame),
            };
            send(result);
        });
    }
    fn select(&mut self, index: usize, ctx: &egui::Context) {
        let Some(entry) = self.rows.get(index) else {
            return;
        };
        let hash = entry.commit.hash.clone();
        self.comparison.select_file(&entry.commit, &entry.path, ctx);
        if index >= FULL_MESSAGES && self.message.as_ref() != Some(&hash) {
            self.read_message(hash.clone(), ctx);
        }
        self.selected = Some(hash);
        self.selected_index = Some(index);
    }
    /// One small read for a selected row that kept only its subject.
    fn read_message(&mut self, hash: String, ctx: &egui::Context) {
        if self.read_workers.stopping() {
            return;
        }
        self.message = Some(hash.clone());
        self.message_cancel.cancel();
        self.message_cancel = Cancellation::default();
        let (cancel, git, context, tx, ctx) = (
            self.message_cancel.clone(),
            self.git.clone(),
            self.context.clone(),
            self.sender.clone(),
            ctx.clone(),
        );
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            if let Some(message) = git.file_history_message(&context, &hash, &cancel) {
                let result = Ok(ResultData::Message(hash, message));
                let _ = tx.send(Event { generation: 0, mode: Mode::History, result });
                ctx.request_repaint();
            }
        });
    }
    fn receive_rows(&mut self, rows: Vec<Entry>, ctx: &egui::Context) {
        if std::mem::take(&mut self.replacing) {
            self.rows.clear();
            self.range = None;
            self.end = None;
            self.selected_index = None;
        }
        let start = self.rows.len();
        for row in &rows {
            let time = row.commit.committed.timestamp();
            self.range = Some(self.range.map_or((time, time), |(oldest, newest)| (oldest.min(time), newest.max(time))));
        }
        self.rows.extend(rows);
        if self.selected_index.is_none() {
            // The selection survives a refresh when its commit is listed again.
            let again = self.selected.as_ref().and_then(|hash| self.rows[start..].iter().position(|e| e.commit.hash == *hash));
            match again {
                Some(offset) => self.select(start + offset, ctx),
                None if self.selected.is_none() => self.select(0, ctx),
                None => {}
            }
        }
        let count = self.rows.len();
        self.status = strings::plural("FileHistoryReading", count as u64, &[&count.to_string()]);
    }
    /// What the status line says once the current mode's read finished.
    fn ready_status(&self) -> String {
        match self.mode {
            // An empty history shows only the background; its list tells screen readers.
            Mode::History if self.rows.is_empty() => String::new(),
            Mode::History => {
                let key = if self.end == Some(End::Capped) { "FileHistoryCapped" } else { "FileHistoryListed" };
                strings::plural(key, self.rows.len() as u64, &[&self.rows.len().to_string()])
            }
            Mode::Blame => strings::format("FileBlameCount", &[&self.blame.len().to_string()]),
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.comparison.poll(ctx);
        while let Ok(event) = self.receiver.try_recv() {
            if let Ok(ResultData::Message(hash, message)) = event.result {
                // Belongs to a commit, not a listing: it fits whenever that commit is shown.
                if self.open {
                    self.comparison.set_message(&hash, message);
                }
                continue;
            }
            if !self.open
                || event.generation != self.generation
                || event.mode != self.mode
                || self.cancel.is_cancelled()
            {
                continue;
            }
            match event.result {
                Ok(ResultData::Rows(rows)) => self.receive_rows(rows, ctx),
                Ok(ResultData::Listed(end)) => {
                    self.busy = false;
                    if self.replacing {
                        // Nothing listed: an empty history replaces the old rows too.
                        self.receive_rows(vec![], ctx);
                    }
                    self.end = Some(end);
                    if self.rows.is_empty() {
                        self.selected = None;
                        self.selected_index = None;
                        self.comparison = comparison::Pane::new(
                            self.context.repository.worktree.clone(),
                            self.git.clone(),
                        )
                        .with_read_workers(self.read_workers.clone());
                        self.comparison.actions.snapshot = Some(self.context.repository.clone());
                    } else if self.selected_index.is_none() {
                        self.select(0, ctx);
                    }
                    self.status = self.ready_status();
                }
                Ok(ResultData::Blame(lines)) => {
                    self.busy = false;
                    self.blame = lines;
                    self.blame_read = true;
                    self.status = self.ready_status();
                }
                Ok(ResultData::Message(..)) => {}
                Err(error) => {
                    self.busy = false;
                    self.replacing = false;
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
        self.message_cancel.cancel();
        self.message = None;
        self.generation += 1;
        self.busy = false;
        self.replacing = false;
        self.comparison.cancel();
        self.status = text("ActionResultCancelled");
    }
    pub fn close(&mut self) {
        self.open = false;
        self.cancel_reads();
    }
    /// Up, Down, Page Up, Page Down, Home and End move the selection through the
    /// whole list while nothing else (a text field, the diff's line cursor, a
    /// menu) has the keyboard.
    fn navigate(&mut self, ctx: &egui::Context) {
        let free = ctx.memory(|memory| memory.focused().is_none()) || self.row_focus;
        if self.rows.is_empty() || !free || egui::Popup::is_any_open(ctx) || ctx.text_edit_focused() {
            return;
        }
        let last = self.rows.len() - 1;
        let current = self.selected_index;
        let page = ((self.viewport.1 / ROW_HEIGHT).floor() as usize).max(1);
        let target = ctx.input_mut(|input| {
            use egui::{Key, Modifiers};
            let mut key = |key| input.consume_key(Modifiers::NONE, key);
            if key(Key::ArrowDown) {
                Some(current.map_or(0, |c| (c + 1).min(last)))
            } else if key(Key::ArrowUp) {
                Some(current.map_or(0, |c| c.saturating_sub(1)))
            } else if key(Key::PageDown) {
                Some(current.map_or(0, |c| (c + page).min(last)))
            } else if key(Key::PageUp) {
                Some(current.map_or(0, |c| c.saturating_sub(page)))
            } else if key(Key::Home) {
                Some(0)
            } else if key(Key::End) {
                Some(last)
            } else {
                None
            }
        });
        if let Some(target) = target {
            if current != Some(target) {
                self.select(target, ctx);
            }
            self.reveal = Some(target);
        }
    }
    fn history(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ui.is_enabled() {
            self.navigate(&ctx);
        }
        let mut chosen = None;
        egui::Panel::top("file_history_timeline").show(ui, |ui| {
            let (Some((oldest, newest)), Some(first), Some(last)) = (self.range, self.rows.first(), self.rows.last()) else {
                return;
            };
            let maximum = newest.max(oldest + 1);
            let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.), egui::Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text("FileHistoryTimeline")));
            let span = (rect.left() + 6.)..=(rect.right() - 6.).max(rect.left() + 6.);
            let x = |entry: &Entry| {
                let fraction = (entry.commit.committed.timestamp() - oldest) as f64 / (maximum - oldest) as f64;
                egui::lerp(span.clone(), fraction.clamp(0., 1.) as f32)
            };
            let palette = crate::workspace_style::Palette::current(ui);
            ui.painter().line_segment([rect.left_center(), rect.right_center()], egui::Stroke::new(1., palette.muted));
            // One mark per pixel column however many revisions share it.
            let mut marked = vec![false; rect.width().max(0.) as usize + 2];
            let marker = |x: f32| egui::Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(8., 22.));
            for entry in &self.rows {
                let x = x(entry);
                let column = ((x - rect.left()).max(0.) as usize).min(marked.len() - 1);
                if !std::mem::replace(&mut marked[column], true) {
                    let mark = marker(x);
                    ui.painter().line_segment([mark.center_top(), mark.center_bottom()], egui::Stroke::new(1., palette.muted));
                }
            }
            if let Some(entry) = self.selected_index.and_then(|i| self.rows.get(i)) {
                let mark = marker(x(entry));
                ui.painter().line_segment([mark.center_top(), mark.center_bottom()], egui::Stroke::new(3., palette.text));
            }
            // The pointer picks the nearest revision.
            let nearest = response.hover_pos().and_then(|pointer| {
                (0..self.rows.len()).min_by(|a, b| (x(&self.rows[*a]) - pointer.x).abs().total_cmp(&(x(&self.rows[*b]) - pointer.x).abs()))
            });
            let response = match nearest {
                Some(index) => {
                    let commit = &self.rows[index].commit;
                    response.on_hover_text(format!("{}\n{}", crate::dates::local(ui.ctx(), &commit.committed), commit.subject()))
                }
                None => response,
            };
            if response.clicked() {
                chosen = nearest;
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
                if self.rows.is_empty() {
                    if self.end.is_some() {
                        crate::workspace_style::empty_state(ui, &text("FileHistoryEmpty"));
                    }
                    return;
                }
                // Rows touch; the selected one is History's inset block.
                ui.spacing_mut().item_spacing.y = 0.;
                let mut area = egui::ScrollArea::vertical().id_salt("file_history_list").auto_shrink([false, false]);
                if let Some(row) = self.reveal.take() {
                    let (offset, height) = self.viewport;
                    let top = row as f32 * ROW_HEIGHT;
                    if top < offset {
                        area = area.vertical_scroll_offset(top);
                    } else if top + ROW_HEIGHT > offset + height {
                        area = area.vertical_scroll_offset((top + ROW_HEIGHT - height).max(0.));
                    }
                }
                // A capped list ends with a row saying so, never with pages.
                let capped = self.end == Some(End::Capped);
                let count = self.rows.len() + usize::from(capped);
                let mut row_focus = false;
                let output = area.show_rows(ui, ROW_HEIGHT, count, |ui, range| {
                    for i in range {
                        let Some(entry) = self.rows.get(i) else {
                            let marker = strings::plural("FileHistoryCapped", self.rows.len() as u64, &[&self.rows.len().to_string()]);
                            let (row, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::hover());
                            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &marker));
                            let palette = crate::workspace_style::Palette::current(ui);
                            let text = row.shrink2(egui::vec2(crate::workspace_style::SELECTION_INSET + 5., 6.));
                            crate::history_row::text(ui, text, &marker, egui::FontId::proportional(crate::workspace_style::type_scale::BODY), palette.muted);
                            continue;
                        };
                        let commit = &entry.commit;
                        let selected = self.selected_index == Some(i);
                        let (row, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, commit.subject()));
                        if response.has_focus() {
                            row_focus = true;
                            // The arrows move the selection, not egui's focus.
                            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
                        }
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
                        let mut file = self.entry.clone();
                        file.path = entry.path.to_string();
                        file.code = entry.code;
                        file.original = entry.original.as_deref().map(str::to_owned);
                        self.comparison.actions.menu_response(response, commit, &file, commit.parents.first().map(String::as_str), true);
                    }
                });
                self.viewport = (output.state.clamped_offset().y, output.inner_rect.height());
                self.row_focus = row_focus;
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
                // An open dropdown, context menu or focused field takes Escape first.
                let escape = crate::workspace_style::escape_closes(&ctx);
                if enabled && !had_review && !self.comparison.actions.modal() && self.comparison.actions.busy == 0 && (close || escape) {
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
                        // A finished read stays; a running one belongs to the other mode.
                        let ready = match self.mode {
                            Mode::History => self.end.is_some(),
                            Mode::Blame => self.blame_read,
                        };
                        if ready && !self.busy {
                            self.status = self.ready_status();
                        } else {
                            self.load(&ctx);
                        }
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
                            self.load(&ctx);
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
            self.load(ctx);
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
