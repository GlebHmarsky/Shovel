//! The commit message: subject and description fields, Commit and Amend, and the amend review.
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
    push: Option<Target>,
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
/// The description grows a line per line up to this many, then scrolls.
const DESCRIPTION_ROWS: usize = 10;

/// The description's measured size. The box starts one line high, as high as the
/// subject, and grows with its wrapped rows, taking height from the file lists above,
/// up to [`DESCRIPTION_ROWS`] while the lists keep [`file_list::FILE_LISTS_MINIMUM`];
/// then it scrolls. Kept in egui memory per panel. A pass that finds the box or the
/// panel sized wrongly (typing, a restored draft, a new width) is discarded and laid
/// out again before anything is shown, so the box never grows over several frames.
#[derive(Clone, Copy, Default)]
struct DescriptionLayout {
    /// The subject's height as drawn: the empty description's height; zero until measured.
    line: f32,
    /// One text row's height, as measured; zero until measured.
    row: f32,
    /// The height of the edit inside the scroll area: its text and margins.
    scrolled: f32,
    /// The message block's height without the description box; unknown until measured.
    chrome: Option<f32>,
    /// The description's scroll area.
    scroll: Option<egui::Id>,
    /// The previous pass was discarded to resize the box: clamp its stale scroll offset.
    resized: bool,
}

impl DescriptionLayout {
    /// The subject's height, or `line` until it is measured.
    fn line(&self, line: f32) -> f32 {
        if self.line > 0. { self.line } else { line }
    }

