//! Activity list, status line, authentication prompt and failure window.
use super::*;
use crate::{
    header_status::{Board, Key},
    workspace_style::{Palette, radius, type_scale},
};

/// A waiting request's "waiting for" line shows in the header only once it has waited this
/// long, so a click that starts at once never flashes it (style guide: loading never flashes).
pub(crate) const WAIT_SHOWN: Duration = Duration::from_millis(300);

/// An Activity label as a short action name ("Create stash", "Pull").
fn action_name(label: &str) -> String {
    text(label).trim_end_matches('…').trim_end().to_owned()
}

impl Controller {
    /// The name of the running request `run` waits behind ("Create stash"): the scheduler's
    /// running work in a lane that holds `run`'s, named as Activity names it. `None` when `run`
    /// is not waiting, or waits for something Activity does not list (repository loading).
    fn blocker(&self, run: &Run, records: &[shovel_core::scheduler::Record]) -> Option<String> {
        let own = records.iter().find(|record| record.id == run.request && !record.running)?;
        let holding = records.iter().find(|record| {
            record.running && record.common == own.common && record.lane.conflicts(own.lane)
        })?;
        if holding.is_automatic_fetch() {
            return Some(text("RustAutomaticFetch"));
        }
        let holder = self.runs.iter().find(|other| other.request != 0 && other.request == holding.id)?;
        Some(action_name(holder.label))
    }

    /// Activity's line for a waiting entry: "Waiting for Create stash" while it waits behind a
    /// listed request, otherwise its status.
    fn waiting_status(&self, run: &Run, records: &[shovel_core::scheduler::Record]) -> String {
        match (run.done, self.blocker(run, records)) {
            (false, Some(blocker)) => strings::format("ActivityWaitingFor", &[&blocker]),
            _ => run.status.clone(),
        }
    }

    /// The tooltip of a busy network button: what its own request waits for ("Waiting for:
    /// Create stash"), that it already runs, or the other transfer it waits out ("Available
    /// when Commit and Push ends").
    pub fn busy_tip(&self, action: NetworkAction, path: &Path, scheduler: &Scheduler) -> String {
        let mut transfers = self.runs.iter().filter(|run| {
            !run.done && !run.background && run.network && crate::Workspace::same_path(&run.path, path)
        });
        match transfers.clone().find(|run| action.own().contains(&run.label)) {
            Some(run) => self
                .blocker(run, &scheduler.active_records())
                .map_or_else(|| action.running_tip(), |blocker| strings::format("WaitingForTip", &[&blocker])),
            None => transfers
                .next()
                .map_or_else(|| action.running_tip(), |run| strings::format("NetworkBusyFor", &[&action_name(run.label)])),
        }
    }

