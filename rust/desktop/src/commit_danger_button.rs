//! The Discard button of the Local Changes discard reviews. Those reviews start on it, so
//! Enter discards; its red fill says so before the key is pressed.
use eframe::egui;

/// A Windows critical red that keeps white text readable (about 5.9:1) in both themes.
const FILL: egui::Color32 = egui::Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// Adds the destructive button. Disabled, or in high contrast (which has no red), it is an
/// ordinary button. Hover lightens it and a press darkens it; its border is a soft red at rest
/// and a vivid red with keyboard focus (`workspace_style::button_focus`).
pub(crate) fn show(ui: &mut egui::Ui, enabled: bool, label: String) -> egui::Response {
    let palette = crate::workspace_style::Palette::current(ui);
    let red = enabled && !palette.high_contrast;
    if !red {
        return ui.add_enabled(enabled, egui::Button::new(label));
    }
    let button = egui::Button::new(egui::RichText::new(label).color(egui::Color32::WHITE));
    let response = crate::workspace_style::filled_button(ui, enabled, button, FILL);
    if response.hovered() || response.is_pointer_button_down_on() {
        let shade = if response.is_pointer_button_down_on() {
            egui::Color32::from_black_alpha(48)
        } else {
            egui::Color32::from_white_alpha(28)
        };
        let radius = f32::from(crate::workspace_style::radius::SMALL);
        // Inside the border, so a focused button keeps its vivid edge.
        let inset = if response.has_focus() { crate::workspace_style::BUTTON_FOCUS_WIDTH } else { 1. };
        ui.painter().rect_filled(response.rect.shrink(inset), radius, shade);
    }
    response
}
