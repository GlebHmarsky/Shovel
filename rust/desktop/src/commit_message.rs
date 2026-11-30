//! The commit message: subject and description fields, Commit and Amend, and the amend review.
use super::*;
pub(super) struct CommitReview {
    context: Arc<Context>,
    draft: drafts::Text,
    push: Option<Target>,
}
const SUBJECT_RECOMMENDED: usize = 50;
const MESSAGE_COLUMN: usize = 72;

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
        // Sized to its fields and buttons, so no empty band is left under the Commit button.
        let message = egui::Panel::bottom(if self.inline {
            "inline_commit_message"
        } else {
            "commit_message"
        })
        .resizable(false)
        .show(ui, |ui| {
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
            let subject = message_field(ui, &mut self.draft.subject, false);
            let description = message_field(ui, &mut self.draft.description, true);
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
            ui.horizontal(|ui| {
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
                if ui
                    .add_enabled(reason.is_none(), egui::Button::new(text(label)))
                    .on_hover_text(if push {
                        target.clone().unwrap_or_else(|| text("CommitNoUpstream"))
                    } else {
                        text("CommitReady")
                    })
                    .on_disabled_hover_text(text(reason.unwrap_or(label)))
                    .clicked()
                {
                    self.request_commit(push, &ctx);
                }
                if push {
                    let target = target.unwrap_or_else(|| text("CommitNoUpstream"));
                    ui.add(egui::Label::new(egui::RichText::new(&target).small()).truncate())
                        .on_hover_text(target);
                }
            });
        });
        self.message_height = message.response.rect.height();
    }
    pub(super) fn show_amend_review(&mut self, ctx: &egui::Context) {
        if let Some(review) = &self.confirm_amend {
            let ((confirmed, canceled), dismissed) = crate::workspace_style::show_dialog(
                ctx, egui::Id::unique("confirm_amend"), &text("CommitAmendReview"), 420., true, true, |ui| {
                    crate::workspace_style::dialog_body(ui, |ui| {
                        let branch = review.context.repository.branch.as_deref().unwrap_or("HEAD");
                        let hash = review.context.repository.head.as_deref().unwrap_or("");
                        ui.label(strings::format("CommitConfirmAmend", &[branch, hash.get(..8).unwrap_or(hash)]))
                            .on_hover_text(hash);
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

fn message_field(ui: &mut egui::Ui, value: &mut String, description: bool) -> egui::Response {
    let (label, count_rect) = ui
        .horizontal(|ui| {
            let label = ui.label(text(if description {
                "CommitDescription"
            } else {
                "CommitSubject"
            }));
            let rect = (!description).then(|| {
                ui.allocate_space(egui::vec2(ui.available_width(), label.rect.height()))
                    .1
            });
            (label.id, rect)
        })
        .inner;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let (output, viewport) = if description {
        let height = ui.text_style_height(&egui::TextStyle::Monospace) * 3. + 8.;
        let scroll = egui::ScrollArea::vertical()
            .id_salt("commit_description")
            .auto_shrink([false, true])
            .max_height(height)
            .show(ui, |ui| {
                egui::TextEdit::multiline(value)
                    .desired_rows(3)
                    .font(font.clone())
                    .desired_width(f32::INFINITY)
                    .show(ui)
            });
        (scroll.inner, scroll.inner_rect)
    } else {
        let output = egui::TextEdit::singleline(value)
            .char_limit(MESSAGE_COLUMN)
            .font(font.clone())
            .desired_width(f32::INFINITY)
            .show(ui);
        (output, ui.clip_rect())
    };
    let clip = output.text_clip_rect.intersect(viewport);
    let guide = output.galley_pos.x
        + ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * MESSAGE_COLUMN as f32;
    let palette = crate::workspace_style::Palette::current(ui);
    if clip.x_range().contains(guide) && clip.is_positive() {
        ui.painter().with_clip_rect(clip).vline(
            guide,
            clip.y_range(),
            egui::Stroke::new(1., palette.border),
        );
    }
    if let Some(count_rect) = count_rect {
        let length = value.chars().count();
        let remaining = MESSAGE_COLUMN as i64 - length as i64;
        let color = if length > MESSAGE_COLUMN {
            palette.diff_removed_text
        } else if length > SUBJECT_RECOMMENDED {
            crate::workspace_style::Palette::change_status('M', ui.visuals().dark_mode)
        } else {
            palette.text
        };
        // The count belongs to the label above the edit. Do not move the parent layout cursor.
        ui.place(
            count_rect,
            egui::Label::new(egui::RichText::new(remaining.to_string()).color(color))
                .halign(egui::Align::Max),
        )
        .on_hover_text(text("CommitCharactersRemaining"));
    }
    output.response.response.labelled_by(label)
}
