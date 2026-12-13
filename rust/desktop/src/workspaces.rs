//! Workspaces: the toolbar's Workspaces button (switch, Configure…), the Workspaces dialog
//! (add, rename, remove) and the window title. Each workspace keeps its own open tabs; the
//! data lives in `shovel_core::settings` (`settings/workspaces.rs`).
use crate::strings::text;
use crate::workspace_style::{self, Palette, icon, MenuIcon};
use eframe::egui;
use shovel_core::settings::{ACTIVE_WORKSPACE, Settings, WORKSPACES, WorkspaceEntry, WorkspaceNameError, WORKSPACE_IN_TITLE};
use std::{cell::RefCell, rc::Rc};

/// A row of the Workspaces dialog's list.
const ROW_HEIGHT: f32 = 24.;
/// The list's height: about twelve rows, like Fork's.
const LIST_HEIGHT: f32 = 300.;
/// Longest caption under the toolbar icon before it is cut short.
const CAPTION_CHARS: usize = 16;

/// What the toolbar button's menu asked for.
pub enum Choice {
    Switch(String),
    Configure,
}

/// The workspaces as the toolbar, the caption and the window title show them every frame.
struct Shown {
    entries: Vec<WorkspaceEntry>,
    active: String,
    /// The active workspace's full name and its toolbar caption.
    name: String,
    caption: String,
}

/// The settings values [`Shown`] is read from: the list of workspaces and the active one.
type ShownSource = (Option<serde_json::Value>, Option<serde_json::Value>);

thread_local! {
    /// [`Shown`] and the settings values it was read from.
    static SHOWN: RefCell<Option<(ShownSource, Rc<Shown>)>> = const { RefCell::new(None) };
}

/// The workspaces in `settings`, read again only when their list or the active one changed.
fn shown(settings: &Settings) -> Rc<Shown> {
    SHOWN.with_borrow_mut(|cached| {
        let source = (settings.get(WORKSPACES), settings.get(ACTIVE_WORKSPACE));
        if let Some(((list, active), shown)) = cached.as_ref()
            && (list.as_ref(), active.as_ref()) == source
        {
            return shown.clone();
        }
        let name = settings.active_workspace_name();
        let shown = Rc::new(Shown {
            entries: settings.workspaces(),
            active: settings.active_workspace(),
            caption: caption(&name),
            name,
        });
        *cached = Some(((source.0.cloned(), source.1.cloned()), shown.clone()));
        shown
    })
}

/// The active workspace's name, as [`Settings::active_workspace_name`] reads it.
pub fn active_name(settings: &Settings) -> String {
    shown(settings).name.clone()
}

/// The toolbar caption: the active workspace's own name, without its folders.
fn caption(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    if last.chars().count() > CAPTION_CHARS {
        format!("{}…", last.chars().take(CAPTION_CHARS - 1).collect::<String>())
    } else {
        last.to_owned()
    }
}

/// The Workspaces button at the right end of the toolbar: the active workspace's name under
/// the icon, and a dropdown with every workspace (folders as submenus) and Configure….
pub fn toolbar(ui: &mut egui::Ui, settings: &Settings) -> Option<Choice> {
    let workspaces = shown(settings);
    let font = egui::FontId::proportional(workspace_style::type_scale::SMALL);
    let width = ui.painter().layout_no_wrap(workspaces.caption.clone(), font.clone(), egui::Color32::WHITE).size().x;
    let button = egui::Button::new("")
        .min_size(egui::vec2(
            (width + 14.).max(28.) + 2. * workspace_style::spacing::BUTTON_PADDING.x,
            workspace_style::TOOLBAR_HEIGHT,
        ))
        .frame_when_inactive(false);
    let response = ui.add(button);
    response.widget_info(|| {
        let label = crate::strings::format("WorkspacesButton", &[&workspaces.name]);
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
    });
    let color = if ui.is_enabled() { ui.style().interact(&response).fg_stroke.color } else { Palette::current(ui).disabled };
    let top = egui::pos2(response.rect.center().x, response.rect.top() + 11.);
    workspace_style::paint_icon(ui, top, icon::COPY, 20., color);
    let shown = ui.painter().text(
        egui::pos2(response.rect.center().x - 5., response.rect.bottom() - 1.),
        egui::Align2::CENTER_BOTTOM,
        &workspaces.caption,
        font,
        color,
    );
    workspace_style::paint_icon(ui, egui::pos2(shown.right() + 6., shown.center().y), icon::CARET_DOWN, 9., color);
    let response = response.on_hover_text(text("WorkspacesTip"));
    crate::context_menu::dropdown(&response, |ui| {
        crate::context_menu::with_icons(ui, |ui| {
            crate::context_menu::header(ui, text("WorkspacesTitle"));
            let all: Vec<&WorkspaceEntry> = workspaces.entries.iter().collect();
            let mut chosen = menu_level(ui, &all, 0, &workspaces.active).map(Choice::Switch);
            crate::context_menu::separator(ui);
            if crate::context_menu::icon_item(ui, None, text("WorkspacesConfigure"), None, true).clicked() {
                chosen = Some(Choice::Configure);
            }
            chosen
        })
    })
    .flatten()
}

