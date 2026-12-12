//! The commit message: subject and description fields, Amend and the Commit button.
use super::*;
#[path = "commit_message_keys.rs"]
mod keys;
#[path = "commit_recent_messages.rs"]
mod recent;
#[path = "commit_message_suggestions.rs"]
mod suggest;
#[path = "commit_spelling.rs"]
mod spelling;
pub(super) struct CommitReview {
    context: Arc<Context>,
    draft: drafts::Text,
    after: queue::After,
}
const SUBJECT_RECOMMENDED: usize = 50;
const MESSAGE_COLUMN: usize = 72;
/// Room inside the message block around the fields and the Commit button.
const BLOCK_PADDING: i8 = 16;
/// Room around the text inside the subject and the description. Tall enough that a
/// field's own one-line height, not the theme's minimum, decides it, so the subject, the
/// empty description and every added row measure the same.
const FIELD_MARGIN: egui::Vec2 = egui::vec2(8., 6.);
/// Space between the message box and the Commit button row.
const FOOTER_GAP: f32 = 14.;
/// Without a saved maximum, the description grows to this many rows before it scrolls.
const DEFAULT_DESCRIPTION_ROWS: usize = 8;
/// The splitter above the message block reaches this far above and below its top edge.
const SPLITTER_REACH: (f32, f32) = (3., 6.);
/// The saved largest message block height is kept within these bounds when it is read back.
pub(super) const MESSAGE_HEIGHT_LIMITS: (f32, f32) = (60., 4000.);

/// The message block's vertical layout in a left column. The block is as tall as its
/// description's rows need, one row when empty, up to the largest height the splitter above
/// it sets (saved); past that the description scrolls. It grows upwards: the Commit row
/// stays at the column's bottom and the file lists above give it the room. While the
/// splitter is dragged, the block follows the pointer to show that largest height.
struct BlockLayout {
    /// The block's height, padding included.
    height: f32,
    /// The smallest and largest heights the splitter allows in this column.
    range: (f32, f32),
}

impl BlockLayout {
    /// `rows` measures text as the description lays it out ([`description_text_height`]);
    /// `text` is the description's own height from it.
    fn new(ui: &egui::Ui, area: f32, margins: f32, saved: Option<f32>, rows: impl Fn(&str) -> f32, text: f32) -> Self {
        let line = field_height(ui, ui.text_style_height(&egui::TextStyle::Monospace));
        // The subject, the divider and the footer: everything but the description.
        let fixed = margins + line + 1. + FOOTER_GAP + footer_height(ui);
        let description = |text: f32| (text + 2. * FIELD_MARGIN.y).max(line);
        let minimum = fixed + line;
        // The file lists keep their headers and a few rows; a tiny column gives the block all.
        let maximum = (area - file_list::FILE_LISTS_MINIMUM).max(minimum);
        let default = fixed + description(rows(&"\n".repeat(DEFAULT_DESCRIPTION_ROWS - 1)));
        let cap = saved.unwrap_or(default).clamp(minimum, maximum);
        let wanted = fixed + description(text);
        // Rounded up to whole pixels, so the description is never a fraction of a pixel
        // shorter than its text, which would scroll it by that fraction.
        let pixels = ui.ctx().pixels_per_point();
        let height = ((wanted.clamp(minimum, cap) * pixels).ceil() / pixels).min(maximum).min(area);
        Self { height, range: (minimum, maximum) }
    }
}

/// The height of the description's text laid out as its field lays it out at `wrap`
/// points wide: every row, wrapped ones and an empty last line included. The block is sized
/// from it before the field is drawn.
fn description_text_height(ui: &egui::Ui, text: &str, font: &egui::FontId, wrap: f32) -> f32 {
    let line = ui.fonts_mut(|fonts| fonts.row_height(font)) + ui.spacing().extra_text_line_spacing;
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), egui::Color32::PLACEHOLDER, wrap);
    job.keep_trailing_whitespace = true;
    for section in &mut job.sections {
        section.format.line_height = Some(line);
    }
    // Like the field, never less than one row.
    ui.fonts_mut(|fonts| fonts.layout_job(job)).size().y.max(line)
}

