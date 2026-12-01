//! Reads and streams History rows for tabs and locates commits, refs and stashes in them.
use super::*;

impl Workspace {
    pub(super) fn refresh(&mut self, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.get(self.selected) {
            self.tab_markers.invalidate(tab.id);
        }
        if let Some(index) = self.inline_editor() {
            self.editors[index].request_refresh(ctx);
        } else {
            if let Some(pane) = self
                .tabs
                .get_mut(self.selected)
                .and_then(|tab| tab.comparison.as_mut())
            {
                pane.load_files(ctx);
            }
            self.refresh_at(self.selected, ctx);
        }
    }

    pub(super) fn refresh_at(&mut self, index: usize, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.get(index) {
            self.refresh_owner(tab.id, ctx);
        }
    }

    pub(super) fn refresh_owner(&mut self, id: u64, ctx: &egui::Context) {
        self.refresh_history(id, false, ctx);
    }

    pub(super) fn spawn_history_read(
        &self,
        ctx: &egui::Context,
        cancel: Cancellation,
        read: impl FnOnce() -> Event + Send + 'static,
        failed: impl FnOnce() -> Event + Clone + Send + 'static,
    ) {
        let sender = self.sender.clone();
        let worker_ctx = ctx.clone();
        let lease = self.read_workers.start(cancel);
        let worker_failed = failed.clone();
        let worker = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
                .unwrap_or_else(|_| worker_failed());
            let _ = sender.send(event);
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let _ = self.sender.send(failed());
            ctx.request_repaint();
        }
    }

    pub(super) fn refresh_history(&mut self, id: u64, first: bool, ctx: &egui::Context) {
        if self.closing || self.pending_exit || self.confirm_exit_without_save {
            return;
        }
        let known_identity = self
            .tabs
            .iter()
            .chain(self.retained_tabs.iter())
            .find(|t| t.id == id)
            .and_then(|t| {
                t.view.reopen_commit_owner.clone().or_else(|| {
                    t.observed_snapshot()
                        .map(|s| s.identity.fingerprint.clone())
                        .or_else(|| self.known_identity(&t.path))
                })
            });
        let Some(git) = self.git.clone() else {
            return;
        };
        let foreground = self.tabs.get(self.selected).is_some_and(|tab| tab.id == id);
        let open = self.tabs.iter().any(|tab| tab.id == id);
        let Some(tab) = self
            .tabs
            .iter_mut()
            .chain(self.retained_tabs.iter_mut())
            .find(|t| t.id == id)
        else {
            return;
        };
        if tab.view.identity_blocked {
            return;
        }
        if tab.loading {
            tab.refresh_again = true;
            return;
        }
        if foreground {
            tab.view.prewarm = false;
        }
        tab.loading = true;
        tab.divergence.mark_stale();
        // The sidebar and remotes reads in flight keep running: the read's result
        // restarts the sidebar only when its refs fingerprint changed (`sidebar::Cache::start`)
        // and brings the remote configuration with it. A watched change or a
        // finished action still drops them at once.
        tab.view.external_history_change = false;
        let generation = tab.view.begin();
        // Only whole rows, or rows a running stream still fills, can stay when the
        // refs are unchanged; a stream that stopped early or rows cut to their first
        // screen are read again.
        let previous = tab
            .history
            .as_ref()
            .filter(|_| tab.rows.as_ref().is_some_and(|rows| rows.whole()))
            .map(|history| {
                (
                    history.snapshot.identity.clone(),
                    history.snapshot.fingerprint.clone(),
                )
            });
        let path = tab.path.clone();
        let id = tab.id;
        let watching = if open {
            tab.start_watching(ctx)
        } else {
            None
        };
        let cancel = Cancellation::default();
        tab.view.read_cancel = cancel.clone();
        tab.view.read_started = Some(std::time::Instant::now());
        let filter = tab.view.filter.applied().cloned();
        let initial = (foreground && filter.is_none() && tab.rows.is_none() && tab.observed_snapshot().is_none())
            .then(|| (self.sender.clone(), ctx.clone()));
        let sender = self.sender.clone();
        let worker_ctx = ctx.clone();
        self.spawn_history_read(
            ctx,
            cancel.clone(),
            move || {
                if let Some(ready) = watching {
                    // Keep startup responsive on filesystems that stall watch setup.
                    let _ = ready.recv_timeout(std::time::Duration::from_millis(75));
                }
                #[cfg(test)]
                history_cache::tests::wait_for_read(&path);
                let git = git.as_ref().clone().with_foreground_reads(foreground);
                let publish = |rows: &HistoryIndex| {
                    if let Some((sender, ctx)) = &initial
                        && sender
                            .send(Event::InitialHistory(id, generation, Box::new(rows.clone())))
                            .is_ok()
                    {
                        ctx.request_repaint();
                    }
                };
                let result = history_view::read_expected(
                    &git,
                    &path,
                    previous
                        .as_ref()
                        .map(|(identity, fingerprint)| (identity, (!first).then_some(fingerprint.as_str()))),
                    known_identity.as_deref(),
                    initial.as_ref().map(|_| &publish as &dyn Fn(&HistoryIndex)),
                    filter.as_ref(),
                    &cancel,
                );
                match result {
                    Ok((mut read, remotes)) => {
                        let _ = sender.send(Event::Remotes(id, generation, remotes));
                        let Some(stream) = read.take_stream() else {
                            return Event::Loaded(id, generation, read, first);
                        };
                        let count = match &read {
                            history_view::Read::Rows(history, ..) if filter.is_none() => {
                                Some((git.clone(), history.as_ref().clone()))
                            }
                            _ => None,
                        };
                        let _ = sender.send(Event::Loaded(id, generation, read, first));
                        worker_ctx.request_repaint();
                        history_view::stream_rows(stream, count, id, generation, &sender, &worker_ctx, &cancel)
                    }
                    Err(error) => Event::Failed(id, generation, error),
                }
            },
            move || Event::Failed(id, generation, history_view::Failure::interrupted()),
        );
    }

    pub(super) fn locate(&mut self, hash: String, ctx: &egui::Context) {
        self.locate_history_target(hash, false, ctx);
    }

    pub(super) fn reveal_stash(&mut self, hash: String, ctx: &egui::Context) {
        self.locate_history_target(hash, true, ctx);
    }

    /// Select a commit (or a stash row) anywhere in History. A commit the
    /// stream has not listed yet is selected when it arrives; one the filter
    /// hides is found in All Commits, and the filter is cleared.
    pub(super) fn locate_history_target(&mut self, hash: String, stash: bool, ctx: &egui::Context) {
        if self.closing || self.pending_exit || self.confirm_exit_without_save {
            return;
        }
        if !stash {
            self.show_history(ctx);
        }
        let Some(tab) = self.tabs.get_mut(self.selected) else {
            return;
        };
        if tab.view.identity_blocked {
            return;
        }
        tab.view.pending_stash_reveal = None;
        if tab.rows.as_ref().is_some_and(|rows| rows.position(&hash).is_some()) {
            tab.locating = None;
            tab.view.anchor = None;
            tab.selected = Some(hash);
            tab.scroll_selected = true;
            if stash {
                self.show_history(ctx);
            }
            return;
        }
        if tab.loading || tab.view.stale {
            if stash {
                tab.view.pending_stash_reveal = Some(hash);
            } else {
                tab.locating = Some((hash, false));
            }
            if !tab.loading {
                self.refresh_at(self.selected, ctx);
            }
            return;
        }
        tab.locating = Some((hash, stash));
        if !tab.rows.as_ref().is_some_and(|rows| rows.streaming) {
            self.locate_not_listed(ctx);
        }
    }

    /// The selected tab's rows are complete and do not list the commit it is
    /// locating: search All Commits when a filter hides it, otherwise report it.
    pub(super) fn locate_not_listed(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get_mut(self.selected) else { return };
        let Some((hash, stash)) = tab.locating.clone() else { return };
        if tab.view.filter.filtered() {
            tab.view.filter.forget();
            tab.view.clear_views();
            let id = tab.id;
            self.refresh_history(id, true, ctx);
            return;
        }
        tab.locating = None;
        if stash {
            self.open_stashes(Some(hash));
        } else {
            tab.error = Some(strings::text("RustRefNotFound"));
        }
    }
}
