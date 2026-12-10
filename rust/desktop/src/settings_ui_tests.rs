use super::*;
use egui::{Event, Pos2, Rect, Vec2, epaint::Shape};

fn frame(
    ctx: &egui::Context,
    dialog: &mut Dialog,
    size: Vec2,
    events: Vec<Event>,
) -> egui::FullOutput {
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |_| {
            dialog.show(ctx, None);
        },
    )
}

/// What one frame published, taken out and the frame released before the caller reads
/// nodes or asserts on shapes.
struct Painted {
    tree: egui::accesskit::TreeUpdate,
    shapes: Vec<egui::epaint::ClippedShape>,
}

fn released(mut out: egui::FullOutput) -> Painted {
    let tree = out.platform_output.accesskit_update.take();
    let shapes = std::mem::take(&mut out.shapes);
    out.drop_without_applying_deltas();
    Painted {
        tree: tree.expect("accessibility is enabled on the context"),
        shapes,
    }
}

fn settled(ctx: &egui::Context, dialog: &mut Dialog, size: Vec2) -> Painted {
    for _ in 0..3 {
        frame(ctx, dialog, size, vec![]).drop_without_applying_deltas();
    }
    released(frame(ctx, dialog, size, vec![]))
}

fn bounds(out: &Painted, label: &str) -> Rect {
    let node = out
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label) && n.bounds().is_some())
        .unwrap_or_else(|| panic!("Missing control {label}"));
    let r = node.1.bounds().unwrap();
    Rect::from_min_max(
        egui::pos2(r.x0 as f32, r.y0 as f32),
        egui::pos2(r.x1 as f32, r.y1 as f32),
    )
}

fn click(ctx: &egui::Context, dialog: &mut Dialog, size: Vec2, pos: Pos2) {
    frame(ctx, dialog, size, vec![Event::PointerMoved(pos)]).drop_without_applying_deltas();
    for pressed in [true, false] {
        frame(
            ctx,
            dialog,
            size,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
    }
}

fn painted(out: &Painted, predicate: impl Fn(&str) -> bool) -> &egui::epaint::TextShape {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if predicate(t.galley.text()) => Some(t),
            _ => None,
        })
        .expect("visible text shape")
}

#[test]
fn accent_preset_is_a_settings_draft_with_a_safe_fallback() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(1000., 720.);
    let mut saved = Settings::default();
    saved.set(ACCENT_SETTING, json!("future-color"));
    assert_eq!(AccentPreset::from_settings(&saved), AccentPreset::Orange);
    let mut dialog = Dialog::new(&saved);
    // Each accent is its own named color circle; no dropdown to open first.
    let open = settled(&ctx, &mut dialog, size);
    let teal = bounds(&open, &text("SettingsAccentTeal")).center();
    assert!(bounds(&open, &text("SettingsAccentBrightOrange")).width() > 0.);
    click(&ctx, &mut dialog, size, teal);
    assert_eq!(
        AccentPreset::from_settings(&dialog.values),
        AccentPreset::Teal
    );
    // The pending accent is applied live while Settings is open.
    let live = ctx.data(|data| data.get_temp::<Palette>(egui::Id::unique("workspace-palette"))).map(|p| p.accent);
    assert_eq!(live, Some(AccentPreset::Teal.color(true)));
    assert_eq!(AccentPreset::from_settings(&saved), AccentPreset::Orange);
    dialog.merge(&mut saved);
    assert_eq!(AccentPreset::from_settings(&saved), AccentPreset::Teal);
    assert_eq!(
        AccentPreset::from_settings(&Dialog::new(&saved).values),
        AccentPreset::Teal
    );
    let directory = tempfile::tempdir().unwrap();
    let mut store = shovel_core::settings::SettingsStore::new(directory.path().to_owned());
    store.load().unwrap();
    store.save(&saved).unwrap();
    assert_eq!(
        AccentPreset::from_settings(&store.load().unwrap()),
        AccentPreset::Teal
    );
}

