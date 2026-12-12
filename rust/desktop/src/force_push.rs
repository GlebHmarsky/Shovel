//! Force push (with lease). A push the remote refused because it has new commits
//! offers it from its failure window, or the Sync menu offers it for a diverged
//! branch. Either starts a review job that fetches the remote, then a confirmation
//! listing the remote commits that would be removed and the local ones replacing
//! them. It starts on Force push, leasing the exact remote commit shown; Escape or
//! Cancel closes it. Sync never forces on its own.
use super::operation_submission::Work;
use super::*;
use crate::workspace_style::{self, Palette};
use shovel_core::force_push::{self as core, Entry, Preview};

/// A refused push: its Activity entry, the repository it ran in and its target.
#[derive(Clone)]
pub(super) struct Offer {
    pub(super) sequence: u64,
    pub(super) snapshot: Snapshot,
    pub(super) target: PushTarget,
}

/// A force push review read after a fresh fetch, and the repository it was read in.
#[derive(Clone)]
pub(super) struct Review {
    pub(super) snapshot: Snapshot,
    pub(super) preview: Preview,
}

fn destination(target: &PushTarget) -> String {
    format!("{}/{}", target.destination.remote, target.destination.branch)
}

fn short(hash: &str) -> &str {
    hash.get(..8).unwrap_or(hash)
}

/// Worker, after a Push or Sync's push: a refusal for new remote commits records the
/// offer; a forced push that succeeded clears the Sync button's rejected state.
pub(super) fn after_push(
    git: &Git,
    review: &network::Context,
    action: &Action,
    completed: &network::Completed,
    sequence: u64,
    sender: &Sender<Event>,
) {
    let worktree = &review.repository.worktree;
    match action {
        Action::ForcePush { .. } if completed.succeeded() => {
            let _ = sender.send(Event::SyncRejected(worktree.clone(), false));
        }
        Action::Push { target, .. } if !completed.succeeded() => {
            let target = match target {
                Some(target) => target.clone(),
                None => match git.default_push(review, &Cancellation::default()) {
                    Ok(target) => target,
                    Err(_) => return,
                },
            };
            if core::rejected_for_new_commits(&completed.output, &target.destination.branch) {
                let _ = sender.send(Event::ForceOffer(Box::new(Offer {
                    sequence,
                    snapshot: review.repository.clone(),
                    target: PushTarget { commit: None, ..target },
                })));
            }
        }
        _ => {}
    }
}

/// Worker: fetch the target's remote, then read what a forced push would replace.
pub(super) fn preview(
    git: &Git,
    review: &network::Context,
    target: &PushTarget,
    auth: &authentication::Session,
    progress: network::Progress,
    sender: &Sender<Event>,
) -> Result<network::Completed, String> {
    let fetch = Action::Fetch {
        remote: Some(target.destination.remote.clone()),
        all: false,
    };
    let completed = git
        .execute_network(review, &fetch, Some(auth), Some(progress))
        .map_err(|e| error_log(&e))?;
    if !completed.succeeded() {
        return Ok(completed);
    }
    let snapshot = completed.updated.as_ref().map_err(error_log)?.clone();
    let preview = git
        .force_push_preview(&snapshot.worktree, target, &Cancellation::default())
        .map_err(|e| error_log(&e))?;
    let _ = sender.send(Event::ForcePreview(Box::new(Review { snapshot, preview })));
    Ok(completed)
}

/// The cached target the Sync menu offers: the branch's upstream, once it has diverged.
pub(super) fn diverged_target(
    snapshot: Option<&Snapshot>,
    divergence: &shovel_core::divergence::State,
) -> Option<PushTarget> {
    use shovel_core::divergence::State;
    let snapshot = snapshot?;
    if !matches!(divergence, State::Available { ahead, behind } if *ahead > 0 && *behind > 0) {
        return None;
    }
    Some(PushTarget {
        source: snapshot.branch.clone()?,
        commit: None,
        destination: snapshot.upstream_target.clone()?,
    })
}

/// One side of the review: a heading with the count, then up to ten commits.
fn commit_list(ui: &mut egui::Ui, palette: &Palette, heading: String, entries: &[Entry], total: u64) {
    ui.add_space(4.);
    ui.label(RichText::new(heading).strong());
    if entries.is_empty() {
        ui.label(RichText::new(text("ForcePushNone")).color(palette.muted));
    }
    for entry in entries {
        ui.horizontal(|ui| {
            ui.label(RichText::new(short(&entry.hash)).monospace().color(palette.muted));
            ui.add(egui::Label::new(&entry.subject).truncate())
                .on_hover_text(&entry.author);
        });
    }
    let more = total.saturating_sub(entries.len() as u64);
    if more > 0 {
        ui.label(RichText::new(strings::format("ForcePushMore", &[&more.to_string()])).color(palette.muted));
    }
}

impl Controller {
    pub(super) fn record_force_offer(&mut self, offer: Offer) {
        self.force_offers.retain(|other| other.sequence != offer.sequence);
        self.force_offers.push(offer);
        if self.force_offers.len() > 16 {
            self.force_offers.remove(0);
        }
    }

