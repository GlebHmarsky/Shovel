//! The commit message draft: loading, autosave and saving a copy when the store fails.
use super::*;
impl Editor {
    pub fn draft_problem(&self) -> Option<&str> {
        self.draft_error
            .as_deref()
            .filter(|_| self.draft_dirty && !self.draft_copying)
    }
    pub(super) fn load_draft(&mut self, ctx: &egui::Context, retry: bool) {
        self.draft_loaded = false;
        let path = self.path.clone();
        let store = self.store.clone();
        let lease = self.read_workers.start_required();
        self.spawn_draft_task(
            ctx,
            move || {
                let _lease = lease;
                #[cfg(test)]
                crate::history_cache::tests::wait_for_read(&store.directory);
                let cancel = Cancellation::default();
                let result = identity::read(&path)
                    .map_err(drafts::Error::Io)
                    .map(|identity| {
                        let draft = store.load(&identity, &cancel);
                        (identity, draft)
                    });
                Event::DraftLoaded { retry, result }
            },
            move || Event::DraftLoaded {
                retry,
                result: Err(drafts::Error::Io(std::io::ErrorKind::Interrupted.into())),
            },
        );
    }
    pub(super) fn spawn_draft_task(
        &self,
        ctx: &egui::Context,
        task: impl FnOnce() -> Event + Send + 'static,
        failed: impl FnOnce() -> Event + Clone + Send + 'static,
    ) {
        let tx = self.sender.clone();
        let worker_ctx = ctx.clone();
        let interrupted = failed.clone();
        let worker = thread::Builder::new().spawn(move || {
            let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                .unwrap_or_else(|_| interrupted());
            let _ = tx.send(event);
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let _ = self.sender.send(failed());
            ctx.request_repaint();
        }
    }
    pub(super) fn edited(&mut self) {
        self.draft_sequence += 1;
        self.draft_dirty = true;
        if self.draft_revision_known {
            self.draft_error = None;
        }
        self.draft_saved_at = Instant::now();
    }
    pub(super) fn begin_draft_copy(
        &mut self,
        ctx: &egui::Context,
        pick: impl FnOnce(rfd::FileDialog) -> Option<PathBuf> + Send + 'static,
    ) {
        if self.draft_problem().is_none() || self.action_busy() || self.draft_saving {
            return;
        }
        self.draft_copying = true;
        let dialog = crate::file_picker::draft_copy();
        let draft = self.own_draft().clone();
        let owner = self
            .identity
            .clone()
            .or_else(|| self.context.as_ref().map(|c| c.repository.identity.clone()));
        let (sequence, tx, ctx) = (self.draft_sequence, self.sender.clone(), ctx.clone());
        thread::spawn(move || {
            let result = pick(dialog)
                .map(|directory| draft.save_copy(&directory, owner.as_ref()))
                .transpose();
            let _ = tx.send(Event::DraftCopied(sequence, result));
            ctx.request_repaint();
        });
    }
    pub(super) fn can_flush_draft(&self) -> bool {
        self.draft_dirty
            && !self.draft_saving
            && !self.draft_copying
            && self.draft_loaded
            && self.draft_error.is_none()
            && self.identity.is_some()
    }
    pub fn flush(&mut self, ctx: &egui::Context) {
        if !self.can_flush_draft() {
            return;
        }
        let Some(identity) = self.identity.clone() else {
            return;
        };
        self.draft_saving = true;
        let sequence = self.draft_sequence;
        // Amend's message is not the user's draft: their own text stays saved meanwhile.
        let draft = self.own_draft().clone();
        let expected = self.revision.clone();
        let store = self.store.clone();
        let directory = store.directory.clone();
        let copy = self.recovery_id.clone();
        self.spawn_draft_task(
            ctx,
            move || {
                let cancel = Cancellation::default();
                let result = store
                    .save(&identity, expected.as_deref(), &draft, &cancel)
                    .map_err(|error| {
                        let key = if store.recovery(&identity, &copy, &draft, &cancel).is_ok() {
                            "CommitDraftRecovery".to_owned()
                        } else {
                            error.to_string()
                        };
                        strings::format(&key, &[&store.directory.to_string_lossy()])
                    });
                #[cfg(test)]
                crate::history_cache::tests::wait_for_read(&store.directory);
                Event::DraftSaved(sequence, result)
            },
            move || {
                Event::DraftSaved(
                    sequence,
                    Err(strings::format(
                        "CommitDraftUnavailable",
                        &[&directory.to_string_lossy()],
                    )),
                )
            },
        );
    }
    pub(super) fn loaded_draft(
        &mut self,
        retry: bool,
        result: Result<(Identity, Result<drafts::Snapshot, drafts::Error>), drafts::Error>,
    ) {
        self.draft_loaded = true;
        match result {
            Ok((identity, result)) => {
                if !self.accept_identity(&identity) {
                    self.draft_revision_known = false;
                    self.draft_error = Some(strings::format(
                        "CommitDraftIdentityChanged",
                        &[&self.store.directory.to_string_lossy()],
                    ));
                    return;
                }
                self.identity = Some(identity);
                match result {
                    Ok(snapshot) => {
                        if retry && self.draft_dirty {
                            if snapshot.text == *self.own_draft() {
                                self.draft_dirty = false;
                            } else if snapshot.revision != self.revision
                                || !self.draft_revision_known
                                    && !snapshot.text.is_empty()
                            {
                                self.draft_revision_known = false;
                                self.draft_error = Some(strings::format(
                                    "CommitDraftChanged",
                                    &[&self.store.directory.to_string_lossy()],
                                ));
                                return;
                            }
                        }
                        self.draft_revision_known = true;
                        self.revision = snapshot.revision;
                        if self.draft_sequence == 0 {
                            *self.amend_draft.as_mut().unwrap_or(&mut self.draft) = snapshot.text;
                        }
                        self.draft_error = (snapshot.has_recovery
                            && (!retry || !self.draft_dirty))
                        .then(|| {
                            strings::format(
                                "CommitDraftCopies",
                                &[&self.store.directory.to_string_lossy()],
                            )
                        });
                    }
                    Err(error) => {
                        self.draft_error = Some(strings::format(
                            &error.to_string(),
                            &[&self.store.directory.to_string_lossy()],
                        ));
                    }
                }
            }
            Err(error) => {
                self.draft_error = Some(strings::format(
                    &error.to_string(),
                    &[&self.store.directory.to_string_lossy()],
                ))
            }
        }
    }
    pub(super) fn saved_draft(&mut self, sequence: u64, result: Result<drafts::Snapshot, String>) {
        self.draft_saving = false;
        match result {
            Ok(snapshot) => {
                self.revision = snapshot.revision;
                if sequence == self.draft_sequence {
                    self.draft_dirty = false;
                    if snapshot.has_recovery {
                        self.draft_error = Some(strings::format(
                            "CommitDraftCopies",
                            &[&self.store.directory.to_string_lossy()],
                        ));
                    }
                }
            }
            Err(error) => self.draft_error = Some(error),
        }
    }
    pub(super) fn copied_draft(
        &mut self,
        sequence: u64,
        result: std::io::Result<Option<PathBuf>>,
    ) {
        self.draft_copying = false;
        self.status = Some(match result {
            Ok(Some(path)) => {
                let key = if sequence == self.draft_sequence {
                    self.draft_dirty = false;
                    self.draft_error = None;
                    "CommitDraftCopySaved"
                } else {
                    "CommitDraftCopyEarlier"
                };
                strings::format(key, &[&path.to_string_lossy()])
            }
            Ok(None) => text("CommitDraftCopyCancelled"),
            Err(error) => {
                strings::format("CommitDraftCopyFailed", &[&error.to_string()])
            }
        });
    }
}