/// The Commit button row's height: a button's.
fn footer_height(ui: &egui::Ui) -> f32 {
    let text = ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y;
    text.max(ui.spacing().interact_size.y).ceil()
}

impl Editor {
    pub(super) fn push_target(&self) -> Option<&Target> {
        let repository = &self.context.as_ref()?.repository;
        repository
            .upstream_target
            .as_ref()
            .filter(|target| repository.remotes.contains(&target.remote))
    }
    pub(super) fn commit_reason(&self, push: bool) -> Option<&'static str> {
        let Some(context) = &self.context else {
            return Some("CommitWaitForRead");
        };
        if self.stash_holding() {
            Some("CommitStashRunning")
        } else if !self.working_ready() {
            Some("CommitWaitForRead")
        } else if self.committing() {
            Some("CommitRunning")
        } else if push && self.push_target().is_none() {
            Some("CommitNoUpstream")
        } else if self.draft.subject.trim().is_empty() {
            Some("CommitMessageRequired")
        } else if self.draft.message().len() > 65536 {
            Some("CommitMessageLimit")
        } else if !context.group(Group::Conflicted).is_empty() {
            Some("CommitUnresolved")
        } else if !context.repository.operations.is_empty() {
            Some("ActionSequence")
        } else if !self.amend
            && context.repository.operations != ["merge"]
            && context.group(Group::Staged).is_empty()
            && !self.queue.has_stage()
        {
            Some("CommitNothingStaged")
        } else {
            None
        }
    }
    /// Why the Commit chevron's `then` cannot run now: Commit's own reasons, and for Sync
    /// another transfer in this repository, which would refuse it.
    fn then_reason(&self, then: Then, ctx: &egui::Context) -> Option<&'static str> {
        self.commit_reason(then != Then::Nothing).or_else(|| {
            let worktree = &self.context.as_ref()?.repository.worktree;
            (then == Then::Sync
                && crate::operations::NetworkBusy::read(ctx).busy(crate::operations::NetworkAction::Sync, worktree))
            .then_some("NetworkBusyOther")
        })
    }
    pub(super) fn request_commit(&mut self, push: bool, ctx: &egui::Context) {
        self.request_commit_then(if push { Then::Push } else { Then::Nothing }, ctx);
    }
    pub(super) fn request_commit_then(&mut self, then: Then, ctx: &egui::Context) {
        if self.has_prompt() || self.file_menu.is_some() || self.then_reason(then, ctx).is_some() {
            return;
        }
        let review = CommitReview {
            context: self.context.clone().unwrap(),
            draft: self.draft.clone(),
            after: match then {
                Then::Nothing => queue::After::Nothing,
                Then::Push => self.push_target().cloned().map_or(queue::After::Nothing, queue::After::Push),
                Then::Sync => queue::After::Sync,
            },
        };
        // Amend runs without a review, as in Fork: the button names it, and a pushed last
        // commit is pointed out beside it.
        self.submit_commit(review, self.amend, ctx);
    }
    pub(super) fn request_primary_action(&mut self, push: bool, ctx: &egui::Context) {
        if self.recovery_kind().is_some() {
            if !push && self.can_continue() {
                self.continue_request = self.context.clone();
            }
        } else {
            self.request_commit(push, ctx);
        }
    }
    pub(super) fn submit_commit(&mut self, review: CommitReview, amend: bool, ctx: &egui::Context) {
        let action = Action::Commit {
            message: review.draft.message(),
            amend,
        };
        self.submit_captured(action, review.context, Some(review.draft), review.after, ctx);
    }
    /// The message block at the bottom of the left column, as tall as its description needs
    /// up to the height the splitter above it sets (see [`BlockLayout`]): the subject and
    /// description in one box, then Amend and the Commit button.
    pub(super) fn show_message_panel(&mut self, ui: &mut egui::Ui, commit_shortcut: Option<bool>) {
        let ctx = ui.ctx().clone();
        let panel_id = if self.inline {
            "inline_commit_message"
        } else {
            "commit_message"
        };
        // The left column the message shares with the file lists above it.
        let column = ui.available_rect_before_wrap();
        let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(BLOCK_PADDING);
        // The frame's margins and the separator line the panel reserves above itself.
        let margins = frame.total_margin().sum().y
            + ui.visuals().widgets.noninteractive.bg_stroke.width.round();
        // The description wraps at the block's inner width less the field's own margins.
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let wrap = column.width() - frame.total_margin().sum().x - 2. * FIELD_MARGIN.x;
        let measure = |ui: &egui::Ui, text: &str| description_text_height(ui, text, &font, wrap);
        let rows = measure(ui, &self.draft.description);
        let mut layout = BlockLayout::new(ui, column.height(), margins, self.message_area, |text| measure(ui, text), rows);
        layout.height = self.message_splitter(ui, column, &layout, ui.scope_id().with((panel_id, "splitter")));
        let panel = egui::Panel::bottom(panel_id).resizable(false).frame(frame).exact_size(layout.height);
        let message = panel.show(ui, |ui| {
            let inner = ui.max_rect();
            let footer = egui::Rect::from_min_max(egui::pos2(inner.left(), inner.bottom() - footer_height(ui)), inner.max);
            if let Some(error) = self.draft_error.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    if self.draft_dirty
                        && ui
                            .add_enabled(
                                !self.action_busy() && !self.draft_saving,
                                egui::Button::new(text("CommitDraftCopy")),
                            )
                            .clicked()
                    {
                        self.begin_draft_copy(ui.ctx(), rfd::FileDialog::pick_folder);
                    }
                });
            }
            let ids = (ui.make_persistent_id("commit_subject"), ui.make_persistent_id("commit_description"));
            // The keys an open popup took from this pass (see `keys`).
            let owner = egui::Id::unique(("commit_message", &self.path));
            let (popup, keys) = keys::take(&ctx, owner).unzip();
            let keys = keys.unwrap_or_default();
            self.undo_recent(ui, ids.0, ids.1);
            let focused = ui.memory(|memory| memory.has_focus(ids.0) || memory.has_focus(ids.1));
            let summon = focused && keys::take_summon(&ctx);
            let before = focused.then(|| self.draft.clone());
            let fields = message_box(ui, ids, &mut self.draft, footer.top() - FOOTER_GAP);
            if fields.changed {
                self.edited();
                // Text the user cleared stays in the recent messages when Settings keeps typed messages.
                if let Some(before) = before.filter(|before| !before.is_empty() && self.draft.is_empty()) {
                    self.remember_message(before, drafts::Kept::Typed, &ctx);
                }
            }
            let none: &[egui::Event] = &[];
            let pick = |wanted| if popup == Some(wanted) { keys.as_slice() } else { none };
            if let Some(chosen) =
                self.show_recent(ui, owner, &fields.recent, fields.subject, pick(keys::Popup::Recent))
            {
                self.choose_recent(&ctx, chosen, ids.0, ids.1);
            }
            let caret = fields.caret.filter(|_| !self.recent_open(&ctx));
            self.suggest(ui, owner, caret, pick(keys::Popup::Suggestions), ids, summon);
            self.spell(ui, owner, &fields.shown, pick(keys::Popup::Spelling));
            if let Some(push) = commit_shortcut {
                self.request_primary_action(push, &ctx);
            }
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(footer).layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| self.message_footer(ui, &ctx),
            );
        });
        self.message_height = message.response.rect.height();
        // Typing, a paste or a chosen message gave the description more or fewer rows after
        // this pass sized the block for the old text: this pass is drawn again at the new
        // size before anything is shown, so the box never shows a frame too short or tall.
        if measure(ui, &self.draft.description) != rows {
            ctx.request_discard("commit description rows");
        }
    }

    /// The splitter on the message block's top edge, between the Staged list and the box:
    /// dragging it sets the block's largest height (saved with the layout), within
    /// `layout.range`; meanwhile the block is drawn that tall. Registered before the block
    /// and the lists, so the box's fields stay on top of it.
    fn message_splitter(&mut self, ui: &egui::Ui, column: egui::Rect, layout: &BlockLayout, id: egui::Id) -> f32 {
        let top = column.bottom() - layout.height;
        let strip = egui::Rect::from_x_y_ranges(column.x_range(), top - SPLITTER_REACH.0..=top + SPLITTER_REACH.1);
        let response = ui.interact(strip, id, egui::Sense::drag());
        let name = strings::text("CommitResizeMessage");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, ui.is_enabled(), &name));
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) else {
            return layout.height;
        };
        // Where the edge was grabbed, so it follows the pointer without jumping.
        if response.drag_started() {
            ui.data_mut(|data| data.insert_temp(id, pointer.y - top));
        }
        let grab = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(0.);
        let (minimum, maximum) = layout.range;
        let height = (column.bottom() - (pointer.y - grab)).clamp(minimum, maximum).min(column.height());
        self.message_area = Some(height);
        height
    }

    /// Amend on the left and the right-aligned Commit button, or Continue while a
    /// sequence is paused.
    fn message_footer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if let Some(kind) = self.recovery_kind() {
            let ready = self.can_continue();
            let unresolved = !self.loading
                && !self.refresh_pending
                && self
                    .current_context()
                    .is_some_and(|c| !c.group(Group::Conflicted).is_empty());
            let rechecking = self.loading || self.refresh_pending || self.has_working_queue();
            // A stage or refresh keeps Continue drawn, disabled, while Local Changes is read
            // again; the checking text shows beside it only after a longer wait.
            self.continue_shown = ready || (self.continue_shown && !unresolved);
            let waiting = !ready && !unresolved && (rechecking || !self.continue_shown);
            let checking = crate::recovery_ui::checking_waited(&mut self.continue_checking, waiting, ctx);
            if self.continue_shown {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Continue is the way out of the pause: green, like the banner's.
                    let palette = crate::workspace_style::Palette::current(ui);
                    let (fill, label) = crate::workspace_style::continue_control(&palette);
                    if crate::workspace_style::filled_button(
                        ui,
                        ready,
                        egui::Button::new(
                            egui::RichText::new(crate::recovery_ui::continue_label(kind)).strong().color(label),
                        ),
                        fill,
                    )
                    .on_hover_text(text("RecoveryContinueHelp"))
                    .clicked()
                    {
                        self.request_primary_action(false, ctx);
                    }
                    if checking {
                        ui.add(egui::Label::new(egui::RichText::new(text("RecoveryStatusChecking")).weak()).truncate());
                    }
                });
            } else if unresolved || checking {
                ui.add(
                    egui::Label::new(egui::RichText::new(text(if unresolved {
                        "CommitUnresolved"
                    } else {
                        "RecoveryStatusChecking"
                    })).weak())
                    .truncate(),
                );
            }
            return;
        }
        self.continue_shown = false;
        let allow_amend = self.context.as_ref().is_some_and(|c| {
            c.repository.head.is_some() && c.repository.operations.is_empty()
        });
        let mut amend = self.amend;
        if ui
            .add_enabled(
                allow_amend && self.working_ready() && self.draft_loaded,
                egui::Checkbox::new(&mut amend, text("CommitAmend")),
            )
            .on_hover_text(text("CommitAmendHelp"))
            .changed()
        {
            self.set_amend(amend, ctx);
        }
        let amend = self.amend;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let push = ui.input(|input| input.modifiers.shift);
            let label = commit_label(amend, push);
            let reason = self.commit_reason(push);
            let mut chosen = None;
            let button = crate::workspace_style::split_button(
                ui,
                &text(label),
                reason.is_none(),
                egui::vec2(0., footer_height(ui)),
                &text("CommitMoreActions"),
                |ui| {
                    for &then in Then::choices(amend) {
                        let key = then.label(amend);
                        let reason = self.then_reason(then, ui.ctx());
                        let icon = crate::workspace_style::MenuIcon::item(key);
                        let item = crate::context_menu::icon_item(ui, icon, text(key), None, reason.is_none());
                        if item.on_disabled_hover_text(text(reason.unwrap_or(key))).clicked() {
                            chosen = Some(then);
                        }
                    }
                },
            );
            if let Some(then) = chosen {
                self.request_commit_then(then, ctx);
            }
            // With Shift held the push target is written beside the button.
            let button = if push {
                button
            } else {
                button.on_hover_text(text(if amend { "CommitAmendReady" } else { "CommitReady" }))
            };
            // A pending Commit that waits behind another request names it, as Pull does.
            let tip = match reason {
                Some("CommitRunning") => self
                    .commit_waiting_for()
                    .map(|blocker| strings::format("WaitingForTip", &[&blocker])),
                _ => None,
            }
            .unwrap_or_else(|| text(reason.unwrap_or(label)));
            if button.on_disabled_hover_text(tip).clicked() {
                self.request_commit(push, ctx);
            }
            if amend && self.amend_pushed() {
                pushed_warning(ui);
            }
            if push {
                let target = self
                    .push_target()
                    .map(|t| strings::format("CommitPushTarget", &[&t.remote, &t.branch]))
                    .unwrap_or_else(|| text("CommitNoUpstream"));
                ui.add(egui::Label::new(egui::RichText::new(target).small()).truncate());
            }
        });
    }
}

