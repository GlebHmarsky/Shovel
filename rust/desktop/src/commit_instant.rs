//! Instant Commit. Once a Commit (not Amend) is accepted, its staged rows leave the file
//! lists, the message box clears and History shows a temporary row for it (`pending`); Git runs
//! as before. When it fails, or never runs, the rows come back with the real read and the
//! message comes back too, unless a new one was typed meanwhile: then the failed one is only
//! kept among the recent messages. The error shows under the diff.
use super::*;
use shovel_core::process::{self, Lifetime};

impl Editor {
    /// Commit `id` was accepted with `message`, checked against `context`.
    pub(super) fn begin_commit(&mut self, id: u64, message: &str, context: &Context, ctx: &egui::Context) {
        let staged = self
            .context
            .as_ref()
            .map(|shown| shown.group(Group::Staged).to_vec())
            .unwrap_or_default();
        self.begin_optimistic(optimistic::Owner::Queue(id), optimistic::Kind::Commit, staged, ctx);
        self.draft = drafts::Text::default();
        self.edited();
        self.operation_error = None;
        self.operation_output.clear();
        let Some(parent) = context.repository.head.clone() else { return };
        let subject = message.lines().next().unwrap_or_default().to_owned();
        let author = self.author.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap_or_default();
        pending::begin(pending::Pending::new(self.path.clone(), id, parent, subject, author));
        self.read_author(id, ctx);
    }
    /// The author Git will record, read once per commit off the UI thread: the row shows the
    /// last one read until then.
    fn read_author(&self, id: u64, ctx: &egui::Context) {
        let (git, root, cache, ctx) = (self.git.clone(), self.path.clone(), self.author.clone(), ctx.clone());
        let lease = self.read_workers.start_required();
        let _ = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let request = git.request(&root, ["var", "GIT_AUTHOR_IDENT"], Lifetime::Read, 8192);
            let Ok(result) = process::run(&request, &Cancellation::default(), None) else { return };
            if let Some((name, email)) = result
                .success()
                .then(|| pending::parse_ident(&String::from_utf8_lossy(&result.stdout)))
                .flatten()
            {
                pending::set_author(&root, id, &name, &email);
                *cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((name, email));
                ctx.request_repaint();
            }
        });
    }
    /// Commit `id` created `hash` (or Git reported none): History's row fills in until its
    /// read lists the commit.
    pub(super) fn commit_created(&self, id: u64, hash: Option<&str>) {
        match hash {
            Some(hash) => pending::created(&self.path, id, hash),
            None => pending::end(&self.path, id),
        }
    }
    /// Commit `id` failed or never ran: History's row goes, and `draft` comes back into an
    /// empty message box. False when a new message was typed meanwhile.
    pub(super) fn restore_commit(&mut self, id: u64, draft: drafts::Text) -> bool {
        pending::end(&self.path, id);
        if !self.draft.is_empty() {
            return false;
        }
        self.draft = draft;
        self.edited();
        true
    }
}
