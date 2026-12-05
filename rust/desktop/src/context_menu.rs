//! The one style for right-click menus.
//!
//! Order every menu the same way: the primary action first, then navigation and copy,
//! destructive actions last in red, with a separator between groups. Shortcut hints sit
//! right-aligned in muted text and are spoken as the item's keyboard shortcut, not as
//! part of its name. A disabled item explains itself on hover only when the reason is
//! not obvious; callers add that with `on_disabled_hover_text`.
//!
//! Escape or a click outside closes a menu. A click on a disabled item, a separator or
//! the header keeps it open, as in Windows menus; choosing an item closes it. Opening a
//! menu closes any other, because egui keeps one context menu open per viewport and a
//! right click elsewhere is a click outside the open one.
//!
//! A menu shown inside [`with_icons`] (the top menu bar, [`show_icons`] context menus and
//! the toolbar dropdowns) has an icon column before its labels: every item, choice and
//! submenu gets a [`MenuIcon::cell`], empty where no icon fits, so all labels line up. A
//! destructive item paints its icon red like its label. Menus outside it keep no column.
use crate::workspace_style::MenuIcon;
use eframe::egui::{self, IntoAtoms, PopupCloseBehavior};

/// Context key of the open [`with_icons`] scopes. Submenus show inside their parent's call,
/// so the scope reaches them, and items from other modules (Remotes) join the column too.
fn icon_column_id() -> egui::Id {
    egui::Id::unique("context-menu-icon-column")
}

/// Shows `add` with an icon column: items inside it, in submenus too, start with an icon
/// cell, given or empty.
pub fn with_icons<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let _column = IconColumn::begin(ui);
    add(ui)
}

/// The icon column from here to the end of the enclosing block, for a menu body too long to
/// wrap in [`with_icons`]: `let _column = IconColumn::begin(ui);`.
pub struct IconColumn(egui::Context);

impl IconColumn {
    pub fn begin(ui: &egui::Ui) -> Self {
        let id = icon_column_id();
        let depth = ui.ctx().data(|d| d.get_temp::<u32>(id)).unwrap_or(0);
        ui.ctx().data_mut(|d| d.insert_temp(id, depth + 1));
        Self(ui.ctx().clone())
    }
}

impl Drop for IconColumn {
    fn drop(&mut self) {
        let id = icon_column_id();
        let depth = self.0.data(|d| d.get_temp::<u32>(id)).unwrap_or(1);
        self.0.data_mut(|d| d.insert_temp(id, depth.saturating_sub(1)));
    }
}

fn icon_column(ui: &egui::Ui) -> bool {
    ui.ctx().data(|d| d.get_temp::<u32>(icon_column_id())).unwrap_or(0) > 0
}

/// The label's atoms: the icon cell first when the column is on.
fn atoms(ui: &egui::Ui, icon: Option<MenuIcon>, text: impl Into<egui::WidgetText>) -> egui::Atoms<'static> {
    colored_atoms(ui, icon, None, text)
}

/// [`atoms`] with the icon painted in `color` when given.
fn colored_atoms(
    ui: &egui::Ui,
    icon: Option<MenuIcon>,
    color: Option<egui::Color32>,
    text: impl Into<egui::WidgetText>,
) -> egui::Atoms<'static> {
    let text: egui::WidgetText = text.into();
    if icon.is_some() || icon_column(ui) {
        (MenuIcon::cell(icon, color), text).into_atoms()
    } else {
        text.into_atoms()
    }
}

/// Where an item's label starts inside the menu when the column is on, for text rows.
fn column_indent(ui: &egui::Ui) -> f32 {
    if icon_column(ui) {
        ui.spacing().button_padding.x + crate::workspace_style::MENU_ICON + ui.spacing().icon_spacing
    } else {
        0.
    }
}

/// Shows `add` as the context menu of `response` (opened by a right click on it).
pub fn show<R>(response: &egui::Response, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    popup(egui::Popup::context_menu(response))
        .show(add)
        .map(|inner| inner.inner)
}

