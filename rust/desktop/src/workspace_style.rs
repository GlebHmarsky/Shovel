//! Workspace color roles for the Dark and Light palettes.
use eframe::egui::{self, Color32, Stroke};
use shovel_core::settings::Settings;

pub const ACCENT_SETTING: &str = "AccentPreset";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccentPreset {
    /// The muted History orange, the default since 2026-11-29 (owner preference).
    #[default]
    Orange,
    /// The vivid orange that was the default accent in 0.55.0 to 0.58.0.
    BrightOrange,
    Blue,
    Teal,
    Purple,
}

impl AccentPreset {
    pub const ALL: [Self; 5] = [Self::Orange, Self::BrightOrange, Self::Blue, Self::Teal, Self::Purple];

    pub fn from_settings(settings: &Settings) -> Self {
        let saved = settings
            .get(ACCENT_SETTING)
            .and_then(|value| value.as_str());
        Self::ALL
            .into_iter()
            .find(|preset| Some(preset.id()) == saved)
            .unwrap_or_default()
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Orange => "orange",
            Self::BrightOrange => "bright-orange",
            Self::Blue => "blue",
            Self::Teal => "teal",
            Self::Purple => "purple",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Orange => "SettingsAccentOrange",
            Self::BrightOrange => "SettingsAccentBrightOrange",
            Self::Blue => "SettingsAccentBlue",
            Self::Teal => "SettingsAccentTeal",
            Self::Purple => "SettingsAccentPurple",
        }
    }

    pub fn color(self, dark: bool) -> Color32 {
        let (bright, deep) = match self {
            // The first History lane color before 0.55.0, which the owner preferred.
            Self::Orange => (0xdba24a, 0x855812),
            Self::BrightOrange => (0xf08060, 0xa0391d),
            Self::Blue => (0x79b8ff, 0x255a99),
            Self::Teal => (0x65d4c9, 0x14665f),
            Self::Purple => (0xc6a1ff, 0x68439e),
        };
        let rgb = if dark { bright } else { deep };
        Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    }
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub high_contrast: bool,
    pub chrome: Color32,
    pub tab_strip: Color32,
    pub canvas: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub input: Color32,
    pub border: Color32,
    pub text: Color32,
    pub history_text: Color32,
    pub muted: Color32,
    pub disabled: Color32,
    pub hover: Color32,
    /// A hovered list row (History, file lists, sidebar, Reflog). In Light it is a quiet tint
    /// under the row's normal text, so it never reads as a second selection; read the text
    /// color through [`Palette::row_hover_text`].
    pub row_hover: Color32,
    /// Whether a hovered row keeps its normal text colors (Light) instead of `selection_text`.
    pub row_hover_keeps_text: bool,
    pub pressed: Color32,
    pub selected: Color32,
    pub active_selection: Color32,
    pub selection_text: Color32,
    pub accent: Color32,
    pub focus: Color32,
    pub author_peer: Color32,
    pub diff_added_background: Color32,
    pub diff_added_text: Color32,
    pub diff_removed_background: Color32,
    pub diff_removed_text: Color32,
}
impl Palette {
    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                high_contrast: false,
                chrome: Color32::from_rgb(27, 27, 27),
                // The repository tab strip is near-black in both themes.
                tab_strip: Color32::from_rgb(16, 16, 16),
                canvas: Color32::from_rgb(34, 34, 34),
                sidebar: Color32::from_rgb(43, 43, 43),
                panel: Color32::from_rgb(50, 50, 50),
                raised: Color32::from_rgb(48, 48, 48),
                input: Color32::from_rgb(39, 39, 39),
                border: Color32::from_rgb(72, 72, 72),
                text: Color32::from_rgb(228, 228, 228),
                history_text: Color32::from_rgb(255, 255, 255),
                muted: Color32::from_rgb(184, 184, 184),
                disabled: Color32::from_rgb(133, 133, 133),
                hover: Color32::from_rgb(59, 59, 59),
                row_hover: Color32::from_rgb(59, 59, 59),
                row_hover_keeps_text: false,
                pressed: Color32::from_rgb(69, 69, 69),
                selected: Color32::from_rgb(74, 74, 74),
                active_selection: Color32::from_rgb(36, 101, 170),
                selection_text: Color32::from_rgb(255, 255, 255),
                accent: AccentPreset::Orange.color(true),
                focus: Color32::from_rgb(123, 183, 245),
                author_peer: Color32::from_rgb(56, 54, 34),
                diff_added_background: Color32::from_rgb(33, 58, 43),
                diff_added_text: Color32::from_rgb(184, 230, 196),
                diff_removed_background: Color32::from_rgb(70, 37, 42),
                diff_removed_text: Color32::from_rgb(255, 184, 189),
            }
        } else {
            Self {
                high_contrast: false,
                chrome: Color32::from_rgb(243, 243, 243),
                tab_strip: Color32::from_rgb(16, 16, 16),
                canvas: Color32::from_rgb(255, 255, 255),
                sidebar: Color32::from_rgb(236, 236, 236),
                panel: Color32::from_rgb(247, 247, 247),
                raised: Color32::from_rgb(228, 228, 228),
                input: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(176, 176, 176),
                text: Color32::from_rgb(32, 32, 32),
                history_text: Color32::from_rgb(32, 32, 32),
                muted: Color32::from_rgb(85, 85, 85),
                disabled: Color32::from_rgb(119, 119, 119),
                hover: Color32::from_rgb(70, 103, 134),
                row_hover: Color32::from_rgb(222, 233, 244),
                row_hover_keeps_text: true,
                pressed: Color32::from_rgb(54, 86, 115),
                selected: Color32::from_rgb(73, 102, 131),
                active_selection: Color32::from_rgb(36, 101, 170),
                selection_text: Color32::from_rgb(255, 255, 255),
                accent: AccentPreset::Orange.color(false),
                focus: Color32::from_rgb(36, 95, 156),
                author_peer: Color32::from_rgb(255, 243, 191),
                diff_added_background: Color32::from_rgb(224, 241, 228),
                diff_added_text: Color32::from_rgb(32, 92, 50),
                diff_removed_background: Color32::from_rgb(249, 226, 229),
                diff_removed_text: Color32::from_rgb(139, 36, 51),
            }
        }
    }
}

impl Palette {
    fn with_accent(mut self, preset: AccentPreset, dark: bool) -> Self {
        self.accent = preset.color(dark);
        self
    }

    pub fn accent_control(&self, dark: bool) -> (Color32, Color32) {
        if self.high_contrast {
            (self.active_selection, self.selection_text)
        } else if dark {
            (self.accent, self.chrome)
        } else {
            (self.accent, self.selection_text)
        }
    }

    /// Text on a hovered row whose resting text is `normal`.
    pub fn row_hover_text(&self, normal: Color32) -> Color32 {
        if self.row_hover_keeps_text { normal } else { self.selection_text }
    }

    pub fn change_status(code: char, on_dark: bool) -> Color32 {
        let (light, dark) = match code {
            'D' => (0xFF8A8A, 0xA42532),
            'A' => (0x8DDD9E, 0x21703C),
            'M' => (0xF6DD72, 0x745600),
            'R' | 'C' => (0x89D8FF, 0x12628D),
            'T' => (0xBFC5CD, 0x515762),
            'U' => (0xFFB5DB, 0x92275E),
            _ => (0xBFC5CD, 0x515762),
        };
        let rgb = if on_dark { light } else { dark };
        Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    }

    /// Conflict orange: a fixed status color, independent of the Appearance accent.
    pub const CONFLICT: Color32 = Color32::from_rgb(0xF0, 0x8C, 0x1E);

    /// The palette last applied to `ctx`, without a `Ui`.
    #[cfg(test)]
    pub fn current_in(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::unique("workspace-palette")))
            .unwrap_or_else(|| Self::for_mode(ctx.global_style().visuals.dark_mode))
    }

    pub fn current(ui: &egui::Ui) -> Self {
        ui.ctx()
            .data(|d| d.get_temp(egui::Id::unique("workspace-palette")))
            .unwrap_or_else(|| Self::for_mode(ui.visuals().dark_mode))
    }
    /// Every color role from the Windows high contrast system colors: window and window text
    /// for surfaces, text and lines, highlight and highlight text for hover, press and
    /// selection, gray text for disabled controls. Built-in themes paint buttons in the window
    /// colors (button face equals window), so buttons take them too.
    fn with_contrast(mut self, colors: ContrastColors) -> Self {
        let ContrastColors { window: bg, text: fg, highlight, highlight_text: on_highlight, gray_text } = colors;
        self.high_contrast = true;
        self.chrome = bg;
        self.tab_strip = bg;
        self.canvas = bg;
        self.sidebar = bg;
        self.panel = bg;
        self.raised = bg;
        self.input = bg;
        self.author_peer = bg;
        self.text = fg;
        self.history_text = fg;
        self.muted = fg;
        self.focus = fg;
        self.border = fg;
        self.accent = fg;
        self.hover = highlight;
        self.row_hover = highlight;
        self.row_hover_keeps_text = false;
        self.pressed = highlight;
        self.selected = highlight;
        self.active_selection = highlight;
        self.selection_text = on_highlight;
        self.disabled = gray_text;
        self.diff_added_background = bg;
        self.diff_removed_background = bg;
        self.diff_added_text = fg;
        self.diff_removed_text = fg;
        self
    }
}

/// The Windows system colors Shovel paints with while high contrast is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContrastColors {
    pub window: Color32,
    pub text: Color32,
    pub highlight: Color32,
    pub highlight_text: Color32,
    pub gray_text: Color32,
}

impl ContrastColors {
    /// Windows 11's Aquatic theme (the dark default) and Desert (the light one), for tests and
    /// screenshots of high contrast without changing Windows settings.
    #[cfg(test)]
    pub const AQUATIC: Self = Self {
        window: Color32::from_rgb(0x20, 0x20, 0x20),
        text: Color32::WHITE,
        highlight: Color32::from_rgb(0x8E, 0xE3, 0xF0),
        highlight_text: Color32::from_rgb(0x26, 0x3B, 0x50),
        gray_text: Color32::from_rgb(0xA6, 0xA6, 0xA6),
    };
    #[cfg(test)]
    pub const DESERT: Self = Self {
        window: Color32::from_rgb(0xFF, 0xFA, 0xEF),
        text: Color32::from_rgb(0x3D, 0x3D, 0x3D),
        highlight: Color32::from_rgb(0x90, 0x39, 0x09),
        highlight_text: Color32::from_rgb(0xFF, 0xF5, 0xE3),
        gray_text: Color32::from_rgb(0x67, 0x67, 0x67),
    };

    /// The system colors while Windows high contrast is on, else none.
    #[cfg(windows)]
    fn system() -> Option<Self> {
        use windows_sys::Win32::{
            Graphics::Gdi::*,
            UI::{
                Accessibility::HIGHCONTRASTW,
                WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
            },
        };
        #[cfg(test)]
        if let Some(forced) = FORCED_CONTRAST.get() {
            return forced;
        }
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        // Windows fills only the caller-owned structure. We do not dereference its scheme pointer.
        if unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) }
            == 0
            || hc.dwFlags & 1 == 0
        {
            return None;
        }
        let system = |index| {
            let rgb = unsafe { GetSysColor(index) };
            Color32::from_rgb(rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8)
        };
        Some(Self {
            window: system(COLOR_WINDOW),
            text: system(COLOR_WINDOWTEXT),
            highlight: system(COLOR_HIGHLIGHT),
            highlight_text: system(COLOR_HIGHLIGHTTEXT),
            gray_text: system(COLOR_GRAYTEXT),
        })
    }
}

#[cfg(test)]
thread_local! {
    /// What this test thread's Shovel sees in place of the Windows setting: `Some(None)`
    /// is high contrast off, `Some(Some(colors))` on with those colors.
    static FORCED_CONTRAST: std::cell::Cell<Option<Option<ContrastColors>>> = const { std::cell::Cell::new(None) };
}

/// Simulates Windows high contrast (`Some(colors)`) or its absence (`None`) on this test thread,
/// from the next time the palette is applied.
#[cfg(test)]
pub fn force_contrast(colors: Option<ContrastColors>) {
    FORCED_CONTRAST.set(Some(colors));
}

#[cfg(test)]
pub fn apply(ctx: &egui::Context, light: bool) {
    apply_accent(ctx, light, AccentPreset::default());
}

pub fn apply_accent(ctx: &egui::Context, light: bool, preset: AccentPreset) {
    let p = Palette::for_mode(!light).with_accent(preset, !light);
    #[cfg(windows)]
    let p = match ContrastColors::system() {
        Some(colors) => p.with_contrast(colors),
        None => p,
    };
    apply_palette(ctx, light, p);
}

pub fn dialog_checkbox(ui: &mut egui::Ui, checked: &mut bool, label: String) -> egui::Response {
    let p = Palette::current(ui);
    let enabled = ui.is_enabled();
    let color = if enabled { p.text } else { p.disabled };
    let galley = ui.painter().layout(
        label.clone(),
        egui::TextStyle::Body.resolve(ui.style()),
        color,
        (ui.available_width() - 29.).max(24.),
    );
    let (rect, mut response) = ui.allocate_exact_size(
        egui::vec2(galley.size().x + 29., (galley.size().y + 6.).max(27.)),
        egui::Sense::click(),
    );
    if response.clicked() {
        response.request_focus();
        *checked = !*checked;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *checked, &label)
    });
    let painter = ui.painter();
    let square = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 10., rect.center().y),
        egui::Vec2::splat(19.),
    );
    let (fill, tick) = if !enabled {
        (p.raised, p.disabled)
    } else {
        p.accent_control(ui.visuals().dark_mode)
    };
    painter.rect(
        square,
        3.,
        if *checked { fill } else { p.input },
        Stroke::new(
            1.,
            if enabled && (*checked || response.hovered()) {
                p.accent
            } else {
                p.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    if *checked {
        let center = square.center();
        painter.add(egui::Shape::line(
            [(-5., 0.), (-1.5, 3.5), (5.5, -4.)]
                .map(|(x, y)| center + egui::vec2(x, y))
                .to_vec(),
            Stroke::new(2.3, tick),
        ));
    }
    if response.has_focus() {
        painter.rect_stroke(
            square.expand(2.),
            f32::from(radius::SMALL),
            Stroke::new(1.5, p.focus),
            egui::StrokeKind::Outside,
        );
    }
    painter.galley(
        egui::pos2(rect.left() + 29., rect.center().y - galley.size().y / 2.),
        galley,
        color,
    );
    response
}

pub fn show_closable_window(
    ctx: &egui::Context,
    window: egui::Window<'_>,
    title: &str,
    open: &mut bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    if !*open {
        return;
    }
    window.title_bar(false).show(ctx, |ui| {
        if dialog_heading(ui, title, true) {
            *open = false;
        }
        body(ui);
    });
}

/// A modeless popup window dismissed like a context menu: Escape or a press outside it closes
/// it, except a press on `toggle`, the control that opens and closes it. It has a title and no
/// close button; moving or resizing it never closes it. While `dismissible` is false (a modal
/// owns input) it stays open. Escape goes to an open dropdown first.
pub fn show_light_dismiss_window(
    ctx: &egui::Context,
    window: egui::Window<'_>,
    title: &str,
    open: &mut bool,
    toggle: Option<egui::Rect>,
    dismissible: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    if !*open {
        return;
    }
    let dropdown_open = egui::Popup::is_any_open(ctx);
    let shown = window.title_bar(false).show(ctx, |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(title).heading())
                        .truncate()
                        .selectable(false),
                );
            },
        );
        ui.separator();
        body(ui);
    });
    let Some(rect) = shown.filter(|_| dismissible).map(|shown| shown.response.rect) else {
        return;
    };
    // The resize edges reach a few points past the frame; grabbing them is not "outside".
    let style = ctx.global_style();
    let edges = rect.expand(
        style
            .interaction
            .resize_grab_radius_side
            .max(style.interaction.resize_grab_radius_corner),
    );
    let outside = ctx.input(|input| {
        input.pointer.any_pressed()
            && input.pointer.press_origin().is_some_and(|pos| {
                !edges.contains(pos) && toggle.is_none_or(|toggle| !toggle.contains(pos))
            })
    });
    let escape = !dropdown_open
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if outside || escape {
        *open = false;
    }
}

/// Per viewport, whether a text field had keyboard focus when that viewport's last pass
/// ended. egui takes a field's focus away on Escape before the next pass runs, so
/// [`escape_closes`] reads this instead of the focus it finds.
#[derive(Default)]
struct FieldFocus(std::collections::HashMap<egui::ViewportId, bool>);

impl egui::Plugin for FieldFocus {
    fn debug_name(&self) -> &'static str {
        "field_focus"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        self.0.insert(ctx.viewport_id(), ctx.text_edit_focused());
    }
}

/// Whether Escape pressed in this pass closes the inspector or Commit window drawn in `ctx`'s
/// viewport. An open dropdown or context menu takes Escape first and closes, and a focused
/// text field takes it to give up its focus; the next Escape closes the window. Call it in
/// every pass the window shows, before its own widgets (the first call starts the focus
/// record), then add the window's other conditions.
pub fn escape_closes(ctx: &egui::Context) -> bool {
    let field = ctx.plugin_or_default::<FieldFocus>().lock().0.get(&ctx.viewport_id()).copied();
    ctx.input(|input| input.key_pressed(egui::Key::Escape))
        && !field.unwrap_or(false)
        && !egui::Popup::is_any_open(ctx)
}

/// Tells screen readers whether the tab, list row or tree row `id` is the selected one. Such
/// items report selection, not a pressed toggle, so a reader says "selected" and moves its
/// selection with them.
pub fn report_selected(ctx: &egui::Context, id: egui::Id, selected: bool) {
    ctx.accesskit_node_builder(id, |node| {
        node.clear_toggled();
        node.set_selected(selected);
    });
}

