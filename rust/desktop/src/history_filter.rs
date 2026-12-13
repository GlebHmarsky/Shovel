//! The History filter bar: branch, author, message, path and file name, per tab and never
//! saved. Typing waits [`DEBOUNCE`] before Git runs; a newer filter cancels
//! the read of an older one. Reads run on workers like every History read;
//! `shovel_core::history_filter` says how the graph is drawn for each filter.
//!
//! The bar is hidden until Ctrl+F or Repository → Filter. It slides down from the
//! top of History over [`SLIDE_SECONDS`], pushing the list down, and slides back up
//! when closed; with Windows animations off it moves at once. Closing clears the
//! filter, so a hidden bar never hides commits.
use super::*;
use shovel_core::history_filter::Filter;
use std::time::{Duration, Instant};

pub(super) const DEBOUNCE: Duration = Duration::from_millis(300);
/// Length of the bar's slide, eased out (fast start, gentle stop) both ways.
pub(super) const SLIDE_SECONDS: f32 = 0.15;

/// One tab's filter: the fields as typed, the filter its rows show, and the
/// read in flight.
#[derive(Default)]
pub(super) struct State {
    pub reference: Option<String>,
    pub author: String,
    pub message: String,
    pub path: String,
    /// Part of a file name, wherever the file is.
    pub file: String,
    /// The filter of the presented rows; `None` is All Commits.
    applied: Option<Filter>,
    /// A read of the first rows for `requested` is running.
    reading: bool,
    requested: Option<Filter>,
    /// The last filter whose read failed; it is not retried until edited.
    failed: Option<Option<Filter>>,
    edited: Option<Instant>,
    cancel: Cancellation,
    focus: bool,
    /// The bar is shown (or sliding in). Per tab, closed at start.
    open: bool,
    /// Windows animations were off when the bar last opened or closed.
    instant: bool,
}

impl State {
    fn draft(&self) -> Filter {
        Filter {
            reference: self.reference.clone(),
            author: self.author.clone(),
            message: self.message.clone(),
            path: self.path.clone(),
            file: self.file.clone(),
        }
    }
    /// The filter the fields ask for; `None` when they do not narrow.
    pub fn wanted(&self, worktree: &std::path::Path) -> Option<Filter> {
        Some(self.draft().normalized(worktree)).filter(|filter| !filter.is_empty())
    }
    /// The filter refreshes and searches of these rows must use.
    pub fn applied(&self) -> Option<&Filter> {
        self.applied.as_ref()
    }
    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn filtered(&self) -> bool {
        self.applied.is_some()
    }
    /// The fields differ from the presented rows and a read will follow.
    pub fn pending(&self, worktree: &std::path::Path) -> bool {
        let wanted = self.wanted(worktree);
        self.reading || wanted != self.applied && self.failed.as_ref() != Some(&wanted)
    }
    fn edited(&mut self) {
        self.edited = Some(Instant::now());
        self.failed = None;
    }
    /// Empty every field; the unfiltered rows are read without waiting.
    pub fn clear(&mut self) {
        self.reference = None;
        self.author.clear();
        self.message.clear();
        self.path.clear();
        self.file.clear();
        self.edited = None;
        self.failed = None;
    }
    /// Unfiltered rows replace the filtered ones (a sidebar search that only
    /// All Commits contains). The bar closes with it.
    pub fn forget(&mut self) {
        self.cancel.cancel();
        self.close();
        self.applied = None;
        self.reading = false;
        self.requested = None;
    }
    /// Show the bar (Ctrl+F, Repository → Filter) and focus Message.
    pub fn open(&mut self) {
        if !self.open {
            self.open = true;
            self.instant = header_status::reduced_motion();
        }
        self.focus = true;
    }
    /// Hide the bar and clear its filter back to All Commits.
    pub fn close(&mut self) {
        if self.open {
            self.open = false;
            self.instant = header_status::reduced_motion();
        }
        self.focus = false;
        self.clear();
    }
    /// The read for `requested` published its rows.
    pub fn loaded(&mut self) {
        if std::mem::take(&mut self.reading) {
            self.applied = self.requested.take();
        }
    }
    pub fn read_failed(&mut self) {
        if std::mem::take(&mut self.reading) {
            self.failed = Some(self.requested.take());
        }
    }
    /// Dropped without a result, as after an external change.
    pub fn interrupted(&mut self) {
        self.reading = false;
        self.requested = None;
    }
}

