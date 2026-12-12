//! Workspaces: the toolbar's Workspaces button (switch, Configure…), the Workspaces dialog
//! (add, rename, remove) and the window title. Each workspace keeps its own open tabs; the
//! data lives in `shovel_core::settings` (`settings/workspaces.rs`).
use crate::strings::text;
use crate::workspace_style::{self, Palette, icon, MenuIcon};
use eframe::egui;
use shovel_core::settings::{Settings, WorkspaceEntry, WorkspaceNameError, WORKSPACE_IN_TITLE};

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
    let name = settings.active_workspace_name();
    let caption = caption(&name);
    let font = egui::FontId::proportional(workspace_style::type_scale::SMALL);
    let width = ui.painter().layout_no_wrap(caption.clone(), font.clone(), egui::Color32::WHITE).size().x;
    let button = egui::Button::new("")
        .min_size(egui::vec2(
            (width + 14.).max(28.) + 2. * workspace_style::spacing::BUTTON_PADDING.x,
            workspace_style::TOOLBAR_HEIGHT,
        ))
        .frame_when_inactive(false);
    let response = ui.add(button);
    let label = crate::strings::format("WorkspacesButton", &[&name]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let color = if ui.is_enabled() { ui.style().interact(&response).fg_stroke.color } else { Palette::current(ui).disabled };
    let top = egui::pos2(response.rect.center().x, response.rect.top() + 11.);
    workspace_style::paint_icon(ui, top, icon::COPY, 20., color);
    let shown = ui.painter().text(
        egui::pos2(response.rect.center().x - 5., response.rect.bottom() - 1.),
        egui::Align2::CENTER_BOTTOM,
        caption,
        font,
        color,
    );
    workspace_style::paint_icon(ui, egui::pos2(shown.right() + 6., shown.center().y), icon::CARET_DOWN, 9., color);
    let response = response.on_hover_text(text("WorkspacesTip"));
    let active = settings.active_workspace();
    let entries = settings.workspaces();
    crate::context_menu::dropdown(&response, |ui| {
        crate::context_menu::with_icons(ui, |ui| {
            crate::context_menu::header(ui, text("WorkspacesTitle"));
            let all: Vec<&WorkspaceEntry> = entries.iter().collect();
            let mut chosen = menu_level(ui, &all, 0, &active).map(Choice::Switch);
            crate::context_menu::separator(ui);
            if crate::context_menu::icon_item(ui, None, text("WorkspacesConfigure"), None, true).clicked() {
                chosen = Some(Choice::Configure);
            }
            chosen
        })
    })
    .flatten()
}

/// One menu level: workspaces whose name has `depth + 1` parts are items, the others are
/// grouped into a submenu per folder. `entries` is sorted, so a folder's members are adjacent.
fn menu_level(ui: &mut egui::Ui, entries: &[&WorkspaceEntry], depth: usize, active: &str) -> Option<String> {
    let mut chosen = None;
    let mut index = 0;
    while index < entries.len() {
        let parts: Vec<&str> = entries[index].name.split('/').collect();
        if parts.len() <= depth + 1 {
            let entry = entries[index];
            let current = entry.id == active;
            let check = current.then(|| MenuIcon::glyph(icon::CHECK));
            let leaf = parts.last().copied().unwrap_or_default();
            if crate::context_menu::icon_choice(ui, check, leaf, current).clicked() {
                chosen = Some(entry.id.clone());
            }
            index += 1;
            continue;
        }
        let folder = parts[depth].to_lowercase();
        let end = index
            + entries[index..]
                .iter()
                .take_while(|entry| {
                    let parts: Vec<&str> = entry.name.split('/').collect();
                    parts.len() > depth + 1 && parts[depth].to_lowercase() == folder
                })
                .count();
        let members = &entries[index..end];
        let label = parts[depth].to_owned();
        let holds_active = members.iter().any(|entry| entry.id == active);
        let glyph = if holds_active { icon::FOLDER_OPEN } else { icon::FOLDER };
        crate::context_menu::icon_submenu(ui, Some(MenuIcon::glyph(glyph)), label, true, |ui| {
            if let Some(id) = menu_level(ui, members, depth + 1, active) {
                chosen = Some(id);
            }
        });
        index = end;
    }
    chosen
}

/// What the dialog asks the workspace to do; switching closes and opens tabs.
pub enum Request {
    Remove(String),
}

/// The Workspaces dialog (Configure…): one list of every workspace by its full name,
/// + to add, − to remove, double click or F2 to rename. Changes apply at once.
#[derive(Default)]
pub struct Dialog {
    selected: Option<String>,
    /// The workspace being renamed and the typed name.
    editing: Option<(String, String)>,
    /// Give the rename field focus on its first frame.
    focus_edit: bool,
    error: Option<WorkspaceNameError>,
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
        let (close, dismissed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("workspaces-dialog"),
            &text("WorkspacesTitle"),
            360.,
            true,
            !editing,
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
                                for entry in &entries {
                                    changed |= self.row(ui, entry, entry.id == active, settings, &p);
                                }
                            });
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.;
                            let add = list_button(ui, icon::PLUS, "WorkspacesAdd", true);
                            let removable = self
                                .selected
                                .as_ref()
                                .and_then(|id| entries.iter().find(|e| &e.id == id))
                                .filter(|entry| entry.removable());
                            let remove = list_button(ui, icon::MINUS, "WorkspacesRemove", removable.is_some());
                            if add.clicked() && let Some(id) = settings.add_workspace(&text("WorkspacesNewName")) {
                                if self.editing.is_some() {
                                    self.finish_rename(settings);
                                }
                                if let Some(entry) = settings.workspaces().into_iter().find(|e| e.id == id) {
                                    self.start_rename(&entry);
                                }
                                changed = true;
                            }
                            let delete = ui.input(|i| i.key_pressed(egui::Key::Delete)) && self.editing.is_none();
                            if (remove.clicked() || delete) && let Some(entry) = removable {
                                request = Some(Request::Remove(entry.id.clone()));
                                self.editing = None;
                                self.selected = Some(active.clone());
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
        if (close || dismissed) && self.editing.is_some() {
            changed |= self.finish_rename(settings);
            return (self.editing.is_some(), changed, request);
        }
        (!(close || dismissed), changed, request)
    }

    /// One list row: the full name, or the rename field.
    fn row(&mut self, ui: &mut egui::Ui, entry: &WorkspaceEntry, active: bool, settings: &mut Settings, p: &Palette) -> bool {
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
            let escape = field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if escape {
                self.editing = None;
                self.error = None;
                return false;
            }
            if field.lost_focus() {
                return self.finish_rename(settings);
            }
            return false;
        }
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
        let selected = self.selected.as_deref() == Some(entry.id.as_str());
        if selected {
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
        let rename = response.double_clicked() || (selected && ui.input(|i| i.key_pressed(egui::Key::F2)));
        if rename && self.editing.is_none() {
            self.start_rename(entry);
        }
        if active {
            response.on_hover_text(text("WorkspacesActive"));
        }
        changed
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
        format!("{} — {app}", settings.active_workspace_name())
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
    fn the_title_shows_the_workspace_only_when_asked() {
        let mut settings = Settings::default();
        assert_eq!(window_title(&settings), text("AppTitle"));
        settings.set(WORKSPACE_IN_TITLE, serde_json::json!(true));
        assert_eq!(window_title(&settings), format!("Work — {}", text("AppTitle")));
    }
}