/// What follows a commit: nothing (the Commit button), a plain push of the branch to its
/// upstream, or the toolbar's Sync (fetch, pull, push) with its saved options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    Nothing,
    Push,
    Sync,
}

impl Then {
    /// The Commit chevron's choices. Amend offers no Sync: Sync's pull would rebase the
    /// amended commit onto the pushed one it replaces, duplicating it or conflicting with it.
    fn choices(amend: bool) -> &'static [Self] {
        if amend { &[Self::Push] } else { &[Self::Push, Self::Sync] }
    }

    fn label(self, amend: bool) -> &'static str {
        match self {
            Self::Sync => "CommitAndSync",
            _ => commit_label(amend, self == Self::Push),
        }
    }
}

/// The Commit button's and its menu's label: with Amend ticked it names the commit it replaces.
fn commit_label(amend: bool, push: bool) -> &'static str {
    match (amend, push) {
        (false, false) => "Commit",
        (false, true) => "CommitAndPush",
        (true, false) => "CommitAmendLast",
        (true, true) => "CommitAmendAndPush",
    }
}

/// "Amending commit that has already been pushed", left of the Amend button: a warning
/// sign and one line of text, cut short when the row is narrow, so it never moves anything.
/// A hint, not a question: the amend runs as asked.
fn pushed_warning(ui: &mut egui::Ui) {
    const ICON: f32 = 16.;
    let message = text("CommitAmendPushed");
    let palette = crate::workspace_style::Palette::current(ui);
    let gap = ui.spacing().item_spacing.x;
    let mut job = egui::text::LayoutJob::simple_singleline(
        message.clone(),
        egui::TextStyle::Body.resolve(ui.style()),
        palette.text,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((ui.available_width() - ICON - gap).max(0.));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = egui::vec2(ICON + gap + galley.size().x, ui.available_height());
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let center = rect.center().y;
    crate::workspace_style::paint_icon(
        ui,
        egui::pos2(rect.left() + ICON / 2., center),
        crate::workspace_style::icon::WARNING,
        ICON,
        warning_color(ui),
    );
    let at = egui::pos2(rect.left() + ICON + gap, center - galley.size().y / 2.);
    // Cut short, the hint shows itself whole on hover.
    let tip = if galley.elided { message.clone() } else { text("CommitAmendPushedHelp") };
    ui.painter().galley(at, galley, palette.text);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &message));
    response.on_hover_text(tip);
}