pub(super) fn field_id(tab: u64, field: &'static str) -> egui::Id {
    egui::Id::unique(("history-filter", field, tab))
}

pub(super) struct Bar {
    /// Esc in the bar or its close button closed it; the list takes focus.
    pub closed: bool,
}

/// The bar's slot at the top of History for one tab. The slot grows from nothing
/// to the bar's height (plus the usual gap) while the bar slides down inside it,
/// clipped, so the list below moves with it. Closed, it takes no space and
/// leaves nothing in the accessibility tree.
pub(super) fn show(
    ui: &mut egui::Ui,
    tab: u64,
    worktree: &std::path::Path,
    state: &mut State,
    references: &[shovel_core::git::Reference],
    palette: &workspace_style::Palette,
    popup_was_open: bool,
) -> Bar {
    let duration = if state.instant { 0. } else { SLIDE_SECONDS };
    // Asked every frame, closed too, so the first opening already slides.
    let shown = ui.ctx().animate_bool_with_time_and_easing(
        egui::Id::unique(("history-filter-slide", tab)),
        state.open,
        duration,
        egui::emath::easing::cubic_out,
    );
    if shown <= 0. {
        return Bar { closed: false };
    }
    let height_id = egui::Id::unique("history-filter-height");
    let height = ui
        .data(|data| data.get_temp::<f32>(height_id))
        .unwrap_or_else(|| ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body) + 4.));
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.;
    let (slot, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), (height + gap) * shown), egui::Sense::hover());
    ui.spacing_mut().item_spacing.y = gap;
    let bar = egui::Rect::from_min_size(egui::pos2(slot.left(), slot.bottom() - gap - height), egui::vec2(slot.width(), height));
    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("history-filter-bar", tab))
            .max_rect(bar)
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            .accessibility_label(strings::text("HistoryFilterRegion"))
            .accessibility_role(egui::accesskit::Role::Search),
    );
    bar_ui.set_clip_rect(slot.intersect(ui.clip_rect()));
    let closed = row(&mut bar_ui, tab, worktree, state, references, palette, popup_was_open);
    if !state.open && !state.draft().is_empty() {
        // Typed into while sliding away: a hidden bar never hides commits.
        state.clear();
    }
    let measured = bar_ui.min_rect().height();
    if measured != height {
        ui.data_mut(|data| data.insert_temp(height_id, measured));
        ui.ctx().request_repaint();
    }
    Bar { closed }
}