    /// An offer for the run Local Changes owns as `request`. A run not recorded yet (its
    /// worker can finish before the editor publishes its Activity entry) takes it when it is.
    pub(super) fn record_owned_force_offer(&mut self, request: u64, mut offer: Offer) {
        match self.runs.iter().find(|run| run.request == request) {
            Some(run) => {
                offer.sequence = run.sequence;
                self.record_force_offer(offer);
            }
            None => {
                self.owned_offers.push((request, offer));
                if self.owned_offers.len() > 16 {
                    self.owned_offers.remove(0);
                }
            }
        }
    }

    /// From the failure window: the workspace starts the review once it can.
    pub(super) fn request_force_review(&mut self, sequence: u64) {
        if let Some(index) = self.force_offers.iter().position(|offer| offer.sequence == sequence) {
            self.force_request = Some(self.force_offers.remove(index));
        }
    }

    /// Starts the review a failure window asked for. Called once per frame.
    pub fn start_requested_force_review(&mut self, git: &Arc<Git>, scheduler: &Scheduler, ctx: &egui::Context) {
        if let Some(offer) = self.force_request.take() {
            self.review_force_push(&offer.snapshot, offer.target, git.clone(), scheduler, ctx);
        }
    }

    /// An accepted job: fetch the remote, then open the confirmation with what it read.
    pub(super) fn review_force_push(
        &mut self,
        snapshot: &Snapshot,
        target: PushTarget,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        let common = shovel_core::case::path_key(&snapshot.common_directory);
        let ticket = self.reserve_run(
            RequestKind::ForceReview,
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            format!("force-review:{:x}", Sha256::digest(format!("{target:?}"))),
            scheduler,
            ctx,
        )?;
        let label = destination(&target);
        self.activate_work(ticket, Some(label), Work::ForcePreview(target), snapshot, git, scheduler, ctx);
        Some(ticket.0)
    }

    fn submit_force_push(
        &mut self,
        review: Review,
        git: Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) -> Option<u64> {
        let Review { snapshot, preview } = review;
        let common = shovel_core::case::path_key(&snapshot.common_directory);
        let label = destination(&preview.target);
        let action = Action::ForcePush {
            target: preview.target,
            expected: preview.expected,
        };
        let ticket = self.reserve_run(
            RequestKind::ForcePush,
            &snapshot.worktree,
            (&snapshot.identity.fingerprint, &common),
            format!("force-push:{:x}", Sha256::digest(format!("{action:?}"))),
            scheduler,
            ctx,
        )?;
        let work = Work::Network { action, resolve_push: false };
        self.activate_work(ticket, Some(label), work, &snapshot, git, scheduler, ctx);
        Some(ticket.0)
    }

    /// The destructive confirmation. It starts on its action, so Enter forces;
    /// Escape, Cancel and the close button dismiss it.
    pub(super) fn force_push_dialog(&mut self, ctx: &egui::Context, git: Option<&Arc<Git>>, scheduler: &Scheduler) {
        let Some(review) = self.force_review.take() else {
            return;
        };
        let preview = &review.preview;
        let target = destination(&preview.target);
        let (mut confirm, mut cancel) = (false, false);
        let (_, dismissed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("force-push"),
            &text("ForcePushTitle"),
            520.,
            true,
            true,
            |ui| {
                let palette = Palette::current(ui);
                workspace_style::dialog_body(ui, |ui| {
                    ui.label(strings::format("ForcePushSummary", &[&preview.target.source, &target]));
                    commit_list(
                        ui,
                        &palette,
                        strings::format("ForcePushOverwritten", &[&preview.overwritten_total.to_string()]),
                        &preview.overwritten,
                        preview.overwritten_total,
                    );
                    commit_list(
                        ui,
                        &palette,
                        strings::format("ForcePushReplacing", &[&preview.replacing_total.to_string()]),
                        &preview.replacing,
                        preview.replacing_total,
                    );
                    ui.add_space(4.);
                    ui.label(
                        RichText::new(strings::format("ForcePushLease", &[&target, short(&preview.expected)]))
                            .color(palette.muted),
                    );
                });
                workspace_style::dialog_footer(ui, |ui| {
                    let size = egui::vec2(94., 29.);
                    let primary = workspace_style::danger_button_with(ui, git.is_some(), text("ForcePushButton"), |button| button.min_size(size));
                    let dismiss = ui.add(egui::Button::new(text("CancelOperation")).min_size(size));
                    workspace_style::dialog_confirm_focus(ui, "force-push", &primary, &dismiss);
                    confirm = primary.clicked();
                    cancel = dismiss.clicked();
                });
            },
        );
        if confirm && let Some(git) = git {
            self.submit_force_push(review, git.clone(), scheduler, ctx);
        } else if !(cancel || dismissed) {
            self.force_review = Some(review);
        }
    }
}

#[cfg(test)]
#[path = "force_push_tests.rs"]
mod tests;