/// The shared tab: flat text that turns the Appearance accent, with an accent underline, when
/// selected. Hover, press and keyboard focus show their own feedback; the width never changes
/// with selection; inactive tabs are muted. Use it for view switches such as Activity's
/// All / User / Background and the details pane's Commit / Changed Files.
pub fn accent_tab(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let p = Palette::current(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let color = if !ui.is_enabled() {
        p.disabled
    } else if selected {
        p.accent
    } else {
        p.muted
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let size = egui::vec2(galley.size().x + 20., 26.);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, ui.is_enabled(), label));
    report_selected(ui.ctx(), response.id, selected);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let pressed = response.is_pointer_button_down_on();
        if pressed {
            painter.rect_filled(rect, f32::from(radius::SMALL), p.pressed);
        } else if response.hovered() {
            painter.rect_filled(rect, f32::from(radius::SMALL), p.row_hover);
        }
        // High contrast fills hover and press with the system highlight: text and underline
        // take the highlight text color on it, as every other control does.
        let on_highlight = p.high_contrast && ui.is_enabled() && (pressed || response.hovered());
        let (color, underline) = if on_highlight { (p.selection_text, p.selection_text) } else { (color, p.accent) };
        if selected {
            let y = rect.bottom() - 1.;
            painter.line_segment(
                [egui::pos2(rect.left() + 4., y), egui::pos2(rect.right() - 4., y)],
                Stroke::new(2., underline),
            );
        }
        if response.has_focus() {
            painter.rect_stroke(rect, f32::from(radius::SMALL), Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        painter.galley_with_override_text_color(rect.center() - galley.size() / 2., galley, color);
    }
    response
}

/// The shared color swatch for a row of color choices (Settings → Appearance accent, a
/// repository tab's marker): a disc of `color`, or a slashed empty disc for "none", with a
/// ring around the chosen one, a thin ring on hover, a focus outline, and `name` for screen
/// readers and the tooltip.
pub fn swatch(ui: &mut egui::Ui, color: Option<Color32>, selected: bool, name: &str) -> egui::Response {
    const SIZE: f32 = 26.;
    let p = Palette::current(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, name)
    });
    let response = response.on_hover_text(name);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        if selected {
            painter.circle_stroke(center, 12., Stroke::new(2., p.text));
        } else if response.hovered() {
            painter.circle_stroke(center, 12., Stroke::new(1., p.muted));
        }
        let disc = 8.5;
        if let Some(color) = color {
            painter.circle(center, disc, color, Stroke::new(1., p.border));
        } else {
            // Phosphor's prohibit sign, its ring the disc's size.
            paint_icon(ui, center, icon::PROHIBIT, 23., p.muted);
        }
        if response.has_focus() {
            painter.rect_stroke(rect, radius::SMALL, Stroke::new(1., p.focus), egui::StrokeKind::Inside);
        }
    }
    response
}

fn dialog_heading(ui: &mut egui::Ui, title: &str, dismissible: bool) -> bool {
    let closed = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let close_width = 28.;
                let palette = Palette::current(ui);
                let (rect, response) = ui
                    .add_enabled_ui(dismissible, |ui| {
                        ui.allocate_exact_size(egui::vec2(close_width, 28.), egui::Sense::click())
                    })
                    .inner;
                let label = crate::strings::text("WindowClose");
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), &label)
                });
                let response = response.on_hover_text(label);
                let painter = ui.painter();
                let foreground = if response.enabled()
                    && (response.hovered() || response.is_pointer_button_down_on())
                {
                    let (fill, foreground) = if palette.high_contrast {
                        (palette.active_selection, palette.selection_text)
                    } else if response.is_pointer_button_down_on() {
                        (Color32::from_rgb(154, 32, 25), Color32::WHITE)
                    } else {
                        (Color32::from_rgb(196, 43, 28), Color32::WHITE)
                    };
                    painter.rect_filled(rect, f32::from(radius::SMALL), fill);
                    foreground
                } else if response.enabled() {
                    painter.rect_filled(rect, f32::from(radius::SMALL), palette.raised);
                    palette.text
                } else {
                    palette.disabled
                };
                button_focus(ui, &response, None);
                paint_icon(ui, rect.center(), icon::X, 16., foreground);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 28.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(title).heading())
                                .truncate()
                                .selectable(false),
                        );
                    },
                );
                response.clicked()
            },
        )
        .inner;
    ui.separator();
    closed
}

/// A blocking, owner-relative dialog. Clicking the backdrop leaves the review open.
pub fn show_dialog<T>(
    ctx: &egui::Context,
    id: egui::Id,
    title: &str,
    preferred_width: f32,
    enabled: bool,
    dismissible: bool,
    contents: impl FnOnce(&mut egui::Ui) -> T,
) -> (T, bool) {
    modal_focus(ctx, true);
    // egui clicks a focused button on every Enter press. A confirmation starts on its
    // action, so only a fresh press answers it: an Enter held since the dialog opened
    // (from the menu or row that opened it) repeats without confirming.
    ctx.input_mut(|input| {
        input.events.retain(|event| {
            !matches!(event, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: true, .. })
        });
    });
    let width = (ctx.content_rect().width() - 44.)
        .min(preferred_width)
        .max(1.);
    // A dialog that was not shown in the previous pass has just opened: its
    // initial focus is given again (see `dialog_initial_focus`).
    let focus_id = id.with("dialog-initial-focus");
    let pass = ctx.cumulative_pass_nr();
    let mut focus = ctx
        .data(|data| data.get_temp::<DialogFocus>(focus_id))
        .unwrap_or_default();
    if focus.pass + 1 != pass {
        focus.given = None;
    }
    let reopened = focus.pass + 1 != pass;
    focus.pass = pass;
    // Once shown, the dialog keeps its top edge: content that arrives later grows it
    // downward instead of re-centering (and jumping) the whole dialog.
    let place_id = id.with("dialog-placement");
    let screen = ctx.content_rect();
    let placed = ctx
        .data(|data| data.get_temp::<DialogPlacement>(place_id))
        .filter(|placed| !reopened && placed.screen == screen);
    // Since when it waits: from its review's request, else from when it opened.
    let opened_id = id.with("dialog-opened");
    let now = ctx.input(|input| input.time);
    let opened = ctx
        .data(|data| data.get_temp::<ReviewRequest>(id.with("review-requested")))
        .filter(|request| request.pass + 1 >= pass)
        .map(|request| request.since)
        .or_else(|| ctx.data(|data| data.get_temp::<f64>(opened_id)).filter(|_| !reopened))
        .unwrap_or(now);
    ctx.data_mut(|data| {
        data.insert_temp(focus_id, focus);
        data.insert_temp(current_dialog_key(), focus_id);
        data.insert_temp(opened_id, opened);
        data.insert_temp(current_review_key(), opened);
    });
    let mut area = egui::Modal::default_area(id);
    if let Some(placed) = placed {
        area = area.anchor(egui::Align2::CENTER_TOP, egui::vec2(0., placed.top - screen.top()));
    }
    let response = egui::Modal::new(id)
        .area(area)
        .frame(egui::Frame::window(&ctx.style_of(ctx.theme())).inner_margin(12))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.;
            ui.spacing_mut().interact_size.y = 26.;
            if !enabled {
                ui.disable();
            }
            let close = dialog_heading(ui, title, dismissible);
            (contents(ui), close, ui.is_sizing_pass() || !ui.is_visible())
        });
    ctx.data_mut(|data| {
        data.remove::<egui::Id>(current_dialog_key());
        data.remove::<f64>(current_review_key());
    });
    let rect = response.response.rect;
    if !response.inner.2 {
        // A dialog grown past the bottom moves up just enough to fit again.
        let top = placed.map_or(rect.top(), |placed| {
            placed.top.min(screen.bottom() - rect.height()).max(screen.top())
        });
        ctx.data_mut(|data| data.insert_temp(place_id, DialogPlacement { top, screen }));
    }
    let escape = enabled
        && dismissible
        && response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    (response.inner.0, response.inner.1 || escape)
}

#[derive(Clone, Copy)]
struct DialogPlacement {
    top: f32,
    screen: egui::Rect,
}

#[derive(Clone, Copy)]
struct ReviewRequest {
    pass: u64,
    since: f64,
}

fn current_review_key() -> egui::Id {
    egui::Id::unique("current-dialog-review-requested")
}

/// How long a review waits for its read before its dialog opens anyway.
pub const REVIEW_OPEN_DELAY: f64 = 0.2;
/// How long a review's read runs before its "Checking…" line appears.
pub const REVIEW_PENDING_DELAY: f64 = 0.3;

/// A review dialog `id` is requested this pass: whether to show it yet. It opens once its
/// read is `ready`, or after [`REVIEW_OPEN_DELAY`], so a quick read never shows a
/// "Checking…" line that is replaced at once. Call every pass while the review is open.
pub fn review_dialog_ready(ctx: &egui::Context, id: egui::Id, ready: bool) -> bool {
    let key = id.with("review-requested");
    let pass = ctx.cumulative_pass_nr();
    let now = ctx.input(|input| input.time);
    let mut request = ctx
        .data(|data| data.get_temp::<ReviewRequest>(key))
        .filter(|request| request.pass + 1 >= pass)
        .unwrap_or(ReviewRequest { pass, since: now });
    request.pass = pass;
    ctx.data_mut(|data| data.insert_temp(key, request));
    let waited = now - request.since;
    if ready || waited >= REVIEW_OPEN_DELAY {
        return true;
    }
    ctx.data_mut(|data| data.insert_temp(hidden_review_key(), pass));
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(REVIEW_OPEN_DELAY - waited));
    false
}

fn hidden_review_key() -> egui::Id {
    egui::Id::unique("review-waiting-to-open")
}

/// Whether a review dialog was held back last pass while its read runs: the workspace then
/// takes no input but is not greyed, so nothing flashes before the dialog opens.
pub fn review_waiting_to_open(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<u64>(hidden_review_key()))
        .is_some_and(|held| held + 1 >= pass)
}

/// Swallows pointer input over the whole window without drawing anything.
pub fn block_input_invisibly(ctx: &egui::Context) {
    egui::Area::new(egui::Id::unique("review-input-block"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::Pos2::ZERO)
        .show(ctx, |ui| {
            let rect = ui.ctx().content_rect();
            ui.allocate_rect(rect, egui::Sense::click_and_drag());
        });
}

/// A dialog's waiting line ("Checking…") in a slot that is always reserved: the text
/// appears only once the dialog (or its review's read) has waited [`REVIEW_PENDING_DELAY`],
/// and nothing moves when it does. Outside a dialog it shows at once.
pub fn dialog_pending_line(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    let now = ui.input(|input| input.time);
    let since = ui.ctx().data(|data| data.get_temp::<f64>(current_review_key()));
    let waited = since.map_or(f64::INFINITY, |since| now - since);
    if waited < REVIEW_PENDING_DELAY {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(REVIEW_PENDING_DELAY - waited));
    }
    ui.add_visible(waited >= REVIEW_PENDING_DELAY, egui::Label::new(text))
}

#[derive(Clone, Copy, Default)]
struct DialogFocus {
    pass: u64,
    given: Option<egui::Id>,
}

fn current_dialog_key() -> egui::Id {
    egui::Id::unique("current-dialog-initial-focus")
}

/// The outline of a focused text field: the theme's focus color, as on focused buttons.
/// egui outlines a focused field in `selection.stroke`, which is also the selected-text
/// color (white in every theme), so Light's white field showed no outline at all.
pub fn text_field_focus_stroke(ui: &egui::Ui) -> Stroke {
    Stroke::new(1., Palette::current(ui).focus)
}

/// Over a framed text field `response` that has focus, paints [`text_field_focus_stroke`]
/// on its border. Every framed `TextEdit` goes through this or [`text_field`].
pub fn text_field_focus(ui: &egui::Ui, response: &egui::Response) {
    if response.has_focus() {
        let radius = ui.visuals().widgets.active.corner_radius;
        ui.painter().rect_stroke(response.rect, radius, text_field_focus_stroke(ui), egui::StrokeKind::Inside);
    }
}

/// `ui.add(edit)` for a framed text field, with its focus outline ([`text_field_focus`]).
pub fn text_field(ui: &mut egui::Ui, edit: egui::TextEdit<'_>) -> egui::Response {
    let response = ui.add(edit);
    text_field_focus(ui, &response);
    response
}

/// Whether Enter was pressed in the single-line text field `field` this pass (egui takes a
/// single-line field's focus away on Enter). Enter in a form's last, or only, single-line
/// field runs the form's primary action when that is enabled; a multi-line field keeps
/// Enter as a new line.
pub fn field_entered(ui: &egui::Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

/// Button borders (style guide, "Button focus"). A button shows keyboard focus by making its
/// own border stronger in its own hue, never with a separate outline: a plain button's gray
/// border turns a strong gray, a filled button's softer, lighter rim turns a vivid shade of
/// its fill (brighter in Dark, deeper in Light). Focus is 2 px against a 1 px rest border; high
/// contrast keeps the window text color and shows focus by width alone, 3 px.
impl Palette {
    /// A button's border at rest: the plain gray border, or for a button filled with `hue` a
    /// softer, lighter rim of that hue.
    pub fn button_border(&self, hue: Option<Color32>) -> Stroke {
        match hue {
            Some(hue) if !self.high_contrast => Stroke::new(1., hue.lerp_to_gamma(Color32::WHITE, 0.35)),
            _ => Stroke::new(1., self.border),
        }
    }

    /// The border of a focused button whose fill (or, for a plain button, `None`) is `hue`.
    pub fn button_focus_border(&self, hue: Option<Color32>, dark: bool) -> Stroke {
        let color = match hue {
            _ if self.high_contrast => self.border,
            None => self.muted,
            Some(hue) => {
                let mut hsva = egui::ecolor::HsvaGamma::from(hue);
                hsva.s = (hsva.s * 1.2).min(1.);
                hsva.v = if dark { 1. } else { hsva.v * 0.75 };
                hsva.into()
            }
        };
        // High contrast keeps one color, so its focus border is a pixel wider still.
        Stroke::new(if self.high_contrast { BUTTON_FOCUS_WIDTH + 1. } else { BUTTON_FOCUS_WIDTH }, color)
    }
}

/// The width of a focused button's border outside high contrast (a resting border is 1 px).
pub const BUTTON_FOCUS_WIDTH: f32 = 2.;

/// Over a focused button `response` filled with `hue` (`None` for a plain or frameless one),
/// paints its focus border ([`Palette::button_focus_border`]); nothing when it has no focus.
/// egui's own buttons get the plain one from the theme; call this for a button that sets its
/// own fill or stroke, or paints itself.
pub fn button_focus(ui: &egui::Ui, response: &egui::Response, hue: Option<Color32>) {
    if response.has_focus() {
        let stroke = Palette::current(ui).button_focus_border(hue, ui.visuals().dark_mode);
        ui.painter().rect_stroke(response.rect, f32::from(radius::SMALL), stroke, egui::StrokeKind::Inside);
    }
}

/// Adds `button` filled with `hue` and its border ([`Palette::button_border`]), with the
/// focus border in its place while it has focus. The caller sets the label's contrasting color.
pub fn filled_button(ui: &mut egui::Ui, enabled: bool, button: egui::Button<'_>, hue: Color32) -> egui::Response {
    let response = ui.add_enabled(enabled, button.fill(hue));
    if !response.enabled() {
        return response;
    }
    if response.has_focus() {
        button_focus(ui, &response, Some(hue));
    } else {
        // egui sizes a button for its theme border's width in each state, so `Button::stroke`
        // of another width would shift it: the hued border is painted over that one instead.
        let mut border = Palette::current(ui).button_border(Some(hue));
        border.width = border.width.max(ui.style().interact(&response).bg_stroke.width);
        ui.painter().rect_stroke(response.rect, f32::from(radius::SMALL), border, egui::StrokeKind::Inside);
    }
    response
}

/// The fill of [`danger_button`]: a Windows critical red that keeps white text readable
/// (about 5.9:1) in both themes.
const DANGER_FILL: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// The action of every destructive confirmation (Discard, Drop, Delete, Remove, Force push,
/// Hard reset): a red filled button. Confirmations start on their action, so Enter runs it;
/// the red says so before the key is pressed. Disabled, or in high contrast (which has no
/// red), it is an ordinary button. Hover lightens it and a press darkens it; its border is a
/// soft red at rest and a vivid red with keyboard focus ([`button_focus`]).
pub fn danger_button(ui: &mut egui::Ui, enabled: bool, label: impl Into<String>) -> egui::Response {
    danger_button_with(ui, enabled, label, |button| button)
}

/// [`danger_button`] whose button `shape` adjusts (a minimum size, truncation).
pub fn danger_button_with(
    ui: &mut egui::Ui,
    enabled: bool,
    label: impl Into<String>,
    shape: impl FnOnce(egui::Button<'static>) -> egui::Button<'static>,
) -> egui::Response {
    let label = label.into();
    let red = enabled && !Palette::current(ui).high_contrast;
    if !red {
        return ui.add_enabled(enabled, shape(egui::Button::new(label)));
    }
    let button = shape(egui::Button::new(egui::RichText::new(label).color(Color32::WHITE)));
    let response = filled_button(ui, enabled, button, DANGER_FILL);
    if response.hovered() || response.is_pointer_button_down_on() {
        let shade = if response.is_pointer_button_down_on() {
            Color32::from_black_alpha(48)
        } else {
            Color32::from_white_alpha(28)
        };
        // Inside the border, so a focused button keeps its vivid edge.
        let inset = if response.has_focus() { BUTTON_FOCUS_WIDTH } else { 1. };
        ui.painter().rect_filled(response.rect.shrink(inset), f32::from(radius::SMALL), shade);
    }
    response
}

/// Inside `show_dialog`: focuses the first enabled candidate once when the
/// dialog opens, and again whenever `key` changes (a dialog that swaps forms).
/// For forms and notices; a confirmation uses `dialog_confirm_focus`.
pub fn dialog_initial_focus(ui: &egui::Ui, key: impl std::hash::Hash + std::fmt::Debug, candidates: &[&egui::Response]) {
    if ui.is_sizing_pass() {
        return;
    }
    let ctx = ui.ctx();
    let Some(focus_id) = ctx.data(|data| data.get_temp::<egui::Id>(current_dialog_key())) else {
        return;
    };
    let key = egui::Id::unique(key);
    let mut focus = ctx
        .data(|data| data.get_temp::<DialogFocus>(focus_id))
        .unwrap_or_default();
    if focus.given == Some(key) {
        return;
    }
    if let Some(target) = candidates.iter().find(|response| response.enabled()) {
        target.request_focus();
        focus.given = Some(key);
        ctx.data_mut(|data| data.insert_temp(focus_id, focus));
    }
}

/// Inside a confirmation's footer: Enter continues and Escape cancels. The action that
/// continues (`confirm`, danger-styled or not) takes focus when the dialog opens, and
/// again whenever `key` changes. While `confirm` is disabled (a review still reading, or
/// one that cannot run) Cancel holds focus; when it becomes enabled focus moves to it,
/// unless the user has put focus on another control in the meantime.
pub fn dialog_confirm_focus(
    ui: &egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    confirm: &egui::Response,
    cancel: &egui::Response,
) {
    if ui.is_sizing_pass() {
        return;
    }
    let ctx = ui.ctx();
    let Some(focus_id) = ctx.data(|data| data.get_temp::<egui::Id>(current_dialog_key())) else {
        return;
    };
    let key = egui::Id::unique(key);
    let (target, given, other) = if confirm.enabled() {
        (confirm, key.with("confirm"), key.with("cancel"))
    } else {
        (cancel, key.with("cancel"), key.with("confirm"))
    };
    let mut focus = ctx
        .data(|data| data.get_temp::<DialogFocus>(focus_id))
        .unwrap_or_default();
    if focus.given == Some(given) {
        return;
    }
    // Between the two answers focus follows the action; a control the user chose keeps it.
    let chosen = ctx.memory(|memory| memory.focused()).filter(|id| *id != confirm.id && *id != cancel.id);
    if focus.given != Some(other) || chosen.is_none() {
        target.request_focus();
    }
    focus.given = Some(given);
    ctx.data_mut(|data| data.insert_temp(focus_id, focus));
}

/// The footer row: right-aligned buttons laid out left to right, so Tab and
/// Shift+Tab follow their visual order. Add the primary action before Cancel.
pub fn dialog_footer<T>(ui: &mut egui::Ui, actions: impl FnOnce(&mut egui::Ui) -> T) -> T {
    ui.separator();
    trailing_row(ui, actions)
}

/// A right-aligned row whose controls are added, and tabbed, left to right.
pub fn trailing_row<T>(ui: &mut egui::Ui, actions: impl FnOnce(&mut egui::Ui) -> T) -> T {
    let id = ui.scope_id().with("trailing-row-width");
    let width = ui.data(|data| data.get_temp::<f32>(id));
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(29.)),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add_space((ui.available_width() - width.unwrap_or(0.)).max(0.));
            let start = ui.cursor().min.x;
            let inner = actions(ui);
            let used = (ui.min_rect().right() - start).max(0.);
            if width.is_none_or(|width| (width - used).abs() > 0.5) {
                ui.data_mut(|data| data.insert_temp(id, used));
                // Lay the row out again at its measured width before it is shown.
                ui.ctx().request_discard("dialog footer width");
            }
            inner
        },
    )
    .inner
}

