//! Activity list, status line, authentication prompt and failure window.
use super::*;

impl Controller {
    pub fn summary(&self, path: &std::path::Path) -> Option<String> {
        let mut runs = self
            .runs
            .iter()
            .rev()
            .filter(|r| !r.background && crate::Workspace::same_path(&r.path, path));
        runs.clone()
            .find(|r| !r.done)
            .or_else(|| runs.next())
            .map(|r| format!("{} · {}", r.title(), r.status))
    }

    pub fn progress(&self, path: &Path, scheduler: &Scheduler) -> Option<String> {
        let runs = self.runs.iter().rev().filter(|run| {
            !run.done && !run.dialog_open && crate::Workspace::same_path(&run.path, path)
        });
        runs.clone().next()?;
        let records = scheduler.active_records();
        let mut running = None;
        let mut waiting = None;
        let mut queued = 0;
        for run in runs {
            if let Some(record) = records
                .iter()
                .find(|record| record.id == run.request)
            {
                if record.running {
                    running.get_or_insert(run);
                } else {
                    waiting.get_or_insert(run);
                    queued += 1;
                }
            }
        }
        let mut message = if let Some(run) = running {
            format!("{} · {}", run.title(), run.status)
        } else {
            strings::format("ActionQueued", &[&waiting?.title()])
        };
        if queued > usize::from(running.is_none()) {
            message.push_str(" · ");
            message.push_str(&strings::format(
                "OperationQueuedCount",
                &[&queued.to_string()],
            ));
        }
        Some(message)
    }

    /// Housekeeping in `path`: staging or unstaging from Local Changes, which never rolls the header.
    pub fn housekeeping(&self, path: &Path) -> bool {
        self.runs.iter().any(|run| {
            !run.done
                && crate::header_status::QUIET_LABELS.contains(&run.label)
                && crate::Workspace::same_path(&run.path, path)
        })
    }

    /// The header's user operation for `path`: the oldest running run, else the oldest waiting
    /// one. A Clone belongs to no open repository, so every header shows it.
    pub fn header_activity(
        &self,
        path: Option<&Path>,
        scheduler: &Scheduler,
    ) -> Option<crate::header_status::Activity> {
        let records = scheduler.active_records();
        let mut running = None;
        let mut waiting = Vec::new();
        for run in self.runs.iter().filter(|run| {
            !run.done
                && !run.dialog_open
                && !run.background
                && !crate::header_status::QUIET_LABELS.contains(&run.label)
                && (run.label == "ActionTitleClone"
                    || path.is_some_and(|path| crate::Workspace::same_path(&run.path, path)))
        }) {
            match records.iter().find(|record| record.id == run.request) {
                Some(record) if record.running => {
                    running.get_or_insert(run);
                }
                Some(_) => waiting.push(run),
                None => {}
            }
        }
        let shown = running.or_else(|| waiting.first().copied())?;
        Some(crate::header_status::Activity {
            request: shown.request,
            label: shown.label,
            target: shown.target.clone(),
            status: shown.status.clone(),
            running: running.is_some(),
            queued: waiting.len() - usize::from(running.is_none()),
            reported: self
                .progress
                .get(&crate::header_status::Key::Run(shown.sequence))
                .or_else(|| self.progress.get(&crate::header_status::Key::Request(shown.request)))
                .unwrap_or_default(),
        })
    }

    fn shown(&self, run: &Run, path: Option<&PathBuf>) -> bool {
        path.is_none_or(|path| crate::Workspace::same_path(&run.path, path))
            && match self.filter {
                ActivityFilter::All => true,
                ActivityFilter::User => !run.background,
                ActivityFilter::Background => run.background,
            }
    }

    pub(super) fn activity_runs<'a>(&'a self, path: Option<&'a PathBuf>) -> impl Iterator<Item = &'a Run> {
        self.runs.iter().rev().filter(move |run| self.shown(run, path))
    }

