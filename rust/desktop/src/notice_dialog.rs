//! Errors and refusals the workspace reports: a modal with OK, one message at a time, in
//! the order they came. Only a close's waiting text stays a line (`Workspace::notice`,
//! drawn by `show_wait_line`), in a fixed place over the window so nothing moves.
use crate::{strings, workspace_style};
use eframe::egui;
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct Queue {
    waiting: VecDeque<String>,
    /// Messages answered so far: the next one takes initial focus again.
    answered: u64,
}

impl Queue {
    /// Queues `message` behind those already waiting. One still waiting is not repeated, so
    /// a refusal asked again (a second close) does not stack copies.
    pub(crate) fn push(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !message.trim().is_empty() && !self.waiting.contains(&message) {
            self.waiting.push_back(message);
        }
    }

    /// Whether a message is shown: its dialog blocks the workspace like any other.
    pub(crate) fn is_open(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The message shown now.
    #[cfg(test)]
    pub(crate) fn current(&self) -> Option<&str> {
        self.waiting.front().map(String::as_str)
    }

    /// The dialog of the first waiting message: its text can be selected and copied, and
    /// OK (which starts with focus, so Enter answers), Escape or the close button dismiss it
    /// and show the next one.
    pub(crate) fn show(&mut self, ctx: &egui::Context, enabled: bool) {
        let Some(message) = self.waiting.front() else {
            return;
        };
        let answered = self.answered;
        let (ok, dismissed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("workspace-notice"),
            &strings::text("OperationAttentionTitle"),
            420.,
            enabled,
            true,
            |ui| {
                workspace_style::dialog_body(ui, |ui| {
                    ui.add(egui::Label::new(message.as_str()).wrap().selectable(true));
                });
                workspace_style::dialog_footer(ui, |ui| {
                    let palette = workspace_style::Palette::current(ui);
                    let (fill, foreground) = palette.accent_control(ui.visuals().dark_mode);
                    let label = egui::RichText::new(strings::text("OK")).color(foreground);
                    let ok = workspace_style::filled_button(
                        ui,
                        enabled,
                        egui::Button::new(label).min_size(egui::vec2(70., 28.)),
                        fill,
                    );
                    workspace_style::dialog_initial_focus(ui, ("workspace-notice", answered), &[&ok]);
                    ok.clicked()
                })
            },
        );
        if ok || dismissed {
            self.waiting.pop_front();
            self.answered += 1;
            ctx.request_repaint();
        }
    }
}

/// A close's waiting text, over the bottom of the window in a fixed place and a layer of its
/// own: it takes no room in the layout, so showing or clearing it moves nothing, and it stays
/// readable over the dimming. Painted, not an `Area`, so it shows on its first frame.
pub(crate) fn show_wait_line(ui: &egui::Ui, text: &str) {
    let palette = workspace_style::Palette::current(ui);
    let screen = ui.ctx().content_rect();
    let font = egui::FontId::proportional(workspace_style::type_scale::BODY);
    let width = (screen.width() - 64.).clamp(40., 560.);
    let galley = ui.painter().layout(text.to_owned(), font, palette.text, width);
    let padding = egui::vec2(10., 6.);
    let size = galley.size() + 2. * padding;
    let bottom = screen.center_bottom() - egui::vec2(0., 16.);
    let rect = egui::Rect::from_min_size(bottom - egui::vec2(size.x / 2., size.y), size);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("workspace-wait-line")));
    painter.rect(
        rect,
        f32::from(workspace_style::radius::MEDIUM),
        palette.raised,
        egui::Stroke::new(1., palette.border),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + padding, galley, palette.text);
    // Screen readers still hear it.
    let response = ui.interact(rect, egui::Id::unique("workspace-wait-line"), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}