/// Shows `add` as the dropdown of `response`, a toolbar chevron: a click on it opens or
/// closes the list under its left edge. It looks and closes like a context menu. Down or
/// Up from the chevron moves into the items, the arrows move between them, and Enter
/// chooses one; a mouse click focuses the chevron so the keys work after it too.
pub fn dropdown<R>(response: &egui::Response, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if response.clicked() {
        response.request_focus();
    }
    popup(egui::Popup::menu(response).align(egui::RectAlign::BOTTOM_START))
        .show(add)
        .map(|inner| inner.inner)
}

/// [`show`] with the icon column ([`with_icons`]).
pub fn show_icons<R>(response: &egui::Response, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    show(response, |ui| with_icons(ui, add))
}

/// Gives a menu popup anchored elsewhere (such as the Local Changes file menu, which
/// opens from cached selection state) the same look and close behavior as [`show`].
pub fn popup(popup: egui::Popup<'_>) -> egui::Popup<'_> {
    popup
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .style(egui::containers::menu::menu_style)
        .gap(0.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
}

/// The formatted text of a shortcut, for an item's hint.
pub fn keys(ctx: &egui::Context, modifiers: egui::Modifiers, key: egui::Key) -> String {
    ctx.format_shortcut(&egui::KeyboardShortcut::new(modifiers, key))
}

/// A menu item. Choosing it closes the menu.
pub fn item(ui: &mut egui::Ui, label: impl Into<String>, shortcut: Option<&str>, enabled: bool) -> egui::Response {
    add(ui, None, label.into(), shortcut, enabled, false)
}

/// An [`item`] with `icon` in the icon column (inside [`with_icons`] only).
pub fn icon_item(
    ui: &mut egui::Ui,
    icon: Option<MenuIcon>,
    label: impl Into<String>,
    shortcut: Option<&str>,
    enabled: bool,
) -> egui::Response {
    add(ui, icon, label.into(), shortcut, enabled, false)
}

/// A destructive item, painted in the error color; place it last, after a separator.
pub fn danger_item(
    ui: &mut egui::Ui,
    label: impl Into<String>,
    shortcut: Option<&str>,
    enabled: bool,
) -> egui::Response {
    add(ui, None, label.into(), shortcut, enabled, true)
}

/// A [`danger_item`] with `icon` in the icon column, red like its label.
pub fn icon_danger_item(
    ui: &mut egui::Ui,
    icon: Option<MenuIcon>,
    label: impl Into<String>,
    shortcut: Option<&str>,
    enabled: bool,
) -> egui::Response {
    add(ui, icon, label.into(), shortcut, enabled, true)
}

/// One of several exclusive options, highlighted and spoken as selected when it is the
/// current one. Choosing it closes the menu.
pub fn choice(ui: &mut egui::Ui, label: impl Into<String>, selected: bool) -> egui::Response {
    icon_choice(ui, None, label, selected)
}

/// A [`choice`] with `icon` in the icon column (inside [`with_icons`] only).
pub fn icon_choice(ui: &mut egui::Ui, icon: Option<MenuIcon>, label: impl Into<String>, selected: bool) -> egui::Response {
    let label = label.into();
    let response = ui.add(egui::Button::selectable(selected, atoms(ui, icon, label.as_str())));
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, &label));
    if response.clicked() {
        ui.close();
    }
    response
}

/// A line between groups.
pub fn separator(ui: &mut egui::Ui) {
    ui.separator();
}

/// A muted, non-interactive line above the items, such as the selection count.
pub fn header(ui: &mut egui::Ui, text: impl Into<String>) {
    note(ui, egui::RichText::new(text.into()).weak());
}

/// A non-interactive line of text in a menu, such as a status note. In the icon column's
/// menus it starts where the item labels start.
pub fn note(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) {
    let indent = column_indent(ui);
    let label = egui::Label::new(text).selectable(false);
    if indent > 0. {
        egui::Frame::new()
            .inner_margin(egui::Margin { left: indent.round() as i8, ..Default::default() })
            .show(ui, |ui| ui.add(label));
    } else {
        ui.add(label);
    }
}

