//! Reads history pages for tabs and locates commits, refs and stashes in them.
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

    pub(super) fn first_page(&mut self, ctx: &egui::Context) {
        self.show_history(ctx);
        if let Some(tab) = self.tabs.get(self.selected) {
            self.refresh_history(tab.id, true, ctx);
        }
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
        if tab.loading || (!first && tab.locating.is_some()) {
            tab.refresh_again = true;
            return;
        }
        tab.locate_cancel.cancel();
        if foreground {
            tab.view.prewarm = false;
        }
        tab.locating = None;
        tab.loading = true;
        tab.divergence.mark_stale();
        tab.remotes.invalidate();
        tab.sidebar.invalidate();
        tab.view.external_history_change = false;
        let generation = tab.view.begin();
        let previous = tab
            .history
            .as_ref()
            .filter(|_| tab.page.is_some())
            .map(|history| {
                (
                    history.snapshot.identity.clone(),
                    history.snapshot.fingerprint.clone(),
                )
            });
        let anchor = (!first).then(|| {
            let page = tab.page.as_ref()?;
            if page.cursor.offset == 0 && tab.view.offset.y <= 0.5 {
                return None;
            }
            let index = (tab.view.offset.y / history_row::HEIGHT).floor() as usize;
            let entry = page.entries.get(index)?;
            Some((entry.commit.hash.clone(), page.cursor.offset))
        }).flatten();
        let path = tab.path.clone();
        let id = tab.id;
        let watching = if open {
            tab.start_watching(ctx)
        } else {
            None
        };
        let cancel = Cancellation::default();
        let filter = tab.view.filter.applied().cloned();
        let initial = (foreground && filter.is_none() && tab.page.is_none() && tab.observed_snapshot().is_none())
            .then(|| (self.sender.clone(), ctx.clone()));
        let remotes_sender = self.sender.clone();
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
                let publish = |page: &Page| {
                    if let Some((sender, ctx)) = &initial
                        && sender
                            .send(Event::InitialHistory(id, generation, Box::new(page.clone())))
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
                    initial.as_ref().map(|_| &publish as &dyn Fn(&Page)),
                    filter.as_ref(),
                    &cancel,
                );
                let result = result.and_then(|(read, remotes)| {
                    let read = history_view::anchor_refresh(&git, read, anchor, filter.as_ref(), &cancel)?;
                    Ok((read, remotes))
                });
                match result {
                    Ok(((read, previous), remotes)) => {
                        let _ = remotes_sender.send(Event::Remotes(id, generation, remotes));
                        Event::Loaded(id, generation, read, first, previous)
                    }
                    Err(error) => Event::Failed(id, generation, error),
                }
            },
            move || Event::Failed(id, generation, history_view::Failure::interrupted()),
        );
    }

    pub(super) fn page(&mut self, older: bool, ctx: &egui::Context) {
        self.read_history_page(older, None, ctx);
    }

    pub(super) fn read_history_page(
        &mut self,
        older: bool,
        viewport_height: Option<f32>,
        ctx: &egui::Context,
    ) {
        if self.closing || self.pending_exit || self.confirm_exit_without_save {
            return;
        }
        self.show_history(ctx);
        let Some(git) = self.git.clone() else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.selected) else {
            return;
        };
        if tab.loading || tab.view.identity_blocked {
            return;
        }
        if !older && tab.page.as_ref().is_some_and(|page| page.cursor.offset > 0)
            && (tab.view.stale || tab.previous.is_empty())
        {
            self.first_page(ctx);
            return;
        }
        if tab.view.stale {
            return;
        }
        let (Some(history), Some(page)) = (&tab.history, &tab.page) else {
            return;
        };
        let cursor = if older {
            let Some(next) = page.next.clone() else {
                return;
            };
            next
        } else {
            let Some(previous) = tab.previous.last().cloned() else {
                return;
            };
            previous
        };
        tab.locate_cancel.cancel();
        tab.locating = None;
        tab.loading = true;
        let generation = tab.view.begin();
        let history = history.clone();
        let filter = tab.view.filter.applied().cloned();
        let id = tab.id;
        let cancel = Cancellation::default();
        self.spawn_history_read(
            ctx,
            cancel.clone(),
            move || {
                #[cfg(test)]
                history_cache::tests::wait_for_read(&history.snapshot.worktree);
                let git = git.as_ref().clone().with_foreground_reads(true);
                match history_view::read_filtered_page(&git, &history, &cursor, filter.as_ref(), &cancel) {
                    Ok(page) => Event::Page(id, generation, Box::new(page), older, viewport_height),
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
        if tab
            .page
            .as_ref()
            .is_some_and(|p| p.entries.iter().any(|e| e.commit.hash == hash))
        {
            tab.locate_cancel.cancel();
            tab.locating = None;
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
                if !tab.loading {
                    self.refresh_at(self.selected, ctx);
                }
            }
            return;
        }
        let (Some(git), Some(history)) = (self.git.clone(), tab.history.clone()) else {
            return;
        };
        tab.locate_cancel.cancel();
        tab.locate_cancel = Cancellation::default();
        tab.view.locate_generation = tab.view.locate_generation.wrapping_add(1);
        let generation = tab.view.locate_generation;
        let cancel = tab.locate_cancel.clone();
        tab.locating = Some(hash.clone());
        let id = tab.id;
        let failed_hash = hash.clone();
        let filter = tab.view.filter.applied().cloned();
        self.spawn_history_read(
            ctx,
            cancel.clone(),
            move || {
                #[cfg(test)]
                history_cache::tests::wait_for_read(&history.snapshot.worktree);
                let git = git.as_ref().clone().with_foreground_reads(true);
                let search = |filter: Option<&shovel_core::history_filter::Filter>|
                    -> Result<Option<(Page, Vec<Cursor>)>, String> {
                    let mut cursor = Cursor::default();
                    let mut previous = Vec::new();
                    loop {
                        let page = match filter {
                            Some(filter) => git.filtered_page(&history, filter, &cursor, &cancel),
                            None => git.page(&history, &cursor, &cancel),
                        }
                        .map_err(error_text)?;
                        if page.entries.iter().any(|e| e.commit.hash == hash) {
                            return Ok(Some((page, previous)));
                        }
                        let Some(next) = page.next else {
                            return Ok(None);
                        };
                        history_view::push_cursor(&mut previous, cursor);
                        cursor = next;
                    }
                };
                // A target the filter hides is found in All Commits, and the
                // filter is cleared so the page shown is the one searched.
                let mut result = search(filter.as_ref()).map(|found| found.map(|found| (found, false)));
                if filter.is_some() && matches!(result, Ok(None)) {
                    result = search(None).map(|found| found.map(|found| (found, true)));
                }
                let result = result.map(|found| found.map(|((page, previous), cleared)| (page, previous, cleared)));
                Event::Located(id, generation, hash, stash, result)
            },
            move || {
                Event::Located(
                    id,
                    generation,
                    failed_hash,
                    stash,
                    Err(strings::text("RustHistoryWorkerFailed")),
                )
            },
        );
    }
}