/// One menu level, in the user's order: workspaces whose name has `depth + 1` parts are
/// items; the others make one submenu per folder, placed where its first member is.
fn menu_level(ui: &mut egui::Ui, entries: &[&WorkspaceEntry], depth: usize, active: &str) -> Option<String> {
    let mut chosen = None;
    let mut shown: Vec<String> = Vec::new();
    let folder_at = |entry: &WorkspaceEntry| {
        let parts: Vec<&str> = entry.name.split('/').collect();
        (parts.len() > depth + 1).then(|| parts[depth].to_owned())
    };
    for (index, entry) in entries.iter().enumerate() {
        let Some(label) = folder_at(entry) else {
            let current = entry.id == active;
            let check = current.then(|| MenuIcon::glyph(icon::CHECK));
            let leaf = entry.name.rsplit('/').next().unwrap_or_default();
            if crate::context_menu::icon_choice(ui, check, leaf, current).clicked() {
                chosen = Some(entry.id.clone());
            }
            continue;
        };
        let key = label.to_lowercase();
        if shown.contains(&key) {
            continue;
        }
        let members: Vec<&WorkspaceEntry> = entries[index..]
            .iter()
            .copied()
            .filter(|entry| folder_at(entry).is_some_and(|folder| folder.to_lowercase() == key))
            .collect();
        shown.push(key);
        let holds_active = members.iter().any(|entry| entry.id == active);
        let glyph = if holds_active { icon::FOLDER_OPEN } else { icon::FOLDER };
        crate::context_menu::icon_submenu(ui, Some(MenuIcon::glyph(glyph)), label, true, |ui| {
            if let Some(id) = menu_level(ui, &members, depth + 1, active) {
                chosen = Some(id);
            }
        });
    }
    chosen
}

/// What the dialog asks the workspace to do; switching closes and opens tabs.
pub enum Request {
    /// Confirmed: remove this workspace (switching away first when it is open).
    Remove(String),
}

/// The Workspaces dialog (Configure…): one list of every workspace by its full name in the
/// user's order. + adds, − (or Delete) removes after a confirmation, double click or F2
/// renames, dragging a row or Alt+Up/Down moves it. Changes apply at once.
#[derive(Default)]
pub struct Dialog {
    selected: Option<String>,
    /// The workspace being renamed and the typed name.
    editing: Option<(String, String)>,
    /// Give the rename field focus on its first frame.
    focus_edit: bool,
    error: Option<WorkspaceNameError>,
    /// The row being dragged to a new place.
    drag: Option<String>,
    /// The workspace waiting for the remove confirmation.
    confirm: Option<String>,
    /// Escape cancelled a rename and is still held: it must not also close the dialog, in a
    /// later pass of the same frame or while the key repeats.
    escape_held: bool,
}

impl Dialog {
    pub fn new(settings: &Settings) -> Self {
        Self { selected: Some(settings.active_workspace()), ..Self::default() }
    }