#[test]
fn vertical_categories_publish_linked_tabs_and_keep_arrow_navigation_inside_the_rail() {
    use egui::accesskit::{Action, NodeId, Orientation, TreeUpdate};

    fn current(tree: &TreeUpdate, key: &str) -> NodeId {
        let tabs: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::Role::Tab)
            .collect();
        assert_eq!(tabs.len(), Page::ALL.len());
        let (_, list) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == egui::Role::TabList)
            .unwrap();
        assert_eq!(list.orientation(), Some(Orientation::Vertical));
        assert_eq!(list.children().len(), Page::ALL.len());
        let selected: Vec<_> = tabs
            .iter()
            .filter(|(_, node)| node.is_selected() == Some(true))
            .collect();
        assert_eq!(selected.len(), 1);
        let (id, tab) = selected[0];
        assert_eq!(tab.label(), Some(text(key).as_str()));
        assert!(list.children().contains(id));
        assert!(tab.supports_action(Action::Focus));
        assert!(
            tabs.iter()
                .all(|(candidate, node)| node.supports_action(Action::Focus) == (candidate == id))
        );
        let (panel_id, panel) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == egui::Role::TabPanel)
            .unwrap();
        assert_eq!(tab.controls(), [*panel_id]);
        assert_eq!(panel.labelled_by(), [*id]);
        *id
    }

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut dialog = Dialog::new(&Settings::default());
    let size = egui::vec2(760., 520.);
    let opening = settled(&ctx, &mut dialog, size);
    let initial_tree = &opening.tree;
    let initial = current(initial_tree, Page::General.key());
    frame(
        &ctx,
        &mut dialog,
        size,
        vec![Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: Action::Focus,
                target_tree: initial_tree.tree_id,
                target_node: initial,
                data: None,
            },
        )],
    )
    .drop_without_applying_deltas();

    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    };
    for (input, page) in [
        (egui::Key::ArrowDown, Page::LocalChanges),
        (egui::Key::End, Page::Updates),
        (egui::Key::ArrowDown, Page::General),
        (egui::Key::ArrowUp, Page::Updates),
        (egui::Key::Home, Page::General),
    ] {
        frame(&ctx, &mut dialog, size, key(input)).drop_without_applying_deltas();
        let output = settled(&ctx, &mut dialog, size);
        let tree = &output.tree;
        assert_eq!(dialog.page, page);
        assert_eq!(tree.focus, current(tree, page.key()));
    }
    frame(&ctx, &mut dialog, size, key(egui::Key::Tab)).drop_without_applying_deltas();
    let output = settled(&ctx, &mut dialog, size);
    let tree = &output.tree;
    assert_eq!(dialog.page, Page::General);
    let (_, control) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    // The first control is the Color theme dropdown.
    assert_eq!(control.role(), egui::Role::ComboBox);
}

#[test]
fn preview_uses_pending_layout_and_font_and_both_modes_keep_the_original_settings() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(900., 620.);
    let mut saved = Settings::default();
    saved.set("DiffSideBySide", json!(false));
    saved.set("DiffFontSize", json!(12));
    let mut dialog = Dialog::new(&saved);
    let opening = settled(&ctx, &mut dialog, size);
    click(
        &ctx,
        &mut dialog,
        size,
        bounds(&opening, &text("SettingsPageDiff")).center(),
    );
    let unified = settled(&ctx, &mut dialog, size);
    let old = painted(&unified, |t| t.contains("-     10"));
    let new = painted(&unified, |t| t.contains("+     60"));
    assert_eq!(old.pos.x, new.pos.x);
    assert!(old.pos.y < new.pos.y);
    assert_eq!(new.galley.job.sections[0].format.font_id.size, 12.);
    // Default layout is a dropdown: open it, then choose Side by side.
    let layout = unified.tree.nodes.iter().find(|(_, n)| n.role() == egui::Role::ComboBox).unwrap().1.bounds().unwrap();
    click(&ctx, &mut dialog, size, egui::pos2(((layout.x0 + layout.x1) / 2.) as f32, ((layout.y0 + layout.y1) / 2.) as f32));
    let open = settled(&ctx, &mut dialog, size);
    click(&ctx, &mut dialog, size, bounds(&open, &text("SettingsDiffSideBySide")).center());
    let controls = settled(&ctx, &mut dialog, size);
    let slider = controls
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::Role::Slider)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    click(
        &ctx,
        &mut dialog,
        size,
        egui::pos2(slider.x1 as f32 - 2., ((slider.y0 + slider.y1) / 2.) as f32),
    );
    let paired = settled(&ctx, &mut dialog, size);
    let old = painted(&paired, |t| t.contains("-     10"));
    let new = painted(&paired, |t| t.contains("+     60"));
    assert_eq!(old.pos.y, new.pos.y);
    assert!(old.pos.x < new.pos.x);
    assert_eq!(new.galley.job.sections[0].format.font_id.size, 24.);
    assert_eq!(saved.get("DiffSideBySide"), Some(&json!(false)));
    assert_eq!(saved.get("DiffFontSize"), Some(&json!(12)));
}