pub fn dialog_body<T>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> T) -> T {
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height((ui.ctx().content_rect().height() - 115.).max(42.))
        .show(ui, contents)
        .inner
}

pub fn dim_owner(ctx: &egui::Context) {
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("disabled-owner"),
    ))
    .rect_filled(ctx.content_rect(), 0., Color32::from_black_alpha(100));
}

fn owner_focus_key(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("dialog-owner-focus", ctx.viewport_id()))
}

/// Call once per pass, before the owner's widgets, with whether a dialog blocks
/// the owner. Opening one takes keyboard focus from the owner; closing it gives
/// focus back. egui blocks the owner's layers for one more pass after a modal
/// closes (it checks the previous pass's top modal layer) and drops the focus of
/// widgets it blocks, so focus returns only once that layer is gone.
pub fn modal_focus(ctx: &egui::Context, blocking: bool) {
    let id = owner_focus_key(ctx);
    let previous = ctx.data(|data| data.get_temp::<Option<egui::Id>>(id));
    if blocking && previous.is_none() {
        let focus = ctx.memory_mut(|memory| {
            let focus = memory.focused();
            if let Some(focus) = focus {
                memory.surrender_focus(focus);
            }
            focus
        });
        ctx.data_mut(|data| data.insert_temp(id, focus));
        egui::Popup::close_all(ctx);
    } else if !blocking
        && let Some(focus) = previous
        && ctx.memory(|memory| memory.top_modal_layer()).is_none()
    {
        ctx.data_mut(|data| data.remove::<Option<egui::Id>>(id));
        if let Some(focus) = focus {
            ctx.memory_mut(|memory| memory.request_focus(focus));
        }
    }
}

/// From a closing dialog: the owner widget `modal_focus` gives focus back to,
/// in place of the one that had it when the dialog opened.
pub fn return_focus(ctx: &egui::Context, target: egui::Id) {
    let id = owner_focus_key(ctx);
    if ctx.data(|data| data.get_temp::<Option<egui::Id>>(id)).is_some() {
        ctx.data_mut(|data| data.insert_temp(id, Some(target)));
    } else {
        ctx.memory_mut(|memory| memory.request_focus(target));
    }
}

fn apply_palette(ctx: &egui::Context, light: bool, p: Palette) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("workspace-palette"), p));
    ctx.set_theme(if p.high_contrast {
        egui::ThemePreference::System
    } else if light {
        egui::ThemePreference::Light
    } else {
        egui::ThemePreference::Dark
    });
    // A high contrast theme picks its own background (Desert is light, Aquatic dark) whatever
    // the app mode, so egui's base visuals and `dark_mode` follow the window color.
    let light = if p.high_contrast {
        let [r, g, b, _] = egui::Rgba::from(p.canvas).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5
    } else {
        ctx.theme() == egui::Theme::Light
    };
    let mut v = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    v.panel_fill = p.canvas;
    v.window_fill = p.panel;
    v.faint_bg_color = p.sidebar;
    v.extreme_bg_color = p.input;
    v.hyperlink_color = p.focus;
    v.error_fg_color = p.diff_removed_text;
    v.window_stroke = Stroke::new(1., p.border);
    v.window_corner_radius = radius::MEDIUM.into();
    v.menu_corner_radius = radius::MEDIUM.into();
    v.selection.bg_fill = p.active_selection;
    v.selection.stroke = Stroke::new(1., p.selection_text);
    for (widget, fill, foreground) in [
        (&mut v.widgets.noninteractive, p.canvas, p.text),
        (&mut v.widgets.inactive, p.raised, p.text),
        (&mut v.widgets.hovered, p.hover, p.selection_text),
        // egui also takes strong text (bold names and subjects) from the active style, so in
        // high contrast it keeps window text on the window color: highlight text there would
        // vanish. A focused or pressed control shows its focus outline instead.
        (
            &mut v.widgets.active,
            if light || p.high_contrast {
                p.raised
            } else {
                p.pressed
            },
            if light || p.high_contrast {
                p.text
            } else {
                p.selection_text
            },
        ),
        (&mut v.widgets.open, p.selected, p.selection_text),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1., p.border);
        widget.fg_stroke = Stroke::new(1., foreground);
        widget.corner_radius = radius::SMALL.into();
        widget.expansion = 0.;
    }
    // egui paints a focused (or pressed) button, combo box, radio or checkbox with the active
    // style: its border turns the plain button's focus border, which keeps keyboard focus
    // visible where Light's fill matches rest.
    v.widgets.active.bg_stroke = p.button_focus_border(None, !light);
    if p.high_contrast {
        // Secondary text stays solid window text; only disabled text is gray.
        v.weak_text_color = Some(p.muted);
    }
    // High contrast follows the system theme, which can flip between frames: both of egui's
    // styles get the system colors.
    let shared = |s: &mut egui::Style| {
        s.spacing.button_padding = spacing::BUTTON_PADDING;
        s.spacing.item_spacing = spacing::ITEM;
        use egui::{FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(type_scale::SMALL)),
            (TextStyle::Body, FontId::proportional(type_scale::BODY)),
            (TextStyle::Button, FontId::proportional(type_scale::BODY)),
            (TextStyle::Heading, FontId::proportional(type_scale::SECTION)),
            (TextStyle::Monospace, FontId::monospace(type_scale::MONOSPACE)),
        ]
        .into();
    };
    if p.high_contrast {
        ctx.all_styles_mut(|s| {
            s.visuals = v.clone();
            shared(s);
        });
    } else {
        ctx.set_visuals(v);
        ctx.global_style_mut(shared);
    }
}

pub fn pane(fill: Color32, horizontal: i8, vertical: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(horizontal, vertical))
}

pub const TOOLBAR_HEIGHT: f32 = 38.;
pub const CONTROL_GAP: f32 = 4.;

/// A single keyboard/accessibility target for the icon and its caption.
pub fn action(ui: &mut egui::Ui, key: &str, enabled: bool) -> egui::Response {
    action_with_count(ui, key, enabled, None)
}
pub fn action_with_count(
    ui: &mut egui::Ui,
    key: &str,
    enabled: bool,
    count: Option<(&str, &str)>,
) -> egui::Response {
    let label = crate::strings::text(key);
    ui.add_enabled(enabled, |ui: &mut egui::Ui| {
        let font = egui::FontId::proportional(type_scale::SMALL);
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font, ui.visuals().text_color());
        let count_galley = count.map(|(value, _)| {
            ui.painter().layout_no_wrap(
                value.to_owned(),
                egui::FontId::proportional(type_scale::SMALL),
                ui.visuals().text_color(),
            )
        });
        let count_width = count_galley.as_ref().map_or(0., |g| g.size().x + 16.);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(
                (galley.size().x + 2. * spacing::BUTTON_PADDING.x).max(43.).max(count_width),
                TOOLBAR_HEIGHT,
            ),
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        let p = Palette::current(ui);
        let state = ui.style().interact(&response);
        let color = if ui.is_enabled() {
            state.fg_stroke.color
        } else {
            p.disabled
        };
        if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, f32::from(radius::SMALL), state.bg_fill);
        }
        button_focus(ui, &response, None);
        if let Some(icon) = MenuIcon::action(key) {
            icon.paint(ui, egui::pos2(rect.center().x, rect.top() + 11.), 20., color);
        }
        if let (Some((value, name)), Some(badge)) = (count, count_galley) {
            let size = egui::vec2((badge.size().x + 8.).max(15.), 15.);
            let badge_rect = egui::Rect::from_min_size(
                egui::pos2(rect.right() - size.x - 1., rect.top() + 1.),
                size,
            );
            ui.painter().rect_filled(badge_rect, 7., p.raised);
            ui.painter().rect_stroke(
                badge_rect,
                7.,
                Stroke::new(1., p.border),
                egui::StrokeKind::Inside,
            );
            // The badge keeps the resting button color, so its count keeps the resting text
            // color: hover text (highlight text in high contrast) would vanish on it.
            ui.painter().galley_with_override_text_color(
                badge_rect.center() - badge.size() / 2.,
                badge,
                if ui.is_enabled() { p.text } else { p.disabled },
            );
            ui.interact(badge_rect, response.id.with("count"), egui::Sense::hover())
                .widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Label,
                        ui.is_enabled(),
                        crate::strings::format("LabelWithValue", &[&crate::strings::text(name), value]),
                    )
                });
        }
        ui.painter().galley_with_override_text_color(
            egui::pos2(
                rect.center().x - galley.size().x / 2.,
                rect.bottom() - galley.size().y - 1.,
            ),
            galley,
            color,
        );
        response
    })
}
/// Size of the caret on the narrow dropdown buttons beside a toolbar action.
const OPTIONS_CARET: f32 = 12.;

/// How a sidebar row draws. Rows touch, so a selected neighbour shares the edge
/// (`joined_above`, `joined_below`) and a multi-selection reads as one block.
#[derive(Clone, Copy, Default)]
pub struct RowState {
    /// Picked by the user in the sidebar; nothing is selected when it opens.
    pub selected: bool,
    /// The checked-out branch or this worktree, shown in bold rather than selected.
    pub current: bool,
    pub joined_above: bool,
    pub joined_below: bool,
}
/// How far a selected row's block sits in from the list's left and right edges.
pub const SELECTION_INSET: f32 = 4.;

/// The selected-row block for a list row: inset [`SELECTION_INSET`] at the sides and
/// rounded with [`radius::MEDIUM`], except where a selected neighbour touches it
/// (`joined_above`, `joined_below`), so a multi-selection reads as one block.
pub fn row_selection_shape(rect: egui::Rect, joined_above: bool, joined_below: bool) -> (egui::Rect, egui::CornerRadius) {
    let top = if joined_above { 0 } else { radius::MEDIUM };
    let bottom = if joined_below { 0 } else { radius::MEDIUM };
    (rect.shrink2(egui::vec2(SELECTION_INSET, 0.)), egui::CornerRadius { nw: top, ne: top, sw: bottom, se: bottom })
}

/// Paints a selected row the way History does, in `fill`; hover stays the full-width
/// [`Palette::row_hover`]. Returns the block's shape, for the row's focus outline.
pub fn paint_row_selection(
    ui: &egui::Ui,
    rect: egui::Rect,
    (joined_above, joined_below): (bool, bool),
    fill: Color32,
) -> (egui::Rect, egui::CornerRadius) {
    let (block, corners) = row_selection_shape(rect, joined_above, joined_below);
    ui.painter().rect_filled(block, corners, fill);
    (block, corners)
}

/// What a branch row shows after its name: Phosphor arrows with the commits ahead of and
/// behind its upstream, a note such as "Upstream missing", or "…" while that is read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracking {
    pub ahead: u64,
    pub behind: u64,
    pub note: String,
    pub pending: bool,
}
impl Tracking {
    /// Read after the row's name: "2 ahead, 1 behind", or the note.
    pub fn spoken(&self) -> String {
        let counts = [("SidebarAhead", self.ahead), ("SidebarBehind", self.behind)]
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .map(|(key, count)| crate::strings::format(key, &[&count.to_string()]));
        counts.chain((!self.note.is_empty()).then(|| self.note.clone())).collect::<Vec<_>>().join(", ")
    }
}
/// Height of a [`reference_row`].
pub const REFERENCE_ROW_HEIGHT: f32 = 24.;
pub fn reference_row(ui: &mut egui::Ui, state: RowState, label: &str, kind: &str) -> egui::Response {
    tracked_reference_row(ui, state, label, kind, &Tracking::default())
}
/// A [`reference_row`] that ends in the branch's [`Tracking`]. The accessible name is the
/// label and the spoken tracking, like "main, 2 ahead, 1 behind".
pub fn tracked_reference_row(
    ui: &mut egui::Ui,
    state: RowState,
    label: &str,
    kind: &str,
    tracking: &Tracking,
) -> egui::Response {
    let RowState { selected, current, joined_above, joined_below } = state;
    let p = Palette::current(ui);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), REFERENCE_ROW_HEIGHT), egui::Sense::click());
    if selected {
        paint_row_selection(ui, rect, (joined_above, joined_below), p.selected);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0., p.row_hover);
    }
    let center = egui::pos2(rect.left() + 9., rect.center().y);
    // High contrast hover is the system highlight: the row takes the selection's text on it.
    let on_highlight = selected || p.high_contrast && response.hovered();
    let fg = if on_highlight { p.selection_text } else { p.text };
    // The selection fill takes the row's own colours, so the stash gray yields to it.
    let color = if kind == "Stashes" && !p.high_contrast && !selected {
        Color32::from_gray(if ui.visuals().dark_mode { 168 } else { 102 })
    } else if on_highlight {
        fg
    } else {
        p.muted
    };
    if let Some(icon) = section_icon(kind) {
        icon.paint(ui, center, 14., color);
    }
    let font = current
        .then(|| avatar_bold_font(ui.ctx(), type_scale::BODY))
        .flatten()
        .unwrap_or(egui::FontId::proportional(type_scale::BODY));
    // The tracking keeps its room; a long name is the part that is cut short.
    let detail_color = if on_highlight { fg } else { p.muted };
    let small = egui::FontId::proportional(type_scale::SMALL);
    let mut detail = Vec::new();
    for (glyph, count) in [(icon::ARROW_UP, tracking.ahead), (icon::ARROW_DOWN, tracking.behind)] {
        if count > 0 {
            detail.push((Some(glyph), count.to_string()));
        }
    }
    if tracking.pending {
        detail.push((None, "…".to_owned()));
    }
    if !tracking.note.is_empty() {
        detail.push((None, tracking.note.clone()));
    }
    let detail: Vec<_> = detail
        .into_iter()
        .map(|(glyph, text)| (glyph, ui.painter().layout_no_wrap(text, small.clone(), detail_color)))
        .collect();
    let detail_width: f32 = detail
        .iter()
        .map(|(glyph, galley)| glyph.map_or(0., |_| TRACKING_ARROW) + galley.size().x)
        .sum::<f32>()
        + TRACKING_GAP * detail.len().saturating_sub(1) as f32;
    let reserved = if detail.is_empty() { 0. } else { detail_width + 8. };
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, fg);
    // A cut name ends inside the selection block.
    job.wrap.max_width = (rect.width() - 23. - SELECTION_INSET - reserved).max(1.);
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    let elided = galley.elided;
    let mut x = rect.left() + 22. + galley.size().x + 8.;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.galley(egui::pos2(rect.left() + 22., rect.center().y - galley.size().y / 2.), galley, fg);
    for (glyph, galley) in detail {
        if let Some(glyph) = glyph {
            paint_icon(ui, egui::pos2(x + TRACKING_ARROW / 2., rect.center().y), glyph, 12., detail_color);
            x += TRACKING_ARROW;
        }
        let width = galley.size().x;
        painter.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.), galley, detail_color);
        x += width + TRACKING_GAP;
    }
    if response.clicked() {
        response.request_focus();
    }
    let spoken = tracking.spoken();
    let name = if spoken.is_empty() { label.to_owned() } else { format!("{label}, {spoken}") };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &name)
    });
    // Like a truncated label: the full name only when it does not fit.
    if elided { response.on_hover_text(label) } else { response }
}
/// Room for one ahead or behind arrow before its count, and the gap between the counts.
const TRACKING_ARROW: f32 = 10.;
const TRACKING_GAP: f32 = 5.;

