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

    pub fn current(ui: &egui::Ui) -> Self {
        ui.ctx()
            .data(|d| d.get_temp(egui::Id::unique("workspace-palette")))
            .unwrap_or_else(|| Self::for_mode(ui.visuals().dark_mode))
    }
    #[cfg(windows)]
    fn with_system_contrast(mut self) -> Self {
        use windows_sys::Win32::{
            Graphics::Gdi::*,
            UI::{
                Accessibility::HIGHCONTRASTW,
                WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
            },
        };
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        // Windows fills only the caller-owned structure. We do not dereference its scheme pointer.
        if unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) }
            == 0
            || hc.dwFlags & 1 == 0
        {
            return self;
        }
        let system = |index| {
            let rgb = unsafe { GetSysColor(index) };
            Color32::from_rgb(rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8)
        };
        let bg = system(COLOR_WINDOW);
        let fg = system(COLOR_WINDOWTEXT);
        let highlight = system(COLOR_HIGHLIGHT);
        let on_highlight = system(COLOR_HIGHLIGHTTEXT);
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
        self.pressed = highlight;
        self.selected = highlight;
        self.active_selection = highlight;
        self.selection_text = on_highlight;
        self.disabled = system(COLOR_GRAYTEXT);
        self.diff_added_background = bg;
        self.diff_removed_background = bg;
        self.diff_added_text = fg;
        self.diff_removed_text = fg;
        self
    }
}
#[cfg(test)]
pub fn apply(ctx: &egui::Context, light: bool) {
    apply_accent(ctx, light, AccentPreset::default());
}

pub fn apply_accent(ctx: &egui::Context, light: bool, preset: AccentPreset) {
    let p = Palette::for_mode(!light).with_accent(preset, !light);
    #[cfg(windows)]
    let p = p.with_system_contrast();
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
            4.,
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
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Tab, ui.is_enabled(), selected, label)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.is_pointer_button_down_on() {
            painter.rect_filled(rect, 4., p.pressed);
        } else if response.hovered() {
            painter.rect_filled(rect, 4., p.hover);
        }
        if selected {
            let y = rect.bottom() - 1.;
            painter.line_segment(
                [egui::pos2(rect.left() + 4., y), egui::pos2(rect.right() - 4., y)],
                Stroke::new(2., p.accent),
            );
        }
        if response.has_focus() {
            painter.rect_stroke(rect, 4., Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        painter.galley(rect.center() - galley.size() / 2., galley, color);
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
            let stroke = Stroke::new(1.5, p.muted);
            painter.circle_stroke(center, disc - 0.5, stroke);
            let slash = egui::vec2(1., -1.) * (disc - 0.5) * std::f32::consts::FRAC_1_SQRT_2;
            painter.line_segment([center - slash, center + slash], stroke);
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
                    painter.rect_filled(rect, 4., fill);
                    foreground
                } else if response.enabled() {
                    painter.rect_filled(rect, 4., palette.raised);
                    palette.text
                } else {
                    palette.disabled
                };
                if response.has_focus() {
                    painter.rect_stroke(
                        rect,
                        4.,
                        Stroke::new(1.5, palette.focus),
                        egui::StrokeKind::Inside,
                    );
                }
                let center = rect.center();
                for direction in [egui::vec2(4.5, 4.5), egui::vec2(4.5, -4.5)] {
                    painter.line_segment(
                        [center - direction, center + direction],
                        Stroke::new(1.5, foreground),
                    );
                }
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
    focus.pass = pass;
    ctx.data_mut(|data| {
        data.insert_temp(focus_id, focus);
        data.insert_temp(current_dialog_key(), focus_id);
    });
    let response = egui::Modal::new(id)
        .frame(egui::Frame::window(&ctx.style_of(ctx.theme())).inner_margin(12))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.;
            ui.spacing_mut().interact_size.y = 26.;
            if !enabled {
                ui.disable();
            }
            let close = dialog_heading(ui, title, dismissible);
            (contents(ui), close)
        });
    ctx.data_mut(|data| data.remove::<egui::Id>(current_dialog_key()));
    let escape = enabled
        && dismissible
        && response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    (response.inner.0, response.inner.1 || escape)
}