/// The bar's controls in one row: heading, branch, author, message, path, Clear,
/// status and, at the right end, the close button.
fn row(
    ui: &mut egui::Ui,
    tab: u64,
    worktree: &std::path::Path,
    state: &mut State,
    references: &[shovel_core::git::Reference],
    palette: &workspace_style::Palette,
    popup_was_open: bool,
) -> bool {
    // A dropdown takes Esc first; only a later Esc closes the bar.
    let escape = !popup_was_open && ui.input(|input| input.key_pressed(egui::Key::Escape));
    let mut focused = false;
    let mut closed = false;
    {
        ui.spacing_mut().item_spacing.x = 6.;
        let (filtered_text, idle_text) = (strings::text("HistoryFilterActive"), strings::text("HistoryFilterLabel"));
        let font = egui::TextStyle::Body.resolve(ui.style());
        let width = [&filtered_text, &idle_text]
            .into_iter()
            .map(|text| ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.clone(), font.clone(), palette.text).size().x))
            .fold(0., f32::max);
        let heading = if state.filtered() {
            RichText::new(filtered_text).strong().color(palette.accent)
        } else {
            RichText::new(idle_text).color(palette.muted)
        };
        ui.add_sized([width, ui.spacing().interact_size.y], egui::Label::new(heading));
        let all = strings::text("AllCommits");
        let short = |name: &str| {
            name.strip_prefix("refs/heads/")
                .or_else(|| name.strip_prefix("refs/remotes/"))
                .unwrap_or(name)
                .to_owned()
        };
        let before = state.reference.clone();
        let branch = egui::ComboBox::from_id_salt(field_id(tab, "branch")).icon(crate::workspace_style::combo_caret)
            .selected_text(state.reference.as_deref().map_or(all.clone(), short))
            .width(150.)
            .height(360.)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.reference, None, &all);
                for reference in references.iter().filter(|reference| {
                    (reference.name.starts_with("refs/heads/") || reference.name.starts_with("refs/remotes/"))
                        && !reference.name.ends_with("/HEAD")
                }) {
                    ui.selectable_value(&mut state.reference, Some(reference.name.clone()), short(&reference.name));
                }
            })
            .response;
        name(ui, &branch, "HistoryFilterBranch");
        focused |= branch.has_focus();
        if state.reference != before {
            state.edited();
            state.edited = None;
        }
        let status_width = ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap(strings::text("HistoryFiltering"), font.clone(), palette.text).size().x
        });
        let clear_width = 60.;
        let close_size = ui.spacing().interact_size.y;
        let fields = (ui.available_width() - status_width - clear_width - close_size - 6. * ui.spacing().item_spacing.x).max(220.);
        let mut changed = false;
        for (key, hint, value, share) in [
            ("author", "HistoryFilterAuthor", &mut state.author, 0.2),
            ("message", "HistoryFilterMessage", &mut state.message, 0.35),
            ("path", "HistoryFilterPath", &mut state.path, 0.25),
            ("file", "HistoryFilterFile", &mut state.file, 0.2),
        ] {
            let output = egui::TextEdit::singleline(value)
                .id(field_id(tab, key))
                .hint_text(strings::text(hint))
                .desired_width(fields * share)
                .show(ui);
            let response = output.response;
            crate::workspace_style::text_field_focus(ui, &response);
            name(ui, &response, hint);
            changed |= response.changed();
            // A text field gives up focus on the Esc that closes the bar.
            focused |= response.has_focus() || response.lost_focus();
            if key == "message" && std::mem::take(&mut state.focus) {
                response.request_focus();
            }
        }
        if changed {
            state.edited();
        }
        let any = !state.draft().is_empty() || state.filtered();
        let clear = ui.add_enabled(any, egui::Button::new(strings::text("HistoryFilterClear")).min_size(egui::vec2(clear_width, 0.)));
        name(ui, &clear, "HistoryFilterClearName");
        focused |= clear.has_focus();
        if clear.clicked() {
            state.clear();
        }
        let status = if state.pending(worktree) { strings::text("HistoryFiltering") } else { String::new() };
        ui.add_sized([status_width, ui.spacing().interact_size.y], egui::Label::new(RichText::new(status).color(palette.muted)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = close_button(ui, close_size, palette);
            focused |= close.has_focus();
            closed |= close.clicked();
        });
    }
    if escape && focused {
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        closed = true;
    }
    if closed {
        state.close();
    }
    closed
}

/// A small square × with hover, pressed and focus states, named "Close filter".
fn close_button(ui: &mut egui::Ui, size: f32, palette: &workspace_style::Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let label = strings::text("HistoryFilterClose");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), &label));
    let response = response.on_hover_text(label);
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, f32::from(workspace_style::radius::SMALL), palette.pressed);
    } else if response.hovered() {
        painter.rect_filled(rect, f32::from(workspace_style::radius::SMALL), palette.hover);
    }
    workspace_style::button_focus(ui, &response, None);
    let color = if response.hovered() || response.has_focus() { palette.text } else { palette.muted };
    workspace_style::paint_icon(ui, rect.center(), workspace_style::icon::X, 13., color);
    response
}

fn name(ui: &egui::Ui, response: &egui::Response, key: &str) {
    let label = strings::text(key);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
}