    /// The box height in a left column `area` this tall: one line (the subject's height)
    /// for empty text, a row more per row up to [`DESCRIPTION_ROWS`].
    fn height(&self, area: f32, line: f32, row: f32) -> f32 {
        let line = self.line(line);
        let row = if self.row > 0. { self.row } else { row };
        let wanted = self.scrolled.min(line + (DESCRIPTION_ROWS - 1) as f32 * row);
        let cap = area - file_list::FILE_LISTS_MINIMUM - self.chrome.unwrap_or(0.);
        wanted.min(cap).max(line)
    }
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
    pub(super) fn request_commit(&mut self, push: bool, ctx: &egui::Context) {
        if self.has_prompt() || self.file_menu.is_some() || self.commit_reason(push).is_some() {
            return;
        }
        let review = CommitReview {
            context: self.context.clone().unwrap(),
            draft: self.draft.clone(),
            push: if push {
                self.push_target().cloned()
            } else {
                None
            },
        };
        if self.amend {
            self.confirm_amend = Some(review);
        } else {
            self.submit_commit(review, false, ctx);
        }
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
        self.submit_captured(action, review.context, Some(review.draft), review.push, ctx);
    }
    /// The message block at the bottom of the left column: the subject and description
    /// joined in one box, then Amend and the right-aligned Commit button.
    pub(super) fn show_message_panel(&mut self, ui: &mut egui::Ui, commit_shortcut: Option<bool>) {
        let ctx = ui.ctx().clone();
        let panel_id = if self.inline {
            "inline_commit_message"
        } else {
            "commit_message"
        };
        // The left column the message shares with the file lists above it.
        let area = ui.available_rect_before_wrap().height();
        let layout_id = ui.scope_id().with((panel_id, "description_layout"));
        let mut layout: DescriptionLayout = ui.data(|d| d.get_temp(layout_id)).unwrap_or_default();
        let row = ui.text_style_height(&egui::TextStyle::Monospace);
        let line = field_height(ui, row);
        // Whole physical pixels, so a measurement never drifts by a rounding fraction.
        let pixels = ui.ctx().pixels_per_point();
        let snap = move |points: f32| (points * pixels).round() / pixels;
        let box_height = snap(layout.height(area, line, row));
        let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(BLOCK_PADDING);
        // The frame's margins and the separator line the panel reserves above itself.
        let margins = frame.total_margin().sum().y
            + ui.visuals().widgets.noninteractive.bg_stroke.width.round();
        let mut panel = egui::Panel::bottom(panel_id).resizable(false).frame(frame);
        if let Some(chrome) = layout.chrome {
            // Sized to its fields and buttons in this pass, so the panel neither overflows
            // the column nor leaves an empty band under the Commit button.
            panel = panel.exact_size((chrome + box_height).min(area));
        }
        let mut measured = None;
        let message = panel.show(ui, |ui| {
            let top = ui.max_rect().top();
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
            let before = focused.then(|| self.draft.clone());
            let fields = message_box(
                ui,
                ids,
                &mut self.draft,
                Description {
                    height: box_height,
                    line: layout.line(line),
                    resized: layout.resized.then_some(layout.scroll).flatten(),
                    scrolled: layout.scrolled,
                },
            );
            if fields.changed {
                self.edited();
                // Text the user cleared stays in the recent messages.
                if let Some(before) = before.filter(|before| !before.is_empty() && self.draft.is_empty()) {
                    self.remember_message(before, &ctx);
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
            self.suggest(ui, owner, caret, pick(keys::Popup::Suggestions), ids);
            self.spell(ui, owner, &fields.shown, pick(keys::Popup::Spelling));
            if let Some(push) = commit_shortcut {
                self.request_primary_action(push, &ctx);
            }
            ui.add_space(FOOTER_GAP);
            let footer = ui.horizontal(|ui| self.message_footer(ui, &ctx));
            // The content's own extent: the panel's minimum height would inflate `min_rect`.
            let chrome = snap(footer.response.rect.bottom() - top - box_height + margins);
            measured = Some((fields.measured, chrome));
        });
        self.message_height = message.response.rect.height();
        if let Some((measured, chrome)) = measured {
            let previous = layout;
            layout = DescriptionLayout {
                line: snap(measured.line),
                row: measured.row,
                scrolled: measured.scrolled,
                chrome: Some(chrome),
                scroll: Some(measured.scroll),
                resized: false,
            };
            let height = snap(layout.height(area, line, row));
            let stale = (height - box_height).abs() > 0.5
                || previous.chrome.is_none_or(|old| (old - chrome).abs() > 0.5);
            if stale {
                // Typing a line, a restored draft or a new width changed the box: lay the
                // pass out again instead of showing a jump.
                layout.resized = true;
                ctx.request_discard("commit description height");
            }
            ui.data_mut(|d| d.insert_temp(layout_id, layout));
        }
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
                    if ui
                        .add_enabled(ready, egui::Button::new(crate::recovery_ui::continue_label(kind)))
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
        if ui
            .add_enabled(
                allow_amend && self.working_ready(),
                egui::Checkbox::new(&mut self.amend, text("CommitAmend")),
            )
            .changed()
            && self.amend
            && self.draft.is_empty()
            && let Some(context) = &self.context
        {
            let (subject, body) = context
                .head_message
                .split_once('\n')
                .unwrap_or((&context.head_message, ""));
            self.draft = drafts::Text {
                subject: subject.into(),
                description: body.trim_start_matches(['\r', '\n']).into(),
            };
            self.edited();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let push = ui.input(|input| input.modifiers.shift);
            let label = if push { "CommitAndPush" } else { "Commit" };
            let reason = self.commit_reason(push);
            let button = ui.add_enabled(reason.is_none(), egui::Button::new(text(label)));
            // With Shift held the push target is written beside the button.
            let button = if push { button } else { button.on_hover_text(text("CommitReady")) };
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
            if push {
                let target = self
                    .push_target()
                    .map(|t| strings::format("CommitPushTarget", &[&t.remote, &t.branch]))
                    .unwrap_or_else(|| text("CommitNoUpstream"));
                ui.add(egui::Label::new(egui::RichText::new(target).small()).truncate());
            }
        });
    }
    pub(super) fn show_amend_review(&mut self, ctx: &egui::Context) {
        if let Some(review) = &self.confirm_amend {
            let ((confirmed, canceled), dismissed) = crate::workspace_style::show_dialog(
                ctx, egui::Id::unique("confirm_amend"), &text("CommitAmendReview"), 420., true, true, |ui| {
                    crate::workspace_style::dialog_body(ui, |ui| {
                        let branch = review.context.repository.branch.as_deref().unwrap_or("HEAD");
                        let hash = review.context.repository.head.as_deref().unwrap_or("");
                        ui.label(strings::format("CommitConfirmAmend", &[branch, hash.get(..8).unwrap_or(hash)]));
                        if let Some(target) = &review.push {
                            ui.label(strings::format("CommitPushTarget", &[&target.remote, &target.branch]));
                        }
                    });
                    crate::workspace_style::dialog_footer(ui, |ui| {
                        let confirmed = ui.button(text("CommitAmendReview"));
                        let canceled = ui.button(text("ActionCancel"));
                        // Amend rewrites history: Enter cancels until the user moves focus.
                        crate::workspace_style::dialog_initial_focus(ui, (), &[&canceled]);
                        (confirmed.clicked(), canceled.clicked())
                    })
                },
            );
            if confirmed && let Some(review) = self.confirm_amend.take() {
                self.submit_commit(review, true, ctx);
            } else if canceled || dismissed {
                self.confirm_amend = None;
            }
        }
    }
}

/// The description box for this pass, from [`DescriptionLayout`].
struct Description {
    height: f32,
    /// The subject's height: the empty description is as high.
    line: f32,
    /// The scroll area of a box that was just resized: its offset may point past the end.
    resized: Option<egui::Id>,
    /// The edit's height inside the scroll area at the last measurement.
    scrolled: f32,
}

/// What laying out the description measured.
struct Measured {
    /// The subject's height as drawn.
    line: f32,
    /// One row's height.
    row: f32,
    /// The edit's height inside the scroll area.
    scrolled: f32,
    scroll: egui::Id,
}

/// What the message box did in this pass.
struct Fields {
    changed: bool,
    measured: Measured,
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

/// Puts the caret of the text field `id` at character `index`.
fn place_caret(ctx: &egui::Context, id: egui::Id, index: usize) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(index))));
    state.store(ctx, id);
    ctx.memory_mut(|memory| memory.request_focus(id));
}