#[derive(Clone, Copy, Default)]
struct DialogFocus {
    pass: u64,
    given: Option<egui::Id>,
}

fn current_dialog_key() -> egui::Id {
    egui::Id::unique("current-dialog-initial-focus")
}

/// Inside `show_dialog`: focuses the first enabled candidate once when the
/// dialog opens, and again whenever `key` changes (a dialog that swaps forms).
/// List the safe default first; never a destructive action.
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
    let light = ctx.theme() == egui::Theme::Light;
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
        (
            &mut v.widgets.active,
            if light && !p.high_contrast {
                p.raised
            } else {
                p.pressed
            },
            if light && !p.high_contrast {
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
    // egui paints a focused button, radio or checkbox with the active style;
    // the focus color keeps keyboard focus visible where Light's fill matches rest.
    v.widgets.active.bg_stroke = Stroke::new(1.5, p.focus);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.button_padding = egui::vec2(8., 3.);
        s.spacing.item_spacing = egui::vec2(6., 3.);
    });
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
        let font = egui::FontId::proportional(12.);
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font, ui.visuals().text_color());
        let count_galley = count.map(|(value, _)| {
            ui.painter().layout_no_wrap(
                value.to_owned(),
                egui::FontId::proportional(10.),
                ui.visuals().text_color(),
            )
        });
        let count_width = count_galley.as_ref().map_or(0., |g| g.size().x + 16.);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(
                (galley.size().x + 12.).max(43.).max(count_width),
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
            ui.painter().rect_filled(rect, 4., state.bg_fill);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, 4., Stroke::new(1., p.focus), egui::StrokeKind::Inside);
        }
        let glyph = match key {
            "OpenRepository" => Some(icon::FOLDER_OPEN),
            "Commit" => Some(icon::CHECK),
            "BranchToolbar" => Some(icon::GIT_BRANCH),
            "Stashes" => Some(icon::STACK),
            _ => None,
        };
        if let Some(glyph) = glyph {
            paint_icon(ui, egui::pos2(rect.center().x, rect.top() + 11.), glyph, 20., color);
        }
        if matches!(key, "Fetch" | "Pull" | "Push") {
            let origin = egui::pos2(rect.center().x - 10., rect.top() + 1.);
            network_arrow(ui.painter(), origin, color, key == "Fetch", key == "Push");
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
            ui.painter().galley_with_override_text_color(
                badge_rect.center() - badge.size() / 2.,
                badge,
                color,
            );
            ui.interact(badge_rect, response.id.with("count"), egui::Sense::hover())
                .widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Label,
                        ui.is_enabled(),
                        format!("{}: {value}", crate::strings::text(name)),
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
/// The chevron is drawn from geometry so it survives system font substitution.
pub fn options_button(ui: &mut egui::Ui, label: String, enabled: bool) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(egui::vec2(16., TOOLBAR_HEIGHT))
            .frame_when_inactive(false),
    );
    let p = Palette::current(ui);
    let center = response.rect.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(-3.5, -1.5),
            center + egui::vec2(3.5, -1.5),
            center + egui::vec2(0., 2.5),
        ],
        if enabled { p.text } else { p.disabled },
        Stroke::NONE,
    ));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    response.on_hover_text(label)
}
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
pub fn reference_row(ui: &mut egui::Ui, state: RowState, label: &str, kind: &str) -> egui::Response {
    let RowState { selected, current, joined_above, joined_below } = state;
    let p = Palette::current(ui);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), egui::Sense::click());
    if selected || response.hovered() {
        let (top, bottom) = if selected {
            (if joined_above { 0 } else { 3 }, if joined_below { 0 } else { 3 })
        } else {
            (3, 3)
        };
        let corners = egui::CornerRadius { nw: top, ne: top, sw: bottom, se: bottom };
        ui.painter()
            .rect_filled(rect, corners, if selected { p.selected } else { p.hover });
    }
    let center = egui::pos2(rect.left() + 9., rect.center().y);
    let fg = if selected { p.selection_text } else { p.text };
    let stroke = Stroke::new(
        1.2,
        // The selection fill takes the row's own colours, so the stash gray yields to it.
        if kind == "Stashes" && !p.high_contrast && !selected {
            Color32::from_gray(if ui.visuals().dark_mode { 168 } else { 102 })
        } else if selected {
            fg
        } else {
            p.muted
        },
    );
    if kind == "Tags" {
        let points = vec![
            center + egui::vec2(-5., -4.),
            center + egui::vec2(1., -4.),
            center + egui::vec2(5., 0.),
            center + egui::vec2(1., 4.),
            center + egui::vec2(-5., 4.),
        ];
        ui.painter().add(egui::Shape::closed_line(points, stroke));
    } else {
        ui.painter().line_segment(
            [center + egui::vec2(0., -5.), center + egui::vec2(0., 5.)],
            stroke,
        );
        for dy in [-4., 4.] {
            ui.painter()
                .circle_stroke(center + egui::vec2(0., dy), 2., stroke);
        }
    }
    let font = current
        .then(|| avatar_bold_font(ui.ctx(), 13.))
        .flatten()
        .unwrap_or(egui::FontId::proportional(13.));
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, fg);
    job.wrap.max_width = (rect.width() - 23.).max(1.);
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(
            egui::pos2(rect.left() + 22., rect.center().y - galley.size().y / 2.),
            galley,
            fg,
        );
    if response.clicked() {
        response.request_focus();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    response
}

