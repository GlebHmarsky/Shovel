//! The commit message: subject and description fields, Commit and Amend, and the amend review.
use super::*;
pub(super) struct CommitReview {
    context: Arc<Context>,
    draft: drafts::Text,
    push: Option<Target>,
}
const SUBJECT_RECOMMENDED: usize = 50;
const MESSAGE_COLUMN: usize = 72;
/// Room around the description's text inside its box, as at the original three-row height.
const DESCRIPTION_PADDING: f32 = 8.;
/// While the description grows, the file lists keep their headers and four rows each.
/// The filter bar (28) above the panes, then each pane's header (28) and four rows (22).
const FILE_LISTS_MINIMUM: f32 = 28. + 2. * (28. + 4. * 22.) + 8.;

/// The description box's measured size. The box grows with its wrapped text, taking
/// height from the file lists above, up to about half of the Local Changes area; then
/// it scrolls. Kept in egui memory per panel. A pass that finds the box or the panel
/// sized wrongly (typing, a restored draft, a new width) is discarded and laid out
/// again before anything is shown, so the box never grows over several frames.
#[derive(Clone, Copy, Default)]
struct DescriptionLayout {
    /// The laid-out text's height (wrapped rows) at the box's current width; zero for up to three rows.
    text: f32,
    /// The height of the edit inside the scroll area.
    scrolled: f32,
    /// The message panel's height without the description box; unknown until measured.
    chrome: Option<f32>,
    /// The description's scroll area.
    scroll: Option<egui::Id>,
    /// The previous pass was discarded to resize the box: clamp its stale scroll offset.
    resized: bool,
}