/// The subject and the description as one box: a thin divider between them, their
/// placeholders inside. Enter in the subject moves to the description, Backspace at the
/// very start of the description back to the end of the subject, and a multi-line paste
/// into the subject keeps its first line there and puts the rest in the description.
fn message_box(
    ui: &mut egui::Ui,
    (subject_id, description_id): (egui::Id, egui::Id),
    draft: &mut drafts::Text,
    description: Description,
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
    let (subject, recent, measured, rect, caret, shown) = ui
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
            let (output, mut measured, clip) =
                description_field(ui, description_id, &mut draft.description, font, description);
            measured.line = subject.response.response.rect.height();
            let rect = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.min_rect().bottom());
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
            (subject, recent, measured, rect, caret, shown)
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
    // One box: the fields have no frames of their own; this one shows hover and focus.
    let visuals = ui.visuals();
    let focused = ui.memory(|memory| memory.has_focus(subject_id) || memory.has_focus(description_id));
    let stroke = if focused {
        crate::workspace_style::text_field_focus_stroke(ui)
    } else if ui.rect_contains_pointer(rect) && ui.is_enabled() {
        visuals.widgets.hovered.bg_stroke
    } else {
        visuals.widgets.inactive.bg_stroke
    };
    ui.painter().set(
        background,
        egui::epaint::RectShape::new(
            rect,
            visuals.widgets.inactive.corner_radius,
            visuals.text_edit_bg_color(),
            stroke,
            egui::StrokeKind::Inside,
        ),
    );
    // The whole row, button included: the recent-messages list is as wide as the box.
    let subject = subject.response.response.rect.union(recent.rect);
    Fields { changed, measured, recent, subject, caret, shown }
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

/// The description: one line high when empty, growing a row per row up to the box
/// height it is given, then scrolling. Also reports its measurements.
fn description_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    font: egui::FontId,
    description: Description,
) -> (egui::text_edit::TextEditOutput, Measured, egui::Rect) {
    let label = spoken_label(ui, &text("CommitDescription"));
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("commit_description")
        .auto_shrink([false, false])
        .max_height(description.height)
        .min_scrolled_height(description.height);
    let limit = (description.scrolled - description.height).max(0.);
    if let Some(scroll_id) = description.resized
        && let Some(state) = egui::scroll_area::State::load(ui.ctx(), scroll_id)
        && state.unclamped_offset().y > limit
    {
        // A box that grew to fit its text must not keep the offset it scrolled to
        // in the discarded pass: that would draw a blank band under the text.
        scroll = scroll.vertical_scroll_offset(limit);
    }
    let scroll = scroll.show(ui, |ui| {
        // The box follows the caret in the same frame, without an animated scroll.
        ui.style_mut().scroll_animation = egui::style::ScrollAnimation::none();
        egui::TextEdit::multiline(value)
            .id(id)
            .desired_rows(1)
            .min_size(egui::vec2(0., description.line))
            .font(font.clone())
            .hint_text(text("CommitDescription"))
            .frame(egui::Frame::NONE.inner_margin(FIELD_MARGIN))
            .desired_width(f32::INFINITY)
            .show(ui)
    });
    let rows = scroll.inner.galley.rows.len().max(1);
    let measured = Measured {
        line: description.line,
        row: scroll.inner.galley.size().y / rows as f32,
        scrolled: scroll.content_size.y,
        scroll: scroll.id,
    };
    // The 72-column guide of the description: Git's body wrap width, in the field's
    // monospace font. Text may run past it.
    let output = scroll.inner;
    let clip = scroll.inner_rect.shrink2(egui::vec2(0., 1.));
    let guide = output.galley_pos.x
        + ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * MESSAGE_COLUMN as f32;
    if clip.x_range().contains(guide) && clip.is_positive() {
        let border = crate::workspace_style::Palette::current(ui).border;
        ui.painter()
            .with_clip_rect(clip)
            .vline(guide, clip.y_range(), egui::Stroke::new(1., border));
    }
    output.response.response.clone().labelled_by(label);
    (output, measured, scroll.inner_rect)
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
        .font(font)
        .hint_text(text("CommitSubject"))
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
    } else if palette.high_contrast {
        palette.text
    } else if length <= MESSAGE_COLUMN {
        if dark {
            egui::Color32::from_rgb(0xF5, 0xA6, 0x23)
        } else {
            egui::Color32::from_rgb(0xB3, 0x5F, 0x00)
        }
    } else if dark {
        egui::Color32::from_rgb(0xFF, 0x6B, 0x6B)
    } else {
        egui::Color32::from_rgb(0xC4, 0x2B, 0x1C)
    }
}
