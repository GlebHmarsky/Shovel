//! The Discard button of the Local Changes discard reviews. Those reviews start on it, so
//! Enter discards; its red fill says so before the key is pressed.
use eframe::egui;

/// A Windows critical red that keeps white text readable (about 5.9:1) in both themes.
const FILL: egui::Color32 = egui::Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// Adds the destructive button. Disabled, or in high contrast (which has no red), it is an
/// ordinary button. Hover lightens it, a press darkens it, and focus draws the outline.
pub(crate) fn show(ui: &mut egui::Ui, enabled: bool, label: String) -> egui::Response {
    let palette = crate::workspace_style::Palette::current(ui);
    let red = enabled && !palette.high_contrast;
    let button = if red {
        egui::Button::new(egui::RichText::new(label).color(egui::Color32::WHITE)).fill(FILL)
    } else {
        egui::Button::new(label)
    };
    let response = ui.add_enabled(enabled, button);
    let radius = f32::from(crate::workspace_style::radius::SMALL);
    if red && (response.hovered() || response.is_pointer_button_down_on()) {
        let shade = if response.is_pointer_button_down_on() {
            egui::Color32::from_black_alpha(48)
        } else {
            egui::Color32::from_white_alpha(28)
        };
        ui.painter().rect_filled(response.rect, radius, shade);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.),
            radius,
            egui::Stroke::new(1.5, palette.focus),
            egui::StrokeKind::Outside,
        );
    }
    response
}