/// Warning orange: the subject counter past 50 and the pushed warning.
fn warning_color(ui: &egui::Ui) -> egui::Color32 {
    crate::workspace_style::warning_color(ui)
}

/// What the message box did in this pass.
struct Fields {
    changed: bool,
    /// The recent-messages button inside the subject.
    recent: egui::Response,
    /// The subject's row: its field and the button.
    subject: egui::Rect,
    /// The focused field's caret, when nothing is selected.
    caret: Option<suggest::Caret>,
    /// The subject and the description as drawn, for spell check.
    shown: [spelling::Shown; 2],
}

/// A field one row of `row` high: the subject, and the empty description.
fn field_height(ui: &egui::Ui, row: f32) -> f32 {
    (row + 2. * FIELD_MARGIN.y).max(ui.spacing().interact_size.y)
}

/// Names a field for screen readers with a label that is not drawn: the placeholder
/// inside the field is its visible label, and it goes away as the user types.
fn spoken_label(ui: &egui::Ui, name: &str) -> egui::Id {
    let id = ui.scope_id().with(("spoken-label", name));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Label);
        node.set_value(name);
    });
    id
}

/// A field's placeholder in the field's own font: egui draws a hint in the body font
/// otherwise, a taller row than the monospace text, so the first typed letter jumped up.
fn placeholder(key: &str, font: &egui::FontId) -> egui::RichText {
    egui::RichText::new(text(key)).font(font.clone())
}