impl Workspace {
    /// Repository → Filter: open the selected tab's bar as Ctrl+F does.
    pub(super) fn open_history_filter(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.selected) {
            tab.view.filter.open();
        }
    }

    /// Start, restart or cancel the selected tab's filter read. Runs every frame
    /// History is shown; it only compares fields and clocks on the UI thread.
    pub(super) fn poll_history_filter(&mut self, ctx: &egui::Context) {
        if self.closing || self.pending_exit || self.confirm_exit_without_save {
            return;
        }
        let Some(git) = self.git.clone() else { return };
        let Some(tab) = self.tabs.get_mut(self.selected) else { return };
        if tab.view.identity_blocked || tab.history.is_none() {
            return;
        }
        let wanted = tab.view.filter.wanted(&tab.path);
        let state = &mut tab.view.filter;
        if state.reading {
            if state.requested == wanted {
                return;
            }
            // Superseded: its result can only be dropped, so stop its Git read now.
            state.cancel.cancel();
            state.interrupted();
            tab.view.generation = tab.view.generation.wrapping_add(1);
            tab.loading = false;
        }
        if wanted == state.applied || state.failed.as_ref() == Some(&wanted) {
            return;
        }
        if tab.loading {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        let waited = state.edited.map_or(DEBOUNCE, |edited| edited.elapsed());
        if waited < DEBOUNCE {
            ctx.request_repaint_after(DEBOUNCE - waited);
            return;
        }
        let Some(history) = tab.history.clone() else { return };
        let state = &mut tab.view.filter;
        state.cancel = Cancellation::default();
        state.reading = true;
        state.requested.clone_from(&wanted);
        let cancel = state.cancel.clone();
        tab.locating = None;
        tab.loading = true;
        tab.error = None;
        let generation = tab.view.begin();
        tab.view.read_cancel = cancel.clone();
        let id = tab.id;
        let path = tab.path.clone();
        let sender = self.sender.clone();
        let worker_ctx = ctx.clone();
        self.spawn_history_read(
            ctx,
            cancel.clone(),
            move || {
                #[cfg(test)]
                history_cache::tests::wait_for_read(&history.snapshot.worktree);
                let git = git.as_ref().clone().with_foreground_reads(true);
                let count = wanted.is_none().then(|| (git.clone(), history.clone()));
                let (event, stream) = match history_view::read_filter(&git, &history, &path, wanted.as_ref(), &cancel) {
                    Ok(history_view::Filtered::Rows(rows, stream)) => (Event::Filtered(id, generation, rows), stream),
                    Ok(history_view::Filtered::Reloaded(mut read, remotes)) => {
                        let _ = sender.send(Event::Remotes(id, generation, remotes));
                        let stream = read.take_stream();
                        (Event::Loaded(id, generation, read, true), stream)
                    }
                    Err(failure) => (Event::Failed(id, generation, failure), None),
                };
                let Some(stream) = stream else { return event };
                let _ = sender.send(event);
                worker_ctx.request_repaint();
                history_view::stream_rows(stream, count, id, generation, &sender, &worker_ctx, &cancel)
            },
            move || Event::Failed(id, generation, history_view::Failure::interrupted()),
        );
    }
}

impl Tab {
    /// Show the first rows of a new filter; the rest stream in. The selected
    /// commit stays selected when the filter lists it.
    pub(super) fn publish_filtered_rows(&mut self, rows: HistoryIndex) {
        self.view.filter.loaded();
        self.view.clear_views();
        let rows = history_rows::Rows::new(rows, self.view.generation, self.view.read_cancel.clone());
        let keep = self.selected.as_ref().is_some_and(|hash| rows.position(hash).is_some());
        if !keep {
            self.selected = rows.first_hash();
        }
        self.scroll_selected = keep;
        self.rows = Some(rows);
        self.view.current_lane_color = None;
        self.rows_arrived();
        self.update_lane_color();
        self.error = None;
        self.estimate_cache();
        self.loading = false;
        self.view.published();
    }

    /// The current branch's lane gets the accent, except in a simplified graph,
    /// where every dot shares one color.
    pub(super) fn update_lane_color(&mut self) {
        let simplified = self
            .view
            .filter
            .applied()
            .is_some_and(|filter| !filter.author.is_empty() || !filter.message.is_empty());
        self.view.current_lane_color = self
            .history
            .as_ref()
            .filter(|history| history.snapshot.branch.is_some() && !simplified)
            .and_then(|history| history.snapshot.head.as_deref())
            .zip(self.rows.as_ref())
            .and_then(|(head, rows)| rows.position(head).map(|row| (row, rows)))
            .and_then(|(row, rows)| rows.index.graph(row..row + 1).pop())
            .map(|graph| graph.color);
    }
}

#[cfg(test)]
#[path = "history_filter_tests.rs"]
mod tests;