    /// Automatic fetches the scheduler holds now. Their entries are recorded only when they end,
    /// so these rows show a waiting or running one; a waiting one can be removed.
    fn live_automatic_fetches(records: &[shovel_core::scheduler::Record]) -> Vec<Run> {
        records
            .iter()
            .filter(|record| record.is_automatic_fetch())
            .filter_map(|record| {
                let path = record.key.strip_prefix("automatic-fetch:")?;
                Some(Run {
                    background: true,
                    // Stable across frames, apart from recorded entries, so selection holds.
                    sequence: u64::MAX - record.id,
                    request: record.id,
                    path: PathBuf::from(path),
                    label: "RustAutomaticFetch",
                    target: None,
                    status: text(if record.running {
                        "ActionStageFetching"
                    } else {
                        "OperationWaiting"
                    }),
                    output: String::new(),
                    done: false,
                    dialog_open: false,
                    reopen_commit: None,
                    show_failure: false,
                })
            })
            .collect()
    }

    pub fn activity(
        &self,
        ui: &mut egui::Ui,
        path: Option<&PathBuf>,
        scheduler: &Scheduler,
    ) -> Option<(PathBuf, String)> {
        let key = ui.scope_id().with("selected-run");
        let records = scheduler.active_records();
        let live = Self::live_automatic_fetches(&records);
        let runs: Vec<_> = live
            .iter()
            .rev()
            .filter(|run| self.shown(run, path))
            .chain(self.activity_runs(path))
            .collect();
        let remembered = ui.ctx().data(|data| data.get_temp::<u64>(key));
        let Some(mut selected) = runs
            .iter()
            .copied()
            .find(|run| Some(run.sequence) == remembered)
            .or_else(|| runs.first().copied())
        else {
            ui.label(text("ActivityEmpty"));
            return None;
        };
        let mut reopen = None;
        let width = ui.available_width();
        egui::Panel::left("activity-list")
            .exact_size((width * 0.38).clamp(140., 360.))
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for run in &runs {
                            let root = run.path.to_string_lossy();
                            let root = PathText::new(ui.ctx(), &root);
                            let name = run
                                .path
                                .file_name()
                                .unwrap_or(run.path.as_os_str())
                                .to_string_lossy();
                            let name = PathText::new(ui.ctx(), &name);
                            let label = run.title();
                            let summary = |target| {
                                strings::format("ActivityRunSummary", &[target, &label, &run.status])
                            };
                            let visual = summary(name.visual());
                            let response = ui.add_sized(
                                [ui.available_width(), 24.],
                                egui::Button::selectable(
                                    run.sequence == selected.sequence,
                                    (&visual, egui::Atom::grow()),
                                )
                                .truncate(),
                            );
                            ui.ctx().accesskit_node_builder(response.id, |node| {
                                node.set_value(summary(root.spoken()))
                            });
                            if response
                                .on_hover_text(format!("{visual}\n{}", root.visual()))
                                .clicked()
                            {
                                selected = run;
                                ui.ctx()
                                    .data_mut(|data| data.insert_temp(key, run.sequence));
                            }
                        }
                    });
            });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(selected.title());
                if !selected.done
                    && records
                        .iter()
                        .any(|record| record.id == selected.request && !record.running)
                    && ui.button(text("CancelWaitingRequest")).clicked()
                {
                    scheduler.remove_waiting(selected.request);
                }
                if let Some(failed) = &selected.reopen_commit {
                    if ui.button(text("ReopenCommit")).clicked() {
                        reopen = Some((selected.path.clone(), failed.owner.clone()));
                    }
                    if ui.button(text("CopySubmittedMessage")).clicked() {
                        ui.ctx().copy_text(failed.message.clone());
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::both()
                .id_salt(selected.sequence)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(&selected.status);
                    if !selected.output.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(&selected.output).monospace())
                                .selectable(true),
                        );
                    }
                });
        });
        reopen
    }

    pub fn status(
        &self,
        ui: &mut egui::Ui,
        path: Option<&PathBuf>,
        scheduler: &Scheduler,
    ) -> Option<(PathBuf, String)> {
        let mut reopen = None;
        let records = scheduler.active_records();
        for run in self.activity_runs(path) {
            ui.horizontal(|ui| {
                let path = run.path.to_string_lossy();
                let name = run
                    .path
                    .file_name()
                    .unwrap_or(run.path.as_os_str())
                    .to_string_lossy();
                let path = PathText::new(ui.ctx(), &path);
                let name = PathText::new(ui.ctx(), &name);
                let label = run.title();
                let summary = |target| {
                    strings::format("ActivityRunSummary", &[target, &label, &run.status])
                };
                let row = ui
                    .add(egui::Label::new(summary(name.visual())).selectable(!name.reordered()))
                    .on_hover_text(path.visual());
                ui.ctx()
                    .accesskit_node_builder(row.id, |node| node.set_value(summary(path.spoken())));
                if !run.done
                    && records
                        .iter()
                        .any(|r| r.id == run.request && !r.running)
                    && ui.button(text("CancelWaitingRequest")).clicked()
                {
                    scheduler.remove_waiting(run.request);
                }
                if let Some(failed) = &run.reopen_commit {
                    if ui.button(text("ReopenCommit")).clicked() {
                        reopen = Some((run.path.clone(), failed.owner.clone()));
                    }
                    if ui.button(text("CopySubmittedMessage")).clicked() {
                        ui.ctx().copy_text(failed.message.clone());
                    }
                }
                if !run.output.is_empty() {
                    egui::CollapsingHeader::new(text("ActionOutput"))
                        .id_salt(run.sequence)
                        .show(ui, |ui| {
                            egui::ScrollArea::both().max_height(170.).show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(&run.output).monospace())
                                        .selectable(true),
                                );
                            });
                        });
                }
            });
        }
        reopen
    }

    pub fn show_prompt(&mut self, ctx: &egui::Context) {
        let Some(question) = self.prompts.front_mut() else {
            return;
        };
        let mut reply = None;
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx, egui::Id::unique("authentication"), &text("AuthTitle"), 500., true, true, |ui| {
            let mut entered = false;
            crate::workspace_style::dialog_body(ui, |ui| {
            if let Some(run) = self.runs.iter().find(|r| r.sequence == question.run) {
                let path = run.path.to_string_lossy();
                let path = PathText::new(ctx, &path);
                let label = run.title();
                let context = |target| strings::format("AuthContext", &[target, &label]);
                path_text::label(
                    ui,
                    context(path.visual()),
                    path.reordered().then(|| context(path.spoken())),
                );
            }
            ui.label(text("AuthPromptSource"));
            egui::ScrollArea::vertical()
                .max_height(220.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(&question.prompt.message).selectable(true));
                });
            ui.label(text("RustAuthExplanation"));
            if question.prompt.kind == authentication::Kind::Secret {
                let label = ui.label(text("AuthResponse"));
                let field = ui.make_persistent_id("askpass_response");
                if question.focus && ui.is_visible() && !ui.is_sizing_pass() {
                    ui.memory_mut(|memory| memory.request_focus(field));
                    question.focus = false;
                }
                let mut output = egui::TextEdit::singleline(&mut *question.response)
                    .id(field)
                    .password(true)
                    .char_limit(4096)
                    .show(ui);
                output.state.clear_undoer();
                output.state.store(ctx, output.response.id);
                let response = output.response.response.labelled_by(label.id);
                entered = response.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
            }
            });
            crate::workspace_style::dialog_footer(ui, |ui| {
                let secret = question.prompt.kind == authentication::Kind::Secret;
                let accept = ui.button(text(if secret { "AuthSubmit" } else { "AuthApprove" }));
                let decline = ui.button(text("RustAuthDecline"));
                if !secret {
                    // A host or approval question is the user's call: Enter declines.
                    crate::workspace_style::dialog_initial_focus(ui, (), &[&decline]);
                }
                if decline.clicked() {
                    reply = Some(None);
                } else if secret {
                    if accept.clicked() || entered {
                        reply = Some(Some(question.response.as_bytes().to_vec().into()));
                    }
                } else if accept.clicked() {
                    let response = if question.prompt.kind == authentication::Kind::Confirmation {
                        b"yes".to_vec()
                    } else {
                        vec![]
                    };
                    reply = Some(Some(response.into()));
                }
            });
        });
        if dismissed {
            reply = Some(None);
        }
        if let Some(reply) = reply {
            question.response.zeroize();
            let _ = question.prompt.answer.send(reply);
            self.prompts.pop_front();
        }
    }

    pub(super) fn next_failure(&self) -> Option<usize> {
        if !self.prompts.is_empty() {
            return None;
        }
        self.runs
            .iter()
            .position(|r| r.show_failure && Some(r.sequence) == self.active_failure)
            .or_else(|| self.runs.iter().position(|r| r.show_failure))
    }

    pub fn failure_path(&self) -> Option<&Path> {
        self.next_failure().map(|i| self.runs[i].path.as_path())
    }

    /// Taken once: the user asked to set the Git identity from a failed commit.
    pub fn take_identity_request(&mut self) -> bool {
        std::mem::take(&mut self.identity_requested)
    }

    pub fn show_failure(&mut self, ctx: &egui::Context) {
        let Some(index) = self.next_failure() else {
            return;
        };
        let run = &mut self.runs[index];
        if self.active_failure != Some(run.sequence) {
            let inactive = ctx.input(|i| {
                !i.raw.focused
                    && i.raw
                        .viewports
                        .iter()
                        .all(|(id, info)| *id == i.raw.viewport_id || info.focused == Some(false))
            });
            if inactive {
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::ROOT,
                    egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational,
                    ),
                );
            }
            self.active_failure = Some(run.sequence);
        }
        let mut open = true;
        let mut dismiss = false;
        let mut force = false;
        let offered = self
            .force_offers
            .iter()
            .any(|offer| offer.sequence == run.sequence);
        let title = text("OperationAttentionTitle");
        let window = egui::Window::new(&title)
            .id(egui::Id::unique("operation-failure"))
            .collapsible(false)
            .order(egui::Order::Foreground)
            .default_width(580.);
        crate::workspace_style::show_closable_window(ctx, window, &title, &mut open, |ui| {
                ui.heading(run.title());
                let path = run.path.to_string_lossy();
                let display = PathText::new(ctx, &path);
                if display.reordered() {
                    path_text::label(ui, display.visual().into(), Some(display.spoken().into()));
                    if ui.button(text("FileMenuCopyFull")).clicked() {
                        ctx.copy_text(path.into_owned());
                    }
                } else {
                    ui.add(egui::Label::new(display.visual()).selectable(true));
                }
                ui.add(egui::Label::new(&run.status).selectable(true));
                let output = run.output.trim();
                if !output.is_empty() && output != run.status.trim() {
                    ui.label(text("OperationAttentionLogs"));
                    egui::ScrollArea::both()
                        .id_salt(run.sequence)
                        .max_height(280.)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(output).monospace())
                                    .selectable(true),
                            );
                        });
                }
                if offered {
                    // Pulling first stays the way forward; forcing is the deliberate alternative.
                    ui.label(text("ForcePushRejectedHint"));
                }
                ui.horizontal(|ui| {
                    dismiss = ui.button(text("OperationAttentionDismiss")).clicked();
                    if offered && ui.button(text("ForcePushOffer")).clicked() {
                        force = true;
                        dismiss = true;
                    }
                    if missing_identity(&run.output) || missing_identity(&run.status) {
                        // Git needs user.name and user.email; offer the page that sets them.
                        if ui.button(text("CommitSetIdentity")).clicked() {
                            self.identity_requested = true;
                            dismiss = true;
                        }
                    }
                });
        });
        run.show_failure = open && !dismiss;
        let sequence = run.sequence;
        if force {
            self.request_force_review(sequence);
        }
        if !self.runs[index].show_failure {
            self.active_failure = None;
            ctx.request_repaint();
        }
    }
}