/// Puts the caret of the text field `id` at character `index`.
fn place_caret(ctx: &egui::Context, id: egui::Id, index: usize) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(index))));
    state.store(ctx, id);
    ctx.memory_mut(|memory| memory.request_focus(id));
}

/// The subject and the description as one box ending at `bottom`: a thin divider between
/// them, their placeholders inside. The description fills the rest of the box, which the
/// block sized to its rows, and scrolls past its largest height.
/// Enter in the subject moves to the description, Backspace at the very start of the
/// description back to the end of the subject, and a multi-line paste into the subject
/// keeps its first line there and puts the rest in the description.
fn message_box(
    ui: &mut egui::Ui,
    (subject_id, description_id): (egui::Id, egui::Id),
    draft: &mut drafts::Text,
    bottom: f32,
) -> Fields {
    let mut changed = false;
    if ui.memory(|memory| memory.has_focus(description_id))
        && egui::TextEdit::load_state(ui.ctx(), description_id)
            .and_then(|state| state.cursor.char_range())
            .is_some_and(|range| range.primary.index.0 == 0 && range.secondary.index.0 == 0)
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
    {
        place_caret(ui.ctx(), subject_id, draft.subject.chars().count());
    }
    let spill = if ui.memory(|memory| memory.has_focus(subject_id)) {
        split_paste(ui)
    } else {
        None
    };
    let palette = crate::workspace_style::Palette::current(ui);
    let background = ui.painter().add(egui::Shape::Noop);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let (subject, recent, rect, caret, shown) = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let top = ui.cursor().min.y;
            let (subject, recent) = subject_field(ui, subject_id, &mut draft.subject, font.clone());
            let divider = ui.cursor().min.y;
            ui.painter().hline(
                ui.max_rect().x_range(),
                divider + 0.5,
                egui::Stroke::new(1., palette.border),
            );
            ui.add_space(1.);
            let height = (bottom - ui.cursor().min.y).max(0.);
            let (output, clip) = description_field(ui, description_id, &mut draft.description, font, height);
            let rect = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=bottom.max(ui.min_rect().bottom()));
            changed |= output.response.response.changed();
            let caret = [(suggest::Field::Subject, &subject), (suggest::Field::Description, &output)]
                .into_iter()
                .find(|(_, field)| field.response.response.has_focus())
                .and_then(|(field, output)| {
                    let range = output.cursor_range.filter(|range| range.primary == range.secondary)?;
                    let rect = output.galley.pos_from_cursor(range.primary).translate(output.galley_pos.to_vec2());
                    Some(suggest::Caret { field, index: range.primary.index.0, at: rect.left_bottom(), top: rect.top() })
                });
            let shown = |field, id, output: &egui::text_edit::TextEditOutput, clip: egui::Rect| spelling::Shown {
                field,
                id,
                galley: output.galley.clone(),
                pos: output.galley_pos,
                clip: output.text_clip_rect.intersect(clip),
                response: output.response.response.clone(),
            };
            let shown = [
                shown(suggest::Field::Subject, subject_id, &subject, subject.text_clip_rect),
                shown(suggest::Field::Description, description_id, &output, clip),
            ];
            (subject, recent, rect, caret, shown)
        })
        .inner;
    changed |= subject.response.response.changed();
    if subject.response.response.lost_focus()
        && ui.input(|input| {
            input.events.iter().any(|event| matches!(event, egui::Event::Key {
                key: egui::Key::Enter, pressed: true, repeat: false, modifiers, ..
            } if *modifiers == egui::Modifiers::NONE))
        })
    {
        // One Enter acts as two: the commit keeps a blank line under the subject.
        place_caret(ui.ctx(), description_id, 0);
    }
    if let Some(rest) = spill {
        draft.description = if draft.description.is_empty() {
            rest
        } else {
            format!("{rest}\n{}", draft.description)
        };
        changed = true;
    }
    // One box: the fields have no frames of their own. Its border stays grey whether it is
    // hovered or focused; the caret alone shows which field has focus.
    let visuals = ui.visuals();
    ui.painter().set(
        background,
        egui::epaint::RectShape::new(
            rect,
            visuals.widgets.inactive.corner_radius,
            visuals.text_edit_bg_color(),
            visuals.widgets.inactive.bg_stroke,
            egui::StrokeKind::Inside,
        ),
    );
    // The whole row, button included: the recent-messages list is as wide as the box.
    let subject = subject.response.response.rect.union(recent.rect);
    Fields { changed, recent, subject, caret, shown }
}