    fn start_rename(&mut self, entry: &WorkspaceEntry) {
        self.selected = Some(entry.id.clone());
        self.editing = Some((entry.id.clone(), entry.name.clone()));
        self.focus_edit = true;
        self.error = None;
    }

    /// Saves the typed name; a refused one keeps the field open with the reason.
    fn finish_rename(&mut self, settings: &mut Settings) -> bool {
        let Some((id, name)) = self.editing.clone() else {
            return false;
        };
        match settings.rename_workspace(&id, &name) {
            Ok(()) => {
                self.editing = None;
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error);
                self.focus_edit = true;
                false
            }
        }
    }

    /// Shows the dialog. Returns whether it stays open, whether settings changed, and a
    /// request for the workspace.
    pub fn show(&mut self, ctx: &egui::Context, settings: &mut Settings) -> (bool, bool, Option<Request>) {
        let mut changed = false;
        let mut request = None;
        let editing = self.editing.is_some();
        let confirming = self.confirm.is_some();
        self.escape_held &= ctx.input(|i| i.key_down(egui::Key::Escape));
        let (close, dismissed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("workspaces-dialog"),
            &text("WorkspacesTitle"),
            360.,
            !confirming,
            !editing && !confirming && !self.escape_held,
            |ui| {
                let p = Palette::current(ui);
                // The hint's line also carries a refused name's reason, so nothing moves.
                let (hint, color) = match self.error {
                    Some(WorkspaceNameError::Empty) => (text("WorkspacesNameEmpty"), p.diff_removed_text),
                    Some(WorkspaceNameError::Taken) => (text("WorkspacesNameTaken"), p.diff_removed_text),
                    Some(WorkspaceNameError::TooLong) => (text("WorkspacesNameTooLong"), p.diff_removed_text),
                    None => (text("WorkspacesHint"), p.muted),
                };
                ui.add(egui::Label::new(egui::RichText::new(hint).color(color)).truncate().selectable(false));
                let entries = settings.workspaces();
                let active = settings.active_workspace();
                egui::Frame::new()
                    .fill(p.input)
                    .stroke(egui::Stroke::new(1., p.border))
                    .corner_radius(workspace_style::radius::SMALL)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .max_height(LIST_HEIGHT)
                            .min_scrolled_height(LIST_HEIGHT)
                            .show(ui, |ui| {
                                ui.add_space(4.);
                                let mut rows = Vec::with_capacity(entries.len());
                                for entry in &entries {
                                    let (row_changed, rect) = self.row(ui, entry, entry.id == active, settings, &p);
                                    changed |= row_changed;
                                    rows.push(rect);
                                }
                                changed |= self.drop_dragged(ui, &entries, &rows, settings, &p);
                            });
                        changed |= self.move_with_keys(ui, &entries, settings);
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.;
                            let add = list_button(ui, icon::PLUS, "WorkspacesAdd", true);
                            // Any workspace can go, as long as one stays.
                            let removable = self
                                .selected
                                .as_ref()
                                .and_then(|id| entries.iter().find(|e| &e.id == id))
                                .filter(|_| entries.len() > 1);
                            let mut remove = list_button(ui, icon::MINUS, "WorkspacesRemove", removable.is_some());
                            if entries.len() == 1 {
                                remove = remove.on_disabled_hover_text(text("WorkspacesRemoveLast"));
                            }
                            if add.clicked() && let Some(id) = settings.add_workspace(&text("WorkspacesNewName")) {
                                if self.editing.is_some() {
                                    self.finish_rename(settings);
                                }
                                if let Some(entry) = settings.workspaces().into_iter().find(|e| e.id == id) {
                                    self.start_rename(&entry);
                                }
                                changed = true;
                            }
                            let delete = !confirming
                                && self.editing.is_none()
                                && ui.input(|i| i.key_pressed(egui::Key::Delete));
                            if (remove.clicked() || delete) && let Some(entry) = removable {
                                self.confirm = Some(entry.id.clone());
                                self.drag = None;
                            }
                        });
                    });
                let mut title = settings.workspace_in_title();
                if workspace_style::dialog_checkbox(ui, &mut title, text("WorkspacesShowInTitle"))
                    .on_hover_text(text("WorkspacesShowInTitleTip"))
                    .changed()
                {
                    settings.set(WORKSPACE_IN_TITLE, serde_json::json!(title));
                    changed = true;
                }
                workspace_style::dialog_footer(ui, |ui| {
                    let close = ui.add(egui::Button::new(text("UpdateClose")).min_size(egui::vec2(70., 28.)));
                    workspace_style::dialog_initial_focus(ui, (), &[&close]);
                    close.clicked()
                })
            },
        );
        if let Some(id) = self.confirm.clone() {
            match confirm_remove(ctx, settings, &id) {
                Some(true) => {
                    self.selected = settings.workspace_after_removal(&id);
                    self.confirm = None;
                    request = Some(Request::Remove(id));
                }
                Some(false) => self.confirm = None,
                None => {}
            }
            return (true, changed, request);
        }
        if (close || dismissed) && self.editing.is_some() {
            changed |= self.finish_rename(settings);
            return (self.editing.is_some(), changed, request);
        }
        (!(close || dismissed), changed, request)
    }

    /// One list row: the full name, or the rename field. Returns whether settings changed
    /// and the row's rect (for dropping a dragged row).
    fn row(&mut self, ui: &mut egui::Ui, entry: &WorkspaceEntry, active: bool, settings: &mut Settings, p: &Palette) -> (bool, egui::Rect) {
        let width = ui.available_width();
        if let Some((id, name)) = &mut self.editing
            && *id == entry.id
        {
            let field = ui.add_sized(
                [width - 8., ROW_HEIGHT],
                egui::TextEdit::singleline(name).margin(egui::Margin::symmetric(6, 3)).char_limit(100),
            );
            workspace_style::text_field_focus(ui, &field);
            if self.error.is_some() {
                ui.painter().rect_stroke(field.rect, workspace_style::radius::SMALL, egui::Stroke::new(1., p.diff_removed_text), egui::StrokeKind::Inside);
            }
            if self.focus_edit {
                field.request_focus();
                self.focus_edit = false;
            }
            if field.changed() {
                self.error = None;
            }
            // egui drops a field's focus on Escape before the pass runs, so the field has
            // just lost it: cancel instead of saving on that lost focus.
            let escape = (field.has_focus() || field.lost_focus())
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if escape {
                self.editing = None;
                self.error = None;
                self.escape_held = true;
                return (false, field.rect);
            }
            if field.lost_focus() {
                return (self.finish_rename(settings), field.rect);
            }
            return (false, field.rect);
        }
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click_and_drag());
        let selected = self.selected.as_deref() == Some(entry.id.as_str());
        let dragged = self.drag.as_deref() == Some(entry.id.as_str());
        if dragged {
            ui.painter().rect_filled(rect, 0., p.row_hover);
        } else if selected {
            workspace_style::paint_row_selection(ui, rect, (false, false), p.active_selection);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, 0., p.row_hover);
        }
        let color = if selected { p.selection_text } else { p.text };
        let font = egui::FontId::proportional(workspace_style::type_scale::BODY);
        let galley = ui.painter().layout_no_wrap(entry.name.clone(), font, color);
        let text_pos = egui::pos2(rect.left() + 10., rect.center().y - galley.size().y / 2.);
        ui.painter().with_clip_rect(rect).galley(text_pos, galley, color);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, &entry.name));
        let mut changed = false;
        if response.clicked() || response.double_clicked() {
            if self.editing.is_some() {
                changed |= self.finish_rename(settings);
            }
            if self.editing.is_none() {
                self.selected = Some(entry.id.clone());
                response.request_focus();
            }
        }
        if response.drag_started() {
            if self.editing.is_some() {
                changed |= self.finish_rename(settings);
            }
            if self.editing.is_none() {
                self.selected = Some(entry.id.clone());
                self.drag = Some(entry.id.clone());
            }
        }
        let rename = response.double_clicked() || (selected && ui.input(|i| i.key_pressed(egui::Key::F2)));
        if rename && self.editing.is_none() {
            self.start_rename(entry);
        }
        if active && self.drag.is_none() {
            response.on_hover_text(text("WorkspacesActive"));
        }
        (changed, rect)
    }

    /// While a row is dragged: a line marks the gap it would land in, the list scrolls near
    /// its edges, and releasing moves it there. Returns whether the order changed.
    fn drop_dragged(&mut self, ui: &egui::Ui, entries: &[WorkspaceEntry], rows: &[egui::Rect], settings: &mut Settings, p: &Palette) -> bool {
        let Some(id) = self.drag.clone() else {
            return false;
        };
        let Some(from) = entries.iter().position(|e| e.id == id) else {
            self.drag = None;
            return false;
        };
        let (pointer, released) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.any_released() || !i.pointer.any_down()));
        let gap = pointer.map_or(from, |pos| drop_gap(rows, pos.y));
        if released {
            self.drag = None;
            return settings.move_workspace(&id, if gap > from { gap - 1 } else { gap });
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if gap != from && gap != from + 1 {
            let y = rows.get(gap).map_or_else(|| rows.last().map_or(0., |r| r.bottom()), |r| r.top());
            let x = rows.first().map_or(ui.clip_rect().x_range(), |r| r.x_range());
            ui.painter().hline(x, y, egui::Stroke::new(2., p.accent));
        }
        if let Some(pos) = pointer {
            let clip = ui.clip_rect();
            let step = if pos.y < clip.top() + ROW_HEIGHT {
                6.
            } else if pos.y > clip.bottom() - ROW_HEIGHT {
                -6.
            } else {
                0.
            };
            if step != 0. {
                ui.scroll_with_delta(egui::vec2(0., step));
            }
        }
        ui.ctx().request_repaint();
        false
    }

    /// Alt+Up and Alt+Down move the selected workspace one place.
    fn move_with_keys(&mut self, ui: &egui::Ui, entries: &[WorkspaceEntry], settings: &mut Settings) -> bool {
        if self.editing.is_some() || self.confirm.is_some() {
            return false;
        }
        let Some(id) = self.selected.clone() else {
            return false;
        };
        let Some(index) = entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let (up, down) = ui.input_mut(|i| {
            (i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown))
        });
        if up && index > 0 {
            return settings.move_workspace(&id, index - 1);
        }
        if down {
            return settings.move_workspace(&id, index + 1);
        }
        false
    }
}