/// A submenu that opens on hover, with the shared Phosphor caret
/// ([`crate::workspace_style::submenu`]). Returns the button's response, so a disabled
/// one can explain itself.
pub fn submenu(
    ui: &mut egui::Ui,
    label: impl Into<String>,
    enabled: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    icon_submenu(ui, None, label, enabled, add)
}

/// A [`submenu`] with `icon` in the icon column (inside [`with_icons`] only).
pub fn icon_submenu(
    ui: &mut egui::Ui,
    icon: Option<MenuIcon>,
    label: impl Into<String>,
    enabled: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let label = label.into();
    let atoms = atoms(ui, icon, label);
    ui.add_enabled_ui(enabled, |ui| crate::workspace_style::submenu(ui, atoms, add).response)
        .inner
}

/// An item that cuts its label short to fit, such as a recent repository's path; the
/// accessible name is the whole label.
pub fn truncated_item(ui: &mut egui::Ui, icon: Option<MenuIcon>, label: impl Into<String>, enabled: bool) -> egui::Response {
    let label = label.into();
    let response = ui.add_enabled(enabled, egui::Button::new(atoms(ui, icon, label.as_str())).truncate());
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label.as_str()));
    if response.clicked() {
        ui.close();
    }
    response
}

fn add(
    ui: &mut egui::Ui,
    icon: Option<MenuIcon>,
    label: String,
    shortcut: Option<&str>,
    enabled: bool,
    danger: bool,
) -> egui::Response {
    // High contrast has no red: the item keeps the system text colors, so hover shows it in
    // highlight text on the highlight like every other item.
    let red = (danger && enabled && !crate::workspace_style::Palette::current(ui).high_contrast)
        .then(|| ui.visuals().error_fg_color);
    let text = match red {
        Some(red) => egui::RichText::new(&label).color(red),
        None => egui::RichText::new(&label),
    };
    let mut button = egui::Button::new(colored_atoms(ui, icon, red, text));
    if let Some(shortcut) = shortcut {
        // Pushed after a growing gap, so it ends at the item's right edge in weak text.
        button = button.shortcut_text(shortcut);
    }
    let response = ui.add_enabled(enabled, button);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(label.as_str());
        if let Some(shortcut) = shortcut {
            node.set_keyboard_shortcut(shortcut);
        }
    });
    if response.clicked() {
        ui.close();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Two rows, each with its own context menu; the first has two submenus.
    struct Harness {
        ctx: egui::Context,
        chosen: RefCell<Vec<&'static str>>,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            Self { ctx, chosen: RefCell::default() }
        }
        fn frame(&self, events: Vec<egui::Event>) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600., 400.))),
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    for row in ["Row A", "Row B"] {
                        let response = ui.add(egui::Button::new(row).sense(egui::Sense::click()));
                        show(&response, |ui| {
                            if item(ui, format!("{row} open"), None, true).clicked() {
                                self.chosen.borrow_mut().push(row);
                            }
                            item(ui, "Copy", Some("Ctrl+C"), true);
                            item(ui, "Unavailable", None, false);
                            if row == "Row A" {
                                separator(ui);
                                submenu(ui, "One", true, |ui| {
                                    item(ui, "One child", None, true);
                                });
                                submenu(ui, "Two", true, |ui| {
                                    item(ui, "Two child", None, true);
                                });
                            }
                            separator(ui);
                            danger_item(ui, "Remove", Some("Delete"), true);
                        });
                    }
                });
            });
            out.textures_delta.clear();
            out
        }
        /// Center of the first node named `label`, if painted.
        fn find(&self, label: &str) -> Option<egui::Pos2> {
            let out = self.frame(vec![]);
            let found = out.platform_output.accesskit_update.as_ref().and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    (node.label() == Some(label)).then(|| node.bounds()).flatten()
                })
            });
            out.drop_without_applying_deltas();
            found.map(|r| egui::pos2((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.))
        }
        fn shown(&self, label: &str) -> bool {
            self.find(label).is_some()
        }
        fn click(&self, pos: egui::Pos2, button: egui::PointerButton) {
            self.frame(vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
            for pressed in [true, false] {
                let event = egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
                self.frame(vec![event]).drop_without_applying_deltas();
            }
            self.frame(vec![]).drop_without_applying_deltas();
        }
        fn open(&self, row: &str) {
            let pos = self.find(row).unwrap();
            self.click(pos, egui::PointerButton::Secondary);
            assert!(self.shown(&format!("{row} open")), "{row}'s menu did not open");
        }
        fn hover(&self, label: &str) {
            let pos = self.find(label).unwrap();
            for _ in 0..3 {
                self.frame(vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
            }
        }
        fn escape(&self) {
            for pressed in [true, false] {
                let event = egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                };
                self.frame(vec![event]).drop_without_applying_deltas();
            }
            self.frame(vec![]).drop_without_applying_deltas();
        }
    }

    #[test]
    fn menu_opens_switches_and_closes_on_escape_outside_click_or_choice_only() {
        let h = Harness::new();
        h.open("Row A");
        // Opening another row's menu closes the first.
        h.open("Row B");
        assert!(!h.shown("Row A open"));
        // Hovering one submenu then the other switches between them.
        h.open("Row A");
        h.hover("One");
        assert!(h.shown("One child"));
        h.hover("Two");
        assert!(h.shown("Two child") && !h.shown("One child"));
        // A disabled item does not close the menu; Escape does.
        let disabled = h.find("Unavailable").unwrap();
        h.click(disabled, egui::PointerButton::Primary);
        assert!(h.shown("Row A open"), "a click on a disabled item closed the menu");
        h.escape();
        assert!(!h.shown("Row A open") && !egui::Popup::is_any_open(&h.ctx));
        // A click outside closes it without choosing anything.
        h.open("Row A");
        h.click(egui::pos2(500., 350.), egui::PointerButton::Primary);
        assert!(!h.shown("Row A open") && !egui::Popup::is_any_open(&h.ctx));
        // Choosing an item runs it once and closes the menu.
        h.open("Row B");
        let choice = h.find("Row B open").unwrap();
        h.click(choice, egui::PointerButton::Primary);
        assert_eq!(*h.chosen.borrow(), ["Row B"]);
        assert!(!h.shown("Row B open"));
    }

    /// A toolbar chevron with a dropdown, as `workspace_style::options_menu` draws it.
    struct Dropdown {
        ctx: egui::Context,
        chosen: RefCell<Vec<&'static str>>,
    }

    impl Dropdown {
        fn frame(&self, events: Vec<egui::Event>) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600., 400.))),
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add_space(40.);
                    ui.horizontal(|ui| {
                        ui.add_space(100.);
                        let chevron = ui.button("Chevron");
                        dropdown(&chevron, |ui| {
                            for (label, enabled) in [("First", true), ("Unavailable", false), ("Last", true)] {
                                if item(ui, label, None, enabled).clicked() {
                                    self.chosen.borrow_mut().push(label);
                                }
                            }
                        });
                    });
                });
            });
            out.textures_delta.clear();
            out
        }
        fn rect(&self, label: &str) -> Option<egui::Rect> {
            let out = self.frame(vec![]);
            let found = out.platform_output.accesskit_update.as_ref().and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| (node.label() == Some(label)).then(|| node.bounds()).flatten())
            });
            out.drop_without_applying_deltas();
            found.map(|r| egui::Rect::from_min_max(egui::pos2(r.x0 as f32, r.y0 as f32), egui::pos2(r.x1 as f32, r.y1 as f32)))
        }
        fn click(&self, pos: egui::Pos2) {
            self.frame(vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
            for pressed in [true, false] {
                let event = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                self.frame(vec![event]).drop_without_applying_deltas();
            }
            self.frame(vec![]).drop_without_applying_deltas();
        }
        fn open(&self) -> egui::Rect {
            let chevron = self.rect("Chevron").unwrap();
            self.click(chevron.center());
            assert!(self.rect("First").is_some(), "the dropdown did not open");
            chevron
        }
        fn key(&self, key: egui::Key) {
            for pressed in [true, false] {
                let event = egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
                self.frame(vec![event]).drop_without_applying_deltas();
            }
            self.frame(vec![]).drop_without_applying_deltas();
        }
    }

    #[test]
    fn dropdown_opens_under_its_chevron_closes_like_a_menu_and_follows_the_arrow_keys() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let h = Dropdown { ctx, chosen: RefCell::default() };
        // Under the chevron, from its left edge.
        let chevron = h.open();
        let first = h.rect("First").unwrap();
        assert!(first.top() >= chevron.bottom() - 1. && (first.left() - chevron.left()).abs() <= 12., "{first:?} {chevron:?}");
        // Escape closes; so does a click outside; a disabled item keeps it open.
        h.key(egui::Key::Escape);
        assert!(h.rect("First").is_none());
        h.open();
        h.click(h.rect("Unavailable").unwrap().center());
        assert!(h.rect("First").is_some());
        h.click(egui::pos2(500., 350.));
        assert!(h.rect("First").is_none() && !egui::Popup::is_any_open(&h.ctx));
        // Down enters at the first item and skips the disabled one; Enter chooses and closes.
        h.open();
        h.key(egui::Key::ArrowDown);
        h.key(egui::Key::ArrowDown);
        h.key(egui::Key::Enter);
        assert_eq!(*h.chosen.borrow(), ["Last"]);
        assert!(h.rect("First").is_none());
        // Up from the chevron wraps to the last item; a click on an item chooses it.
        h.open();
        h.key(egui::Key::ArrowUp);
        h.key(egui::Key::ArrowUp);
        h.key(egui::Key::Enter);
        h.open();
        h.click(h.rect("Last").unwrap().center());
        assert_eq!(*h.chosen.borrow(), ["Last", "First", "Last"]);
        assert!(!egui::Popup::is_any_open(&h.ctx));
    }

    #[test]
    fn shortcut_hint_is_right_aligned_and_muted_and_not_part_of_the_name() {
        let h = Harness::new();
        h.open("Row A");
        let out = h.frame(vec![]);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let node = |label: &str| {
            nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .map(|(_, node)| (node.bounds().unwrap(), node.keyboard_shortcut().map(str::to_owned)))
                .unwrap()
        };
        let (copy, copy_keys) = node("Copy");
        let (delete, delete_keys) = node("Remove");
        assert_eq!(copy_keys.as_deref(), Some("Ctrl+C"));
        assert_eq!(delete_keys.as_deref(), Some("Delete"));
        let texts: Vec<(String, egui::Rect, egui::Color32)> = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => {
                    Some((text.galley.text().to_owned(), text.visual_bounding_rect(), text.galley.job.sections[0].format.color))
                }
                _ => None,
            })
            .collect();
        let text = |wanted: &str, row: egui::accesskit::Rect| {
            texts
                .iter()
                .find(|(text, rect, _)| text == wanted && rect.center().y > row.y0 as f32 && rect.center().y < row.y1 as f32)
                .cloned()
                .unwrap_or_else(|| panic!("missing {wanted}: {texts:?}"))
        };
        let (_, hint, hint_color) = text("Ctrl+C", copy);
        let (_, label, label_color) = text("Copy", copy);
        let (_, delete_hint, _) = text("Delete", delete);
        let style = h.ctx.global_style();
        let padding = style.spacing.button_padding.x;
        // The hint ends at the item's inner right edge, level with the other hints.
        let inset = copy.x1 as f32 - hint.right();
        assert!((-0.5..=padding + 1.).contains(&inset), "{hint:?} in {copy:?}");
        assert!((hint.right() - delete_hint.right()).abs() <= 1.);
        assert!(hint.left() > label.right() + padding);
        assert_ne!(hint_color, label_color, "the hint is not muted");
        out.drop_without_applying_deltas();
    }
}
