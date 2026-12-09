//! Amend, as in Fork. Ticking it puts the last commit's message in the box (the user's own
//! draft is kept, saved, and comes back on untick or after the amend), the Commit button
//! reads "Amend Last Commit", and Staged shows the whole amended commit: an
//! [`working::AmendView`] read off the UI thread for each HEAD and index, drawn over the real
//! snapshot like the optimistic layer (`verified` holds the real one). Unstage there takes a
//! file out of the amended commit (`Action::AmendUnstage`). The amend itself is not drawn at
//! once: it shows real progress (owner, 2026-12-05).
use super::*;

/// Amend's view is read again when HEAD, the index or any ref changes (a push or fetch
/// can make the last commit pushed): HEAD, the index stamp and the refs fingerprint.
pub(super) type Key = (String, String, String);

/// `real` with Amend's Staged rows: the view's, and while the view is older than the index
/// (its read is on the way), also the real staged rows of paths the view does not list.
/// `None` when the view was read for another HEAD.
pub(super) fn layer(real: &Context, view: &working::AmendView) -> Option<Context> {
    if real.repository.head.as_deref() != Some(view.head.as_str()) {
        return None;
    }
    let current = view.index_stamp == real.index_stamp;
    let listed: BTreeSet<&str> = view.entries.iter().map(|entry| entry.path.as_str()).collect();
    let mut context = real.clone();
    context
        .entries
        .retain(|entry| entry.group != Group::Staged || !current && !listed.contains(entry.path.as_str()));
    context.entries.extend(view.entries.iter().cloned());
    context.entries.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.path.cmp(&b.path)));
    Some(context)
}

impl Editor {
    /// Amend's view while Amend is ticked and the view describes the real HEAD: Staged shows it.
    pub(super) fn amend_shown(&self) -> Option<&Arc<working::AmendView>> {
        let view = self.amend_view.as_ref().filter(|_| self.amend)?;
        let real = self.real_context()?;
        (real.repository.head.as_deref() == Some(view.head.as_str())).then_some(view)
    }
    /// `real` as Amend shows it, while it does.
    pub(super) fn amend_layer(&self, real: &Context) -> Option<Context> {
        layer(real, self.amend_view.as_ref().filter(|_| self.amend)?)
    }
    /// The user's own message: what is saved as the draft, also while Amend shows another.
    pub(super) fn own_draft(&self) -> &drafts::Text {
        self.amend_draft.as_ref().unwrap_or(&self.draft)
    }
    /// What a staged row's diff compares with while Amend is shown: the amended commit's base.
    pub(super) fn diff_base(&self, entry: &Change) -> Option<String> {
        self.amend_shown().filter(|_| entry.group == Group::Staged).map(|view| view.base.clone())
    }
    /// The last commit is already on a remote-tracking branch.
    pub(super) fn amend_pushed(&self) -> bool {
        self.amend_shown().is_some_and(|view| view.pushed)
    }
    /// Unstage while Amend is shown takes the rows out of the amended commit.
    pub(super) fn amend_action(&self, action: Action) -> Action {
        match (action, self.amend_shown()) {
            (Action::Unstage(entries), Some(view)) => Action::AmendUnstage {
                entries,
                head: view.head.clone(),
                base: view.base.clone(),
            },
            (action, _) => action,
        }
    }
    /// Ticks or unticks Amend: the last commit's message replaces the shown draft, which
    /// comes back on untick.
    pub(super) fn set_amend(&mut self, on: bool, ctx: &egui::Context) {
        if on == self.amend {
            return;
        }
        self.amend = on;
        if on {
            let message = self.real_context().map(|context| context.head_message.clone()).unwrap_or_default();
            let (subject, body) = message.split_once('\n').unwrap_or((&message, ""));
            let last = drafts::Text {
                subject: subject.trim_end_matches('\r').into(),
                description: body.trim_start_matches(['\r', '\n']).into(),
            };
            self.amend_draft = Some(std::mem::replace(&mut self.draft, last));
            self.sync_amend(ctx);
        } else {
            if let Some(own) = self.amend_draft.take() {
                self.draft = own;
            }
            self.amend_view = None;
            self.amend_read = None;
            self.release_amend_rows();
        }
        if self.verified.is_none() {
            self.verified = self.context.clone();
        }
        self.redisplay(ctx);
    }
    /// Finished Amend Unstage rows held drawn until now go back to what is real.
    fn release_amend_rows(&mut self) {
        for id in std::mem::take(&mut self.amend_holding) {
            self.settle_optimistic(optimistic::Owner::Queue(id));
        }
    }
    /// Reads Amend's view when HEAD or the index changed since the last read. Each frame;
    /// nothing runs while they are unchanged.
    pub(super) fn sync_amend(&mut self, ctx: &egui::Context) {
        if !self.amend || self.read_workers.stopping() || self.snapshot_error.is_some() {
            return;
        }
        let Some(real) = self.real_context().cloned() else {
            return;
        };
        let Some(head) = real.repository.head.clone() else {
            return;
        };
        let key = (head, real.index_stamp.clone(), real.repository.fingerprint.clone());
        if self.amend_read.as_ref() == Some(&key) {
            return;
        }
        self.amend_read = Some(key.clone());
        let (git, tx, ctx) = (self.git.clone(), self.sender.clone(), ctx.clone());
        let cancel = Cancellation::default();
        let lease = self.read_workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            let git = git.as_ref().clone().with_foreground_reads(true);
            let result = git.amend_view(&real, &cancel).map(Arc::new);
            let _ = tx.send(Event::AmendLoaded(key, result));
            ctx.request_repaint();
        });
    }
    pub(super) fn amend_loaded(
        &mut self,
        key: Key,
        result: Result<Arc<working::AmendView>, working::Error>,
        ctx: &egui::Context,
    ) {
        if !self.amend || self.amend_read.as_ref() != Some(&key) {
            return;
        }
        // A failed read keeps the rows Staged shows; the next HEAD or index reads again.
        if let Ok(view) = result {
            self.amend_view = Some(view);
        }
        self.release_amend_rows();
        if self.verified.is_none() {
            self.verified = self.context.clone();
        }
        self.redisplay(ctx);
    }
}
