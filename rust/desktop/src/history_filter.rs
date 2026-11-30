//! The History filter bar: branch, author, message and path, per tab and never
//! saved. Typing waits [`DEBOUNCE`] before Git runs; a newer filter cancels
//! the read of an older one. Reads run on workers like every History read;
//! `shovel_core::history_filter` says how the graph is drawn for each filter.
use super::*;
use shovel_core::history_filter::Filter;
use std::time::{Duration, Instant};

pub(super) const DEBOUNCE: Duration = Duration::from_millis(300);

/// One tab's filter: the fields as typed, the filter its page shows, and the
/// read in flight.
#[derive(Default)]
pub(super) struct State {
    pub reference: Option<String>,
    pub author: String,
    pub message: String,
    pub path: String,
    /// The filter of the presented page; `None` is All Commits.
    applied: Option<Filter>,
    /// A first-page read for `requested` is running.
    reading: bool,
    requested: Option<Filter>,
    /// The last filter whose read failed; it is not retried until edited.
    failed: Option<Option<Filter>>,
    edited: Option<Instant>,
    cancel: Cancellation,
    focus: bool,
}

impl State {
    fn draft(&self) -> Filter {
        Filter {
            reference: self.reference.clone(),
            author: self.author.clone(),
            message: self.message.clone(),
            path: self.path.clone(),
        }
    }
    /// The filter the fields ask for; `None` when they do not narrow.
    pub fn wanted(&self, worktree: &std::path::Path) -> Option<Filter> {
        Some(self.draft().normalized(worktree)).filter(|filter| !filter.is_empty())
    }
    /// The filter later pages, refreshes and searches of this page must use.
    pub fn applied(&self) -> Option<&Filter> {
        self.applied.as_ref()
    }
    pub fn filtered(&self) -> bool {
        self.applied.is_some()
    }
    /// The fields differ from the presented page and a read will follow.
    pub fn pending(&self, worktree: &std::path::Path) -> bool {
        let wanted = self.wanted(worktree);
        self.reading || wanted != self.applied && self.failed.as_ref() != Some(&wanted)
    }
    fn edited(&mut self) {
        self.edited = Some(Instant::now());
        self.failed = None;
    }
    /// Empty every field; the unfiltered page is read without waiting.
    pub fn clear(&mut self) {
        self.reference = None;
        self.author.clear();
        self.message.clear();
        self.path.clear();
        self.edited = None;
        self.failed = None;
    }
    /// An unfiltered page replaced the filtered one (a sidebar search that
    /// only All Commits contains).
    pub fn forget(&mut self) {
        self.cancel.cancel();
        self.clear();
        self.applied = None;
        self.reading = false;
        self.requested = None;
    }
    pub fn request_focus(&mut self) {
        self.focus = true;
    }
    /// The read for `requested` published its page.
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
    /// Esc in a field cleared the filter; the list takes focus.
    pub escaped: bool,
}

/// Draw the bar for one tab. Its height never changes with the filter state.
pub(super) fn show(
    ui: &mut egui::Ui,
    tab: u64,
    worktree: &std::path::Path,
    state: &mut State,
    references: &[shovel_core::git::Reference],
    palette: &workspace_style::Palette,
) -> Bar {
    let mut escaped = false;
    let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
    ui.horizontal(|ui| {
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
        let branch = egui::ComboBox::from_id_salt(field_id(tab, "branch"))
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
        if state.reference != before {
            state.edited();
            state.edited = None;
        }
        let status_width = ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap(strings::text("HistoryFiltering"), font.clone(), palette.text).size().x
        });
        let clear_width = 60.;
        let fields = (ui.available_width() - status_width - clear_width - 4. * ui.spacing().item_spacing.x).max(180.);
        let mut changed = false;
        for (key, hint, value, share) in [
            ("author", "HistoryFilterAuthor", &mut state.author, 0.25),
            ("message", "HistoryFilterMessage", &mut state.message, 0.45),
            ("path", "HistoryFilterPath", &mut state.path, 0.30),
        ] {
            let output = egui::TextEdit::singleline(value)
                .id(field_id(tab, key))
                .hint_text(strings::text(hint))
                .desired_width(fields * share)
                .show(ui);
            let response = output.response;
            name(ui, &response, hint);
            changed |= response.changed();
            if escape && (response.has_focus() || response.lost_focus()) {
                escaped = true;
            }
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
        if clear.clicked() {
            state.clear();
        }
        let status = if state.pending(worktree) { strings::text("HistoryFiltering") } else { String::new() };
        ui.add_sized([status_width, ui.spacing().interact_size.y], egui::Label::new(RichText::new(status).color(palette.muted)));
    });
    if escaped {
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        state.clear();
    }
    Bar { escaped }
}

fn name(ui: &egui::Ui, response: &egui::Response, key: &str) {
    let label = strings::text(key);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
}

impl Workspace {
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
        if tab.loading || tab.locating.is_some() {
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
        state.requested = wanted.clone();
        let cancel = state.cancel.clone();
        tab.locate_cancel.cancel();
        tab.locating = None;
        tab.loading = true;
        tab.error = None;
        let generation = tab.view.begin();
        let id = tab.id;
        let path = tab.path.clone();
        let sender = self.sender.clone();
        self.spawn_history_read(
            ctx,
            cancel.clone(),
            move || {
                #[cfg(test)]
                history_cache::tests::wait_for_read(&history.snapshot.worktree);
                let git = git.as_ref().clone().with_foreground_reads(true);
                match history_view::read_filter(&git, &history, &path, wanted.as_ref(), &cancel) {
                    Ok(history_view::Filtered::Page(page)) => Event::Filtered(id, generation, Box::new(page)),
                    Ok(history_view::Filtered::Reloaded(read, remotes)) => {
                        let _ = sender.send(Event::Remotes(id, generation, remotes));
                        Event::Loaded(id, generation, read, true, Vec::new())
                    }
                    Err(failure) => Event::Failed(id, generation, failure),
                }
            },
            move || Event::Failed(id, generation, history_view::Failure::interrupted()),
        );
    }
}

impl Tab {
    /// Show the first page of a new filter. Views saved per page offset belong
    /// to the previous list; the selected commit stays selected when listed.
    pub(super) fn publish_filtered_page(&mut self, page: Page) {
        self.view.filter.loaded();
        self.view.clear_views();
        self.previous.clear();
        let keep = page.entries.iter().any(|entry| Some(&entry.commit.hash) == self.selected.as_ref());
        if !keep {
            self.selected = page.entries.first().map(|entry| entry.commit.hash.clone());
        }
        self.scroll_selected = keep;
        self.page = Some(page);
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
            .zip(self.page.as_ref())
            .and_then(|(head, page)| page.entries.iter().find(|entry| entry.commit.hash == head))
            .map(|entry| entry.graph.color);
    }
}

#[cfg(test)]
#[path = "history_filter_tests.rs"]
mod tests;