/// The gap (0 = above the first row, `rows.len()` = below the last) nearest to `y`.
fn drop_gap(rows: &[egui::Rect], y: f32) -> usize {
    rows.iter().filter(|row| row.center().y < y).count()
}

/// Asks before removing workspace `id`: its name, how many tabs close, and which workspace
/// opens instead when it is the open one. `Some(true)` removes, `Some(false)` cancels,
/// `None` keeps asking.
fn confirm_remove(ctx: &egui::Context, settings: &Settings, id: &str) -> Option<bool> {
    let entries = settings.workspaces();
    let name = entries.iter().find(|e| e.id == id).map(|e| e.name.clone())?;
    let next = settings
        .workspace_after_removal(id)
        .and_then(|next| entries.iter().find(|e| e.id == next).map(|e| e.name.clone()));
    let Some(next) = next else {
        return Some(false);
    };
    let tabs = settings.workspace_tab_count(id);
    let open = settings.active_workspace() == id;
    let ((remove, cancel), dismissed) = workspace_style::show_dialog(
        ctx,
        egui::Id::unique("workspaces-remove"),
        &text("WorkspacesRemoveTitle"),
        420.,
        true,
        true,
        |ui| {
            ui.label(crate::strings::format("WorkspacesRemoveQuestion", &[&name]));
            ui.label(if tabs == 0 {
                text("WorkspacesRemoveNoTabs")
            } else {
                crate::strings::plural("WorkspacesRemoveTabs", tabs as u64, &[&tabs.to_string()])
            });
            if open {
                ui.label(crate::strings::format("WorkspacesRemoveSwitch", &[&next]));
            }
            workspace_style::dialog_footer(ui, |ui| {
                let remove = workspace_style::danger_button(ui, true, text("WorkspacesRemoveConfirm"));
                let cancel = ui.add(egui::Button::new(text("ActionCancel")));
                workspace_style::dialog_confirm_focus(ui, "workspaces-remove", &remove, &cancel);
                (remove.clicked(), cancel.clicked())
            })
        },
    );
    if remove {
        Some(true)
    } else if cancel || dismissed {
        Some(false)
    } else {
        None
    }
}

