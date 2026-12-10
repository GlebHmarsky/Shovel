use crate::strings::text;
use crate::workspace_style::{ACCENT_SETTING, AccentPreset, Palette};
use eframe::egui;
use serde_json::json;
#[cfg(test)]
#[path = "settings_ui_tests.rs"]
mod tests;
use shovel_core::settings::{AvatarPreferences, AvatarProvider, Settings};
pub const KEYS: &[&str] = &[
    "Appearance",
    ACCENT_SETTING,
    "UiScale",
    "CommitInWorkspace",
    shovel_core::settings::COMMIT_FILE_VIEW,
    shovel_core::settings::COMMIT_RECENT_ALL_REPOSITORIES,
    shovel_core::settings::COMMIT_KEEP_TYPED,
    shovel_core::settings::PULL_STRATEGY,
    shovel_core::settings::PULL_AUTO_STASH,
    shovel_core::settings::PUSH_ALL_TAGS,
    "HistoryRefsOnRight",
    "CommitDescriptionInList",
    "Avatars",
    "DiffSideBySide",
    "DiffFontSize",
    "AutoFetchEnabled",
    "AutoFetchIntervalSeconds",
    "AutoFetchCadenceRevision",
    shovel_core::settings::NETWORK_BUTTONS,
    shovel_core::settings::LFS_ALWAYS_SHOW,
    "RiderExecutable",
    "CodeExecutable",
    "BashExecutable",
    "VisualStudioExecutable",
    "ExternalMergeTool",
    "UpdateChannel",
    "CheckUpdatesPeriodically",
];
pub struct Dialog {
    pub identity: crate::git_identity::Editor,
    pub values: Settings,
    page: Page,
    tools: crate::settings_tools::State,
    pub saving: bool,
    pub error: Option<String>,
    /// Save pressed while the identity is being written; preferences follow when it succeeds.
    identity_then_save: bool,
}
impl Dialog {
    pub fn new(settings: &Settings) -> Self {
        Self {
            identity: Default::default(),
            values: settings.clone(),
            page: Page::General,
            tools: Default::default(),
            saving: false,
            error: None,
            identity_then_save: false,
        }
    }
    #[cfg(test)]
    pub fn on_tools_page(&self) -> bool {
        self.page == Page::Tools
    }
    /// Switches to Settings > Tools (from an Open In tool that could not start).
    pub fn show_tools(&mut self) {
        self.page = Page::Tools;
    }
    /// Switches to Settings > Git identity (from a commit refused for a missing identity).
    pub fn show_identity(&mut self) {
        self.page = Page::Identity;
    }
    pub fn merge(&self, target: &mut Settings) {
        for key in KEYS {
            if let Some(v) = self.values.get(key) {
                target.set(*key, v.clone());
            }
        }
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        git: Option<std::sync::Arc<shovel_core::git::Git>>,
    ) -> (bool, bool) {
        self.identity.poll();
        self.tools.start(git.clone(), ctx);
        let mut result = (false, false);
        let height = (ctx.content_rect().height() - 95.).clamp(100., 465.);
        let dismissible = !self.saving && !self.identity.busy;
        let (_, dismissed) = crate::workspace_style::show_dialog(
            ctx,
            egui::Id::unique("settings"),
            &text("SettingsTitle"),
            710.,
            true,
            dismissible,
            |ui| {
                ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                    ui.set_height(height);
                    let p = Palette::current(ui);
                    let nav_width = (ui.available_width() * 0.26).clamp(88., 148.);
                    // The footer is laid out last so Tab reaches Cancel and Save
                    // after the page; its height from the previous pass reserves room.
                    let footer_id = ui.scope_id().with("settings-footer-height");
                    let footer_height = ui.data(|data| data.get_temp::<f32>(footer_id));
                    let area = ui.max_rect();
                    let split = area.bottom() - footer_height.unwrap_or(47.);
                    let footer_area = egui::Rect::from_x_y_ranges(area.x_range(), split..=area.bottom());
                    let content = egui::Rect::from_x_y_ranges(area.x_range(), area.top()..=split);
                    let footer_git = git.clone();
                    let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(content));
                    {
                        let ui = &mut content_ui;
                        let active_tab = egui::Panel::left("settings-categories")
                            .exact_size(nav_width)
                            .resizable(false)
                            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(5))
                            .show(ui, |ui| {
                                ui.add_enabled_ui(!self.saving, |ui| {
                                    ui.add_space(5.);
                                    egui::ScrollArea::vertical()
                                        .id_salt("settings-navigation")
                                        .show(ui, |ui| self.category_tabs(ui, &p))
                                        .inner
                                })
                                .inner
                            })
                            .inner;
                        let margin = if ui.available_width() < 390. { 10 } else { 18 };
                        egui::CentralPanel::default()
                            .frame(egui::Frame::new().fill(p.panel).inner_margin(margin))
                            .show(ui, |ui| {
                                ui.add_enabled_ui(!self.saving, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt(("settings-page", self.page))
                                        .show(ui, |ui| {
                                            let panel = ui.unique_id();
                                            ctx.accesskit_node_builder(panel, |node| {
                                                node.set_role(egui::Role::TabPanel);
                                                node.set_labelled_by(vec![active_tab.accesskit_id()]);
                                            });
                                            ctx.accesskit_node_builder(active_tab, |node| {
                                                node.set_controls(vec![panel.accesskit_id()]);
                                            });
                                            ui.set_min_width(ui.available_width());
                                            ui.spacing_mut().item_spacing.y = OPTION_GAP;
                                            ui.heading(text(self.page.key()));
                                            ui.add_space(5.);
                                            match self.page {
                                                Page::General => general(ui, &mut self.values),
                                                Page::LocalChanges => local_changes(ui, &mut self.values),
                                                Page::History => history(ui, &mut self.values),
                                                Page::Diff => diff(ui, &mut self.values),
                                                Page::Network => network(ui, &mut self.values),
                                                Page::Identity => self.identity.show(ui, git),
                                                Page::Tools => crate::settings_tools::page(ui, &mut self.values, &mut self.tools),
                                                Page::Updates => updates(ui, &mut self.values),
                                            }
                                        });
                                });
                            });
                    }
                    let mut footer_ui = ui.new_child(egui::UiBuilder::new().max_rect(footer_area));
                    let footer = egui::Panel::bottom("settings-footer")
                        .resizable(false)
                        .frame(egui::Frame::new().fill(p.panel).inner_margin(9))
                        .show(&mut footer_ui, |ui| result = self.footer(ui, footer_git));
                    let measured = footer.response.rect.height();
                    if footer_height.is_none_or(|known| (known - measured).abs() > 0.5) {
                        ui.data_mut(|data| data.insert_temp(footer_id, measured));
                        ui.ctx().request_discard("settings footer height");
                    }
                });
            },
        );
        result.1 |= dismissed;
        result
    }

    fn category_tabs(&mut self, ui: &mut egui::Ui, palette: &Palette) -> egui::Id {
        let ctx = ui.ctx();
        ctx.accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(egui::Role::TabList);
            node.set_label(text("SettingsCategories"));
            node.set_orientation(egui::accesskit::Orientation::Vertical);
        });
        let tabs = Page::ALL.map(|page| page.tab(ui, self.page == page, palette));
        let clicked = tabs.iter().position(egui::Response::clicked);
        let mut next = clicked;
        if clicked.is_none()
            && ui.is_enabled()
            && let Some(focused) = tabs.iter().position(egui::Response::has_focus)
        {
            next = ui.input_mut(|input| {
                use egui::Key;
                let last = tabs.len() - 1;
                if input.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                    Some(focused.checked_sub(1).unwrap_or(last))
                } else if input.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                    Some((focused + 1) % tabs.len())
                } else if input.consume_key(egui::Modifiers::NONE, Key::Home) {
                    Some(0)
                } else if input.consume_key(egui::Modifiers::NONE, Key::End) {
                    Some(last)
                } else {
                    None
                }
            });
            if next.is_some() {
                // Replace egui's spatial focus move with movement within the tab list.
                ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            }
        }
        if let Some(index) = next {
            self.page = Page::ALL[index];
            tabs[index].request_focus();
            tabs[index].scroll_to_me(None);
            ui.ctx().request_repaint();
        }
        let active = Page::ALL
            .iter()
            .position(|page| *page == self.page)
            .expect("every settings page has a tab");
        crate::workspace_style::dialog_initial_focus(ui, (), &[&tabs[active]]);
        for (index, tab) in tabs.iter().enumerate() {
            let selected = index == active;
            ui.ctx().accesskit_node_builder(tab.id, |node| {
                node.set_role(egui::Role::Tab);
                node.clear_toggled();
                node.set_selected(selected);
                if selected {
                    node.add_action(egui::accesskit::Action::Focus);
                } else {
                    node.remove_action(egui::accesskit::Action::Focus);
                }
            });
        }
        tabs[active].id
    }

    fn footer(&mut self, ui: &mut egui::Ui, git: Option<std::sync::Arc<shovel_core::git::Git>>) -> (bool, bool) {
        let p = Palette::current(ui);
        let mut result = (false, false);
        if self.identity_then_save && !self.identity.busy {
            self.identity_then_save = false;
            if self.identity.take_saved() == Some(true) {
                self.values.normalize();
                result.0 = true;
            } else {
                self.error = Some(self.identity.status().to_owned());
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        crate::workspace_style::trailing_row(ui, |ui| {
            if self.saving {
                ui.label(text("SettingsSaving"));
            }
            ui.add_enabled_ui(!self.saving && !self.identity.busy, |ui| {
                let save =
                    egui::Button::new(egui::RichText::new(text("SettingsSave")).color(p.text))
                        .fill(p.raised)
                        .stroke((1., p.accent))
                        .min_size(egui::vec2(76., 28.));
                let save = ui.add(save);
                // The accent border hides egui's own focus look: focus strengthens it instead.
                crate::workspace_style::button_focus(ui, &save, Some(p.accent));
                // Save first, then Cancel, as in every other Shovel form.
                result.1 = ui
                    .add(egui::Button::new(text("Cancel")).min_size(egui::vec2(70., 28.)))
                    .clicked();
                if save.clicked() {
                    match self.validate() {
                        Ok(()) if self.identity.dirty() => {
                            self.error = None;
                            match git {
                                Some(git) if self.identity.save(git.clone(), ui.ctx()) => self.identity_then_save = true,
                                _ => self.error = Some(self.identity.status().to_owned()),
                            }
                        }
                        Ok(()) => {
                            self.values.normalize();
                            result.0 = true;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            });
        });
        result
    }

    fn validate(&self) -> Result<(), String> {
        if !AvatarPreferences::from_settings(&self.values).valid() {
            return Err(text("SettingsAvatarInvalid"));
        }
        for key in KEYS.iter().filter(|key| key.ends_with("Executable")) {
            let path = self.values.get(key).and_then(|v| v.as_str()).unwrap_or("");
            if !path.is_empty()
                && (!std::path::Path::new(path).is_absolute()
                    || !path.to_ascii_lowercase().ends_with(".exe")
                    || path.chars().any(char::is_control))
            {
                return Err(text("SettingsToolPathInvalid"));
            }
        }
        crate::settings_tools::merge_tool(&self.values)
            .validate()
            .map_err(|e| text(&e.to_string()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Page {
    General,
    LocalChanges,
    History,
    Diff,
    Network,
    Identity,
    Tools,
    Updates,
}
impl Page {
    fn tab(self, ui: &mut egui::Ui, current: bool, p: &Palette) -> egui::Response {
        category_tab(ui, text(self.key()), current, p)
    }

}

/// One category in a settings dialog's left rail: the current one in the accent, with a
/// bar on its left edge. Shared by Settings and Repository settings.
pub(crate) fn category_tab(ui: &mut egui::Ui, label: String, current: bool, p: &Palette) -> egui::Response {
    let label = egui::RichText::new(label);
    let label = if current && !p.high_contrast {
        label.strong().color(p.accent)
    } else {
        label
    };
    let button = egui::Button::selectable(current, (label, egui::Atom::grow()));
    let button = if current && !p.high_contrast {
        button
            .fill(p.sidebar.lerp_to_gamma(p.accent, 0.08))
            .stroke(egui::Stroke::NONE)
    } else {
        button
    };
    let button = if current {
        button
    } else {
        button.sense(egui::Sense::CLICK)
    };
    let tab = ui.add(button.min_size(egui::vec2(ui.available_width(), 30.)));
    if current {
        let edge = egui::Rect::from_min_size(
            tab.rect.left_top() + egui::vec2(0., 4.),
            egui::vec2(3., tab.rect.height() - 8.),
        );
        ui.painter().rect_filled(edge, 1., p.accent);
    }
    tab
}

impl Page {
    const ALL: [Self; 8] = [
        Self::General,
        Self::LocalChanges,
        Self::History,
        Self::Diff,
        Self::Network,
        Self::Identity,
        Self::Tools,
        Self::Updates,
    ];
    fn key(self) -> &'static str {
        match self {
            Self::General => "SettingsPageGeneral",
            Self::LocalChanges => "SettingsPageLocalChanges",
            Self::History => "SettingsPageHistory",
            Self::Diff => "SettingsPageDiff",
            Self::Network => "SettingsPageNetwork",
            Self::Identity => "SettingsPageIdentity",
            Self::Tools => "SettingsPageTools",
            Self::Updates => "SettingsPageUpdates",
        }
    }
}

/// Space between two settings; the options of one setting sit closer ([`OPTION_GAP`]).
pub(crate) const ROW_GAP: f32 = 12.;
/// Space between the options of one setting, such as its radio buttons.
pub(crate) const OPTION_GAP: f32 = 4.;
/// Width of a dropdown on a settings page.
const CHOICE_WIDTH: f32 = 200.;

/// A heading over several settings that belong together.
pub(super) fn section(ui: &mut egui::Ui, key: &str) {
    ui.add_space(ROW_GAP - OPTION_GAP);
    ui.strong(text(key));
    ui.separator();
}

/// Shows `tip` (a text key) on hover of `response`, enabled or not.
pub(super) fn tip(response: egui::Response, tip: Option<&str>) -> egui::Response {
    tip_text(response, tip.map(text))
}

fn tip_text(response: egui::Response, tip: Option<String>) -> egui::Response {
    match tip {
        Some(tip) => response.on_hover_text(&tip).on_disabled_hover_text(tip),
        None => response,
    }
}

/// `tip_key`'s text, and how many repositories change this setting for themselves
/// (Repository settings), so the app value never silently loses.
pub(crate) fn counted(tip_key: &str, repositories: usize) -> String {
    match repositories {
        0 => text(tip_key),
        1 => format!("{}\n{}", text(tip_key), text("SettingsChangedInOne")),
        n => format!("{}\n{}", text(tip_key), crate::strings::format("SettingsChangedIn", &[&n.to_string()])),
    }
}

/// How many repositories set their own `key` in Repository settings.
pub(crate) fn overriding(values: &Settings, key: &str) -> usize {
    values.repositories_overriding(key, |_| true)
}

/// How many repositories remember their own `field` for the form with `action` number.
fn remembering(values: &Settings, action: u64, field: &str) -> usize {
    values
        .get("NetworkActions")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| entry["Action"].as_u64() == Some(action) && !entry[field].is_null())
        .count()
}

/// One setting: its label in a common column (until the control needs that space for
/// itself) and the control. `tip_key` explains the setting on hover of both the label and
/// whatever response `control` returns.
pub(super) fn form_row(
    ui: &mut egui::Ui,
    key: &str,
    tip_key: Option<&str>,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> egui::Response,
) {
    form_row_text(ui, key, tip_key.map(text), control);
}

/// [`form_row`] with its tooltip's text given.
pub(crate) fn form_row_text(
    ui: &mut egui::Ui,
    key: &str,
    tip_key: Option<String>,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> egui::Response,
) {
    let tip = tip_text;
    ui.push_id(key, |ui| {
        let width = ui.available_width();
        if width < 335. {
            let label = tip(ui.label(text(key)), tip_key.clone());
            ui.vertical(|ui| tip(control(ui, label.id), tip_key));
        } else {
            ui.horizontal_top(|ui| {
                let label_width = (width * 0.31).clamp(98., 155.);
                let label = ui
                    .allocate_ui_with_layout(
                        egui::vec2(label_width, 0.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(label_width);
                            // Centered on the control's first row, so label and control share a baseline.
                            let row = ui.text_style_height(&egui::TextStyle::Body);
                            ui.add_space(((ui.spacing().interact_size.y - row) / 2.).max(0.));
                            ui.label(text(key))
                        },
                    )
                    .inner;
                let label = tip(label, tip_key.clone());
                ui.vertical(|ui| tip(control(ui, label.id), tip_key));
            });
        }
    });
    ui.add_space(ROW_GAP - OPTION_GAP);
}

/// Radio buttons stacked one per line, for options worth reading side by side.
pub(crate) fn radios<T: PartialEq + Clone>(ui: &mut egui::Ui, value: &mut T, options: &[(T, String)]) -> egui::Response {
    let mut all: Option<egui::Response> = None;
    for (option, label) in options {
        let radio = ui.radio_value(value, option.clone(), label);
        all = Some(match all {
            Some(all) => all | radio,
            None => radio,
        });
    }
    all.expect("radio group has options")
}

/// A dropdown, the forms' own (Fetch, Pull, Push), for a quick choice from a list.
pub(crate) fn choice<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    label: egui::Id,
    value: &mut T,
    options: &[(T, String)],
) -> egui::Response {
    let current = options
        .iter()
        .find(|(option, _)| option == value)
        .map(|(_, name)| name.clone())
        .unwrap_or_default();
    egui::ComboBox::from_id_salt(label.with("choice"))
        .icon(crate::workspace_style::combo_caret)
        .width(CHOICE_WIDTH)
        .selected_text(current)
        .show_ui(ui, |ui| {
            for (option, name) in options {
                ui.selectable_value(value, option.clone(), name);
            }
        })
        .response
        .labelled_by(label)
}

/// A checkbox setting, with `tip_key` on hover.
fn boolean(ui: &mut egui::Ui, settings: &mut Settings, key: &str, label: &str, tip_key: &str) -> bool {
    boolean_counted(ui, settings, key, label, tip_key, 0)
}

/// [`boolean`] noting how many repositories change it for themselves.
fn boolean_counted(ui: &mut egui::Ui, settings: &mut Settings, key: &str, label: &str, tip_key: &str, repositories: usize) -> bool {
    let mut value = settings.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
    tip_text(ui.checkbox(&mut value, text(label)), Some(counted(tip_key, repositories)));
    ui.add_space(ROW_GAP - OPTION_GAP);
    settings.set(key, json!(value));
    value
}

/// A settings slider: its rail stands out from the page in both themes.
fn slider(ui: &mut egui::Ui, slider: egui::Slider<'_>) -> egui::Response {
    let p = Palette::current(ui);
    ui.scope(|ui| {
        if !p.high_contrast {
            ui.visuals_mut().widgets.inactive.bg_fill = p.panel.lerp_to_gamma(p.text, 0.28);
        }
        ui.add(slider.trailing_fill(true))
    })
    .inner
}

/// One accent color circle, drawn by the shared swatch.
fn accent_swatch(ui: &mut egui::Ui, preset: AccentPreset, selected: bool) -> egui::Response {
    let color = preset.color(ui.visuals().dark_mode);
    crate::workspace_style::swatch(ui, Some(color), selected, &text(preset.label()))
}

fn general(ui: &mut egui::Ui, values: &mut Settings) {
    let mut light = values.get("Appearance").and_then(|v| v.as_u64()) == Some(1);
    form_row(ui, "SettingsTheme", Some("SettingsThemeTip"), |ui, label| {
        choice(ui, label, &mut light, &[(false, text("WorkspaceDark")), (true, text("WorkspaceLight"))])
    });
    values.set("Appearance", json!(u64::from(light)));
    let mut accent = AccentPreset::from_settings(values);
    form_row(ui, "SettingsAccent", Some("SettingsAccentTip"), |ui, _| {
        ui.horizontal(|ui| {
            for preset in AccentPreset::ALL {
                if accent_swatch(ui, preset, preset == accent).clicked() {
                    accent = preset;
                }
            }
        })
        .response
    });
    values.set(ACCENT_SETTING, json!(accent.id()));
    // Preview the pending look at once; Cancel restores the saved one.
    crate::workspace_style::apply_accent(ui.ctx(), light, accent);
    let mut scale = (values.ui_scale() * 100.).round();
    form_row(ui, "SettingsScale", Some("SettingsScaleHelp"), |ui, label| {
        slider(ui, egui::Slider::new(&mut scale, 70. ..=200.).step_by(1.).integer().suffix("%")).labelled_by(label)
    });
    values.set("UiScale", json!(scale / 100.));
}

fn local_changes(ui: &mut egui::Ui, values: &mut Settings) {
    form_row(ui, "SettingsCommitPlacement", Some("SettingsCommitPlacementTip"), |ui, _| {
        let mut inline = values.commit_in_workspace();
        let group = radios(ui, &mut inline, &[(false, text("SettingsCommitWindow")), (true, text("SettingsCommitSidebar"))]);
        values.set("CommitInWorkspace", json!(inline));
        group
    });
    form_row(ui, "SettingsFileView", Some("SettingsFileViewTip"), |ui, label| {
        file_view(ui, label, values)
    });
    section(ui, "SettingsRecentGroup");
    use shovel_core::settings::{COMMIT_KEEP_TYPED, COMMIT_RECENT_ALL_REPOSITORIES};
    boolean(ui, values, COMMIT_RECENT_ALL_REPOSITORIES, "SettingsRecentAll", "SettingsRecentAllTip");
    boolean(ui, values, COMMIT_KEEP_TYPED, "SettingsKeepTyped", "SettingsKeepTypedTip");
}

/// The Local Changes file view as a dropdown with the same items, icons included, as the
/// Local Changes header's own menu.
fn file_view(ui: &mut egui::Ui, label: egui::Id, values: &mut Settings) -> egui::Response {
    use crate::commit::{FileViewMode, file_view_item};
    let mut mode = FileViewMode::from_id(values.commit_file_view());
    let response = egui::ComboBox::from_id_salt(label.with("choice"))
        .icon(crate::workspace_style::combo_caret)
        .width(CHOICE_WIDTH)
        .selected_text(text(mode.label()))
        .show_ui(ui, |ui| {
            let names = FileViewMode::ALL.map(|mode| text(mode.label()));
            let font = egui::TextStyle::Button.resolve(ui.style());
            let widest = names
                .iter()
                .map(|name| ui.fonts_mut(|fonts| fonts.layout_no_wrap(name.clone(), font.clone(), egui::Color32::PLACEHOLDER).size().x))
                .fold(0., f32::max);
            for (option, name) in FileViewMode::ALL.into_iter().zip(names) {
                if file_view_item(ui, option, &name, option == mode, widest).clicked() {
                    mode = option;
                    ui.close();
                }
            }
        })
        .response
        .labelled_by(label);
    values.set(shovel_core::settings::COMMIT_FILE_VIEW, json!(mode.id()));
    response
}

fn history(ui: &mut egui::Ui, values: &mut Settings) {
    section(ui, "SettingsCommitListGroup");
    boolean(ui, values, "HistoryRefsOnRight", "RustRefsRight", "SettingsRefsRightTip");
    form_row(ui, "SettingsCommitDescription", Some("SettingsCommitDescriptionTip"), |ui, _| {
        let mut inline = values.get("CommitDescriptionInList").and_then(|v| v.as_str()) == Some("Inline");
        let marker = ui
            .horizontal(|ui| {
                let radio = ui.radio_value(&mut inline, false, text("SettingsDescriptionMarker"));
                // The icon History draws after a subject with a description.
                let (rect, _) = ui.allocate_exact_size(egui::vec2(14., radio.rect.height()), egui::Sense::hover());
                let color = Palette::current(ui).muted;
                crate::workspace_style::paint_icon(ui, rect.center(), crate::workspace_style::icon::ARROW_U_DOWN_LEFT, 12., color);
                radio
            })
            .inner;
        let text_option = ui.radio_value(&mut inline, true, text("SettingsDescriptionInline"));
        values.set("CommitDescriptionInList", json!(if inline { "Inline" } else { "Marker" }));
        marker | text_option
    });
    section(ui, "SettingsAvatarSource");
    let mut avatars = AvatarPreferences::from_settings(values);
    let site_note = counted("SettingsAvatarServerTip", overriding(values, shovel_core::settings::AVATAR_SITE));
    form_row(ui, "SettingsProvider", Some("SettingsAvatarHelp"), |ui, _| {
        let mut group = ui.radio_value(&mut avatars.provider, AvatarProvider::Repository, text("SettingsAvatarRepository"));
        // The server address belongs to the first option, so it sits indented under it.
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
            ui.vertical(|ui| {
                ui.add_enabled_ui(avatars.provider == AvatarProvider::Repository, |ui| {
                    let label = tip(ui.label(text("SettingsGiteaServer")), Some("SettingsAvatarServerTip"));
                    let field = crate::workspace_style::text_field(
                        ui,
                        egui::TextEdit::singleline(&mut avatars.site)
                            .desired_width(f32::INFINITY)
                            .char_limit(2048),
                    )
                    .labelled_by(label.id);
                    tip_text(field, Some(site_note.clone()));
                });
            });
        });
        for (provider, key) in [
            (AvatarProvider::Gravatar, "SettingsAvatarGravatar"),
            (AvatarProvider::Initials, "SettingsAvatarInitials"),
        ] {
            group |= ui.radio_value(&mut avatars.provider, provider, text(key));
        }
        group
    });
    avatars.save(values);
}

fn diff(ui: &mut egui::Ui, values: &mut Settings) {
    let mut paired = values
        .get("DiffSideBySide")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut size = values
        .get("DiffFontSize")
        .and_then(|v| v.as_f64())
        .unwrap_or(12.);
    section(ui, "SettingsDiffPreview");
    crate::diff_view::settings_preview(ui, paired, size as f32);
    section(ui, "SettingsDisplayGroup");
    form_row(ui, "SettingsDiffLayout", Some("SettingsDiffHelp"), |ui, label| {
        choice(ui, label, &mut paired, &[(false, text("SettingsDiffUnified")), (true, text("SettingsDiffSideBySide"))])
    });
    values.set("DiffSideBySide", json!(paired));
    form_row(ui, "SettingsDiffFont", Some("SettingsDiffFontTip"), |ui, label| {
        slider(ui, egui::Slider::new(&mut size, 9. ..=24.).integer()).labelled_by(label)
    });
    values.set("DiffFontSize", json!(size));
}

/// The automatic fetch intervals offered, in seconds.
pub(crate) const FETCH_INTERVALS: [u64; 7] = [60, 120, 300, 600, 900, 1800, 3600];

pub(crate) fn interval_name(seconds: u64) -> String {
    match seconds {
        60 => text("SettingsOneMinute"),
        3600 => text("SettingsOneHour"),
        s if s % 60 == 0 => crate::strings::format("SettingsMinutes", &[&(s / 60).to_string()]),
        s => crate::strings::format("SettingsSeconds", &[&s.to_string()]),
    }
}

fn network(ui: &mut egui::Ui, values: &mut Settings) {
    section(ui, "SettingsFetchTitle");
    let enabled = boolean_counted(ui, values, "AutoFetchEnabled", "SettingsFetchEnabled", "SettingsFetchHelp", overriding(values, "AutoFetchEnabled"));
    let mut seconds = values
        .get("AutoFetchIntervalSeconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(shovel_core::settings::AUTO_FETCH_DEFAULT_SECONDS);
    // A saved interval that is not a preset stays selectable until another is chosen.
    let mut options: Vec<(u64, String)> = FETCH_INTERVALS.iter().map(|&s| (s, interval_name(s))).collect();
    if !FETCH_INTERVALS.contains(&seconds) {
        let at = options.iter().position(|(s, _)| *s > seconds).unwrap_or(options.len());
        options.insert(at, (seconds, interval_name(seconds)));
    }
    ui.add_enabled_ui(enabled, |ui| {
        let note = counted("SettingsFetchIntervalTip", overriding(values, "AutoFetchIntervalSeconds"));
        form_row_text(ui, "SettingsFetchInterval", Some(note), |ui, label| {
            choice(ui, label, &mut seconds, &options)
        });
    });
    values.set("AutoFetchIntervalSeconds", json!(seconds));
    values.set(
        "AutoFetchCadenceRevision",
        json!(shovel_core::settings::AUTO_FETCH_CADENCE_REVISION),
    );
    section(ui, "SettingsPullPushGroup");
    use shovel_core::settings::{PULL_AUTO_STASH, PULL_MERGE, PULL_STRATEGY, PUSH_ALL_TAGS};
    let mut merge = values.pull_merge();
    let note = counted("SettingsPullStrategyTip", remembering(values, crate::operations::Kind::Pull.number(), "Strategy"));
    form_row_text(ui, "SettingsPullStrategy", Some(note), |ui, label| {
        choice(ui, label, &mut merge, &[(false, text("SettingsPullRebase")), (true, text("SettingsPullMerge"))])
    });
    values.set(PULL_STRATEGY, json!(if merge { PULL_MERGE } else { "Rebase" }));
    // On unless turned off, so the checkbox starts from the same default the forms use.
    values.set(PULL_AUTO_STASH, json!(values.pull_auto_stash()));
    let stash = remembering(values, crate::operations::Kind::Pull.number(), "AutoStash");
    boolean_counted(ui, values, PULL_AUTO_STASH, "SettingsPullAutoStash", "SettingsPullAutoStashTip", stash);
    let tags = remembering(values, crate::operations::Kind::Push.number(), "AllTags");
    boolean_counted(ui, values, PUSH_ALL_TAGS, "SettingsPushAllTags", "SettingsPushAllTagsTip", tags);
    section(ui, "SettingsToolbarGroup");
    let mut sync = values.sync_button();
    let buttons = values
        .get(shovel_core::settings::REPOSITORY_NETWORK_BUTTONS)
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    form_row_text(ui, "SettingsNetworkButtons", Some(counted("SettingsNetworkHelp", buttons)), |ui, _| {
        radios(ui, &mut sync, &[(true, text("SettingsNetworkSync")), (false, text("SettingsNetworkSeparate"))])
    });
    use shovel_core::settings::{NETWORK_BUTTONS, SEPARATE_BUTTONS, SYNC_BUTTON};
    values.set(NETWORK_BUTTONS, json!(if sync { SYNC_BUTTON } else { SEPARATE_BUTTONS }));
    use shovel_core::settings::LFS_ALWAYS_SHOW;
    let lfs = overriding(values, LFS_ALWAYS_SHOW);
    boolean_counted(ui, values, LFS_ALWAYS_SHOW, "SettingsLfsAlwaysShow", "SettingsLfsAlwaysShowTip", lfs);
}

fn updates(ui: &mut egui::Ui, values: &mut Settings) {
    use shovel_core::updates::Channel;
    let mut channel = values.channel();
    form_row(ui, "SettingsUpdateChannel", Some("RustUpdatesHelp"), |ui, label| {
        choice(
            ui,
            label,
            &mut channel,
            &[Channel::Beta, Channel::Stable].map(|option| (option, option.label().to_owned())),
        )
    });
    values.set_channel(channel);
    boolean(
        ui,
        values,
        "CheckUpdatesPeriodically",
        "SettingsPeriodicUpdates",
        "SettingsPeriodicUpdatesTip",
    );
}
