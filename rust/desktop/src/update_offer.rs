//! Update offer UI: the toolbar card that appears while an update is available,
//! and the release notes shown in the Updates dialog.
use crate::strings::{format, text};
use eframe::egui;

pub(super) const UPDATE_CARD_WIDTH: f32 = 116.;

pub(super) fn offer_card(ui: &mut egui::Ui, version: Option<&semver::Version>) -> bool {
    let Some(version) = version else {
        return false;
    };
    let palette = crate::workspace_style::Palette::current(ui);
    ui.add_sized(
        [UPDATE_CARD_WIDTH, 34.],
        egui::Button::new(
            egui::RichText::new(text("UpdateShovel"))
                .strong()
                .color(palette.selection_text),
        )
        .fill(palette.active_selection),
    )
    .on_hover_text(format("RustUpdateActionHelp", &[&version.to_string()]))
    .clicked()
}

pub(super) fn release_notes(ui: &mut egui::Ui, notes: &str) {
    if notes.trim().is_empty() {
        return;
    }
    ui.strong(text("RustUpdateWhatsNew"));
    egui::ScrollArea::vertical()
        .id_salt("update-release-notes")
        .max_height(150.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(egui::Label::new(notes).wrap().selectable(true));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_release_notes_keep_the_download_action_visible_and_empty_notes_take_no_space() {
        let ctx = egui::Context::default();
        let notes =
            "- Local Changes keeps the previous file selection after refresh.\n".repeat(100);
        for value in [notes.as_str(), ""] {
            let mut action = egui::Rect::NOTHING;
            let mut height = 0.;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600., 380.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let before = ui.cursor().top();
                    release_notes(ui, value);
                    height = ui.cursor().top() - before;
                    action = ui.button(text("RustUpdateDownload")).rect;
                },
            );
            out.drop_without_applying_deltas();
            assert!(action.bottom() < 380.);
            if value.is_empty() {
                assert_eq!(height, 0.);
            } else {
                assert!((150. ..200.).contains(&height), "{height}");
            }
        }
    }

    #[test]
    fn update_card_only_appears_for_an_offer_and_can_be_clicked() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let version = semver::Version::new(0, 99, 0);
        let frame = |available: bool, events| {
            let mut chosen = false;
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.horizontal(|ui| {
                        chosen = offer_card(ui, available.then_some(&version));
                        ui.label("Repository");
                    });
                },
            );
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let bounds = |label| {
                nodes.iter().find_map(|(_, node)| {
                    (node.label().or_else(|| node.value()) == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                })
            };
            let card = bounds("Update Shovel");
            let repository = bounds("Repository").unwrap();
            output.drop_without_applying_deltas();
            (card, repository, chosen)
        };
        let (hidden, idle_repository, _) = frame(false, vec![]);
        assert!(hidden.is_none());
        let (visible, repository, _) = frame(true, vec![]);
        let card = visible.unwrap();
        assert!(card.x1 <= repository.x0 && idle_repository.x0 < repository.x0);
        let pos = egui::pos2(
            ((card.x0 + card.x1) / 2.) as f32,
            ((card.y0 + card.y1) / 2.) as f32,
        );
        frame(true, vec![egui::Event::PointerMoved(pos)]);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(true, vec![button(true)]);
        assert!(frame(true, vec![button(false)]).2);
        assert!(frame(false, vec![]).0.is_none());
    }
}
