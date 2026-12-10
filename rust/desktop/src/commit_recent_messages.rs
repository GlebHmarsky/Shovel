//! The subject's recent-messages list: the user's own commits in this repository on any
//! branch (matched by `user.email`) and messages of commits that failed, newest first;
//! with "Show from all repositories" also commits made through Shovel elsewhere, from
//! Shovel's own log (`drafts::recent_messages`). Choosing one fills the subject and the
//! description; one Ctrl+Z puts back what they held.
use super::*;
use std::sync::Mutex;

/// The list's state, kept in egui memory per Local Changes view (the editor owns no field
/// for it): workers fill it, the message box draws it.
#[derive(Default)]
struct Inner {
    open: bool,
    selected: usize,
    generation: u64,
    loading: bool,
    messages: Vec<drafts::Message>,
    error: Option<String>,
    save_error: Option<String>,
    /// The text a chosen message replaced, and that message: one Ctrl+Z puts the text back
    /// while the fields still hold the message.
    undo: Option<(drafts::Text, drafts::Text)>,
}

#[derive(Clone, Default)]
pub(super) struct Recent(Arc<Mutex<Inner>>);

/// Room a row leaves between the subject and its note ("Not committed", or another
/// repository's folder name).
const NOTE_GAP: f32 = 12.;
/// The widest a note may be, as a share of the row; a longer one is cut short.
const NOTE_SHARE: f32 = 0.4;
/// The separator's height above the checkbox.
const SEPARATOR: f32 = 6.;
/// Rows shown before the list scrolls.
const VISIBLE_ROWS: f32 = 12.;