#[test]
fn tools_aligns_paths_and_stacks_them_in_a_narrow_window_with_a_fixed_footer() {
    for (size, wide) in [
        (egui::vec2(900., 620.), true),
        (egui::vec2(440., 390.), false),
    ] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::workspace_style::apply(&ctx, !wide);
        let mut dialog = Dialog::new(&Settings::default());
        let open = settled(&ctx, &mut dialog, size);
        let rail: Vec<_> = Page::ALL
            .iter()
            .map(|p| bounds(&open, &text(p.key())))
            .collect();
        assert!(
            rail.windows(2)
                .all(|pair| pair[0].left() == pair[1].left() && pair[0].bottom() <= pair[1].top())
        );
        let save = bounds(&open, &text("SettingsSave"));
        assert!(save.right() < bounds(&open, &text("Cancel")).left());
        if wide {
            click(&ctx, &mut dialog, size, bounds(&open, &text("SettingsPageTools")).center());
        } else {
            // Eight categories scroll in a window this short; Tools is below the fold.
            dialog.show_tools();
        }
        let out = settled(&ctx, &mut dialog, size);
        let rider = painted(&out, |s| s == text("SettingsRiderApp"));
        // The grey hint may be cut short beside Browse… in a narrow window.
        let hint = text("SettingsNotFound");
        let field = painted(&out, |s| hint.starts_with(s.trim_end_matches('…')) && s.len() > 4);
        assert!(rider.pos.x > rail[0].right());
        if wide {
            assert!((rider.pos.y - field.pos.y).abs() <= 6. && rider.pos.x + 55. < field.pos.x);
            let next = painted(&out, |s| s == text("SettingsCodeApp"));
            assert_eq!(rider.pos.x, next.pos.x);
        } else {
            assert!(field.pos.y > rider.pos.y && (field.pos.x - rider.pos.x).abs() < 12.);
        }
        let footer = bounds(&out, &text("SettingsSave"));
        assert_eq!(save, footer);
        assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(footer));
    }
}

#[test]
fn tool_path_edits_survive_validation_and_cancel_discards_the_draft() {
    use crate::workspace_interaction_tests::{frame as workspace_frame, sidebar_click, workspace};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(true);
    let mut app = workspace();
    app.tabs.clear();
    app.settings_dialog = Some(Dialog::new(&app.settings));
    let click_control = |app: &mut crate::Workspace, key| {
        sidebar_click(&ctx, app, &text(key), egui::PointerButton::Primary);
    };
    click_control(&mut app, "SettingsPageTools");
    let out = released(workspace_frame(&ctx, &mut app, vec![]));
    let input = painted(&out, |s| s == text("SettingsNotFound")).pos + egui::vec2(4., 4.);
    for event in [
        Event::PointerMoved(input),
        Event::PointerButton {
            pos: input,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Event::PointerButton {
            pos: input,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Event::Text("relative.exe".into()),
    ] {
        workspace_frame(&ctx, &mut app, vec![event]).drop_without_applying_deltas();
    }
    click_control(&mut app, "SettingsSave");
    let dialog = app.settings_dialog.as_ref().unwrap();
    assert_eq!(dialog.error, Some(text("SettingsToolPathInvalid")));
    assert_eq!(
        dialog.values.get("RiderExecutable"),
        Some(&json!("relative.exe"))
    );
    click_control(&mut app, "SettingsPageNetwork");
    click_control(&mut app, "SettingsPageTools");
    let returned = released(workspace_frame(&ctx, &mut app, vec![]));
    painted(&returned, |s| s == "relative.exe");
    click_control(&mut app, "Cancel");
    assert!(app.settings_dialog.is_none());
    assert_ne!(
        app.settings.get("RiderExecutable"),
        Some(&json!("relative.exe"))
    );
}

#[test]
fn keyboard_starts_on_the_selected_category_and_reaches_the_footer_after_the_page() {
    use crate::dialog_keyboard_tests::{Control, focused, names, tab_cycle, tap};
    use egui::{Key, Modifiers};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut dialog = Dialog::new(&Settings::default());
    let size = egui::vec2(760., 520.);
    let result = std::cell::Cell::new((false, false));
    let mut render = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |_| {
                let (saved, closed) = dialog.show(&ctx, None);
                let (was_saved, was_closed) = result.get();
                result.set((was_saved || saved, was_closed || closed));
            },
        )
    };
    let start = focused(&mut render).expect("initial focus");
    assert_eq!((start.role, start.name.as_str()), (egui::Role::Tab, text("SettingsPageGeneral").as_str()));
    tap(&mut render, Key::Enter, Modifiers::NONE);
    assert_eq!(result.get(), (false, false), "Enter on a category neither saves nor closes");
    let cycle = tab_cycle(&mut render);
    let [tab, page @ .., save, cancel, close]: &[Control] = &cycle[..] else {
        panic!("{cycle:?}")
    };
    assert_eq!(tab, &start);
    assert_eq!(names(&[save.clone(), cancel.clone(), close.clone()]), [text("SettingsSave"), text("Cancel"), text("WindowClose")]);
    assert!(!page.is_empty() && page.iter().all(|c| c.rect.left() > tab.rect.right() && c.rect.bottom() <= cancel.rect.top()));
    assert!(save.rect.right() <= cancel.rect.left(), "footer Tab order follows its visual order");
    tap(&mut render, Key::Escape, Modifiers::NONE);
    assert_eq!(result.get(), (false, true), "Escape cancels without saving");
}