/// A paste of several lines into the subject: the event keeps the first line, and the
/// rest, from its first non-empty line, is returned for the description.
fn split_paste(ui: &egui::Ui) -> Option<String> {
    ui.input_mut(|input| {
        let mut rest = None;
        for event in &mut input.events {
            if let egui::Event::Paste(pasted) = event
                && let Some((first, more)) = pasted.split_once('\n')
            {
                let more = more.trim_start_matches(['\r', '\n']).to_owned();
                *pasted = first.trim_end_matches('\r').to_owned();
                rest = Some(more).filter(|more| !more.is_empty());
            }
        }
        rest
    })
}

/// The description: exactly `height` high (the block sized it to its rows, up to its
/// largest height), its text scrolling inside past that. The whole area is the text field,
/// so a click under the last line focuses it too.
fn description_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    font: egui::FontId,
    height: f32,
) -> (egui::text_edit::TextEditOutput, egui::Rect) {
    let label = spoken_label(ui, &text("CommitDescription"));
    // The guide goes under the text, which may run past it.
    let guide = ui.painter().add(egui::Shape::Noop);
    let column = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * MESSAGE_COLUMN as f32;
    // The scroll bar floats over the text (egui's `ScrollStyle::floating`, which allocates
    // no width), so one appearing for a long description never narrows or moves the text.
    let scroll = egui::ScrollArea::vertical()
        .id_salt("commit_description")
        .auto_shrink([false, false])
        .max_height(height)
        .min_scrolled_height(height)
        .show(ui, |ui| {
            // The box follows the caret in the same frame, without an animated scroll.
            ui.style_mut().scroll_animation = egui::style::ScrollAnimation::none();
            egui::TextEdit::multiline(value)
                .id(id)
                .desired_rows(1)
                .min_size(egui::vec2(0., height))
                .hint_text(placeholder("CommitDescription", &font))
                .font(font)
                .frame(egui::Frame::NONE.inner_margin(FIELD_MARGIN))
                .desired_width(f32::INFINITY)
                .show(ui)
        });
    // The 72-column guide: Git's body wrap width in the field's monospace font, a faint line
    // the height of the field. It is measured from the field's edge, not from the text, so
    // the placeholder, typing and a growing box never move it; a narrow column hides it.
    let clip = scroll.inner_rect.shrink2(egui::vec2(0., 1.));
    let x = ui.painter().round_to_pixel_center(scroll.inner_rect.left() + FIELD_MARGIN.x + column);
    if clip.x_range().contains(x) && clip.is_positive() {
        let color = crate::workspace_style::Palette::current(ui).border;
        let line = egui::Shape::vline(x, clip.y_range(), egui::Stroke::new(1., color));
        ui.painter().with_clip_rect(clip).set(guide, line);
    }
    let output = scroll.inner;
    output.response.response.clone().labelled_by(label);
    (output, scroll.inner_rect)
}