impl Editor {
    fn recent(&self, ctx: &egui::Context) -> Recent {
        let id = egui::Id::unique(("commit_recent_messages", &self.path));
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Recent>(id).clone())
    }

    pub(super) fn recent_open(&self, ctx: &egui::Context) -> bool {
        self.recent(ctx).0.lock().unwrap().open
    }

    /// This worktree: the folder whose commits the list reads, and that Shovel's log names.
    fn recent_root(&self) -> PathBuf {
        self.context
            .as_ref()
            .map_or_else(|| self.path.clone(), |c| c.repository.worktree.clone())
    }

    /// The "Show from all repositories" choice the checkbox made since the last call, for
    /// the workspace to save and pass to every Local Changes.
    pub fn take_recent_scope_change(&mut self) -> Option<bool> {
        std::mem::take(&mut self.recent_all_repositories.1).then_some(self.recent_all_repositories.0)
    }

    pub fn apply_recent_scope(&mut self, settings: &shovel_core::settings::Settings) {
        self.recent_all_repositories.0 = settings.commit_recent_all_repositories();
    }

    /// Opens the list and reads it again on a worker: `git log` for the user's commits,
    /// the kept failed messages and, with the box ticked, Shovel's log.
    fn open_recent(&mut self, ctx: &egui::Context) {
        let recent = self.recent(ctx);
        let generation = {
            let mut inner = recent.0.lock().unwrap();
            inner.open = true;
            inner.selected = 0;
            inner.generation += 1;
            inner.loading = true;
            inner.error = None;
            inner.generation
        };
        let git = self.git.clone();
        let root = self.recent_root();
        let identity = self.identity.clone();
        let store = self.store.clone();
        let scope = (self.recent_all_repositories.0, self.recent_keep_typed);
        let cancel = Cancellation::default();
        let lease = self.read_workers.start(cancel.clone());
        let (shared, worker_ctx) = (recent.clone(), ctx.clone());
        let worker = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let (messages, failed) = drafts::recent_messages(&git, &root, &store, identity.as_ref(), scope, &cancel);
            let mut inner = shared.0.lock().unwrap();
            if inner.generation == generation {
                inner.loading = false;
                inner.messages = messages;
                inner.error = failed.then(|| text("CommitRecentFailed"));
            }
            drop(inner);
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let mut inner = recent.0.lock().unwrap();
            inner.loading = false;
            inner.error = Some(text("CommitRecentFailed"));
        }
    }

    /// Keeps `text` as an uncommitted message, on a worker: a failed commit's message, or
    /// text the user replaced or cleared (dropped unless Settings keeps typed messages).
    pub(crate) fn remember_message(&self, text: drafts::Text, kept: drafts::Kept, ctx: &egui::Context) {
        let Some(identity) = self.identity.clone() else {
            return;
        };
        let typed = self.recent_keep_typed;
        if !kept.recorded(typed) || (text.subject.trim().is_empty() && text.description.trim().is_empty()) {
            return;
        }
        self.recent_store_write(ctx, move |store| store.remember(&identity, &text, kept, typed, &Cancellation::default()));
    }

    /// Adds a commit just made here to Shovel's own log, on a worker, for the lists of
    /// other repositories.
    pub(crate) fn log_commit(&self, text: drafts::Text, ctx: &egui::Context) {
        let root = self.recent_root();
        self.recent_store_write(ctx, move |store| store.log_commit(&root, &text, &Cancellation::default()));
    }

    /// Runs `write` on a worker; its error shows under the list.
    fn recent_store_write(
        &self,
        ctx: &egui::Context,
        write: impl FnOnce(&drafts::Store) -> Result<(), drafts::Error> + Send + 'static,
    ) {
        let recent = self.recent(ctx);
        let store = self.store.clone();
        let lease = self.read_workers.start_required();
        let worker_ctx = ctx.clone();
        let _ = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let result = write(&store);
            recent.0.lock().unwrap().save_error = result.err().map(|error| {
                strings::format(&error.to_string(), &[&store.directory.to_string_lossy()])
            });
            worker_ctx.request_repaint();
        });
    }

    /// Ctrl+Z in either field while they still hold a chosen message puts back the text
    /// it replaced, both fields at once. Runs before the fields take the key.
    pub(super) fn undo_recent(&mut self, ui: &egui::Ui, subject: egui::Id, description: egui::Id) {
        let recent = self.recent(ui.ctx());
        let mut inner = recent.0.lock().unwrap();
        let Some((previous, chosen)) = &inner.undo else {
            return;
        };
        if self.draft != *chosen {
            inner.undo = None;
            return;
        }
        let focused = ui.memory(|memory| memory.has_focus(subject) || memory.has_focus(description));
        if focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            self.draft = previous.clone();
            inner.undo = None;
            drop(inner);
            forget_undo(ui.ctx(), &[subject, description]);
            place_caret(ui.ctx(), subject, self.draft.subject.chars().count());
            self.edited();
        }
    }

    /// The button's click opens or closes the list; the list under `field` (the subject)
    /// takes `keys` and returns the chosen message's text.
    pub(super) fn show_recent(
        &mut self,
        ui: &egui::Ui,
        owner: egui::Id,
        button: &egui::Response,
        field: egui::Rect,
        keys: &[egui::Event],
    ) -> Option<drafts::Text> {
        let ctx = ui.ctx().clone();
        let recent = self.recent(&ctx);
        if button.clicked() {
            if recent.0.lock().unwrap().open {
                recent.0.lock().unwrap().open = false;
            } else {
                self.open_recent(&ctx);
            }
        }
        let mut inner = recent.0.lock().unwrap();
        if !inner.open {
            return None;
        }
        let count = inner.messages.len();
        let mut chosen = None;
        for _ in 0..keys::presses(keys, egui::Key::ArrowDown) {
            inner.selected = (inner.selected + 1).min(count.saturating_sub(1));
        }
        for _ in 0..keys::presses(keys, egui::Key::ArrowUp) {
            inner.selected = inner.selected.saturating_sub(1);
        }
        if keys::pressed(keys, egui::Key::Escape, false) || keys::pressed(keys, egui::Key::Enter, true) {
            inner.open = false;
            return None;
        }
        if keys::pressed(keys, egui::Key::Enter, false) {
            chosen = inner.messages.get(inner.selected).map(|m| m.text.clone());
            inner.open = false;
            return chosen;
        }
        let palette = crate::workspace_style::Palette::current(ui);
        let row = ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body) + 8.);
        // The frame, the "Show from all repositories" line under a separator, and a line
        // for a note or an error.
        let chrome = 2. * ui.spacing().menu_margin.sum().y + 3. * row + SEPARATOR;
        let mut all = self.recent_all_repositories.0;
        let rows = (count.max(1) as f32).min(VISIBLE_ROWS);
        let (pivot, at, room) = keys::place(&ctx, field.left(), field.top(), field.bottom(), rows * row + chrome);
        let area = egui::Area::new(owner.with("recent_list"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(at)
            .show(&ctx, |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    let width = field.width() - 2. * ui.spacing().menu_margin.leftf();
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.;
                    let weak = |ui: &mut egui::Ui, message: String| {
                        ui.add(egui::Label::new(egui::RichText::new(message).weak()).selectable(false));
                    };
                    if inner.messages.is_empty() {
                        weak(ui, text(if inner.loading { "CommitRecentLoading" } else { "CommitRecentEmpty" }));
                    }
                    let height = (row * rows).min(room - chrome).max(row);
                    egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                        for index in 0..inner.messages.len() {
                            let message = &inner.messages[index];
                            let (rect, response) = ui.allocate_exact_size(egui::vec2(width, row), egui::Sense::click());
                            let subject = message.text.subject.clone();
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::Button, true, index == inner.selected, &subject)
                            });
                            if response.hovered() && ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO) {
                                inner.selected = index;
                            }
                            if index == inner.selected {
                                ui.painter().rect_filled(rect, crate::workspace_style::radius::SMALL, palette.row_hover);
                                if keys.iter().any(|event| matches!(event, egui::Event::Key { pressed: true, .. })) {
                                    response.scroll_to_me(None);
                                }
                            }
                            let message = &inner.messages[index];
                            let inner_rect = rect.shrink2(egui::vec2(8., 0.));
                            let mut note_width = 0.;
                            if let Some(note) = note(&message.origin) {
                                let mut job = egui::text::LayoutJob::simple_singleline(
                                    note,
                                    egui::TextStyle::Small.resolve(ui.style()),
                                    palette.disabled,
                                );
                                job.wrap = egui::text::TextWrapping::truncate_at_width(inner_rect.width() * NOTE_SHARE);
                                let note = ui.fonts_mut(|fonts| fonts.layout_job(job));
                                note_width = note.size().x + NOTE_GAP;
                                let pos = egui::pos2(inner_rect.right() - note.size().x, rect.center().y - note.size().y / 2.);
                                ui.painter().galley(pos, note, palette.disabled);
                            }
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                message.text.subject.clone(),
                                egui::TextStyle::Body.resolve(ui.style()),
                                egui::Color32::PLACEHOLDER,
                            );
                            job.wrap = egui::text::TextWrapping::truncate_at_width((inner_rect.width() - note_width).max(0.));
                            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                            let color = if index == inner.selected { palette.row_hover_text(palette.text) } else { palette.text };
                            let pos = egui::pos2(inner_rect.left(), rect.center().y - galley.size().y / 2.);
                            ui.painter().galley(pos, galley, color);
                            if response.clicked() {
                                chosen = Some(message.text.clone());
                            }
                        }
                    });
                    ui.separator();
                    ui.checkbox(&mut all, text("CommitRecentAllRepositories"));
                    if let Some(error) = inner.error.clone().or_else(|| inner.save_error.clone()) {
                        ui.add(egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color)).wrap());
                    }
                });
            });
        let outside = ctx.input(|input| {
            input.pointer.any_pressed()
                && input.pointer.interact_pos().is_some_and(|pos| {
                    !area.response.rect.contains(pos) && !button.rect.contains(pos)
                })
        });
        if chosen.is_some() || outside {
            inner.open = false;
        } else {
            keys::claim(&ctx, owner, keys::Popup::Recent);
        }
        drop(inner);
        // The checkbox reads the list again; the old rows stay until the new ones arrive.
        if all != self.recent_all_repositories.0 && chosen.is_none() {
            self.recent_all_repositories = (all, true);
            self.open_recent(&ctx);
        }
        chosen
    }

    /// Fills both fields with `chosen`; the text it replaces is kept as an uncommitted
    /// message and stays one Ctrl+Z away.
    pub(super) fn choose_recent(&mut self, ctx: &egui::Context, chosen: drafts::Text, subject: egui::Id, description: egui::Id) {
        if self.draft == chosen {
            return;
        }
        let previous = std::mem::replace(&mut self.draft, chosen.clone());
        let recent = self.recent(ctx);
        let listed = recent.0.lock().unwrap().messages.iter().any(|m| m.text == previous);
        if !listed {
            self.remember_message(previous.clone(), drafts::Kept::Typed, ctx);
        }
        recent.0.lock().unwrap().undo = Some((previous, chosen));
        forget_undo(ctx, &[subject, description]);
        place_caret(ctx, subject, self.draft.subject.chars().count());
        self.edited();
    }
}

/// The muted note at a row's right: "Not committed", or the folder of the repository a
/// commit made through Shovel elsewhere came from.
fn note(origin: &drafts::Origin) -> Option<String> {
    match origin {
        drafts::Origin::Commit => None,
        drafts::Origin::Failed | drafts::Origin::Typed => Some(text("CommitRecentUncommitted")),
        drafts::Origin::Repository(path) => Some(
            path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
        ),
    }
}

/// Drops the fields' own undo history, so their Ctrl+Z cannot bring back half of a
/// message that one choice replaced as a whole.
fn forget_undo(ctx: &egui::Context, fields: &[egui::Id]) {
    for &id in fields {
        if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
            state.clear_undoer();
            state.store(ctx, id);
        }
    }
}