/// Lays out rows `rows` of a list, each `height` points tall with no spacing between them,
/// and draws with `row` (which returns the row's response) only those the clip rect shows,
/// each under an id of its own index; the others only take their room. A long list in a
/// scroll area then costs only what is on screen, wherever the list starts in it. The row
/// with keyboard focus and its neighbours are drawn wherever they are, as every row was: a
/// row scrolled away keeps its focus, and Tab and Shift+Tab still step through each row.
pub fn visible_rows(ui: &mut egui::Ui, height: f32, rows: std::ops::Range<usize>, mut row: impl FnMut(&mut egui::Ui, usize) -> egui::Response) {
    use std::ops::Range;
    let count = rows.len();
    let shown = visible_range(ui, height, count);
    let key = ui.scope_id().with(("focused-row", rows.start));
    let around = ui
        .data(|data| data.get_temp::<usize>(key))
        .filter(|&focused| focused < count)
        .map_or(0..0, |focused| focused.saturating_sub(1)..(focused + 2).min(count));
    let parts: [Range<usize>; 2] = if around.is_empty() {
        [shown, 0..0]
    } else if around.end < shown.start {
        [around, shown]
    } else if around.start > shown.end {
        [shown, around]
    } else {
        [around.start.min(shown.start)..around.end.max(shown.end), 0..0]
    };
    let (mut laid, mut focused) = (0, None);
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        ui.add_space((part.start - laid) as f32 * height);
        for index in part.clone() {
            let at = rows.start + index;
            if ui.push_id(("row", at), |ui| row(ui, at)).inner.has_focus() {
                focused = Some(index);
            }
        }
        laid = part.end;
    }
    ui.add_space((count - laid) as f32 * height);
    ui.data_mut(|data| match focused {
        Some(index) => {
            data.insert_temp(key, index);
        }
        None => data.remove::<usize>(key),
    });
}

/// Which of `count` rows `height` points tall, laid out from the cursor down, the clip rect
/// shows: the rows [`visible_rows`] draws.
pub fn visible_range(ui: &egui::Ui, height: f32, count: usize) -> std::ops::Range<usize> {
    let (clip, top) = (ui.clip_rect(), ui.cursor().top());
    let first = (((clip.top() - top) / height).floor().max(0.) as usize).min(count);
    let end = (((clip.bottom() - top) / height).ceil().max(0.) as usize).clamp(first, count);
    first..end
}

/// [`egui::Response::on_hover_text`] with a text built only when it is needed: while the
/// tooltip shows, and for the accessibility tree when that is on.
pub fn lazy_hover_text(response: egui::Response, text: impl Fn() -> String) -> egui::Response {
    if response.ctx.has_accesskit_node(response.id) {
        let text = text();
        // As `on_hover_text` does: the accessible description, and the name of a widget
        // that has none.
        response.ctx.accesskit_node_builder(response.id, |node| {
            if node.description().is_none() {
                node.set_description(text.as_str());
            }
            if node.role() != egui::accesskit::Role::Label
                && node.labelled_by().is_empty()
                && node.label().is_none_or(str::is_empty)
            {
                node.set_label(text.as_str());
            }
        });
    }
    response.on_hover_ui(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.add(egui::Label::new(text()));
    })
}

/// An empty pane paints nothing: the plain background already says there is nothing here.
/// Screen readers still hear `description` from a label over the empty region, which is
/// not allocated, so the pane's layout stays as it was.
pub fn empty_state(ui: &mut egui::Ui, description: &str) -> egui::Response {
    let rect = ui.available_rect_before_wrap();
    let response = ui.interact(rect, ui.scope_id().with(("empty-state", description)), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), description));
    response
}

/// The narrow chevron beside a toolbar action: a click (or Enter) opens `content` as its
/// dropdown, the same for every toolbar button ([`crate::context_menu::dropdown`]). Use
/// [`crate::context_menu`] items in it; a chevron never opens a dialog by itself.
pub fn options_menu(
    ui: &mut egui::Ui,
    label: String,
    content: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let button = egui::Button::new("")
        .min_size(egui::vec2(16., TOOLBAR_HEIGHT))
        .frame_when_inactive(false);
    let response = ui.add(button);
    // Every toolbar dropdown has the menus' icon column.
    crate::context_menu::dropdown(&response, |ui| crate::context_menu::with_icons(ui, content));
    let p = Palette::current(ui);
    let color = if ui.is_enabled() { p.text } else { p.disabled };
    paint_icon(ui, response.rect.center(), icon::CARET_DOWN, OPTIONS_CARET, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    response.on_hover_text(label)
}

/// Width of the chevron part inside a [`split_button`].
pub const SPLIT_CHEVRON: f32 = 18.;

/// A split button (Stage, Unstage, Commit): one button body whose right end, behind a thin
/// vertical divider, is a chevron that opens `menu` as a dropdown
/// ([`crate::context_menu::dropdown`], with the menus' icon column). The action, `label`,
/// can be disabled while the chevron stays usable, so the menu's choices are always
/// reachable with the mouse alone; the whole button then looks disabled until its chevron
/// is hovered, focused or open. `size` is the least size of the whole body; each part has
/// its own hover, pressed state and keyboard focus. Focus on either part strengthens the body's
/// own border ([`Palette::button_focus_border`]) and shades the focused part as pressed.
/// Returns the action's response.
pub fn split_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    size: egui::Vec2,
    menu_label: &str,
    menu: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let padding = ui.spacing().button_padding;
    let width = (galley.size().x + 2. * padding.x).max(size.x - SPLIT_CHEVRON) + SPLIT_CHEVRON;
    let height = size.y.max(galley.size().y + 2. * padding.y).max(ui.spacing().interact_size.y);
    let (rect, body) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let chevron_rect = egui::Rect::from_min_max(egui::pos2(rect.right() - SPLIT_CHEVRON, rect.top()), rect.max);
    let action_rect = egui::Rect::from_min_max(rect.min, egui::pos2(chevron_rect.left(), rect.bottom()));
    let mut action_ui = ui.new_child(egui::UiBuilder::new().max_rect(action_rect));
    if !enabled {
        action_ui.disable();
    }
    let action = action_ui.interact(action_rect, body.id.with("action"), egui::Sense::click());
    action.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, action.enabled(), label));
    let chevron = ui.interact(chevron_rect, body.id.with("chevron"), egui::Sense::click());
    chevron.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, chevron.enabled(), menu_label));
    crate::context_menu::dropdown(&chevron, |ui| crate::context_menu::with_icons(ui, menu));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&chevron));

    let p = Palette::current(ui);
    let painter = ui.painter();
    // With its action disabled the whole button reads as disabled, faded as a disabled egui
    // button is: one grey body, border and divider, the caret as grey as the label. Only the
    // part in use (the chevron) lights up over it.
    let mut body = painter.clone();
    if !enabled && ui.is_enabled() {
        body.multiply_opacity(ui.visuals().disabled_alpha());
    }
    let round = radius::SMALL;
    let left = egui::CornerRadius { nw: round, sw: round, ne: 0, se: 0 };
    let right = egui::CornerRadius { nw: 0, sw: 0, ne: round, se: round };
    let widgets = &ui.visuals().widgets;
    let rest = if ui.is_enabled() { widgets.inactive } else { widgets.noninteractive };
    body.rect_filled(rect, round, rest.weak_bg_fill);
    // A part shows its own state as egui's buttons do (a focused one as pressed), so the
    // focused part stands out inside the one border.
    let used = |part: &egui::Response, held: bool| {
        part.enabled() && (held || part.hovered() || part.has_focus() || part.is_pointer_button_down_on())
    };
    for (part, part_rect, corners, held) in [(&action, action_rect, left, false), (&chevron, chevron_rect, right, open)] {
        if used(part, held) {
            let state = if held { &widgets.active } else { ui.style().interact(part) };
            painter.rect_filled(part_rect, corners, state.weak_bg_fill);
        }
    }
    if action.has_focus() || chevron.has_focus() {
        painter.rect_stroke(rect, round, p.button_focus_border(None, ui.visuals().dark_mode), egui::StrokeKind::Inside);
    } else {
        body.rect_stroke(rect, round, rest.bg_stroke, egui::StrokeKind::Inside);
    }
    let divider = painter.round_to_pixel_center(chevron_rect.left());
    body.vline(divider, chevron_rect.y_range().shrink(4.), Stroke::new(1., p.border));
    let color = |part: &egui::Response, held: bool| {
        if part.enabled() && (enabled || used(part, held)) { ui.style().interact(part).text_color() } else { p.disabled }
    };
    painter.galley_with_override_text_color(action_rect.center() - galley.size() / 2., galley, color(&action, false));
    paint_icon(ui, chevron_rect.center(), icon::CARET_DOWN, OPTIONS_CARET, color(&chevron, open));
    chevron.on_hover_text(menu_label);
    action
}

/// Size of the three-line menu button in a header block's corner.
pub const CORNER_MENU_SIZE: f32 = 18.;

/// Three-line menu button in `rect`, drawn over whatever is there, with hover, pressed and focus states.
pub fn corner_menu(ui: &mut egui::Ui, rect: egui::Rect, id: egui::Id, label: &str) -> egui::Response {
    let response = ui.interact(rect, id, egui::Sense::click());
    let p = Palette::current(ui);
    let painter = ui.painter();
    if ui.is_enabled() && (response.is_pointer_button_down_on() || response.hovered()) {
        let fill = if response.is_pointer_button_down_on() { p.selected } else { p.hover };
        painter.rect_filled(rect, f32::from(radius::SMALL), fill);
    }
    let color = if ui.is_enabled() { p.text } else { p.disabled };
    paint_icon(ui, rect.center(), icon::LIST, 14., color);
    button_focus(ui, &response, None);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    response.on_hover_text(label)
}

/// The network arrow's outline in a 20-point box: a curved shaft sweeping in from the upper
/// right and a head pointing down (flipped end to end, up).
fn network_arrow_outline(origin: egui::Pos2, scale: f32, upwards: bool) -> Vec<egui::Pos2> {
    const OUTLINE: [(f32, f32); 12] = [
        (19., 2.), (13.7, 2.3), (9.2, 3.8), (5.7, 6.7), (4., 11.3), // outer edge of the shaft
        (1.5, 11.3), (7.3, 18.), (13., 11.3), // head
        (10.5, 11.3), (11., 9.), (12.5, 6.6), (15., 4.), // inner edge, back to the tail
    ];
    OUTLINE
        .into_iter()
        .map(|(x, y)| {
            let (x, y) = if upwards { (20. - x, 20. - y) } else { (x, y) };
            origin + scale * egui::vec2(x, y)
        })
        .collect()
}

/// Pull and Push draw a filled curved arrow; Fetch draws the same arrow as a hollow outline.
#[cfg(test)]
fn network_arrow(
    painter: &egui::Painter,
    origin: egui::Pos2,
    color: Color32,
    hollow: bool,
    upwards: bool,
) {
    network_arrow_scaled(painter, origin, 1., color, hollow, upwards);
}

/// [`network_arrow`] in a box `20 * scale` points square, its outline thinned in proportion.
fn network_arrow_scaled(painter: &egui::Painter, origin: egui::Pos2, scale: f32, color: Color32, hollow: bool, upwards: bool) {
    let mut outline = network_arrow_outline(origin, scale, upwards);
    if hollow {
        outline.push(outline[0]);
        painter.add(egui::Shape::line(outline, Stroke::new(1.1 * scale, color)));
    } else {
        painter.add(flat_polygons(&[outline], color, painter.pixels_per_point()));
    }
}

/// Size of the icons in a menu's icon column: Phosphor's 16-unit grid at one point a unit.
pub const MENU_ICON: f32 = 16.;

/// An icon a toolbar action or a menu item paints: any [`Icon`], or the toolbar's own Fetch,
/// Pull and Push arrows, drawn at any size so a menu shows them exactly as the toolbar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuIcon {
    Icon(Icon),
    Fetch,
    Pull,
    Push,
    /// The toolbar's Sync arrows ([`paint_sync_icon`]).
    Sync,
}

impl MenuIcon {
    pub const fn glyph(glyph: char) -> Self {
        Self::Icon(Icon::Glyph(glyph))
    }

    /// The icon of the toolbar action `key` ([`action`]); a menu item for the same action uses it.
    pub fn action(key: &str) -> Option<Self> {
        Some(match key {
            "OpenRepository" => Self::glyph(icon::FOLDER_OPEN),
            "Commit" => Self::glyph(icon::CHECK),
            "BranchToolbar" => Self::Icon(Icon::NewBranch),
            "Stashes" => Self::glyph(icon::STACK),
            "Fetch" => Self::Fetch,
            "Pull" => Self::Pull,
            "Push" => Self::Push,
            "Sync" => Self::Sync,
            _ => return None,
        })
    }

    /// The icon of a context or dropdown menu item by its label's string key, the same in every
    /// menu: the toolbar's icon for a toolbar action ([`Self::action`]), a Phosphor glyph only
    /// where one is clearly recognizable, otherwise `None` (an empty slot). The top menu bar's
    /// rows keep their own table (`repository_menu::Item::icon`), with the same choices.
    pub fn item(key: &str) -> Option<Self> {
        let action = match key {
            "ActionTitleFetch" | "FetchAllOpen" => "Fetch",
            "RepositoryPull" | "SyncPullOnly" => "Pull",
            // Pushing a tag or forcing a push is still a push.
            "RepositoryPush" | "SyncPushOnly" | "TagPushTo" | "ForcePushOffer" | "CommitAndPush" | "CommitAmendAndPush" => "Push",
            "Commit" | "CommitAmendLast" => "Commit",
            "Sync" | "Publish" | "CommitAndSync" => "Sync",
            "RepositoryNewBranch" | "BranchNewMenu" => "BranchToolbar",
            // A submodule or worktree opens as a repository tab.
            "SidebarOpenSubmodule" | "WorktreeOpen" => "OpenRepository",
            _ => "",
        };
        if let Some(icon) = Self::action(action) {
            return Some(icon);
        }
        Some(match key {
            "RepositoryNewTag" => Self::glyph(icon::TAG),
            "RepoSettingsMenu" => Self::glyph(icon::GEAR),
            "RepositoryNewWorktree" | "HistoryBranchWorktree" => Self::Icon(Icon::Worktree),
            "SubmoduleAddMenu" => Self::Icon(Icon::Submarine),
            "RepositoryPruneWorktrees" => Self::glyph(icon::BROOM),
            "HistoryMergeIntoCurrent" | "HistoryBranchMerge" => Self::glyph(icon::GIT_MERGE),
            "HistoryCherryPick" => Self::glyph(icon::CHERRIES),
            "HistoryMenuRevertCommit" => Self::glyph(icon::ARROW_COUNTER_CLOCKWISE),
            "HistoryFastForwardTo" => Self::glyph(icon::FAST_FORWARD),
            "HistoryCompareWorktree" | "FileExternalDiff" => Self::glyph(icon::GIT_DIFF),
            "HistoryExportPatch" | "FilePatchMenu" => Self::glyph(icon::EXPORT),
            "HistoryCopySha" | "HistoryCopyInfo" | "HistoryCopyBranchName" | "FileMenuCopy" | "FileMenuCopyFull" | "TabCopyPath" => {
                Self::glyph(icon::COPY)
            }
            "HistoryRenameBranch" => Self::glyph(icon::PENCIL_SIMPLE),
            "HistoryRemoteBranches" => Self::glyph(icon::CLOUD),
            "BranchManageTitleSetUpstream" => Self::glyph(icon::LINK),
            "BranchManageTitleUnsetUpstream" => Self::glyph(icon::LINK_BREAK),
            "SidebarLocate" => Self::glyph(icon::CROSSHAIR),
            "CommitStage" | "LineStage" => Self::glyph(icon::PLUS),
            "CommitUnstage" | "LineUnstage" => Self::glyph(icon::MINUS),
            "FileMenuOpen" => Self::glyph(icon::ARROW_SQUARE_OUT),
            "FileHistoryMenu" => Self::glyph(icon::CLOCK_COUNTER_CLOCKWISE),
            "FileIgnoreMenu" => Self::glyph(icon::EYE_SLASH),
            "FileStashLabel" => Self::glyph(icon::STACK_PLUS),
            "FetchOptions" | "PullOptions" | "PushOptions" | "SyncOptions" => Self::glyph(icon::GEAR),
            // The top menus' and the toolbar's own icons for the same actions.
            "RefreshRepository" => Self::glyph(icon::ARROW_CLOCKWISE),
            "RepositoryOpenExplorer" | "FileMenuExplorer" => Self::glyph(icon::ARROW_BEND_UP_RIGHT),
            "RepositoryOpenConsole" => Self::glyph(icon::TERMINAL_WINDOW),
            "CloseTab" => Self::glyph(icon::X),
            // Destructive: deleting, removing, dropping or discarding.
            "BranchManageTitleDeleteBranch"
            | "RemoteBranchDeleteMenu"
            | "TagDeleteMenu"
            | "WorktreeRemoveMenu"
            | "SubmoduleRemoveMenu"
            | "ActionTitleStashDrop"
            | "StashDropManyMenu"
            | "FileDiscardMenu"
            | "LineDiscard" => Self::glyph(icon::TRASH),
            _ => return None,
        })
    }