/// The recent-messages button's side, and its distance from the box's right edge.
const RECENT_BUTTON: f32 = 22.;
const RECENT_INSET: f32 = 3.;
/// Room the subject's text field leaves at the box's right edge for the button, so typed
/// text and the counter never run under it.
const SUBJECT_TRAILING: f32 = RECENT_INSET + RECENT_BUTTON + 2.;

/// The subject: any length, with the characters left of the recommended 50 ("38", "-3") at the
/// text field's right edge, and right of it, still inside the box, the recent-messages
/// button. Typed text never runs under the counter or the button.
fn subject_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    font: egui::FontId,
) -> (egui::text_edit::TextEditOutput, egui::Response) {
    let label = spoken_label(ui, &text("CommitSubject"));
    let small = egui::TextStyle::Small.resolve(ui.style());
    let measure = |ui: &egui::Ui, count: &str| {
        ui.fonts_mut(|fonts| fonts.layout_no_wrap(count.to_owned(), small.clone(), egui::Color32::PLACEHOLDER))
            .size()
            .x
    };
    let gap = ui.spacing().item_spacing.x;
    // Room for "-999"; a longer count widens it in the next frame.
    let counter = measure(ui, &subject_counter(1049)).max(measure(ui, &subject_counter(value.chars().count())));
    let reserve = (FIELD_MARGIN.x + gap + counter).ceil().min(f32::from(i8::MAX));
    let full = ui.available_rect_before_wrap();
    let room = egui::Rect::from_min_max(full.min, egui::pos2(full.right() - SUBJECT_TRAILING, full.bottom()));
    let edit = egui::TextEdit::singleline(value)
        .id(id)
        .hint_text(placeholder("CommitSubject", &font))
        .font(font)
        .desired_width(f32::INFINITY)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin {
            left: FIELD_MARGIN.x as i8,
            right: reserve as i8,
            top: FIELD_MARGIN.y as i8,
            bottom: FIELD_MARGIN.y as i8,
        }));
    let output = ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| edit.show(ui)).inner;
    output.response.response.clone().labelled_by(label);
    let length = value.chars().count();
    if length > 0 {
        let rect = output.response.response.rect;
        let strip = egui::Rect::from_min_max(
            egui::pos2(rect.right() - reserve + gap, rect.top()),
            egui::pos2(rect.right() - FIELD_MARGIN.x, rect.bottom()),
        );
        // A child UI leaves the parent layout cursor where it was.
        ui.new_child(
            egui::UiBuilder::new()
                .max_rect(strip)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        )
        .add(
            egui::Label::new(
                egui::RichText::new(subject_counter(length))
                    .text_style(egui::TextStyle::Small)
                    .color(counter_color(ui, length)),
            )
            .selectable(false),
        )
        .on_hover_text(text("CommitCharactersRemaining"));
    }
    let field = output.response.response.rect;
    let recent = recent_button(ui, egui::Rect::from_x_y_ranges(field.left()..=full.right(), field.y_range()));
    (output, recent)
}

