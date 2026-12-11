//! Sync: one accepted command that fetches, pulls when the upstream has incoming
//! commits and pushes when the branch has outgoing ones. A step with nothing to do
//! is skipped. A failed or paused Pull stops before Push, and Push never forces.
use crate::{
    authentication,
    divergence::State,
    git::{Git, Snapshot},
    network::{Action, Completed, Context, Error, Progress, Stage},
    process::{Cancellation, OutputCallback},
};

/// The three actions, built from the saved Fetch target and Pull and Push options.
#[derive(Clone, Debug)]
pub struct Plan {
    pub fetch: Action,
    pub pull: Action,
    pub push: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Fetch,
    Pull,
    Push,
}

pub struct Synced {
    /// Every step's commands and output; the last step decides the outcome.
    pub completed: Completed,
    pub steps: Vec<Step>,
    /// Commits the upstream had after Fetch, and the branch had before Push. Both are 0
    /// unless `counted`: a shallow clone can sync without knowing the numbers.
    pub counted: bool,
    pub incoming: u64,
    pub outgoing: u64,
    /// The remote refused the push: the button turns yellow until a later sync.
    pub push_rejected: bool,
}

/// Whether to pull, whether to push, and the ahead and behind counts when they are exact.
type Remaining = (bool, bool, Option<(u64, u64)>);

fn state_code(state: State) -> &'static str {
    match state {
        State::NoUpstream => "SyncNeedsUpstream",
        State::MissingUpstream => "DivergenceMissingUpstream",
        State::Detached => "ActionPullNeedsBranch",
        State::Unborn => "DivergenceUnborn",
        State::Shallow => "SyncShallow",
        _ => "DivergenceFailed",
    }
}

fn append(total: &mut Completed, next: Completed) {
    if !next.output.is_empty() && !total.output.is_empty() && !total.output.ends_with('\n') {
        total.output.push('\n');
    }
    // Each command keeps pointing at its own part of the joined output.
    let shift = total.output.len();
    total.commands.extend(next.commands.into_iter().map(|mut command| {
        command.output = command.output.start + shift..command.output.end + shift;
        command
    }));
    total.output.push_str(&next.output);
    total.output_truncated |= next.output_truncated;
    total.message = next.message;
    total.warning = next.warning.or(total.warning.take());
    total.has_conflicts = next.has_conflicts;
    total.preserves_worktree = next.preserves_worktree;
    total.unchanged = next.unchanged;
    total.updated = next.updated;
    total.related.extend(next.related);
    total.authentication_failure = next
        .authentication_failure
        .or(total.authentication_failure);
    total.file_in_use = next.file_in_use.or(total.file_in_use.take());
}

impl Git {
    pub fn execute_sync(
        &self,
        context: &Context,
        plan: &Plan,
        auth: Option<&authentication::Session>,
        progress: Option<Progress>,
        output: Option<OutputCallback>,
    ) -> Result<Synced, Error> {
        if !matches!(plan.fetch, Action::Fetch { .. })
            || !matches!(plan.pull, Action::Pull { .. })
            || !matches!(plan.push, Action::Push { .. })
        {
            return Err(Error::Code("ActionChanged"));
        }
        let cancel = Cancellation::default();
        let original = &context.repository;
        let step = |context: &Context, step: Step, action: &Action| {
            if let Some(progress) = &progress {
                progress(Stage::Syncing(step));
            }
            self.execute_network_observed(context, action, auth, progress.clone(), output.clone())
        };
        let completed = step(context, Step::Fetch, &plan.fetch)?;
        let mut synced = Synced {
            completed,
            steps: vec![Step::Fetch],
            counted: false,
            incoming: 0,
            outgoing: 0,
            push_rejected: false,
        };
        // Each later step reads the repository again: the previous step moved its refs.
        let next_context = |synced: &mut Synced| -> Option<Context> {
            match self.prepare_network(&original.worktree, &cancel) {
                Ok(next)
                    if next.repository.identity == original.identity
                        && next.repository.branch == original.branch =>
                {
                    Some(next)
                }
                Ok(_) => {
                    synced.completed.message = Some("ActionChanged".into());
                    None
                }
                Err(error) => {
                    synced.completed.message = Some(error.code());
                    None
                }
            }
        };
        // What is left to pull and push; the counts are None past a shallow cutoff.
        let counts = |synced: &mut Synced| -> Option<Remaining> {
            let snapshot: Snapshot = synced.completed.updated.as_ref().ok()?.clone();
            match self.divergence(&snapshot, &cancel) {
                Ok(State::Available { ahead, behind }) => {
                    Some((behind > 0, ahead > 0, Some((ahead, behind))))
                }
                Ok(State::Shallow) => match self.shallow_steps(&snapshot, &cancel) {
                    Ok(Some((pull, push))) => Some((pull, push, None)),
                    Ok(None) => {
                        synced.completed.message = Some("SyncShallow".into());
                        None
                    }
                    Err(error) => {
                        synced.completed.message = Some(Error::from(error).code());
                        None
                    }
                },
                Ok(state) => {
                    synced.completed.message = Some(state_code(state).into());
                    None
                }
                Err(error) => {
                    synced.completed.message = Some(Error::from(error).code());
                    None
                }
            }
        };
        if !synced.completed.succeeded() {
            return Ok(synced);
        }
        let Some((pull, mut push, known)) = counts(&mut synced) else {
            return Ok(synced);
        };
        synced.counted = known.is_some();
        let (mut ahead, behind) = known.unwrap_or_default();
        synced.incoming = behind;
        if pull {
            let Some(next) = next_context(&mut synced) else {
                return Ok(synced);
            };
            synced.steps.push(Step::Pull);
            match step(&next, Step::Pull, &plan.pull) {
                Ok(pulled) => append(&mut synced.completed, pulled),
                Err(error) => {
                    synced.completed.message = Some(error.code());
                    return Ok(synced);
                }
            }
            // A conflicted or paused Pull leaves the recovery banner; never push past it.
            if !synced.completed.succeeded() {
                return Ok(synced);
            }
            match counts(&mut synced) {
                Some((_, now_push, now)) => {
                    push = now_push;
                    synced.counted &= now.is_some();
                    ahead = now.unwrap_or_default().0;
                }
                None => return Ok(synced),
            }
        }
        if synced.counted {
            synced.outgoing = ahead;
        } else {
            synced.incoming = 0;
        }
        if push {
            let Some(next) = next_context(&mut synced) else {
                return Ok(synced);
            };
            synced.steps.push(Step::Push);
            match step(&next, Step::Push, &plan.push) {
                Ok(pushed) => {
                    synced.push_rejected = !pushed.commands.iter().all(|c| c.succeeded());
                    append(&mut synced.completed, pushed);
                }
                Err(error) => {
                    synced.completed.message = Some(error.code());
                    return Ok(synced);
                }
            }
        }
        Ok(synced)
    }
}