    /// Paints the icon centred on `center`, `size` points tall: 20 in the toolbar, [`MENU_ICON`]
    /// in menus. The network arrows fill a 20-point box at 20 and scale with it.
    pub fn paint(self, ui: &egui::Ui, center: egui::Pos2, size: f32, color: Color32) {
        let scale = size / 20.;
        let origin = center - egui::Vec2::splat(10. * scale);
        match self {
            Self::Icon(icon) => icon.paint(ui, center, size, color),
            Self::Fetch => network_arrow_scaled(ui.painter(), origin, scale, color, true, false),
            Self::Pull => network_arrow_scaled(ui.painter(), origin, scale, color, false, false),
            Self::Push => network_arrow_scaled(ui.painter(), origin, scale, color, false, true),
            Self::Sync => sync_icon_scaled(ui.painter(), center, scale, color),
        }
    }

    /// The icon column cell of a menu item: [`MENU_ICON`] square, empty for `None`, so every
    /// label in the menu starts at the same place. It paints in the item's text color, which
    /// follows hover, high contrast and a disabled item's fade, or `color` when given: a
    /// destructive item's red, like its label.
    pub fn cell(icon: Option<Self>, color: Option<Color32>) -> egui::Atom<'static> {
        egui::AtomKind::closure(move |_, _| {
            let size = egui::Vec2::splat(MENU_ICON);
            let paint = move |ui: &egui::Ui, args: egui::AtomPaintArgs| {
                if let Some(icon) = icon {
                    icon.paint(ui, args.rect.center(), MENU_ICON, color.unwrap_or(args.fallback_text_color));
                }
            };
            egui::IntoSizedResult {
                intrinsic_size: size,
                sized: egui::SizedAtomKind::Paint { paint: std::sync::Arc::new(paint), size },
            }
        })
        .into()
    }
}

/// The Sync icon, centred on `center`: the Pull arrow and the Push arrow at three quarters size,
/// one down at the upper left and one up at the lower right, as one flat shape.
pub fn paint_sync_icon(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    sync_icon_scaled(painter, center, 1., color);
}

/// [`paint_sync_icon`] in a box `20 * scale` points square.
fn sync_icon_scaled(painter: &egui::Painter, center: egui::Pos2, scale: f32, color: Color32) {
    let origin = center - egui::Vec2::splat(10. * scale);
    let down = network_arrow_outline(origin, 0.75 * scale, false);
    let up = network_arrow_outline(origin + egui::Vec2::splat(5. * scale), 0.75 * scale, true);
    painter.add(flat_polygons(&[down, up], color, painter.pixels_per_point()));
}

/// Filled simple polygons (concave allowed, not touching each other) as one mesh: an
/// ear-clipped interior and a one-pixel feathered rim like egui's own fills. No two triangles
/// overlap, so a translucent color (a disabled control's gray) renders evenly with no seams.
pub fn flat_polygons(polygons: &[Vec<egui::Pos2>], color: Color32, pixels_per_point: f32) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    let half = 0.5 / pixels_per_point;
    for points in polygons {
        let n = points.len();
        if n < 3 {
            continue;
        }
        let area: f32 = (0..n).map(|i| cross(points[i].to_vec2(), points[(i + 1) % n].to_vec2())).sum();
        let sign = if area < 0. { -1. } else { 1. };
        // Outward edge normals, then each corner's bisector, its miter capped at twice the rim.
        let normal = |i: usize| {
            let d = (points[(i + 1) % n] - points[i]).normalized();
            sign * egui::vec2(d.y, -d.x)
        };
        let base = mesh.vertices.len() as u32;
        let mut inner = Vec::with_capacity(n);
        for (i, &point) in points.iter().enumerate() {
            let (before, after) = (normal((i + n - 1) % n), normal(i));
            let sum = before + after;
            let bisector = if sum.length() < 1e-3 { after } else { sum.normalized() };
            let offset = bisector * (half / bisector.dot(after).max(0.5));
            inner.push(point - offset);
            mesh.colored_vertex(point - offset, color);
            mesh.colored_vertex(point + offset, Color32::TRANSPARENT);
        }
        for i in 0..n as u32 {
            let j = (i + 1) % n as u32;
            mesh.add_triangle(base + 2 * i, base + 2 * j, base + 2 * i + 1);
            mesh.add_triangle(base + 2 * j, base + 2 * j + 1, base + 2 * i + 1);
        }
        for [a, b, c] in ear_clip(&inner, sign) {
            mesh.add_triangle(base + 2 * a, base + 2 * b, base + 2 * c);
        }
    }
    egui::Shape::mesh(mesh)
}

fn cross(a: egui::Vec2, b: egui::Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Triangles covering a simple polygon whose signed area has `sign`, without overlaps.
fn ear_clip(points: &[egui::Pos2], sign: f32) -> Vec<[u32; 3]> {
    let turn = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| sign * cross(b - a, c - a);
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::new();
    while left.len() > 3 {
        let m = left.len();
        let ear = (0..m).find(|&k| {
            let (a, b, c) = (left[(k + m - 1) % m], left[k], left[(k + 1) % m]);
            let (pa, pb, pc) = (points[a], points[b], points[c]);
            turn(pa, pb, pc) >= 0.
                && !left.iter().any(|&o| {
                    let q = points[o];
                    ![a, b, c].contains(&o) && turn(pa, pb, q) > 0. && turn(pb, pc, q) > 0. && turn(pc, pa, q) > 0.
                })
        });
        let Some(k) = ear else { break };
        triangles.push([left[(k + m - 1) % m] as u32, left[k] as u32, left[(k + 1) % m] as u32]);
        left.remove(k);
    }
    if let [a, b, c] = left[..] {
        triangles.push([a as u32, b as u32, c as u32]);
    }
    triangles
}

/// The one corner-radius scale (docs/style-guide.md): small for chips, badges and
/// buttons, medium for selections, panels, windows and menus. Use these, never one-off values.
pub mod radius {
    pub const SMALL: u8 = 4;
    pub const MEDIUM: u8 = 5;
}

/// The one type scale (docs/style-guide.md), in points. egui's Body, Button, Small, Heading
/// and Monospace styles take these values, and custom painters use them directly. Only the
/// central header block keeps its own two fonts.
pub mod type_scale {
    /// List rows, menus, buttons, dialogs and the details pane.
    pub const BODY: f32 = 13.;
    /// Secondary text: toolbar captions, repository tab names, ref labels, counts and notes.
    pub const SMALL: f32 = 11.;
    /// Section headers: dialog, window and page titles; names in the commit details.
    pub const SECTION: f32 = 15.;
    /// The commit details pane's text: values, the description and its changed files.
    pub const DETAILS: f32 = 14.;
    /// The commit subject at the top of the commit details.
    pub const TITLE: f32 = 18.;
    /// Code where the UI shows it in monospace (hashes, file paths in badges).
    pub const MONOSPACE: f32 = 12.;
}

/// Compact spacing (docs/style-guide.md). Use these, never one-off values.
pub mod spacing {
    use eframe::egui::{Vec2, vec2};
    /// Inner padding of every button: dialogs through egui's `button_padding`, and the
    /// toolbar's custom buttons on each side of their caption.
    pub const BUTTON_PADDING: Vec2 = vec2(6., 2.);
    /// Gap between neighbouring widgets.
    pub const ITEM: Vec2 = vec2(6., 3.);
}

/// Phosphor Icons Regular 2.1.2 (MIT, third-party/PHOSPHOR-LICENSE.txt), drawn through [`paint_icon`].
static PHOSPHOR: &[u8] = include_bytes!("../resources/Phosphor.ttf");
const ICON_FAMILY: &str = "icons";

/// Phosphor codepoints (`@phosphor-icons/web` 2.1.2, `src/regular/style.css`).
pub mod icon {
    pub const ARROW_BEND_UP_RIGHT: char = '\u{e026}';
    pub const ARROW_CIRCLE_UP: char = '\u{e030}';
    pub const ARROW_CLOCKWISE: char = '\u{e036}';
    pub const ARROW_COUNTER_CLOCKWISE: char = '\u{e038}';
    pub const ARROW_DOWN: char = '\u{e03e}';
    pub const ARROW_RIGHT: char = '\u{e06c}';
    pub const ARROW_SQUARE_OUT: char = '\u{e5de}';
    pub const ARROW_UP: char = '\u{e08e}';
    pub const ARROW_U_DOWN_LEFT: char = '\u{e07e}';
    pub const BROOM: char = '\u{ec54}';
    pub const CARET_DOWN: char = '\u{e136}';
    pub const CARET_RIGHT: char = '\u{e13a}';
    pub const CHECK: char = '\u{e182}';
    pub const CHERRIES: char = '\u{e830}';
    pub const CIRCLE_HALF: char = '\u{e18c}';
    pub const CLOCK_COUNTER_CLOCKWISE: char = '\u{e1a0}';
    pub const CLOUD: char = '\u{e1aa}';
    pub const CLOUD_ARROW_DOWN: char = '\u{e1ac}';
    pub const COPY: char = '\u{e1ca}';
    pub const CROSSHAIR: char = '\u{e1d6}';
    pub const DOTS_SIX_VERTICAL: char = '\u{eae2}';
    pub const EXPORT: char = '\u{eaf0}';
    pub const EYE_SLASH: char = '\u{e224}';
    pub const FAST_FORWARD: char = '\u{e6a6}';
    pub const FILE: char = '\u{e230}';
    pub const FILE_TEXT: char = '\u{e23a}';
    pub const FOLDER: char = '\u{e24a}';
    pub const FOLDER_OPEN: char = '\u{e256}';
    pub const FOLDER_PLUS: char = '\u{e258}';
    pub const FUNNEL: char = '\u{e266}';
    pub const GEAR: char = '\u{e270}';
    pub const GIT_DIFF: char = '\u{e27c}';
    pub const GIT_MERGE: char = '\u{e280}';
    pub const KEYBOARD: char = '\u{e2d8}';
    pub const LINK: char = '\u{e2e2}';
    pub const LINK_BREAK: char = '\u{e2e4}';
    pub const LIST: char = '\u{e2f0}';
    pub const LIST_CHECKS: char = '\u{eadc}';
    pub const MAGNIFYING_GLASS: char = '\u{e30c}';
    pub const MINUS: char = '\u{e32a}';
    pub const MOON: char = '\u{e330}';
    pub const PENCIL_SIMPLE: char = '\u{e3b4}';
    pub const PLUS: char = '\u{e3d4}';
    pub const PROHIBIT: char = '\u{e3de}';
    pub const PULSE: char = '\u{e000}';
    pub const SQUARE: char = '\u{e45e}';
    pub const STACK: char = '\u{e466}';
    pub const STACK_PLUS: char = '\u{edf6}';
    pub const SUN: char = '\u{e472}';
    pub const TAG: char = '\u{e478}';
    pub const TERMINAL_WINDOW: char = '\u{eae8}';
    pub const TRASH: char = '\u{e4a6}';
    pub const TREE_VIEW: char = '\u{ee48}';
    pub const WARNING: char = '\u{e4e0}';
    pub const X: char = '\u{e4f6}';

    /// Every glyph above, for the font and rendering checks.
    #[cfg(test)]
    pub const ALL: [char; 26] = [
        ARROW_BEND_UP_RIGHT, ARROW_DOWN, ARROW_RIGHT, ARROW_U_DOWN_LEFT, ARROW_UP, CARET_DOWN, CARET_RIGHT, CHECK, CLOUD, COPY, DOTS_SIX_VERTICAL,
        FILE, FOLDER, FOLDER_OPEN, LIST, LIST_CHECKS, MAGNIFYING_GLASS, MINUS, PROHIBIT,
        SQUARE, STACK, TAG, TERMINAL_WINDOW, TREE_VIEW, WARNING, X,
    ];
    /// The glyphs only menus use, at [`super::MENU_ICON`].
    #[cfg(test)]
    pub const MENU: [char; 29] = [
        ARROW_CIRCLE_UP, ARROW_CLOCKWISE, ARROW_COUNTER_CLOCKWISE, ARROW_SQUARE_OUT, BROOM, CHERRIES, CIRCLE_HALF,
        CLOCK_COUNTER_CLOCKWISE, CLOUD_ARROW_DOWN, CROSSHAIR, EXPORT, EYE_SLASH, FAST_FORWARD, FILE_TEXT, FOLDER_PLUS,
        FUNNEL, GEAR, GIT_DIFF, GIT_MERGE, KEYBOARD, LINK, LINK_BREAK, MOON,
        PENCIL_SIMPLE, PLUS, PULSE, STACK_PLUS, SUN, TRASH,
    ];
}

fn add_icon_font(definitions: &mut egui::FontDefinitions) {
    definitions
        .font_data
        .insert("Phosphor".into(), egui::FontData::from_static(PHOSPHOR).into());
    definitions
        .families
        .insert(egui::FontFamily::Name(ICON_FAMILY.into()), vec!["Phosphor".into()]);
}

/// egui's default fonts plus the icon font, for tests (the app gets it from [`install_windows_font`]).
#[cfg(test)]
pub fn install_icon_font(ctx: &egui::Context) {
    let mut definitions = egui::FontDefinitions::default();
    add_icon_font(&mut definitions);
    ctx.set_fonts(definitions);
}

/// Warning orange (the commit subject counter, the pushed warning, the toolbar's LFS warning).
/// High contrast has no status colors, so it takes the full text color there.
pub fn warning_color(ui: &egui::Ui) -> Color32 {
    let palette = Palette::current(ui);
    if palette.high_contrast {
        palette.text
    } else if ui.visuals().dark_mode {
        Color32::from_rgb(0xF5, 0xA6, 0x23)
    } else {
        Color32::from_rgb(0xB3, 0x5F, 0x00)
    }
}

/// The recovery banner's call-to-action hues, fixed like status colors: **Resolve** in
/// conflict orange with dark text, **Continue** in green with white text. High contrast
/// takes the selection colors for both.
pub fn resolve_control(palette: &Palette) -> (Color32, Color32) {
    if palette.high_contrast {
        (palette.active_selection, palette.selection_text)
    } else {
        (Palette::CONFLICT, Color32::from_rgb(24, 16, 4))
    }
}
pub fn continue_control(palette: &Palette) -> (Color32, Color32) {
    if palette.high_contrast {
        (palette.active_selection, palette.selection_text)
    } else {
        (Color32::from_rgb(0x23, 0x7F, 0x45), Color32::WHITE)
    }
}

/// The recovery banner's background and edge: an orange tint while something needs the
/// user (conflicts, a stop to edit, or not yet known), a green one once Continue is ready.
pub fn attention_band(palette: &Palette, dark: bool, ready: bool) -> (Color32, Color32) {
    if palette.high_contrast {
        return (palette.chrome, palette.text);
    }
    match (ready, dark) {
        (false, true) => (Color32::from_rgb(68, 48, 22), Palette::CONFLICT),
        (false, false) => (Color32::from_rgb(255, 238, 209), Color32::from_rgb(0xC9, 0x6A, 0x00)),
        (true, true) => (Color32::from_rgb(29, 60, 40), Color32::from_rgb(0x3C, 0xB3, 0x67)),
        (true, false) => (Color32::from_rgb(222, 242, 228), Color32::from_rgb(0x23, 0x7F, 0x45)),
    }
}

/// A conflict mark beside a control that leads to unresolved files (the sidebar's Local
/// Changes row, the toolbar's Commit): the conflict badge, the same triangle as in file lists.
pub fn conflict_mark(ui: &egui::Ui, center: egui::Pos2) {
    status_badge(ui, center, 'U', true, ui.visuals().dark_mode);
}

/// The icon font's family, named once: History rows and the sidebar paint icons every frame.
fn icon_family() -> egui::FontFamily {
    static FAMILY: std::sync::LazyLock<egui::FontFamily> =
        std::sync::LazyLock::new(|| egui::FontFamily::Name(ICON_FAMILY.into()));
    FAMILY.clone()
}

/// Paints an icon centred on `center`. Fonts load off the UI thread, so until the icon font
/// is installed this draws nothing rather than a placeholder box.
pub fn paint_icon(ui: &egui::Ui, center: egui::Pos2, glyph: char, size: f32, color: Color32) {
    let family = icon_family();
    if !ui.ctx().fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        return;
    }
    ui.painter().text(center, egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(size, family), color);
}

/// An icon Shovel paints: a Phosphor glyph, or Shovel's own shape where no Phosphor icon fits
/// (a style-guide exception): branch, submarine and worktree. Those are vector outlines on
/// Phosphor's grid with its stroke, painted as one flat mesh with the glyphs' coverage curve,
/// so they match the glyphs in size and weight at every scale, theme and color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Glyph(char),
    /// The one branch icon: sidebar branch rows, the header, History labels and anywhere else a
    /// branch is shown. A straight trunk between two commit rings, and a third ring level with
    /// the top one whose line curves down and left into the trunk.
    Branch,
    /// Creating a branch (the toolbar Branch button and "New branch…" rows): a small plus left
    /// of the [`Icon::Branch`] drawing, the pair centred in the box.
    NewBranch,
    Submarine,
    /// A twig: a trunk rising from the bottom that forks to three commit rings.
    Worktree,
    /// The commit subject's recent-messages button (owner's drawing): three full-width lines
    /// and a fourth, half as wide, under them, as if more items could follow.
    RecentMessages,
}

impl Icon {
    /// Paints the icon centred on `center`, `size` points tall like a glyph of that size.
    pub fn paint(self, ui: &egui::Ui, center: egui::Pos2, size: f32, color: Color32) {
        match self {
            Icon::Glyph(glyph) => paint_icon(ui, center, glyph, size, color),
            shape => {
                let painter = ui.painter();
                let transfer = ui.visuals().text_options.color_transfer_function;
                let ppp = painter.pixels_per_point();
                painter.add(outline_icon(shape, center, size, color, ppp, transfer));
            }
        }
    }
}