/// The recent-messages button at the right edge of the subject's row `field`.
fn recent_button(ui: &mut egui::Ui, field: egui::Rect) -> egui::Response {
    let rect = egui::Rect::from_center_size(
        egui::pos2(field.right() - RECENT_INSET - RECENT_BUTTON / 2., field.center().y),
        egui::vec2(RECENT_BUTTON, RECENT_BUTTON.min(field.height() - 2.)),
    );
    let label = text("CommitRecentMessages");
    let response = ui.interact(rect, ui.scope_id().with("commit_recent_button"), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let palette = crate::workspace_style::Palette::current(ui);
    if response.hovered() || response.has_focus() {
        let fill = if response.is_pointer_button_down_on() { palette.pressed } else { palette.hover };
        ui.painter().rect_filled(rect, crate::workspace_style::radius::SMALL, fill);
    }
    crate::workspace_style::button_focus(ui, &response, None);
    let color = if ui.is_enabled() { ui.style().interact(&response).fg_stroke.color } else { palette.disabled };
    crate::workspace_style::Icon::RecentMessages.paint(ui, rect.center(), 16., color);
    response.on_hover_text(label)
}

/// The characters left of the recommended 50, counting below zero past it: "38", "0", "-3".
fn subject_counter(length: usize) -> String {
    (SUBJECT_RECOMMENDED as i64 - length as i64).to_string()
}

/// A quiet grey up to 50, then yellow-orange, and red past 72 (50 + 22). High contrast
/// has no status colors: past 50 the counter takes the full text color.
fn counter_color(ui: &egui::Ui, length: usize) -> egui::Color32 {
    let palette = crate::workspace_style::Palette::current(ui);
    let dark = ui.visuals().dark_mode;
    if length <= SUBJECT_RECOMMENDED {
        palette.disabled
    } else if palette.high_contrast || length <= MESSAGE_COLUMN {
        warning_color(ui)
    } else if dark {
        egui::Color32::from_rgb(0xFF, 0x6B, 0x6B)
    } else {
        egui::Color32::from_rgb(0xC4, 0x2B, 0x1C)
    }
}