impl DescriptionLayout {
    /// The box height in a Local Changes `area` this tall: never below the original
    /// three rows, at most half the area while the file lists keep their minimum.
    fn height(&self, area: f32, minimum: f32) -> f32 {
        let panel = (area * 0.5).min(area - FILE_LISTS_MINIMUM);
        let cap = panel - self.chrome.unwrap_or(0.);
        (self.text + DESCRIPTION_PADDING).min(cap).max(minimum)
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
        if !self.working_ready() {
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
    pub(super) fn show_message_panel(&mut self, ui: &mut egui::Ui, commit_shortcut: Option<bool>) {
        let ctx = ui.ctx().clone();
        let panel_id = if self.inline {
            "inline_commit_message"
        } else {
            "commit_message"
        };
        // The area the message shares with the file lists above it.
        let area = ui.available_rect_before_wrap().height();
        let layout_id = ui.scope_id().with((panel_id, "description_layout"));
        let mut layout: DescriptionLayout = ui.data(|d| d.get_temp(layout_id)).unwrap_or_default();
        let minimum = ui.text_style_height(&egui::TextStyle::Monospace) * 3. + DESCRIPTION_PADDING;
        let box_height = layout.height(area, minimum);
        // The panel's frame margins and the separator line it reserves above itself.
        let margins = egui::Frame::side_top_panel(ui.style()).total_margin().sum().y
            + ui.visuals().widgets.noninteractive.bg_stroke.width.round();
        let mut panel = egui::Panel::bottom(panel_id).resizable(false);
        if let Some(chrome) = layout.chrome {
            // Sized to its fields and buttons in this pass, so the panel neither overflows
            // the window nor leaves an empty band under the Commit button.
            panel = panel.exact_size((chrome + box_height).min(area));
        }
        let mut measured = None;
        let message = panel.show(ui, |ui| {
            let top = ui.max_rect().top();
            if let Some(error) = &self.draft_error {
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
            }
            let subject = message_field(ui, &mut self.draft.subject, None).0;
            let (description, sizes) = message_field(
                ui,
                &mut self.draft.description,
                Some(Description {
                    height: box_height,
                    resized: layout.resized.then_some(layout.scroll).flatten(),
                    scrolled: layout.scrolled,
                }),
            );
            if subject.lost_focus()
                && ui.input(|i| {
                    i.events.iter().any(|event| matches!(event, egui::Event::Key {
                        key: egui::Key::Enter, pressed: true, repeat: false, modifiers, ..
                    } if *modifiers == egui::Modifiers::NONE))
                })
            {
                description.request_focus();
            }
            if subject.changed() || description.changed() {
                self.edited();
            }
            if let Some(push) = commit_shortcut {
                self.request_primary_action(push, &ctx);
            }
            let footer = ui.horizontal(|ui| {
                if let Some(kind) = self.recovery_kind() {
                    if self.can_continue() {
                        if ui
                            .button(crate::recovery_ui::continue_label(kind))
                            .on_hover_text(text("RecoveryContinueHelp"))
                            .clicked()
                        {
                            self.request_primary_action(false, &ctx);
                        }
                    } else {
                        ui.weak(text(
                            if !self.loading
                                && !self.refresh_pending
                                && self
                                    .current_context()
                                    .is_some_and(|c| !c.group(Group::Conflicted).is_empty())
                            {
                                "CommitUnresolved"
                            } else {
                                "RecoveryStatusChecking"
                            },
                        ));
                    }
                    return;
                }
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
                let push = ui.input(|input| input.modifiers.shift);
                let label = if push { "CommitAndPush" } else { "Commit" };
                let target = self
                    .push_target()
                    .map(|t| strings::format("CommitPushTarget", &[&t.remote, &t.branch]));
                let reason = self.commit_reason(push);
                let button = ui.add_enabled(reason.is_none(), egui::Button::new(text(label)));
                // With Shift held the push target is written beside the button.
                let button = if push { button } else { button.on_hover_text(text("CommitReady")) };
                if button.on_disabled_hover_text(text(reason.unwrap_or(label))).clicked() {
                    self.request_commit(push, &ctx);
                }
                if push {
                    let target = target.unwrap_or_else(|| text("CommitNoUpstream"));
                    ui.add(egui::Label::new(egui::RichText::new(target).small()).truncate());
                }
            });
            // The content's own extent: the panel's minimum height would inflate `min_rect`.
            // One item gap under the footer keeps the Commit button off the window's edge.
            let chrome = footer.response.rect.bottom() - top - box_height + margins
                + crate::workspace_style::spacing::ITEM.y;
            measured = sizes.map(|sizes| (sizes, chrome));
        });
        self.message_height = message.response.rect.height();
        if let Some((measured, chrome)) = measured {
            let previous = layout;
            layout = DescriptionLayout {
                text: measured.text,
                scrolled: measured.scrolled,
                chrome: Some(chrome),
                scroll: Some(measured.scroll),
                resized: false,
            };
            let height = layout.height(area, minimum);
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
    /// The scroll area of a box that was just resized: its offset may point past the end.
    resized: Option<egui::Id>,
    /// The edit's height inside the scroll area at the last measurement.
    scrolled: f32,
}

/// What laying out the description measured.
struct Measured {
    /// The wrapped text's height.
    text: f32,
    /// The edit's height inside the scroll area.
    scrolled: f32,
    scroll: egui::Id,
}

/// Draws the subject (`None`) or the description field, which also reports its measurements.
fn message_field(
    ui: &mut egui::Ui,
    value: &mut String,
    description: Option<Description>,
) -> (egui::Response, Option<Measured>) {
    let mut measured = None;
    let label = ui
        .horizontal(|ui| {
            ui.label(text(if description.is_some() {
                "CommitDescription"
            } else {
                "CommitSubject"
            }))
            .id
        })
        .inner;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let output = if let Some(description) = description {
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("commit_description")
            .auto_shrink([false, false])
            .max_height(description.height)
            .min_scrolled_height(description.height);
        let limit = (description.scrolled - description.height).max(0.);
        if let Some(id) = description.resized
            && let Some(state) = egui::scroll_area::State::load(ui.ctx(), id)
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
                .desired_rows(3)
                .font(font.clone())
                .desired_width(f32::INFINITY)
                .show(ui)
        });
        measured = Some(Measured {
            // Up to three rows fit the original box. Measured rows can be a fraction of a
            // pixel taller than the style's row height, which must not nudge that box.
            text: if scroll.inner.galley.rows.len() > 3 {
                scroll.inner.galley.size().y
            } else {
                0.
            },
            scrolled: scroll.content_size.y,
            scroll: scroll.id,
        });
        // The 72-column guide of the description: Git's body wrap width, in the field's
        // monospace font. Text may run past it.
        let output = scroll.inner;
        // Inside the box's frame, not just the text: the guide shows before text reaches it.
        let inside = output.response.response.rect.shrink2(egui::vec2(ui.spacing().button_padding.x, 1.));
        let clip = inside.intersect(scroll.inner_rect);
        let guide = output.galley_pos.x
            + ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * MESSAGE_COLUMN as f32;
        if clip.x_range().contains(guide) && clip.is_positive() {
            let border = crate::workspace_style::Palette::current(ui).border;
            ui.painter()
                .with_clip_rect(clip)
                .vline(guide, clip.y_range(), egui::Stroke::new(1., border));
        }
        output
    } else {
        subject_field(ui, value, font)
    };
    (output.response.response.labelled_by(label), measured)
}

/// Room the subject keeps free at its right edge, right of the counter, for the
/// recent-messages button (none yet).
const SUBJECT_TRAILING: f32 = 0.;

/// The subject: any length, with a counter of the characters left of the recommended 50
/// inside the field at its right edge. Typed text never runs under the counter.
fn subject_field(ui: &mut egui::Ui, value: &mut String, font: egui::FontId) -> egui::text_edit::TextEditOutput {
    let small = egui::TextStyle::Small.resolve(ui.style());
    let measure = |ui: &egui::Ui, count: &str| {
        ui.fonts_mut(|fonts| fonts.layout_no_wrap(count.to_owned(), small.clone(), egui::Color32::PLACEHOLDER))
            .size()
            .x
    };
    let gap = ui.spacing().item_spacing.x;
    // Room for "-999"; a longer count widens it in the next frame.
    let counter = measure(ui, "-999").max(measure(ui, &subject_counter(value.chars().count())));
    let padding = ui.spacing().button_padding;
    let reserve = (padding.x + gap + counter + SUBJECT_TRAILING).ceil().min(f32::from(i8::MAX));
    let output = egui::TextEdit::singleline(value)
        .font(font)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin {
            left: padding.x as i8,
            right: reserve as i8,
            top: padding.y as i8,
            bottom: padding.y as i8,
        })
        .show(ui);
    let length = value.chars().count();
    if length > 0 {
        let rect = output.response.response.rect;
        let strip = egui::Rect::from_min_max(
            egui::pos2(rect.right() - reserve + gap, rect.top()),
            egui::pos2(rect.right() - padding.x - SUBJECT_TRAILING, rect.bottom()),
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
    output
}

/// Characters left of the recommended subject length; negative past it.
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