/// The icon of each sidebar section, on its header and on its rows. Only branches take the
/// branch icon: remotes are a cloud, submodules a submarine and worktrees a twig.
pub fn section_icon(kind: &str) -> Option<Icon> {
    Some(match kind {
        "Branches" => Icon::Branch,
        "Remotes" => Icon::Glyph(icon::CLOUD),
        "Tags" => Icon::Glyph(icon::TAG),
        "Stashes" => Icon::Glyph(icon::STACK),
        "Submodules" => Icon::Submarine,
        "Worktrees" => Icon::Worktree,
        _ => return None,
    })
}

/// Room a sidebar header leaves before its title for the section icon.
const HEADER_ICON_ROOM: f32 = 20.;

/// A sidebar section or remote title for [`collapsing_header`], with room before it for the
/// icon [`header_icon`] paints. The accessible name stays the title alone.
pub fn header_title(ui: &egui::Ui, title: egui::RichText) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    title.append_to(&mut job, ui.style(), egui::FontSelection::Style(egui::TextStyle::Button), egui::Align::Center);
    if let Some(first) = job.sections.first_mut() {
        first.leading_space = HEADER_ICON_ROOM;
    }
    job
}

/// Paints `icon` in the room [`header_title`] left on a shown header, between caret and title.
pub fn header_icon(ui: &egui::Ui, header: &egui::Response, icon: Icon, color: Color32) {
    let center = egui::pos2(header.rect.left() + ui.spacing().indent + HEADER_ICON_ROOM / 2. - 2., header.rect.center().y);
    icon.paint(ui, center, 14., color);
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_distance(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0., 1.);
    (p - (a + ab * t)).length()
}

/// Signed distance from `p` to a custom icon, in units of Phosphor's 16-unit grid (y down),
/// negative inside. Lines are Phosphor's stroke: one unit wide with round ends and joins.
/// `snap` moves a vertical or horizontal line's grid coordinate so its edge meets a physical
/// pixel edge, which keeps trunks and masts crisp at 14 and 20 points, 100 and 150 percent.
fn outline_distance(shape: Icon, p: egui::Pos2, snap: &dyn Fn(f32) -> f32) -> f32 {
    let pos = |(x, y): (f32, f32)| egui::pos2(x, y);
    let lines = |points: &[(f32, f32)]| {
        points.windows(2).map(|w| segment_distance(p, pos(w[0]), pos(w[1]))).fold(f32::MAX, f32::min) - 0.5
    };
    // A hollow commit ring, as Phosphor draws its git icons' nodes.
    const RING: f32 = 1.5;
    let ring = |(x, y): (f32, f32)| ((p - pos((x, y))).length() - RING).abs() - 0.5;
    // The branch with its trunk at `x` (5 in the plain icon).
    let branch = |x: f32| {
        let (trunk, side) = (snap(x), snap(x + 6.));
        let (top, bottom) = (snap(3.5), snap(12.5));
        // The side line leaves its ring straight down, swings left and meets the trunk
        // running down along it, like the curve of a hand-drawn branch.
        let bend = cubic_points([(side, top + RING), (side, 8.25), (trunk, 7.25), (trunk, 10.75)]);
        let trunk_line = lines(&[(trunk, top + RING), (trunk, bottom - RING)]);
        let rings = ring((trunk, top)).min(ring((trunk, bottom))).min(ring((side, top)));
        trunk_line.min(lines(&bend)).min(rings)
    };
    match shape {
        Icon::Branch => branch(5.),
        Icon::NewBranch => {
            // Plus and branch together span 0.25–15.75: a plus three units wide (four with its
            // stroke), a gap of one and a half, then the branch moved right to make room.
            let (x, y, arm) = (snap(2.25), snap(8.), 1.5);
            let plus = lines(&[(x - arm, y), (x + arm, y)]).min(lines(&[(x, y - arm), (x, y + arm)]));
            plus.min(branch(7.75))
        }
        Icon::Worktree => {
            let x = snap(8.);
            let (top, left, right) = ((x, 2.75), (snap(3.25), 6.25), (snap(12.75), 8.5));
            // A twig ends at the rim of its ring, so the ring stays hollow.
            let twig = |fork: (f32, f32), node: (f32, f32)| {
                let reach = pos(node) - (pos(node) - pos(fork)).normalized() * RING;
                lines(&[fork, (reach.x, reach.y)])
            };
            let stem = lines(&[(x, 15.), (x, top.1 + RING)]);
            let twigs = twig((x, 9.5), left).min(twig((x, 12.5), right));
            stem.min(twigs).min(ring(top)).min(ring(left)).min(ring(right))
        }
        Icon::Submarine => {
            // A capsule hull with three portholes, a small conning tower towards the bow, and
            // a tail ending in the propeller's upright stroke.
            let y = 9.5;
            let hull = (segment_distance(p, pos((3.5, y)), pos((10., y))) - 2.5).abs() - 0.5;
            let (fore, aft, stern) = (snap(4.75), snap(7.75), snap(15.));
            let tower = lines(&[(fore, y - 2.5), (fore, 4.5), (aft, 4.5), (aft, y - 2.5)]);
            let tail = lines(&[(12.5, y), (stern, y)]).min(lines(&[(stern, y - 1.75), (stern, y + 1.75)]));
            // Three units apart, so a pixel of hull color stays between them at 14 points.
            let ports = [3.75, 6.75, 9.75].map(|x| (p - pos((snap(x), y))).length() - 0.7).into_iter().fold(f32::MAX, f32::min);
            hull.min(tower).min(tail).min(ports)
        }
        Icon::RecentMessages => {
            let (left, right) = (2.5, 13.5);
            let full = [3.5, 6.5, 9.5].map(|y| lines(&[(left, snap(y)), (right, snap(y))])).into_iter().fold(f32::MAX, f32::min);
            full.min(lines(&[(left, snap(12.5)), (8., snap(12.5))]))
        }
        Icon::Glyph(_) => f32::MAX,
    }
}

/// A cubic Bézier through four control points, flattened to a polyline for [`outline_distance`].
fn cubic_points([a, b, c, d]: [(f32, f32); 4]) -> [(f32, f32); 17] {
    std::array::from_fn(|i| {
        let t = i as f32 / 16.;
        let u = 1. - t;
        let weights = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
        let mix = |pick: fn((f32, f32)) -> f32| [a, b, c, d].iter().zip(weights).map(|(&p, w)| pick(p) * w).sum::<f32>();
        (mix(|p| p.0), mix(|p| p.1))
    })
}

/// A custom icon as one mesh over the physical pixels around it: each vertex sits on a pixel
/// centre and carries that pixel's coverage of the outline, so edges are anti-aliased like a
/// glyph's, no two triangles overlap and a translucent color stays even. Coverage becomes alpha
/// through `transfer`, the curve the theme gives glyphs, so the stroke is as heavy as theirs.
/// The centre moves to the nearest physical pixel corner, so snapped lines land the same way
/// wherever the icon is drawn.
fn outline_icon(
    shape: Icon,
    center: egui::Pos2,
    size: f32,
    color: Color32,
    pixels_per_point: f32,
    transfer: egui::epaint::FontColorTransferFunction,
) -> egui::Shape {
    let center = egui::pos2(
        (center.x * pixels_per_point).round() / pixels_per_point,
        (center.y * pixels_per_point).round() / pixels_per_point,
    );
    let unit = size / 16.;
    // Physical pixels per grid unit; a one-unit line is this wide.
    let scale = unit * pixels_per_point;
    let snap = |v: f32| (((v - 8.) * scale - scale / 2.).round() + scale / 2.) / scale + 8.;
    let distance = |p| outline_distance(shape, p, &snap);
    let left = ((center.x - size / 2.) * pixels_per_point).floor() - 1.;
    let top = ((center.y - size / 2.) * pixels_per_point).floor() - 1.;
    let n = (size * pixels_per_point).ceil() as usize + 3;
    let mut mesh = egui::Mesh::default();
    let mut coverage = Vec::with_capacity(n * n);
    for row in 0..n {
        for column in 0..n {
            let pixel = egui::pos2(
                (left + column as f32 + 0.5) / pixels_per_point,
                (top + row as f32 + 0.5) / pixels_per_point,
            );
            let grid = ((pixel - center) / unit + egui::vec2(8., 8.)).to_pos2();
            let alpha = transfer.alpha_from_coverage(0.5 - distance(grid) * unit * pixels_per_point);
            coverage.push(alpha);
            mesh.colored_vertex(pixel, color.gamma_multiply(alpha));
        }
    }
    for row in 0..n - 1 {
        for column in 0..n - 1 {
            let corners = [row * n + column, row * n + column + 1, (row + 1) * n + column, (row + 1) * n + column + 1];
            if corners.iter().any(|&i| coverage[i] > 0.) {
                let [a, b, c, d] = corners.map(|i| i as u32);
                mesh.add_triangle(a, b, d);
                mesh.add_triangle(a, d, c);
            }
        }
    }
    egui::Shape::mesh(mesh)
}

/// Size of the carets on disclosure headers, drop-down boxes and submenu items.
const SMALL_CARET: f32 = 12.;

/// The icon for [`egui::CollapsingHeader::icon`]: a caret pointing right while closed and
/// down while open, in the header's text color.
pub fn collapsing_caret(ui: &mut egui::Ui, openness: f32, response: &egui::Response) {
    let color = ui.style().interact(response).fg_stroke.color;
    let glyph = if openness < 0.5 { icon::CARET_RIGHT } else { icon::CARET_DOWN };
    paint_icon(ui, response.rect.center(), glyph, SMALL_CARET, color);
}

/// An [`egui::CollapsingHeader`] with the [`collapsing_caret`] instead of egui's triangle.
pub fn collapsing_header(text: impl Into<egui::WidgetText>) -> egui::CollapsingHeader {
    egui::CollapsingHeader::new(text).icon(collapsing_caret)
}

/// The icon for [`egui::ComboBox::icon`]: a down caret in the box's text color.
pub fn combo_caret(ui: &egui::Ui, rect: egui::Rect, visuals: &egui::style::WidgetVisuals, _open: bool) {
    paint_icon(ui, rect.center(), icon::CARET_DOWN, SMALL_CARET, visuals.fg_stroke.color);
}

/// [`egui::Ui::menu_button`], but a submenu item inside a menu ends in a right caret instead
/// of egui's triangle.
pub fn submenu<'a, R>(
    ui: &mut egui::Ui,
    atoms: impl egui::IntoAtoms<'a>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    if !egui::containers::menu::is_in_menu(ui) {
        return ui.menu_button(atoms, contents);
    }
    let caret: egui::Atom<'static> = egui::AtomKind::closure(|ui, _| {
        let size = egui::Vec2::splat(ui.spacing().icon_width);
        let paint = |ui: &egui::Ui, args: egui::AtomPaintArgs| {
            paint_icon(ui, args.rect.center(), icon::CARET_RIGHT, SMALL_CARET, args.fallback_text_color);
        };
        egui::IntoSizedResult {
            intrinsic_size: size,
            sized: egui::SizedAtomKind::Paint { paint: std::sync::Arc::new(paint), size },
        }
    })
    .into();
    let button = egui::Button::new(atoms).right_text(caret);
    let (response, inner) = egui::containers::menu::SubMenuButton::from_button(button).ui(ui, contents);
    egui::InnerResponse::new(inner.map(|inner| inner.inner), response)
}

pub fn install_windows_font(ctx: &egui::Context) {
    let mut definitions = egui::FontDefinitions::default();
    add_icon_font(&mut definitions);
    let Some(system) = std::env::var_os("SystemRoot") else {
        ctx.set_fonts(definitions);
        return;
    };
    let path = std::path::PathBuf::from(system).join("Fonts");
    if let Some(data) = read_windows_font(&path.join("segoeui.ttf")) {
        definitions.font_data.insert("Segoe UI".into(), data.into());
        definitions
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "Segoe UI".into());
    }
    if let Some(data) = read_windows_font(&path.join("segoeuib.ttf")) {
        definitions
            .font_data
            .insert("Segoe UI Bold".into(), data.into());
        let mut family = definitions.families[&egui::FontFamily::Proportional].clone();
        family.insert(0, "Segoe UI Bold".into());
        definitions
            .families
            .insert(egui::FontFamily::Name("author-avatar-bold".into()), family);
    }
    ctx.set_fonts(definitions);
    ctx.request_repaint();
}

fn read_windows_font(path: &std::path::Path) -> Option<egui::FontData> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    const MAX: u64 = 8 * 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX && bytes.get(..4) == Some(&[0, 1, 0, 0]))
        .then(|| egui::FontData::from_owned(bytes))
}

/// Segoe UI Bold at `size`, or the regular face where Windows lacks it.
pub fn bold_font(ctx: &egui::Context, size: f32) -> egui::FontId {
    avatar_bold_font(ctx, size).unwrap_or_else(|| egui::FontId::proportional(size))
}

pub fn avatar_bold_font(ctx: &egui::Context, size: f32) -> Option<egui::FontId> {
    // Named once: every History row paints an avatar every frame.
    static FAMILY: std::sync::LazyLock<egui::FontFamily> =
        std::sync::LazyLock::new(|| egui::FontFamily::Name("author-avatar-bold".into()));
    let family = FAMILY.clone();
    ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family))
        .then_some(egui::FontId::new(size, family))
}

/// Side of the square file status badge, in points (style guide: File status badges).
pub const BADGE_SIZE: f32 = 16.;

/// Whole-pixel geometry of a status badge centred on `center` at `ppp` pixels per point: the
/// square, and the horizontal and vertical bars of `+` (`−` is the horizontal bar alone).
/// Every edge lands on a whole pixel at any scale (a font `+` blurs or skews at 125–130%).
/// Bar thickness and length share a parity, so the `+` is symmetric; when the side has the
/// other parity the mark sits half a pixel off centre, as a hinted glyph would.
fn badge_geometry(center: egui::Pos2, ppp: f32) -> (egui::Rect, egui::Rect, egui::Rect) {
    // The integer nearest to `ideal` with the parity of `like`.
    let near = |ideal: f32, like: f32| {
        let down = ideal.floor();
        let down = if (down - like).rem_euclid(2.) == 0. { down } else { down - 1. };
        if ideal - down > 1. { down + 2. } else { down }
    };
    let side = (BADGE_SIZE * ppp).round();
    // About the stroke weight of the badge letters.
    let bar = (1.25 * ppp).round().max(1.);
    let arm = near(BADGE_SIZE * 0.5 * ppp, bar);
    let min = (center.to_vec2() * ppp - egui::vec2(side, side) / 2.).round();
    let px = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size((min + egui::vec2(x, y)).to_pos2() / ppp, egui::vec2(w, h) / ppp)
    };
    let (inset, bar_inset) = (((side - arm) / 2.).floor(), ((side - bar) / 2.).floor());
    (
        px(0., 0., side, side),
        px(inset, bar_inset, arm, bar),
        px(bar_inset, inset, bar, arm),
    )
}

/// The shared file status badge, centred on `center`: a rounded square with a centred glyph
/// (`M`, `+`, `−`, `R`, `C`, `T`), or an orange warning triangle with `!` for a conflict.
/// The square and the `+` and `−` marks are vector shapes on the pixel grid.
pub fn status_badge(ui: &egui::Ui, center: egui::Pos2, code: char, conflicted: bool, on_dark: bool) {
    let palette = Palette::current(ui);
    let (rect, across, down) = badge_geometry(center, ui.ctx().pixels_per_point());
    let painter = ui.painter().with_clip_rect(rect.expand(1.).intersect(ui.clip_rect()));
    let outline = egui::Stroke::new(if palette.high_contrast { 1. } else { 0. }, palette.text);
    let ink = if palette.high_contrast { palette.text } else { Color32::BLACK };
    if conflicted {
        let r = rect.shrink(0.5);
        let points = vec![egui::pos2(r.center().x, r.top()), r.right_bottom(), r.left_bottom()];
        let fill = if palette.high_contrast { palette.canvas } else { Palette::CONFLICT };
        painter.add(egui::Shape::convex_polygon(points, fill, outline));
        // The mark sits in the wide lower part of the triangle.
        let lower = egui::Rect::from_min_max(egui::pos2(r.left(), r.top() + r.height() * 0.3), r.max);
        centered_glyph(&painter, lower, "!", egui::FontId::proportional(type_scale::SMALL), ink);
        return;
    }
    let fill = if palette.high_contrast { palette.canvas } else { Palette::change_status(code, on_dark) };
    painter.rect(rect, f32::from(radius::SMALL), fill, outline, egui::StrokeKind::Inside);
    match code {
        'A' => {
            painter.rect_filled(across, 0., ink);
            painter.rect_filled(down, 0., ink);
        }
        'D' => {
            painter.rect_filled(across, 0., ink);
        }
        other => centered_glyph(&painter, rect, &other.to_string(), egui::FontId::monospace(type_scale::SMALL), ink),
    }
}

/// Centres a glyph's ink, not its line box, so letters do not sit low or to one side.
fn centered_glyph(painter: &egui::Painter, rect: egui::Rect, glyph: &str, font: egui::FontId, color: Color32) {
    let galley = painter.layout_no_wrap(glyph.to_owned(), font, color);
    let ink = galley.mesh_bounds;
    let position = rect.center() - ink.center().to_vec2();
    let ppp = painter.pixels_per_point();
    painter.galley((position.to_vec2() * ppp).round().to_pos2() / ppp, galley, color);
}

#[cfg(test)]
mod contrast_tests {
    use super::*;