    /// The header's second line while a user request in `path` waits behind another: "Pull:
    /// waiting for Create stash", the oldest such request, once it has waited [`WAIT_SHOWN`].
    /// Before then, how long until it shows, so the header can repaint then.
    pub fn header_waiting(&self, path: &Path, scheduler: &Scheduler) -> (Option<String>, Option<Duration>) {
        let records = scheduler.active_records();
        let Some((run, blocker)) = self
            .runs
            .iter()
            .filter(|run| {
                !run.done && !run.dialog_open && !run.background && crate::Workspace::same_path(&run.path, path)
            })
            .find_map(|run| Some((run, self.blocker(run, &records)?)))
        else {
            return (None, None);
        };
        let waited = (Utc::now() - run.started).to_std().unwrap_or_default();
        if waited < WAIT_SHOWN {
            return (None, Some(WAIT_SHOWN - waited));
        }
        (Some(strings::format("HeaderWaitingFor", &[&action_name(run.label), &blocker])), None)
    }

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
            message.push_str(&strings::plural(
                "OperationQueuedCount",
                queued as u64,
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
        self.user_activity(path, &scheduler.active_records(), true).map(|(activity, _)| activity)
    }

    /// The user command waiting or running in `path`, for the spinner on its tab when the tab
    /// is not shown: what the header would show there. A Clone belongs to no tab.
    pub fn tab_work(&self, path: &Path, records: &[shovel_core::scheduler::Record]) -> Option<TabWork> {
        let (activity, started) = self.user_activity(Some(path), records, false)?;
        let busy = crate::header_status::Busy::user(activity);
        let text = match busy.context_line() {
            context if context.is_empty() => busy.title,
            context => strings::format("TabActivity", &[&busy.title, &context]),
        };
        Some(TabWork { text, started })
    }

    /// [`Self::header_activity`] from `records`, with when the shown run was requested.
    fn user_activity(
        &self,
        path: Option<&Path>,
        records: &[shovel_core::scheduler::Record],
        clone: bool,
    ) -> Option<(crate::header_status::Activity, DateTime<Utc>)> {
        let mut running = None;
        let mut waiting = Vec::new();
        for run in self.runs.iter().filter(|run| {
            !run.done
                && !run.dialog_open
                && !run.background
                && !crate::header_status::QUIET_LABELS.contains(&run.label)
                && if run.label == "ActionTitleClone" {
                    clone
                } else {
                    path.is_some_and(|path| crate::Workspace::same_path(&run.path, path))
                }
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
        // Stage, Unstage and Discard never roll the header, but while an operation holds the
        // repository (a long stash) they wait behind it: count them, so a click shows.
        let held = self
            .runs
            .iter()
            .filter(|run| {
                !run.done
                    && crate::header_status::QUIET_LABELS.contains(&run.label)
                    && path.is_some_and(|path| crate::Workspace::same_path(&run.path, path))
                    && records.iter().any(|record| record.id == run.request && !record.running)
            })
            .count();
        let activity = crate::header_status::Activity {
            request: shown.request,
            label: shown.label,
            target: shown.target.clone(),
            status: shown.status.clone(),
            running: running.is_some(),
            queued: waiting.len() - usize::from(running.is_none()) + held,
            reported: self
                .progress
                .get(&crate::header_status::Key::Run(shown.sequence))
                .or_else(|| self.progress.get(&crate::header_status::Key::Request(shown.request)))
                .unwrap_or_default(),
        };
        Some((activity, shown.started))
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
    fn live_automatic_fetches(records: &[shovel_core::scheduler::Record], automatic: &Board) -> Vec<Run> {
        records
            .iter()
            .filter(|record| record.is_automatic_fetch())
            .filter_map(|record| {
                let path = PathBuf::from(record.key.strip_prefix("automatic-fetch:")?);
                Some(Run {
                    target: automatic.automatic(&path).and_then(|reported| reported.remote),
                    status: text(if record.running {
                        "ActionStageFetching"
                    } else {
                        "OperationWaiting"
                    }),
                    // Stable across frames, apart from recorded entries, so selection holds.
                    ..Run::new(u64::MAX - record.id, record.id, path, "RustAutomaticFetch", true)
                })
            })
            .collect()
    }

    /// Where a user entry's worker reports Git's progress: by run for work Activity started, by
    /// request for work another view started (Clone).
    fn live_key(&self, run: &Run) -> Key {
        [Key::Run(run.sequence), Key::Request(run.request)]
            .into_iter()
            .find(|key| self.progress.get(key).is_some())
            .unwrap_or(Key::Run(run.sequence))
    }

    /// A running entry's latest Git progress line ("Writing objects: 60% (9/15)").
    fn live_line(&self, run: &Run, automatic: &Board) -> Option<String> {
        match (run.done, run.background) {
            (true, _) => None,
            (false, true) => automatic.automatic(&run.path)?.line,
            (false, false) => self.progress.get(&self.live_key(run))?.line,
        }
    }

    /// A running entry's output so far, each progress line updated in place.
    fn live_console(&self, run: &Run, automatic: &Board) -> Option<String> {
        match (run.done, run.background) {
            (true, _) => None,
            (false, true) => automatic.automatic_console(&run.path),
            (false, false) => self.progress.console(&self.live_key(run)),
        }
    }

    /// The details status line: how it ended and when ("succeeded 30/11/2026 23:34:31"), or since
    /// when it runs or waits.
    fn moment(ctx: &egui::Context, run: &Run, running: bool) -> String {
        let live_automatic = run.background && !run.done;
        let Some(ended) = run.ended else {
            if live_automatic {
                return run.status.clone();
            }
            let since = crate::dates::local_seconds(ctx, &run.started);
            if !running {
                return strings::format("ActivityStatusWaiting", &[&since]);
            }
            // Its current step first: "Pushing · running since …".
            let running = strings::format("ActivityStatusRunning", &[&since]);
            return strings::format("ActivityStatusEnded", &[&run.status, &running]);
        };
        let when = crate::dates::local_seconds(ctx, &ended);
        match run.ending {
            Some(Ending::Succeeded) => strings::format("ActivityStatusSucceeded", &[&when]),
            Some(Ending::Failed) => strings::format("ActivityStatusFailed", &[&when]),
            Some(Ending::Cancelled) => strings::format("ActivityStatusCancelled", &[&when]),
            Some(Ending::Other) | None => strings::format("ActivityStatusEnded", &[&run.status, &when]),
        }
    }

    pub fn activity(
        &self,
        ui: &mut egui::Ui,
        path: Option<&PathBuf>,
        scheduler: &Scheduler,
        automatic: &Board,
    ) -> Option<(PathBuf, String)> {
        let key = ui.scope_id().with("selected-run");
        let records = scheduler.active_records();
        let live = Self::live_automatic_fetches(&records, automatic);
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
            crate::workspace_style::empty_state(ui, &text("ActivityEmpty"));
            return None;
        };
        // Running once the scheduler started it, or once Git reports for it.
        let running = |run: &Run| {
            records.iter().any(|record| record.id == run.request && record.running)
                || (!run.done && !run.background && self.progress.get(&self.live_key(run)).is_some())
        };
        let mut reopen = None;
        let width = ui.available_width();
        egui::Panel::left("activity-list")
            .exact_size((width * 0.4).clamp(160., 360.))
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        for run in &runs {
                            let entry = Entry {
                                title: run.entry_title(),
                                result: run
                                    .result
                                    .clone()
                                    .or_else(|| self.live_line(run, automatic))
                                    .unwrap_or_else(|| self.waiting_status(run, &records)),
                                failed: run.ending == Some(Ending::Failed),
                                time: (!(run.background && !run.done))
                                    .then(|| crate::dates::clock(ui.ctx(), &run.ended.unwrap_or(run.started))),
                                // The repository only when the list spans several.
                                repository: path.is_none().then_some(run.path.as_path()),
                            };
                            if entry.show(ui, run.sequence == selected.sequence).clicked() {
                                selected = run;
                                ui.ctx().data_mut(|data| data.insert_temp(key, run.sequence));
                            }
                        }
                    });
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let palette = Palette::current(ui);
            ui.horizontal(|ui| {
                ui.strong(selected.entry_title());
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
            let moment = Self::moment(ui.ctx(), selected, running(selected));
            let color = if selected.ending == Some(Ending::Failed) { palette.diff_removed_text } else { palette.muted };
            ui.add(egui::Label::new(RichText::new(moment).color(color)).selectable(true));
            ui.separator();
            // While Git runs, its output so far: each progress line updates in place.
            let console = self.live_console(selected, automatic);
            let shown = console.as_deref().unwrap_or(&selected.output).trim_end();
            egui::ScrollArea::both()
                .id_salt(selected.sequence)
                .auto_shrink([false, false])
                .stick_to_bottom(!selected.done)
                .show(ui, |ui| {
                    if shown.is_empty() {
                        if !selected.done {
                            ui.label(RichText::new(self.waiting_status(selected, &records)).color(palette.muted));
                        }
                    } else {
                        ui.add(egui::Label::new(RichText::new(shown).monospace()).selectable(true));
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
                    crate::workspace_style::collapsing_header(text("ActionOutput"))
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
        let file = authentication::file_in_use(&question.prompt.message)
            .filter(|_| question.prompt.kind == authentication::Kind::FileInUse)
            .map(str::to_owned);
        if let Some(file) = file {
            // Git waits until this is answered: Yes tries again, No stops (Shovel then puts
            // the branch and local changes back), as does closing the dialog.
            let title = text("FileInUseTitle");
            let (_, dismissed) = crate::workspace_style::show_dialog(
                ctx, egui::Id::unique("file-in-use"), &title, 460., true, true, |ui| {
                    crate::workspace_style::dialog_body(ui, |ui| {
                        if let Some(run) = self.runs.iter().find(|r| r.sequence == question.run) {
                            let path = run.path.to_string_lossy();
                            let path = PathText::new(ctx, &path);
                            let label = run.title();
                            let context = |target| strings::format("AuthContext", &[target, &label]);
                            path_text::label(ui, context(path.visual()), path.reordered().then(|| context(path.spoken())));
                        }
                        ui.add(egui::Label::new(strings::format("FileInUseQuestion", &[&file])).selectable(true));
                        ui.label(text("FileInUseHint"));
                    });
                    crate::workspace_style::dialog_footer(ui, |ui| {
                        let yes = ui.button(text("FileInUseYes"));
                        let no = ui.button(text("FileInUseNo"));
                        crate::workspace_style::dialog_initial_focus(ui, (), &[&yes]);
                        if yes.clicked() {
                            reply = Some(Some(Vec::new().into()));
                        } else if no.clicked() {
                            reply = Some(None);
                        }
                    });
                },
            );
            if dismissed {
                reply = Some(None);
            }
            if let Some(reply) = reply {
                let _ = question.prompt.answer.send(reply);
                self.prompts.pop_front();
            }
            return;
        }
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
                crate::workspace_style::text_field_focus(ui, &response);
                entered = crate::workspace_style::field_entered(ui, &response);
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
        let mut dismiss = false;
        let mut force = false;
        let offered = self
            .force_offers
            .iter()
            .any(|offer| offer.sequence == run.sequence);
        // Git needs user.name and user.email; offer the page that sets them.
        let identity = missing_identity(&run.output) || missing_identity(&run.status);
        let (_, closed) = crate::workspace_style::show_dialog(
            ctx,
            egui::Id::unique("operation-failure"),
            &text("OperationAttentionTitle"),
            580.,
            true,
            true,
            |ui| {
                crate::workspace_style::dialog_body(ui, |ui| {
                    ui.label(RichText::new(run.title()).strong());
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
                });
                crate::workspace_style::dialog_footer(ui, |ui| {
                    let force_push = offered.then(|| ui.button(text("ForcePushOffer")));
                    let set_identity = identity.then(|| ui.button(text("CommitSetIdentity")));
                    let close = ui.button(text("OperationAttentionDismiss"));
                    // The action the failure offers starts with focus, else Close; a new failure
                    // gives it again.
                    let primary = force_push.as_ref().or(set_identity.as_ref()).unwrap_or(&close);
                    crate::workspace_style::dialog_initial_focus(ui, run.sequence, &[primary, &close]);
                    if force_push.is_some_and(|button| button.clicked()) {
                        force = true;
                        dismiss = true;
                    }
                    if set_identity.is_some_and(|button| button.clicked()) {
                        self.identity_requested = true;
                        dismiss = true;
                    }
                    dismiss |= close.clicked();
                });
            },
        );
        run.show_failure = !closed && !dismiss;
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

const ENTRY_HEIGHT: f32 = 40.;
const ENTRY_PADDING: egui::Vec2 = egui::vec2(8., 4.);
const ENTRY_GAP: f32 = 8.;

/// One Activity list row, Fork style: the action and its target with the time on the right,
/// the result below it, and the repository on the right when the list spans several.
struct Entry<'a> {
    title: String,
    result: String,
    failed: bool,
    time: Option<String>,
    repository: Option<&'a Path>,
}

impl Entry<'_> {
    fn show(&self, ui: &mut egui::Ui, selected: bool) -> egui::Response {
        let p = Palette::current(ui);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), ENTRY_HEIGHT), egui::Sense::click());
        let names = self.repository.map(|path| {
            let name = path.file_name().unwrap_or(path.as_os_str());
            (name.to_string_lossy().into_owned(), path.to_string_lossy().into_owned())
        });
        let repository = names
            .as_ref()
            .map(|(name, root)| (PathText::new(ui.ctx(), name), PathText::new(ui.ctx(), root)));
        let describe = |repository: Option<&str>| {
            [Some(self.result.as_str()), repository, self.time.as_deref()]
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
        };
        // Screen readers hear the title, then the result, repository and time as its value.
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &self.title));
        let spoken = describe(repository.as_ref().map(|(_, root)| root.spoken()));
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_value(spoken));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            if selected || response.hovered() {
                painter.rect_filled(rect, radius::MEDIUM, if selected { p.selected } else { p.row_hover });
            }
            // High contrast hover is the system highlight, so it takes the selection's text.
            let (strong, muted, result) = if p.high_contrast && (selected || response.hovered()) {
                (p.selection_text, p.selection_text, p.selection_text)
            } else if selected {
                (p.selection_text, p.selection_text.gamma_multiply(0.8), p.selection_text)
            } else {
                (p.text, p.muted, if self.failed { p.diff_removed_text } else { p.muted })
            };
            let inner = rect.shrink2(ENTRY_PADDING);
            let line = |text: &str, size: f32, color, width: f32| {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    text.to_owned(),
                    egui::FontId::proportional(size),
                    color,
                );
                job.wrap.max_width = width.max(1.);
                job.wrap.max_rows = 1;
                ui.painter().layout_job(job)
            };
            // The right column first, so the title and result give way to it.
            let time = self.time.as_deref().map(|time| line(time, type_scale::SMALL, muted, inner.width() / 2.));
            let name = repository.as_ref().map(|(name, _)| line(name.visual(), type_scale::SMALL, muted, inner.width() * 0.4));
            let room = |right: Option<&Arc<egui::Galley>>| inner.width() - right.map_or(0., |g| g.size().x + ENTRY_GAP);
            let title = line(&self.title, type_scale::BODY, strong, room(time.as_ref()));
            let below = line(&self.result, type_scale::SMALL, result, room(name.as_ref()));
            let top = inner.top();
            let bottom = inner.bottom() - below.size().y;
            if let Some(time) = time {
                let y = top + (title.size().y - time.size().y) / 2.;
                painter.galley(egui::pos2(inner.right() - time.size().x, y), time, muted);
            }
            if let Some(name) = name {
                painter.galley(egui::pos2(inner.right() - name.size().x, bottom), name, muted);
            }
            painter.galley(egui::pos2(inner.left(), top), title, strong);
            painter.galley(egui::pos2(inner.left(), bottom), below, result);
        }
        match repository {
            Some((_, root)) => response.on_hover_text(root.visual()),
            None => response,
        }
    }
}
