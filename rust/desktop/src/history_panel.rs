//! Central History list with keyboard navigation, paging and commit menus.
use super::*;

impl Workspace {
    pub(super) fn show_history_panel(&mut self, ui: &mut egui::Ui, ctx: egui::Context, flags: FrameFlags, inline_editor: Option<usize>) {
        let FrameFlags { popup_was_open, inline_prompt, authenticating, modal_open, shortcuts_blocked, shutdown_prompt, palette, .. } = flags;
        let mut history_edge = None;
        let mut history_action = None;
        let mut history_home = false;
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
                    ui.label(tab.history_notice(&ctx));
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
                let Some(page) = &tab.page else {
                    if history_input
                        && list_focus.has_focus()
                        && let Some(Navigation::Repository(step)) =
                            history_view::keyboard_step(&ctx, &list_focus, None, false)
                    {
                        history_tab = Some(step);
                    }
                    return;
                };
                if page.entries.is_empty() && filtered {
                    ui.horizontal(|ui| {
                        ui.label(strings::text("HistoryFilterNoMatch"));
                        if ui.button(strings::text("HistoryFilterClear")).clicked() {
                            tab.view.filter.clear();
                        }
                    });
                } else if page.entries.is_empty() {
                    ui.label(strings::text("HistoryEmptyAll"));
                }
                let mut row_focus = None;
                let selected_author = page
                    .entries
                    .iter()
                    .find(|e| Some(&e.commit.hash) == tab.selected.as_ref())
                    .map(|e| (&e.commit.author, &e.commit.email));
                let current_ref = tab
                    .history
                    .as_ref()
                    .and_then(|history| history.snapshot.branch.as_deref())
                    .map(|branch| format!("refs/heads/{branch}"));
                let lanes = page
                    .entries
                    .iter()
                    .map(|e| e.graph.width)
                    .max()
                    .unwrap_or(1)
                    .max(2);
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
                let restoring = tab.view.restore_offset.is_some() || tab.scroll_selected;
                if let Some(offset) = tab.view.restore_offset.take() {
                    scroll = scroll.scroll_offset(offset);
                }
                use history_row::HEIGHT;
                if std::mem::take(&mut tab.scroll_selected)
                    && let Some(index) = page
                        .entries
                        .iter()
                        .position(|e| Some(&e.commit.hash) == tab.selected.as_ref())
                {
                    scroll = scroll.vertical_scroll_offset(((index as f32 - 2.) * HEIGHT).max(0.));
                }
                let scroll_output =
                    scroll.show_rows(ui, HEIGHT, page.entries.len(), |ui, range| {
                        for index in range {
                            let entry = &page.entries[index];
                            let selected = tab.selected.as_ref() == Some(&entry.commit.hash);
                            let peer = selected_author.is_some_and(|(name, email)| {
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
                                            incoming: tab
                                                .divergence
                                                .is_incoming(&entry.commit.hash),
                                            current_ref: current_ref.as_deref(),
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
                                self.history_menu = Some(HistoryMenu {
                                    owner: tab.id,
                                    snapshot: history.snapshot.clone(),
                                    commit: entry.commit.clone(),
                                    stash: entry
                                        .references
                                        .iter()
                                        .find(|reference| reference.name.starts_with("stash@{"))
                                        .cloned(),
                                    interactive: rebase_editor::range(
                                        &history.snapshot,
                                        &page.entries,
                                        &entry.commit.hash,
                                        filtered,
                                    ),
                                });
                            }
                            response.context_menu(|ui| {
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
                    });
                tab.view.offset = scroll_output.state.clamped_offset();
                if history_input
                    && let Some(navigation) = history_view::keyboard_step(
                        &ctx,
                        &list_focus,
                        row_focus,
                        !page.entries.is_empty(),
                    )
                {
                    match navigation {
                        Navigation::First
                            if !tab.view.identity_blocked
                                && (page.cursor.offset == 0 || self.git.is_some()) =>
                        {
                            tab.view.home_requested = true;
                        }
                        Navigation::Commit(step) if !page.entries.is_empty() => {
                            let next = page
                                .entries
                                .iter()
                                .position(|entry| Some(&entry.commit.hash) == tab.selected.as_ref())
                                .map_or(0, |index| {
                                    index
                                        .saturating_add_signed(step)
                                        .min(page.entries.len() - 1)
                                });
                            tab.selected = Some(page.entries[next].commit.hash.clone());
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
                if tab.view.home_requested && !tab.loading && !tab.view.identity_blocked {
                    if page.cursor.offset == 0 {
                        tab.finish_history_home();
                        ctx.request_repaint();
                    } else {
                        history_home = true;
                    }
                    return;
                }
                if !modal_open && !restoring && !tab.loading && !tab.view.identity_blocked
                    && ctx.pointer_hover_pos().is_some_and(|point| {
                        scroll_output.inner_rect.contains(point)
                            && ctx.layer_id_at(point) == Some(ui.layer_id())
                    })
                {
                    let wheel = ctx.input(history_view::vertical_wheel);
                    let height = scroll_output.inner_rect.height();
                    let bottom = (scroll_output.content_size.y - height).max(0.);
                    if wheel > 0. && tab.view.offset.y <= 0.5 && page.cursor.offset > 0 {
                        history_edge = Some((false, height));
                    } else if wheel < 0.
                        && tab.view.offset.y >= bottom - 0.5
                        && page.next.is_some()
                    {
                        history_edge = Some((true, height));
                    }
                }
            });
        if inline_editor.is_none() {
            self.poll_history_filter(&ctx);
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
        if history_home {
            self.first_page(&ctx);
        }
        if let Some((menu, command)) = history_action {
            self.invoke_history_menu(menu, command, &ctx);
        }
        if let Some((older, height)) = history_edge {
            self.read_history_page(older, Some(height), &ctx);
        }
    }
}