/// A small + or − button in the strip under the list.
fn list_button(ui: &mut egui::Ui, glyph: char, key: &str, enabled: bool) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new("").min_size(egui::vec2(28., 22.)).frame_when_inactive(false));
    let label = text(key);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    let p = Palette::current(ui);
    let color = if enabled { ui.style().interact(&response).fg_stroke.color } else { p.disabled };
    workspace_style::paint_icon(ui, response.rect.center(), glyph, 14., color);
    response.on_hover_text(label)
}

/// The window title: "Shovel", or "Work — Shovel" with the setting on.
pub fn window_title(settings: &Settings) -> String {
    let app = text("AppTitle");
    if settings.workspace_in_title() {
        format!("{} — {app}", shown(settings).name)
    } else {
        app
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caption_drops_folders_and_cuts_long_names() {
        assert_eq!(caption("Work"), "Work");
        assert_eq!(caption("Clients/Acme"), "Acme");
        assert_eq!(caption("An extremely long workspace"), "An extremely lo…");
    }

    #[test]
    fn a_dragged_row_lands_in_the_nearest_gap() {
        let rows: Vec<egui::Rect> =
            (0..3).map(|i| egui::Rect::from_min_size(egui::pos2(0., i as f32 * 24.), egui::vec2(100., 24.))).collect();
        assert_eq!(drop_gap(&rows, -5.), 0);
        assert_eq!(drop_gap(&rows, 13.), 1);
        assert_eq!(drop_gap(&rows, 40.), 2);
        assert_eq!(drop_gap(&rows, 200.), 3);
    }

    /// With the dialog settled, starts renaming the first workspace, types " typed", taps
    /// `key` and returns whether the dialog stays open.
    fn rename_then(dialog: &mut Dialog, settings: &mut Settings, key: egui::Key) -> bool {
        use egui::{Event, Modifiers};
        let ctx = egui::Context::default();
        let mut open = true;
        let mut render = |dialog: &mut Dialog, settings: &mut Settings, events: Vec<Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 620.))),
                    events,
                    ..Default::default()
                },
                |ui| open &= dialog.show(ui.ctx(), settings).0,
            );
            output.textures_delta.clear();
            output.drop_without_applying_deltas();
        };
        for _ in 0..3 {
            render(dialog, settings, vec![]);
        }
        let entry = settings.workspaces().remove(0);
        dialog.start_rename(&entry);
        render(dialog, settings, vec![]);
        render(dialog, settings, vec![Event::Text(" typed".into())]);
        for pressed in [true, false] {
            let event = Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
            render(dialog, settings, vec![event]);
        }
        render(dialog, settings, vec![]);
        open
    }

    /// Escape in the rename field keeps the old name and the dialog; Enter saves the typed one.
    #[test]
    fn escape_cancels_a_rename_and_enter_saves_it() {
        let mut settings = Settings::default();
        let mut dialog = Dialog::new(&settings);
        let name = settings.workspaces()[0].name.clone();
        let open = rename_then(&mut dialog, &mut settings, egui::Key::Escape);
        assert!(open, "Escape leaves the dialog open");
        assert!(dialog.editing.is_none(), "Escape ends the rename");
        assert_eq!(settings.workspaces()[0].name, name, "Escape keeps the old name");
        let open = rename_then(&mut dialog, &mut settings, egui::Key::Enter);
        assert!(open && dialog.editing.is_none());
        assert_eq!(settings.workspaces()[0].name, format!("{name} typed"), "Enter saves");
    }

    #[test]
    fn the_title_shows_the_workspace_only_when_asked() {
        let mut settings = Settings::default();
        assert_eq!(window_title(&settings), text("AppTitle"));
        settings.set(WORKSPACE_IN_TITLE, serde_json::json!(true));
        assert_eq!(window_title(&settings), format!("Work — {}", text("AppTitle")));
    }
}
