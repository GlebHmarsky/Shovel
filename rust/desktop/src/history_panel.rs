//! Central History list: one continuous list over the whole history, with
//! keyboard navigation and commit menus.
use super::*;
use shovel_core::history_index::FULL_MESSAGES;

impl Workspace {
    pub(super) fn show_history_panel(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags, inline_editor: Option<usize>) {
        let FrameFlags { popup_was_open, inline_prompt, authenticating, modal_open, shortcuts_blocked, shutdown_prompt, palette, .. } = flags;
        let mut history_action = None;
        let mut history_tab = None;
        use history_view::Navigation;
        egui::CentralPanel::default()
            .frame(workspace_style::pane(palette.canvas, 0, 0))
            .show(ui, |ui| {
                if modal_open {
                    ui.disable();
                }
                if let Some(index) = inline_editor {
                    self.editors[index].show_inline(
                        ui,
                        !modal_open || inline_prompt && !authenticating && !shutdown_prompt,
                    );
                    return;
                }
                let Some(tab) = self.tabs.get_mut(self.selected) else {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() / 2. - 55.).max(8.));
                        ui.heading(strings::text("HistoryEmptyTitle"));
                        ui.label(
                            RichText::new(strings::text("HistoryEmptyBody")).color(palette.muted),
                        );
                        ui.add_space(8.);
                        if ui.button(strings::text("OpenRepository")).clicked() {
                            self.pick_repository(&ctx);
                        }
                    });
                    return;
                };
                if !shortcuts_blocked
                    && ctx.input(|input| {
                        input.modifiers.ctrl
                            && !input.modifiers.shift
                            && !input.modifiers.alt
                            && input.key_pressed(egui::Key::F)
                    })
                {
                    tab.view.filter.open();
                }
                let references = tab
                    .history
                    .as_ref()
                    .map_or(&[][..], |history| history.snapshot.references.as_slice());
                let filter_bar = history_filter::show(
                    ui,
                    tab.id,
                    &tab.path,
                    &mut tab.view.filter,
                    references,
                    &palette,
                    popup_was_open,
                );
                let filtered = tab.view.filter.filtered();
                if tab.view.preview.is_some() || tab.view.initial_history {
                    paint_notice(ui, &tab.history_notice(&ctx), &palette);
                }
                if let Some(error) = &tab.error {
                    ui.colored_label(palette.diff_removed_text, error);
                }
                let list_focus = ui.interact(
                    ui.available_rect_before_wrap(),
                    ui.make_persistent_id("history_list_focus"),
                    egui::Sense::focusable_noninteractive(),
                );
                list_focus.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::List,
                        ui.is_enabled(),
                        strings::text(if filtered { "HistoryFilteredCommits" } else { "AllCommits" }),
                    )
                });
                let history_input = !shortcuts_blocked && !popup_was_open;
                if filter_bar.closed {
                    list_focus.request_focus();
                } else if history_input
                    && filtered
                    && list_focus.has_focus()
                    && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    tab.view.filter.clear();
                }
                // Labels of branches, tags and stashes being created, renamed or removed as drawn.
                let ref_overlay = self.operations.refs.tab(tab);
                let Some(rows) = &mut tab.rows else {
                    if history_input
                        && list_focus.has_focus()
                        && let Some(Navigation::Repository(step)) =
                            history_view::keyboard_step(&ctx, &list_focus, None, false)
                    {
                        history_tab = Some(step);
                    }
                    return;
                };
                if rows.is_empty() && !rows.streaming && filtered {
                    ui.horizontal(|ui| {
                        ui.label(strings::text("HistoryFilterNoMatch"));
                        if ui.button(strings::text("HistoryFilterClear")).clicked() {
                            tab.view.filter.clear();
                        }
                    });
                } else if rows.is_empty() && !rows.streaming {
                    workspace_style::empty_state(ui, &strings::text("HistoryEmptyAll"));
                } else if let Some(error) = &rows.failed {
                    ui.colored_label(
                        palette.diff_removed_text,
                        strings::plural("HistoryStreamFailed", rows.len() as u64, &[&rows.len().to_string(), error]),
                    );
                }
                let mut row_focus = None;
                let selected_row = tab.selected.as_deref().and_then(|hash| rows.shown_position(hash));
                let selected_author = selected_row.and_then(|row| rows.shown_author(row));
                let current_ref = ref_overlay
                    .branch(tab.history.as_ref().and_then(|history| history.snapshot.branch.as_deref()))
                    .map(|branch| format!("refs/heads/{branch}"));
                // The checked-out commit, ringed in History; labelled Detached without a branch.
                let head = tab.history.as_ref().and_then(|history| history.snapshot.head.clone());
                let inline_description = self
                    .settings
                    .get("CommitDescriptionInList")
                    .and_then(serde_json::Value::as_str)
                    == Some("Inline");
                let refs_right = self
                    .settings
                    .get("HistoryRefsOnRight")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                ui.spacing_mut().item_spacing.y = 0.;
                let mut scroll = egui::ScrollArea::both().id_salt(tab.id);
                if let Some(offset) = tab.view.restore_offset.take() {
                    scroll = scroll.scroll_offset(offset);
                }
                use history_row::HEIGHT;
                if std::mem::take(&mut tab.scroll_selected)
                    && let Some(index) = selected_row
                {
                    scroll = scroll.vertical_scroll_offset(((index as f32 - 2.) * HEIGHT).max(0.));
                }
                let filtered_rows = filtered;
                let total = rows.total();
                let mut visible = 0..0;
                let scroll_output = scroll.show_rows(ui, HEIGHT, total, |ui, range| {
                    let lanes = rows.shown_width(range.clone());
                    let first = range.start;
                    let read = range.start.min(rows.len())..range.end.min(rows.len());
                    // Rows the stream has not reached yet hold their place until they arrive.
                    rows.prepare(read.clone());
                    let entries = ref_overlay.entries(rows.drawn());
                    for (offset, entry) in entries.iter().enumerate() {
                        let index = first + offset;
                        let selected = selected_row == Some(index);
                        let peer = selected_author.as_ref().is_some_and(|(name, email)| {
                            !email.trim().is_empty()
                                && &entry.commit.author == name
                                && &entry.commit.email == email
                        });
                        let response = ui
                            .push_id(&entry.commit.hash, |ui| {
                                history_row::show(
                                    ui,
                                    entry,
                                    lanes,
                                    history_row::Style {
                                        list_focused: list_focus.has_focus(),
                                        selected,
                                        peer,
                                        refs_right,
                                        worktree: &tab.path,
                                        incoming: tab.divergence.is_incoming(&entry.commit.hash),
                                        current_ref: current_ref.as_deref(),
                                        head: head.as_deref(),
                                        inline_description,
                                        current_lane_color: tab.view.current_lane_color,
                                    },
                                    &palette,
                                )
                            })
                            .inner;
                        if response.has_focus() {
                            row_focus = Some(response.id);
                        }
                        if response.clicked() {
                            if response.clicked_by(egui::PointerButton::Primary) {
                                list_focus.request_focus();
                            }
                            tab.selected = Some(entry.commit.hash.clone());
                        }
                        if response.secondary_clicked()
                            && let Some(history) = &tab.history
                        {
                            let mut commit = entry.commit.clone();
                            if let Some((hash, Some(message))) = &tab.view.message
                                && *hash == commit.hash
                            {
                                commit.message.clone_from(message);
                            }
                            self.history_menu = Some(HistoryMenu {
                                owner: tab.id,
                                snapshot: history.snapshot.clone(),
                                commit,
                                stash: entry
                                    .references
                                    .iter()
                                    .find(|reference| reference.name.starts_with("stash@{"))
                                    .cloned(),
                                interactive: if index < FULL_MESSAGES {
                                    rebase_editor::range(
                                        &history.snapshot,
                                        &rows.index.entries(0..index + 1),
                                        &entry.commit.hash,
                                        filtered_rows,
                                    )
                                } else {
                                    Err("RebaseUnavailableFar")
                                },
                            });
                        }
                        context_menu::show(&response, |ui| {
                            if let Some(menu) = &self.history_menu
                                && menu.owner == tab.id
                                && menu.commit.hash == entry.commit.hash
                            {
                                let git =
                                    self.git.as_ref().filter(|_| !tab.view.identity_blocked);
                                if let Some(reference) = &menu.stash {
                                    stashes::quick_actions(
                                        ui,
                                        stashes::QuickTarget {
                                            snapshot: &menu.snapshot,
                                            reference,
                                            message: menu.commit.subject(),
                                        },
                                        git,
                                        &mut self.operations,
                                        &mut self.branches,
                                        &self.scheduler,
                                    );
                                } else if let Some(command) = menu.show(ui, git.is_some()) {
                                    history_action = Some((menu.clone(), command));
                                }
                            }
                        });
                    }
                    // After a refresh, rows the new stream has not reached yet keep
                    // showing the listing they replace until it does.
                    let past = read.end.max(range.start);
                    let kept = rows.previous_entries(range.clone());
                    for (offset, entry) in kept.iter().enumerate() {
                        let index = past + offset;
                        let peer = selected_author.as_ref().is_some_and(|(name, email)| {
                            !email.trim().is_empty()
                                && &entry.commit.author == name
                                && &entry.commit.email == email
                        });
                        let response = ui
                            .push_id(&entry.commit.hash, |ui| {
                                history_row::show(
                                    ui,
                                    entry,
                                    lanes,
                                    history_row::Style {
                                        list_focused: list_focus.has_focus(),
                                        selected: selected_row == Some(index),
                                        peer,
                                        refs_right,
                                        worktree: &tab.path,
                                        incoming: tab.divergence.is_incoming(&entry.commit.hash),
                                        current_ref: current_ref.as_deref(),
                                        head: head.as_deref(),
                                        inline_description,
                                        current_lane_color: tab.view.current_lane_color,
                                    },
                                    &palette,
                                )
                            })
                            .inner;
                        // Selecting one is kept until the stream lists it; menus wait for that.
                        if response.clicked() {
                            if response.clicked_by(egui::PointerButton::Primary) {
                                list_focus.request_focus();
                            }
                            tab.selected = Some(entry.commit.hash.clone());
                        }
                    }
                    for index in past + kept.len()..range.end {
                        let Some(entry) = rows.ahead_entry(index) else {
                            history_row::placeholder(ui, lanes, &palette);
                            continue;
                        };
                        ui.push_id(&entry.commit.hash, |ui| {
                            let style = history_row::Style {
                                list_focused: false,
                                selected: false,
                                peer: false,
                                refs_right,
                                worktree: &tab.path,
                                incoming: tab.divergence.is_incoming(&entry.commit.hash),
                                current_ref: current_ref.as_deref(),
                                head: head.as_deref(),
                                inline_description,
                                current_lane_color: None,
                            };
                            history_row::provisional(ui, &entry, lanes, style, &palette)
                        });
                    }
                    visible = range;
                });
                // Reads ahead list All Commits, so a filtered listing has none.
                let visible = if filtered_rows { 0..0 } else { visible };
                if let (Some(read), Some(git), Some(history)) =
                    (rows.read_ahead(visible, std::time::Instant::now()), &self.git, &tab.history)
                {
                    let cancel = Cancellation::default();
                    let sender = rows.reading_ahead(&read, cancel.clone());
                    let lease = self.read_workers.start(cancel.clone());
                    let git = git.as_ref().clone().with_foreground_reads(true);
                    let (history, ctx) = (history.clone(), ctx.clone());
                    // Without a worker the dropped sender ends the read as failed.
                    let _ = thread::Builder::new().spawn(move || {
                        let _lease = lease;
                        let index = git.read_ahead(&history, read.skip, read.rows, &cancel).ok();
                        let _ = sender.send((read.generation, index));
                        ctx.request_repaint();
                    });
                }
                tab.view.offset = scroll_output.state.clamped_offset();
                if rows.streaming && scroll_output.inner_rect.height() > 0. {
                    // Placeholders stay on screen until their rows arrive.
                    let last = ((tab.view.offset.y + scroll_output.inner_rect.height()) / HEIGHT).ceil() as usize;
                    if last > rows.len() {
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
                if history_input
                    && let Some(navigation) = history_view::keyboard_step(
                        &ctx,
                        &list_focus,
                        row_focus,
                        !rows.is_empty(),
                    )
                {
                    match navigation {
                        Navigation::First if !tab.view.identity_blocked => {
                            tab.finish_history_home();
                            ctx.request_repaint();
                        }
                        Navigation::Commit(step) if !rows.is_empty() => {
                            let next = selected_row.map_or(0, |index| {
                                index.saturating_add_signed(step).min(rows.shown_len() - 1)
                            });
                            tab.selected = rows.shown_hash(next);
                            let top = next as f32 * HEIGHT;
                            let bottom = top + HEIGHT;
                            let visible_height = scroll_output.inner_rect.height();
                            let offset = tab
                                .view
                                .offset
                                .y
                                .clamp((bottom - visible_height).min(top).max(0.), top);
                            if offset != tab.view.offset.y {
                                tab.view.restore_offset =
                                    Some(egui::vec2(tab.view.offset.x, offset));
                            }
                            ctx.request_repaint();
                        }
                        Navigation::Repository(step) => history_tab = Some(step),
                        _ => {}
                    }
                }
            });
        if inline_editor.is_none() {
            self.poll_history_filter(&ctx);
            self.read_selected_message(&ctx);
        }
        if let Some(step) = history_tab {
            let index = self
                .selected
                .saturating_add_signed(step)
                .min(self.tabs.len().saturating_sub(1));
            if index != self.selected {
                self.select_tab(index, &ctx);
                ctx.request_repaint();
            }
        }
        if let Some((menu, command)) = history_action {
            self.invoke_history_menu(menu, command, &ctx);
        }
    }
}

/// A note about the rows below, such as "Checking history against current
/// refs…", drawn over the list's bottom right corner in a layer of its own, so
/// the list never moves when the note comes or goes.
fn paint_notice(ui: &egui::Ui, notice: &str, palette: &workspace_style::Palette) {
    let area = ui.available_rect_before_wrap();
    let font = egui::FontId::proportional(workspace_style::type_scale::SMALL);
    let galley = ui.painter().layout(notice.to_owned(), font, palette.muted, (area.width() - 32.).max(40.));
    let padding = egui::vec2(8., 4.);
    let size = galley.size() + 2. * padding;
    let corner = area.right_bottom() - egui::vec2(12., 12.);
    let rect = egui::Rect::from_min_max(corner - size, corner).intersect(area);
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Middle, ui.scope_id().with("history_notice")))
        .with_clip_rect(ui.clip_rect().intersect(area));
    painter.rect(
        rect,
        f32::from(workspace_style::radius::MEDIUM),
        palette.raised,
        egui::Stroke::new(1., palette.border),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + padding, galley, palette.muted);
    // Screen readers still hear the note.
    let response = ui.interact(rect, ui.scope_id().with("history_notice"), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, notice));
}