pub fn options_menu(
    ui: &mut egui::Ui,
    label: String,
    content: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let button = egui::Button::new("")
        .min_size(egui::vec2(16., 40.))
        .frame_when_inactive(false);
    let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, content);
    let p = Palette::current(ui);
    let center = response.rect.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(-3.5, -1.5),
            center + egui::vec2(3.5, -1.5),
            center + egui::vec2(0., 2.5),
        ],
        if ui.is_enabled() { p.text } else { p.disabled },
        Stroke::NONE,
    ));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    response.on_hover_text(label)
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
        painter.rect_filled(rect, 4., fill);
    }
    let color = if ui.is_enabled() { p.text } else { p.disabled };
    paint_icon(ui, rect.center(), icon::LIST, 14., color);
    if response.has_focus() {
        painter.rect_stroke(rect, 4., Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    response.on_hover_text(label)
}

/// Pull and Push draw a filled curved arrow; Fetch draws the same arrow as a hollow outline.
fn network_arrow(
    painter: &egui::Painter,
    origin: egui::Pos2,
    color: Color32,
    hollow: bool,
    upwards: bool,
) {
    // Two edges of the same curved shaft, closing at the tail, and a shared arrowhead.
    let outer = [(19., 2.), (13.7, 2.3), (9.2, 3.8), (5.7, 6.7), (4., 11.3)];
    let inner = [(19., 2.), (15., 4.), (12.5, 6.6), (11., 9.), (10.5, 11.3)];
    let point = |(x, y)| {
        origin
            + if upwards {
                egui::vec2(20. - x, 20. - y)
            } else {
                egui::vec2(x, y)
            }
    };
    let left = (1.5, 11.3);
    let tip = (7.3, 18.);
    let right = (13., 11.3);
    if hollow {
        let outline = outer
            .into_iter()
            .chain([left, tip, right])
            .chain(inner.into_iter().rev());
        painter.add(egui::Shape::line(
            outline.map(point).collect(),
            Stroke::new(1.1, color),
        ));
    } else {
        let mut mesh = egui::Mesh::default();
        for (a, b) in outer.into_iter().zip(inner) {
            mesh.colored_vertex(point(a), color);
            mesh.colored_vertex(point(b), color);
        }
        for i in (0..8).step_by(2) {
            mesh.add_triangle(i, i + 2, i + 3);
            mesh.add_triangle(i, i + 3, i + 1);
        }
        painter.add(egui::Shape::mesh(mesh));
        painter.add(egui::Shape::convex_polygon(
            [left, tip, right].map(point).to_vec(),
            color,
            Stroke::NONE,
        ));
    }
}

/// The one corner-radius scale (docs/style-guide.md): small for chips, badges and
/// buttons, medium for selections, panels, windows and menus. Use these, never one-off values.
pub mod radius {
    pub const SMALL: u8 = 4;
    pub const MEDIUM: u8 = 5;
}

/// Phosphor Icons Regular 2.1.2 (MIT, third-party/PHOSPHOR-LICENSE.txt), drawn through [`paint_icon`].
static PHOSPHOR: &[u8] = include_bytes!("../resources/Phosphor.ttf");
const ICON_FAMILY: &str = "icons";

/// Phosphor codepoints (`@phosphor-icons/web` 2.1.2, `src/regular/style.css`).
pub mod icon {
    pub const ARROW_BEND_UP_RIGHT: char = '\u{e026}';
    pub const CARET_DOWN: char = '\u{e136}';
    pub const CHECK: char = '\u{e182}';
    pub const FOLDER_OPEN: char = '\u{e256}';
    pub const GIT_BRANCH: char = '\u{e278}';
    pub const LIST: char = '\u{e2f0}';
    pub const STACK: char = '\u{e466}';
    pub const TAG: char = '\u{e478}';
    pub const TERMINAL_WINDOW: char = '\u{eae8}';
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

/// Paints an icon centred on `center`. Fonts load off the UI thread, so until the icon font
/// is installed this draws nothing rather than a placeholder box.
pub fn paint_icon(ui: &egui::Ui, center: egui::Pos2, glyph: char, size: f32, color: Color32) {
    let family = egui::FontFamily::Name(ICON_FAMILY.into());
    if !ui.ctx().fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        return;
    }
    ui.painter().text(center, egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(size, family), color);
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

pub fn avatar_bold_font(ctx: &egui::Context, size: f32) -> Option<egui::FontId> {
    let family = egui::FontFamily::Name("author-avatar-bold".into());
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
        centered_glyph(&painter, lower, "!", egui::FontId::proportional(11.), ink);
        return;
    }
    let fill = if palette.high_contrast { palette.canvas } else { Palette::change_status(code, on_dark) };
    painter.rect(rect, 3., fill, outline, egui::StrokeKind::Inside);
    match code {
        'A' => {
            painter.rect_filled(across, 0., ink);
            painter.rect_filled(down, 0., ink);
        }
        'D' => {
            painter.rect_filled(across, 0., ink);
        }
        other => centered_glyph(&painter, rect, &other.to_string(), egui::FontId::monospace(11.), ink),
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
    fn the_bundled_icon_font_has_every_glyph_shovel_draws() {
        let ctx = egui::Context::default();
        install_icon_font(&ctx);
        ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
        let font = egui::FontId::new(16., egui::FontFamily::Name(ICON_FAMILY.into()));
        for glyph in [
            icon::ARROW_BEND_UP_RIGHT, icon::CARET_DOWN,
            icon::CHECK, icon::FOLDER_OPEN, icon::GIT_BRANCH, icon::LIST,
            icon::STACK, icon::TAG, icon::TERMINAL_WINDOW,
        ] {
            assert!(ctx.fonts_mut(|fonts| fonts.has_glyph(&font, glyph)), "missing U+{:04X}", glyph as u32);
        }
    }
}