    fn ratio(a: Color32, b: Color32) -> f32 {
        let luminance = |color: Color32| {
            let [r, g, b, _] = egui::Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// A focused text field's last outline is the focus color, distinct from the field and the
    /// panel around it, in Light, Dark and both high contrast schemes; selected text keeps its
    /// own color.
    #[test]
    fn a_focused_text_field_shows_a_visible_outline_in_every_theme() {
        let themes = [
            ("Light", true, Palette::for_mode(false)),
            ("Dark", false, Palette::for_mode(true)),
            ("Aquatic", false, Palette::for_mode(true).with_contrast(ContrastColors::AQUATIC)),
            ("Desert", true, Palette::for_mode(false).with_contrast(ContrastColors::DESERT)),
        ];
        for (name, light, p) in themes {
            let ctx = egui::Context::default();
            apply_palette(&ctx, light, p);
            let id = egui::Id::unique("focused-text-field-test");
            ctx.memory_mut(|memory| memory.request_focus(id));
            let mut text = "beacon".to_owned();
            let mut rect = egui::Rect::NOTHING;
            let mut fill = Color32::TRANSPARENT;
            let mut output = None;
            for _ in 0..2 {
                let out = ctx.run_ui(Default::default(), |ui| {
                    let response = text_field(ui, egui::TextEdit::singleline(&mut text).id(id));
                    assert!(response.has_focus(), "{name}: the field has no focus");
                    (rect, fill) = (response.rect, ui.visuals().text_edit_bg_color());
                });
                if let Some(previous) = output.replace(out) {
                    egui::FullOutput::drop_without_applying_deltas(previous);
                }
            }
            let mut out = output.unwrap();
            let outline = std::mem::take(&mut out.shapes)
                .into_iter()
                .rev()
                .find_map(|clipped| match clipped.shape {
                    egui::Shape::Rect(shape) if shape.rect == rect && shape.stroke.width > 0. => Some(shape.stroke.color),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{name}: no outline"));
            out.drop_without_applying_deltas();
            assert_eq!(outline, p.focus, "{name}");
            for under in [fill, p.panel, p.canvas] {
                assert!(ratio(outline, under) >= 3., "{name}: outline {outline:?} on {under:?} has contrast {:.2}", ratio(outline, under));
            }
            assert_eq!(ctx.global_style().visuals.selection.stroke.color, p.selection_text, "{name}: selected text changed");
        }
    }

    /// Every stroked rectangle in `shapes`, as (rect, stroke), in paint order.
    fn stroked_rects(shapes: Vec<egui::epaint::ClippedShape>) -> Vec<(egui::Rect, Stroke)> {
        fn walk(shape: egui::Shape, out: &mut Vec<(egui::Rect, Stroke)>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.into_iter().for_each(|shape| walk(shape, out)),
                egui::Shape::Rect(rect) if rect.stroke.width > 0. => out.push((rect.rect, rect.stroke)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.into_iter().for_each(|clipped| walk(clipped.shape, &mut out));
        out
    }

    /// A plain, an accent-filled and a red button, each with and without keyboard focus: focus
    /// paints no blue outline (nor any stroke outside the button) and changes the button's own
    /// border, to another color in Light and Dark and a wider one in high contrast. The focus
    /// border keeps 3:1 against the dialog behind it.
    #[test]
    fn a_focused_button_strengthens_its_own_border_and_paints_no_blue_outline() {
        let themes = [
            ("Light", true, Palette::for_mode(false)),
            ("Dark", false, Palette::for_mode(true)),
            ("Aquatic", false, Palette::for_mode(true).with_contrast(ContrastColors::AQUATIC)),
            ("Desert", true, Palette::for_mode(false).with_contrast(ContrastColors::DESERT)),
        ];
        let blues = [Palette::for_mode(false).focus, Palette::for_mode(true).focus];
        for (name, light, p) in themes {
            for kind in ["plain", "accent", "danger"] {
                // The button's border, unfocused then focused.
                let mut borders = Vec::new();
                for focused in [false, true] {
                    let ctx = egui::Context::default();
                    apply_palette(&ctx, light, p);
                    let id = egui::Id::unique(("focused-button-test", kind));
                    let mut rect = egui::Rect::NOTHING;
                    let mut output = None;
                    for _ in 0..3 {
                        let out = ctx.run_ui(Default::default(), |ui| {
                            ui.add_space(20.);
                            ui.horizontal(|ui| {
                                ui.add_space(20.);
                                let response = ui.push_id(id, |ui| match kind {
                                    "plain" => ui.add(egui::Button::new("Cancel")),
                                    "accent" => {
                                        let (fill, text) = p.accent_control(!light);
                                        filled_button(ui, true, egui::Button::new(egui::RichText::new("Fetch").color(text)), fill)
                                    }
                                    _ => danger_button(ui, true, "Discard"),
                                });
                                let response = response.inner;
                                if focused {
                                    response.request_focus();
                                }
                                rect = response.rect;
                            });
                        });
                        if let Some(previous) = output.replace(out) {
                            egui::FullOutput::drop_without_applying_deltas(previous);
                        }
                    }
                    let mut out = output.unwrap();
                    let strokes = stroked_rects(std::mem::take(&mut out.shapes));
                    out.drop_without_applying_deltas();
                    for (shape, stroke) in &strokes {
                        if !p.high_contrast {
                            assert!(!blues.contains(&stroke.color), "{name} {kind} focused={focused}: blue stroke {stroke:?}");
                        }
                        assert!(rect.expand(0.5).contains_rect(*shape), "{name} {kind}: a stroke outside the button, {shape:?} around {rect:?}");
                    }
                    let border = strokes
                        .iter()
                        .rev()
                        .find(|(shape, _)| (shape.min - rect.min).length() < 0.5 && (shape.max - rect.max).length() < 0.5)
                        .map(|(_, stroke)| *stroke)
                        .unwrap_or_else(|| panic!("{name} {kind} focused={focused}: no border"));
                    borders.push(border);
                }
                let (rest, focus) = (borders[0], borders[1]);
                if p.high_contrast {
                    assert!(focus.width > rest.width, "{name} {kind}: focus {focus:?} is no wider than rest {rest:?}");
                } else {
                    assert_ne!(focus.color, rest.color, "{name} {kind}: focus keeps the resting border color");
                }
                assert!(ratio(focus.color, p.panel) >= 3., "{name} {kind}: focus {focus:?} on the dialog has contrast {:.2}", ratio(focus.color, p.panel));
            }
        }
    }

    /// Each text, icon and flat shape `paint` draws with the pointer resting on it (or not),
    /// as (what, its color, the fill under its centre).
    fn inks(ctx: &egui::Context, hover: bool, paint: &dyn Fn(&mut egui::Ui) -> egui::Rect) -> Vec<(String, Color32, Color32)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 120.));
        let run = |events| ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            ui.set_width(300.);
            paint(ui);
        });
        let mut rect = egui::Rect::NOTHING;
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            ui.set_width(300.);
            rect = paint(ui);
        });
        output.drop_without_applying_deltas();
        let pointer = if hover { rect.center() } else { egui::pos2(390., 115.) };
        run(vec![egui::Event::PointerMoved(pointer)]).drop_without_applying_deltas();
        let mut output = run(vec![]);
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        let canvas = Palette::current_in(ctx).canvas;
        let mut fills: Vec<(egui::Rect, Color32)> = vec![];
        let mut inks = vec![];
        let mut stack: Vec<egui::Shape> = shapes.into_iter().rev().map(|clipped| clipped.shape).collect();
        while let Some(shape) = stack.pop() {
            let under = |at: egui::Pos2, fills: &[(egui::Rect, Color32)]| {
                fills.iter().rev().find(|(rect, _)| rect.contains(at)).map_or(canvas, |(_, fill)| *fill)
            };
            match shape {
                egui::Shape::Vec(shapes) => stack.extend(shapes.into_iter().rev()),
                egui::Shape::Rect(rect) if rect.fill.a() == 255 => fills.push((rect.rect, rect.fill)),
                egui::Shape::Text(text) if !text.galley.text().trim().is_empty() => {
                    let section = text.galley.job.sections.first().map_or(text.fallback_color, |s| s.format.color);
                    let color = text.override_text_color.unwrap_or(if section == Color32::PLACEHOLDER { text.fallback_color } else { section });
                    let at = text.visual_bounding_rect().center();
                    inks.push((text.galley.text().to_owned(), color, under(at, &fills)));
                }
                egui::Shape::Mesh(mesh) => {
                    if let Some(vertex) = mesh.vertices.iter().find(|v| v.color.a() > 200) {
                        let at = mesh.calc_bounds().center();
                        inks.push(("a flat icon".to_owned(), vertex.color, under(at, &fills)));
                    }
                }
                _ => {}
            }
        }
        inks
    }

    #[test]
    fn high_contrast_text_and_icons_stay_legible_on_hover_highlight_selection_and_window() {
        type Paint = Box<dyn Fn(&mut egui::Ui) -> egui::Rect>;
        let cases: Vec<(&str, bool, Paint)> = vec![
            ("hovered tab", true, Box::new(|ui| accent_tab(ui, false, "Changed files").rect)),
            ("hovered selected tab", true, Box::new(|ui| accent_tab(ui, true, "Commit").rect)),
            ("hovered branch row", true, Box::new(|ui| {
                let tracking = Tracking { ahead: 2, behind: 1, ..Default::default() };
                tracked_reference_row(ui, RowState::default(), "main", "Branches", &tracking).rect
            })),
            ("selected branch row", false, Box::new(|ui| {
                tracked_reference_row(ui, RowState { selected: true, ..Default::default() }, "main", "Branches", &Tracking::default()).rect
            })),
            ("hovered destructive menu item", true, Box::new(|ui| crate::context_menu::danger_item(ui, "Discard", None, true).rect)),
            ("bold and secondary text", false, Box::new(|ui| {
                ui.label(egui::RichText::new("Ada Lovelace").strong());
                ui.label(egui::RichText::new("2 commits").weak()).rect
            })),
            ("hovered button", true, Box::new(|ui| ui.button("Fetch").rect)),
            ("hovered toolbar count", true, Box::new(|ui| action_with_count(ui, "Stashes", true, Some(("3", "Stashes"))).rect)),
            ("hovered Sync", true, Box::new(|ui| {
                crate::operations::sync_button::sync_button(ui, "Sync", crate::operations::sync_button::SyncState::Changes, 1, 2, true, "Sync").rect
            })),
        ];
        for (scheme, colors) in [("Aquatic", ContrastColors::AQUATIC), ("Desert", ContrastColors::DESERT)] {
            let ctx = egui::Context::default();
            install_icon_font(&ctx);
            force_contrast(Some(colors));
            apply(&ctx, false);
            force_contrast(None);
            ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
            assert!(Palette::current_in(&ctx).high_contrast);
            for (case, hover, paint) in &cases {
                let inks = inks(&ctx, *hover, paint.as_ref());
                assert!(!inks.is_empty(), "{scheme}, {case}: nothing painted");
                for (what, ink, under) in inks {
                    let needed = if what == "a flat icon" { 3. } else { 4.5 };
                    assert!(
                        ratio(ink, under) >= needed,
                        "{scheme}, {case}: {what:?} in {ink:?} on {under:?} has contrast {:.2}",
                        ratio(ink, under)
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod native_caption_tests {
    use super::*;

    #[test]
    fn accent_presets_keep_control_text_legible_and_semantic_colors_unchanged() {
        let luminance = |color: Color32| {
            let linear = egui::Rgba::from(color);
            0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
        };
        for dark in [true, false] {
            let base = Palette::for_mode(dark);
            for preset in AccentPreset::ALL {
                let palette = base.with_accent(preset, dark);
                let (fill, text) = palette.accent_control(dark);
                let light = luminance(fill).max(luminance(text));
                let shade = luminance(fill).min(luminance(text));
                assert!((light + 0.05) / (shade + 0.05) >= 4.5, "{preset:?}");
                assert_eq!(fill, palette.accent);
                assert_eq!(palette.diff_added_text, base.diff_added_text);
                assert_eq!(palette.diff_removed_text, base.diff_removed_text);
                let mut contrast = palette;
                contrast.high_contrast = true;
                assert_eq!(
                    contrast.accent_control(dark),
                    (base.active_selection, base.selection_text)
                );
            }
        }
    }

    #[test]
    fn selected_rows_are_inset_blocks_square_only_where_a_selected_neighbour_joins() {
        let row = egui::Rect::from_min_size(egui::pos2(10., 40.), egui::vec2(200., 22.));
        let m = radius::MEDIUM;
        for ((above, below), (top, bottom)) in
            [((false, false), (m, m)), ((false, true), (m, 0)), ((true, true), (0, 0)), ((true, false), (0, m))]
        {
            let (block, corners) = row_selection_shape(row, above, below);
            assert_eq!(block, egui::Rect::from_min_max(egui::pos2(14., 40.), egui::pos2(206., 62.)));
            assert_eq!(corners, egui::CornerRadius { nw: top, ne: top, sw: bottom, se: bottom });
        }
    }

    #[test]
    fn row_hover_is_a_quiet_tint_in_light_and_never_a_second_selection() {
        let luminance = |color: Color32| {
            let linear = egui::Rgba::from(color);
            0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
        };
        let ratio = |a: Color32, b: Color32| {
            let (light, shade) = (luminance(a).max(luminance(b)), luminance(a).min(luminance(b)));
            (light + 0.05) / (shade + 0.05)
        };
        let light = Palette::for_mode(false);
        // Close to the white list, far from the selection, and the row keeps its own text.
        assert!(ratio(light.row_hover, light.canvas) < 1.25);
        assert!(ratio(light.row_hover, light.selected) > 3.);
        assert!(ratio(light.row_hover, light.active_selection) > 3.);
        assert_eq!(light.row_hover_text(light.history_text), light.history_text);
        assert!(ratio(light.row_hover, light.history_text) >= 4.5);
        let dark = Palette::for_mode(true);
        assert_ne!(dark.row_hover, dark.selected);
        assert_eq!(dark.row_hover_text(dark.text), dark.selection_text);
    }

    #[test]
    fn app_dialog_close_highlights_the_hit_target_and_keeps_disabled_close_inert() {
        use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};
        for light in [false, true] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            apply_palette(&ctx, light, Palette::for_mode(!light));
            let mut open = true;
            let frame = |open: &mut bool, enabled, events| {
                ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 600.))),
                        events,
                        ..Default::default()
                    },
                    |_| {
                        let window = egui::Window::new("Dialog fixture")
                            .resizable(false)
                            .fade_in(false)
                            .fixed_pos(egui::pos2(130., 145.))
                            .enabled(enabled);
                        show_closable_window(&ctx, window, "Dialog fixture", open, |ui| {
                            ui.label("Dialog contents");
                        });
                    },
                )
            };
            frame(&mut open, true, vec![]).drop_without_applying_deltas();
            let mut output = frame(&mut open, true, vec![]);
            let tree = output.platform_output.accesskit_update.take();
            let close = crate::strings::text("WindowClose");
            let bounds = tree
                .as_ref()
                .and_then(|tree| {
                    tree.nodes.iter().find_map(|(_, node)| {
                        (node.label() == Some(&close))
                            .then(|| node.bounds())
                            .flatten()
                    })
                });
            // Release each frame before asserting on what it painted.
            let painted = |mut output: egui::FullOutput| {
                let shapes = std::mem::take(&mut output.shapes);
                output.drop_without_applying_deltas();
                shapes
            };
            let shown = painted(output);
            let bounds = bounds.unwrap();
            let point = egui::pos2(
                ((bounds.x0 + bounds.x1) / 2.) as f32,
                ((bounds.y0 + bounds.y1) / 2.) as f32,
            );
            let highlighted = |shapes: &[egui::epaint::ClippedShape]| {
                shapes.iter().any(|shape| {
                    matches!(&shape.shape,
                    egui::Shape::Rect(rect) if rect.rect.contains(point)
                        && rect.fill == Color32::from_rgb(196, 43, 28))
                })
            };
            assert!(!highlighted(&shown));
            assert!(highlighted(&painted(frame(&mut open, true, vec![Event::PointerMoved(point)]))));
            let click = |pressed| Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            assert!(!highlighted(&painted(frame(&mut open, false, vec![]))));
            for pressed in [true, false] {
                frame(&mut open, false, vec![click(pressed)]).drop_without_applying_deltas();
            }
            assert!(open);
            frame(&mut open, true, vec![]).drop_without_applying_deltas();
            for pressed in [true, false] {
                frame(&mut open, true, vec![click(pressed)]).drop_without_applying_deltas();
            }
            assert!(!open);
        }
    }

    #[test]
    fn native_caption_theme_follows_user_appearance_and_system_contrast_in_each_window() {
        use egui::{
            SystemTheme::{Dark, Light, SystemDefault},
            ViewportCommand, ViewportId,
        };
        let ctx = egui::Context::default();
        let root = ViewportId::ROOT;
        let child = ViewportId::from_hash_of("theme-dialog");
        let draw = |id| {
            let mut input = egui::RawInput {
                viewport_id: id,
                ..Default::default()
            };
            input.viewports.entry(root).or_default();
            input.viewports.entry(child).or_default().parent = Some(root);
            let output = ctx.run_ui(input, |_| {});
            let commands: Vec<_> = output
                .viewport_output
                .get(&id)
                .into_iter()
                .flat_map(|v| &v.commands)
                .filter_map(|cmd| match cmd {
                    ViewportCommand::SetTheme(theme) => Some(*theme),
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            commands
        };
        for (light, contrast, theme) in [
            (false, false, Dark),
            (true, false, Light),
            (true, true, SystemDefault),
            (false, false, Dark),
        ] {
            let mut p = Palette::for_mode(!light);
            p.high_contrast = contrast;
            apply_palette(&ctx, light, p);
            for id in [root, child] {
                assert_eq!(draw(id), [theme]);
                assert!(draw(id).is_empty());
            }
        }
    }
}

/// The square of an Added status badge among painted shapes. The `+` is drawn as bars, not text.
#[cfg(test)]
pub fn added_badge_rect(shape: &egui::Shape) -> Option<egui::Rect> {
    match shape {
        egui::Shape::Rect(r) if [true, false].iter().any(|dark| r.fill == Palette::change_status('A', *dark)) => Some(r.rect),
        _ => None,
    }
}

#[cfg(test)]
mod badge_tests {
    use super::*;

    #[test]
    fn badge_squares_and_marks_sit_on_whole_pixels_and_centred_at_any_scale() {
        let whole = |v: f32| (v - v.round()).abs() < 0.001;
        for percent in 70..=200 {
            let ppp = percent as f32 / 100.;
            for center in [egui::pos2(40., 30.), egui::pos2(40.3, 30.65)] {
                let (square, across, down) = badge_geometry(center, ppp);
                for rect in [square, across, down] {
                    let px = [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(|v| v * ppp);
                    assert!(px.into_iter().all(whole), "{percent}%: {rect:?} is off the pixel grid");
                    assert!(rect.width() * ppp > 0.999 && rect.height() * ppp > 0.999);
                }
                assert!((square.width() - BADGE_SIZE).abs() * ppp <= 0.501, "{percent}%: {square:?}");
                assert!((square.center() - center).length() * ppp <= 1.001, "{percent}%");
                // The `+` is symmetric and at most half a pixel off the square's centre per axis.
                assert!((across.center() - down.center()).length() < 0.001, "{percent}%");
                assert!((across.size() - egui::vec2(down.height(), down.width())).length() < 0.001);
                let off = (across.center() - square.center()) * ppp;
                assert!(off.x.abs() <= 0.501 && off.y.abs() <= 0.501, "{percent}%: {across:?} in {square:?}");
            }
        }
    }

    #[test]
    fn status_glyphs_sit_centered_in_badges_at_100_and_150_percent() {
        for zoom in [1., 1.3, 1.5] {
            for (code, conflicted) in [('M', false), ('A', false), ('D', false), ('R', false), ('U', true)] {
                let ctx = egui::Context::default();
                ctx.set_zoom_factor(zoom);
                let center = egui::pos2(40., 30.);
                let output = ctx.run_ui(Default::default(), |ui| status_badge(ui, center, code, conflicted, false));
                let glyph = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.pos + text.galley.mesh_bounds.center().to_vec2()),
                    _ => None,
                });
                let square = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if (rect.rect.width() - BADGE_SIZE).abs() * zoom <= 1. => Some(rect.rect),
                    _ => None,
                });
                output.drop_without_applying_deltas();
                assert_eq!(square.is_some(), !conflicted, "{code}: a conflict is a triangle, every other status a square");
                // `+` and `−` are drawn bars, not text; letters are text.
                assert_eq!(glyph.is_some(), !matches!(code, 'A' | 'D'), "{code}");
                if let (Some(ink), Some(square)) = (glyph, square) {
                    // Positions snap to whole pixels, so an odd ink width leaves at most a pixel per axis.
                    let off = ink - square.center();
                    assert!(off.x.abs() * zoom <= 1. && off.y.abs() * zoom <= 1., "{code} at {zoom}: glyph ink {ink:?} is off the badge centre");
                }
            }
        }
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn a_branch_row_draws_ahead_and_behind_as_arrows_and_reads_them_as_words() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        install_icon_font(&ctx);
        ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
        let tracking = Tracking { ahead: 2, behind: 1, ..Default::default() };
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(240.);
            tracked_reference_row(ui, RowState::default(), "main", "Branches", &tracking);
        });
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        let tree = out.platform_output.accesskit_update.take().unwrap();
        out.drop_without_applying_deltas();
        for painted in [icon::ARROW_UP.to_string(), "2".into(), icon::ARROW_DOWN.to_string(), "1".into()] {
            assert!(texts.contains(&painted), "{painted:?} missing from {texts:?}");
        }
        assert!(!texts.iter().any(|text| text.contains(['↑', '↓'])), "{texts:?}");
        assert!(
            tree.nodes.iter().any(|(_, node)| node.label() == Some("main, 2 ahead, 1 behind")),
            "the row reads its counts as words"
        );
    }

    #[test]
    fn each_sidebar_section_has_its_own_icon_and_only_branches_take_the_branch_icon() {
        let sections = ["Branches", "Remotes", "Tags", "Stashes", "Submodules", "Worktrees"];
        let icons = sections.map(|key| section_icon(key).unwrap_or_else(|| panic!("{key} has no icon")));
        assert_eq!(icons, [
            Icon::Branch,
            Icon::Glyph(icon::CLOUD),
            Icon::Glyph(icon::TAG),
            Icon::Glyph(icon::STACK),
            Icon::Submarine,
            Icon::Worktree,
        ]);
        // Shovel's own icons fill Phosphor's box like its glyphs and sit on their centre: the
        // branch and the twig tall and narrower, the submarine as wide as the cloud and low.
        let ctx = icon_context(1.);
        let ink = |shape: Icon| {
            let paint = |ui: &mut egui::Ui| shape.paint(ui, egui::pos2(40., 30.), 16., Color32::WHITE);
            let (meshes, _, _) = icon_meshes(&ctx, true, &paint);
            meshes
                .iter()
                .flat_map(|mesh| mesh.vertices.iter().filter(|v| v.color.a() > 127).map(|v| v.pos))
                .fold(egui::Rect::NOTHING, |rect, pos| rect.union(egui::Rect::from_center_size(pos, egui::Vec2::ZERO)))
        };
        for (shape, width, height) in [(Icon::Branch, 9.0..=11., 12.0..=14.), (Icon::Worktree, 11.0..=13., 13.0..=15.), (Icon::Submarine, 13.0..=16., 6.0..=8.)] {
            let ink = ink(shape);
            let center = ink.center() - egui::pos2(40., 30.);
            assert!(width.contains(&ink.width()) && height.contains(&ink.height()), "{shape:?} ink {ink:?}");
            assert!(center.length() <= 1., "{shape:?} sits {center:?} off its centre");
        }
        let paint = |ui: &mut egui::Ui| Icon::Submarine.paint(ui, egui::pos2(40., 30.), 16., Color32::WHITE);
        // Its edges take the glyphs' coverage curve: heavier on dark, where egui thickens text.
        let total_alpha = |dark: bool| {
            ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
            let (meshes, _, _) = icon_meshes(&ctx, true, &paint);
            meshes.iter().flat_map(|mesh| mesh.vertices.iter().map(|v| f32::from(v.color.a()))).sum::<f32>()
        };
        let (dark, light) = (total_alpha(true), total_alpha(false));
        assert!(dark > light * 1.1, "dark {dark} vs light {light}");
    }

    #[test]
    fn the_bundled_icon_font_has_every_glyph_shovel_draws() {
        let ctx = egui::Context::default();
        install_icon_font(&ctx);
        ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
        let font = egui::FontId::new(16., egui::FontFamily::Name(ICON_FAMILY.into()));
        for glyph in icon::ALL.into_iter().chain(icon::MENU) {
            assert!(ctx.fonts_mut(|fonts| fonts.has_glyph(&font, glyph)), "missing U+{:04X}", glyph as u32);
        }
    }

    /// The highest alpha anywhere in `meshes` after blending every triangle over each sample
    /// (a quarter physical pixel apart), and the highest single vertex alpha. Overlapping
    /// translucent triangles push the first above the second; that is a visible darker seam.
    fn blended_alpha(meshes: &[egui::Mesh], pixels_per_point: f32) -> (f32, f32) {
        const STEP: f32 = 0.25;
        let points = meshes.iter().flat_map(|m| m.vertices.iter().map(|v| v.pos.to_vec2() * pixels_per_point));
        let (lo, hi) = points.fold((egui::Vec2::splat(f32::MAX), egui::Vec2::splat(f32::MIN)), |(lo, hi), p| (lo.min(p), hi.max(p)));
        let (w, h) = (((hi.x - lo.x) / STEP) as usize + 2, ((hi.y - lo.y) / STEP) as usize + 2);
        let mut clear = vec![1f32; w * h];
        let mut single = 0f32;
        for mesh in meshes {
            for t in mesh.indices.chunks(3) {
                let v = [t[0], t[1], t[2]].map(|i| &mesh.vertices[i as usize]);
                let p = v.map(|v| v.pos.to_vec2() * pixels_per_point - lo);
                let a = v.map(|v| f32::from(v.color.a()) / 255.);
                single = single.max(a[0]).max(a[1]).max(a[2]);
                let area = cross(p[1] - p[0], p[2] - p[0]);
                if area.abs() < 1e-6 {
                    continue;
                }
                let (min, max) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                for y in (min.y / STEP) as usize..=((max.y / STEP) as usize).min(h - 1) {
                    for x in (min.x / STEP) as usize..=((max.x / STEP) as usize).min(w - 1) {
                        // Off the lattice, so a sample never sits exactly on a shared edge.
                        let s = egui::vec2(x as f32 * STEP + 0.0731, y as f32 * STEP + 0.0417);
                        let b = [cross(p[1] - s, p[2] - s), cross(p[2] - s, p[0] - s), cross(p[0] - s, p[1] - s)].map(|c| c / area);
                        if b.iter().all(|&c| c > 1e-5) {
                            clear[y * w + x] *= 1. - (b[0] * a[0] + b[1] * a[1] + b[2] * a[2]);
                        }
                    }
                }
            }
        }
        (clear.iter().fold(0f32, |m, c| m.max(1. - c)), single)
    }

    /// A context with the icon font at `zoom`, its fonts already built.
    fn icon_context(zoom: f32) -> egui::Context {
        let ctx = egui::Context::default();
        install_icon_font(&ctx);
        ctx.set_zoom_factor(zoom);
        ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
        ctx
    }

    /// Paints with `paint` in one frame, enabled or disabled, and tessellates it. Also returns
    /// whether it drew strokes or outlines (lines, paths, circles, rectangles) rather than one
    /// glyph or one flat mesh: an icon drawn from those is a hand-drawn substitute.
    fn icon_meshes(ctx: &egui::Context, enabled: bool, paint: &dyn Fn(&mut egui::Ui)) -> (Vec<egui::Mesh>, f32, bool) {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            ui.add_enabled_ui(enabled, |ui| paint(ui));
        });
        let shapes = std::mem::take(&mut output.shapes);
        let pixels_per_point = output.pixels_per_point;
        output.drop_without_applying_deltas();
        let hand_drawn = shapes.iter().any(|clipped| !matches!(clipped.shape, egui::Shape::Text(_) | egui::Shape::Mesh(_)));
        let meshes = ctx
            .tessellate(shapes, pixels_per_point)
            .into_iter()
            .filter_map(|clipped| match clipped.primitive {
                egui::epaint::Primitive::Mesh(mesh) => Some(mesh),
                egui::epaint::Primitive::Callback(_) => None,
            })
            .collect();
        (meshes, pixels_per_point, hand_drawn)
    }

    #[test]
    fn every_icon_renders_evenly_in_normal_gray_and_accent_at_100_and_150_percent() {
        // The check itself: two overlapping translucent squares are a seam.
        let square = |x: f32| vec![egui::pos2(x, 0.), egui::pos2(x + 8., 0.), egui::pos2(x + 8., 8.), egui::pos2(x, 8.)];
        let gray = Color32::from_gray(120).gamma_multiply(0.5);
        let seam = [flat_polygons(&[square(0.)], gray, 1.), flat_polygons(&[square(4.)], gray, 1.)]
            .map(|shape| match shape { egui::Shape::Mesh(mesh) => (*mesh).clone(), _ => unreachable!() });
        let (blended, single) = blended_alpha(&seam, 1.);
        assert!(blended > single + 0.1, "the overlap check misses a seam: {blended} vs {single}");

        let center = egui::pos2(40., 30.);
        type Paint = Box<dyn Fn(&mut egui::Ui, Color32)>;
        let mut icons: Vec<(String, Paint)> = vec![
            ("Sync".into(), Box::new(move |ui, color| paint_sync_icon(ui.painter(), center, color))),
            ("Pull".into(), Box::new(move |ui, color| network_arrow(ui.painter(), center, color, false, false))),
            ("Push".into(), Box::new(move |ui, color| network_arrow(ui.painter(), center, color, false, true))),
            ("Menu Pull".into(), Box::new(move |ui, color| MenuIcon::Pull.paint(ui, center, MENU_ICON, color))),
            ("Menu Push".into(), Box::new(move |ui, color| MenuIcon::Push.paint(ui, center, MENU_ICON, color))),
            ("Menu Sync".into(), Box::new(move |ui, color| MenuIcon::Sync.paint(ui, center, MENU_ICON, color))),
            ("Options caret".into(), Box::new(move |ui, color| paint_icon(ui, center, icon::CARET_DOWN, OPTIONS_CARET, color))),
        ];
        // Shovel's own icons at the History label, row and toolbar sizes.
        for shape in [Icon::Branch, Icon::NewBranch, Icon::Submarine, Icon::Worktree] {
            for size in [12., 14., MENU_ICON, 20.] {
                icons.push((format!("{shape:?} at {size}"), Box::new(move |ui, color| shape.paint(ui, center, size, color))));
            }
        }
        // Every Phosphor glyph at the small, row and toolbar sizes Shovel paints.
        for glyph in icon::ALL.into_iter().chain(icon::MENU) {
            for size in [9., 12., 16., 20., 36.] {
                let paint = move |ui: &mut egui::Ui, color| paint_icon(ui, center, glyph, size, color);
                icons.push((format!("U+{:04X} at {size}", glyph as u32), Box::new(paint)));
            }
        }
        // egui's disclosure and drop-down hooks, closed and open.
        for openness in [0., 1.] {
            let paint = move |ui: &mut egui::Ui, color: Color32| {
                ui.visuals_mut().widgets.inactive.fg_stroke.color = color;
                ui.visuals_mut().widgets.noninteractive.fg_stroke.color = color;
                let response = ui.allocate_rect(egui::Rect::from_center_size(center, egui::Vec2::splat(14.)), egui::Sense::hover());
                collapsing_caret(ui, openness, &response);
            };
            icons.push((format!("Collapsing caret {openness}"), Box::new(paint)));
        }
        icons.push((
            "Combo caret".into(),
            Box::new(move |ui, color| {
                let mut visuals = ui.visuals().widgets.inactive;
                visuals.fg_stroke.color = color;
                combo_caret(ui, egui::Rect::from_center_size(center, egui::Vec2::splat(14.)), &visuals, false);
            }),
        ));
        let contexts = [(1., icon_context(1.)), (1.5, icon_context(1.5))];
        for dark in [false, true] {
            let p = Palette::for_mode(dark);
            // Normal (the in-sync green, text), gray in a disabled toolbar, a translucent gray, accent.
            let colors = [
                ("normal", true, Palette::change_status('A', dark)),
                ("text", true, p.text),
                ("disabled", false, p.disabled),
                ("translucent gray", true, p.disabled.gamma_multiply(0.6)),
                ("accent", true, p.accent),
            ];
            for (zoom, ctx) in &contexts {
                for (name, paint) in &icons {
                    for (variant, enabled, color) in colors {
                        let (meshes, pixels_per_point, hand_drawn) = icon_meshes(ctx, enabled, &|ui| paint(ui, color));
                        assert!(meshes.iter().any(|m| !m.indices.is_empty()), "{name} drew nothing");
                        assert!(!hand_drawn, "{name}: drawn from strokes rather than a glyph or one flat shape");
                        let (blended, single) = blended_alpha(&meshes, pixels_per_point);
                        if variant == "disabled" || variant == "translucent gray" {
                            assert!(single < 0.99, "{name} {variant}: expected a translucent color, got {single}");
                        }
                        assert!(
                            blended <= single + 2. / 255.,
                            "{name} {variant} at {zoom}x (dark {dark}): overlapping triangles reach alpha {blended}, one layer is {single}"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod escape_tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, RawInput, Rect};

    /// An inspector's Escape: an open dropdown closes first, a focused text field only loses
    /// its focus, and only the Escape after either closes the window.
    #[test]
    fn escape_goes_to_an_open_dropdown_or_a_focused_field_before_the_window() {
        let ctx = egui::Context::default();
        let (mut choice, mut typed) = (0, String::new());
        // One pass: whether Escape closes the window, the dropdown and the field.
        let mut frame = |events: Vec<Event>| {
            let mut seen = (false, Rect::NOTHING, Rect::NOTHING);
            let output = ctx.run_ui(
                RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 300.))), events, ..Default::default() },
                |ui| {
                    seen.0 = escape_closes(ui.ctx());
                    let picker = egui::ComboBox::from_id_salt("escape-picker")
                        .selected_text("Choice")
                        .show_ui(ui, |ui| ui.selectable_value(&mut choice, 1, "One"));
                    seen.1 = picker.response.rect;
                    seen.2 = ui.text_edit_singleline(&mut typed).rect;
                },
            );
            output.drop_without_applying_deltas();
            seen
        };
        let (_, picker, field) = (0..2).map(|_| frame(vec![])).last().unwrap();
        let click = |frame: &mut dyn FnMut(Vec<Event>) -> (bool, Rect, Rect), at: Rect| {
            frame(vec![Event::PointerMoved(at.center())]);
            for pressed in [true, false] {
                frame(vec![Event::PointerButton { pos: at.center(), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
            frame(vec![]);
        };
        let escape = |frame: &mut dyn FnMut(Vec<Event>) -> (bool, Rect, Rect)| {
            let key = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            let closes = frame(vec![key(true)]).0;
            frame(vec![key(false)]);
            closes
        };
        click(&mut frame, picker);
        assert!(egui::Popup::is_any_open(&ctx), "the dropdown opened");
        assert!(!escape(&mut frame), "Escape closes the open dropdown, not the window");
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!(escape(&mut frame), "the next Escape closes the window");
        click(&mut frame, field);
        assert!(ctx.text_edit_focused(), "the field took focus");
        assert!(!escape(&mut frame), "Escape leaves the focused field, not the window");
        assert!(!ctx.text_edit_focused());
        assert!(escape(&mut frame), "the next Escape closes the window");
    }
}
