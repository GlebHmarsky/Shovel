//! Painting the Local Changes file rows: files in every view mode, folder rows with a
//! caret and folder icon, and the Conflicted heading.
use super::*;
use crate::workspace_style::{Palette, RowState, SELECTION_INSET, icon, paint_icon, paint_row_selection};
use file_tree::{Folder, Pane};

pub(super) const ROW_HEIGHT: f32 = 22.;
/// Indentation per tree level.
const INDENT: f32 = 16.;

/// Where a file row sits: the plain list, a tree level, or the combined list with the
/// path's staged state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    List,
    Tree(u16),
    Combined(Staging),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Staging {
    Unstaged,
    Partial,
    Staged,
}

/// The x range at a row's left that opens or closes a folder, or stages or unstages a
/// combined row, instead of selecting it.
pub(super) fn control(rect: egui::Rect, look: Option<Look>, depth: u16) -> Option<egui::Rangef> {
    let rect = content(rect);
    match look {
        Some(Look::Combined(_)) => Some(egui::Rangef::new(rect.left(), rect.left() + 19.)),
        None => {
            let left = rect.left() + f32::from(depth) * INDENT;
            Some(egui::Rangef::new(left, left + 16.))
        }
        Some(_) => None,
    }
}

pub(super) fn group_name(group: Group) -> String {
    text(match group {
        Group::Conflicted => "ChangesConflicted",
        Group::Staged => "ChangesStaged",
        Group::Unstaged => "ChangesUnstaged",
        Group::Untracked => "ChangesUntracked",
        Group::Ignored => "ChangesIgnored",
    })
}

pub(super) fn heading(ui: &mut egui::Ui, group: Group, count: usize) {
    let name = group_name(group);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::hover());
    let palette = Palette::current(ui);
    ui.painter().rect_filled(rect, 0., palette.raised);
    ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1., palette.border));
    ui.put(
        rect.shrink2(egui::vec2(6., 0.)),
        egui::Label::new(
            egui::RichText::new(strings::format("CommitFileGroup", &[&name, &count.to_string()]))
                .small()
                .strong(),
        )
        .halign(egui::Align::Min),
    );
}

/// Where a row's content starts: clear of the selection block's rounded edge.
fn content(rect: egui::Rect) -> egui::Rect {
    rect.with_min_x(rect.left() + SELECTION_INSET)
}

/// Allocates a row with a stable `id`, so keyboard moves can focus rows not drawn yet,
/// and paints its selection, hover and focus. Rows touch: a selected neighbour joins
/// the selection block (`joined_above`, `joined_below`). Returns the content rect and the text color.
fn row(ui: &mut egui::Ui, id: egui::Id, state: RowState) -> (egui::Rect, egui::Response, egui::Color32) {
    let RowState { selected, joined_above, joined_below, .. } = state;
    let p = Palette::current(ui);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::hover());
    let response = ui.interact(rect, id, egui::Sense::click());
    let window_focused = ui.input(|input| input.focused);
    let mut outline = (rect, egui::CornerRadius::ZERO);
    if selected {
        let fill = if window_focused {
            p.active_selection
        } else if !p.high_contrast && !ui.visuals().dark_mode {
            egui::Color32::from_gray(96)
        } else {
            p.selected
        };
        outline = paint_row_selection(ui, rect, (joined_above, joined_below), fill);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0., p.row_hover);
    }
    if window_focused && response.has_focus() {
        ui.painter().rect_stroke(outline.0, outline.1, egui::Stroke::new(1., p.focus), egui::StrokeKind::Inside);
    }
    let fg = if inverted(&p, selected, &response) { p.selection_text } else { p.text };
    (content(rect), response, fg)
}

/// Whether a row's text and badge take the selection's light-on-dark colors: when selected,
/// or hovered where hover is a full highlight (Dark); Light's hover tint keeps them.
fn inverted(p: &Palette, selected: bool, response: &egui::Response) -> bool {
    selected || response.hovered() && !p.row_hover_keeps_text
}

fn paint_text(ui: &egui::Ui, rect: egui::Rect, left: f32, text: &str, color: egui::Color32) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), egui::FontId::proportional(crate::workspace_style::type_scale::BODY), color);
    job.wrap.max_width = (rect.right() - left - 6.).max(1.);
    job.wrap.max_rows = 1;
    let galley = painter.layout_job(job);
    painter.galley(egui::pos2(left, rect.center().y - galley.size().y / 2.), galley, color);
}

/// A file row; `stashed`: a stash push takes it, so it is marked "being stashed" at its right.
pub(super) fn file_row(ui: &mut egui::Ui, id: egui::Id, entry: &Change, state: RowState, look: Look, stashed: bool) -> egui::Response {
    let selected = state.selected;
    let (mut rect, response, fg) = row(ui, id, state);
    if stashed {
        let mark = text("CommitBeingStashed");
        let font = egui::FontId::proportional(crate::workspace_style::type_scale::SMALL);
        let galley = ui.painter().layout_no_wrap(mark, font, Palette::current(ui).muted);
        let width = galley.size().x;
        let left = rect.right() - width - 8.;
        if left > rect.left() + 80. {
            ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.), galley, fg);
            rect.max.x = left - 4.;
        }
    }
    let highlighted = inverted(&Palette::current(ui), selected, &response);
    let code = match entry.group {
        Group::Conflicted => 'M',
        Group::Untracked => 'A',
        _ => entry.code,
    };
    let badge = match look {
        Look::List => rect.left() + 13.,
        Look::Tree(depth) => rect.left() + f32::from(depth) * INDENT + 13.,
        Look::Combined(_) => rect.left() + 31.,
    };
    if let Look::Combined(staging) = look {
        checkbox(ui, egui::pos2(rect.left() + 11., rect.center().y), staging, response.hovered());
    }
    crate::workspace_style::status_badge(
        ui,
        egui::pos2(badge, rect.center().y),
        code,
        entry.group == Group::Conflicted,
        ui.visuals().dark_mode || highlighted,
    );
    let path = crate::path_text::PathText::new(ui.ctx(), &entry.path);
    let original = entry.original.as_ref().map(|p| crate::path_text::PathText::new(ui.ctx(), p));
    let shown = match look {
        Look::Tree(_) => crate::path_text::PathText::new(ui.ctx(), file_tree::file_name(&entry.path)).visual().to_owned(),
        _ => path.visual().to_owned(),
    };
    paint_text(ui, rect, badge + 12., &shown, fg);
    let kind = text(&format!("ChangeCode{}", entry.code));
    let group = match look {
        Look::Combined(Staging::Partial) => text("ChangesPartial"),
        Look::Combined(Staging::Staged) => group_name(Group::Staged),
        _ => group_name(entry.group),
    };
    let label = |path: &str, original: Option<&str>| {
        let status = if entry.group == Group::Untracked {
            strings::format("CommitUntrackedRow", &[&group, path])
        } else {
            strings::format("CommitChangeRow", &[&group, &kind, path])
        };
        let status = match original {
            Some(old) => strings::format("CommitOriginalPath", &[&status, old]),
            None => status,
        };
        if stashed { strings::format("CommitBeingStashedRow", &[&status]) } else { status }
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            selected,
            label(path.spoken(), original.as_ref().map(|p| p.spoken())),
        )
    });
    if let Look::Combined(staging) = look {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_toggled(match staging {
                Staging::Unstaged => egui::accesskit::Toggled::False,
                Staging::Partial => egui::accesskit::Toggled::Mixed,
                Staging::Staged => egui::accesskit::Toggled::True,
            });
        });
    }
    response.on_hover_ui(|ui| {
        ui.label(label(path.visual(), original.as_ref().map(|p| p.visual())));
    })
}

/// A drawn check box: empty when unstaged, a dash when partly staged, a tick when staged.
fn checkbox(ui: &egui::Ui, center: egui::Pos2, staging: Staging, hovered: bool) {
    let p = Palette::current(ui);
    let square = egui::Rect::from_center_size(center, egui::Vec2::splat(13.));
    let (fill, tick) = if ui.is_enabled() { p.accent_control(ui.visuals().dark_mode) } else { (p.raised, p.disabled) };
    let marked = staging != Staging::Unstaged;
    let painter = ui.painter();
    let border = if ui.is_enabled() && (marked || hovered) { p.accent } else { p.border };
    painter.rect(square, 2., if marked { fill } else { p.input }, egui::Stroke::new(1., border), egui::StrokeKind::Inside);
    let stroke = egui::Stroke::new(1.6, tick);
    match staging {
        Staging::Unstaged => {}
        Staging::Partial => {
            painter.line_segment([center - egui::vec2(3.5, 0.), center + egui::vec2(3.5, 0.)], stroke);
        }
        Staging::Staged => {
            painter.add(egui::Shape::line(
                [(-3.5, 0.), (-1., 2.5), (3.5, -2.5)].map(|(x, y)| center + egui::vec2(x, y)).to_vec(),
                stroke,
            ));
        }
    }
}

pub(super) fn folder_row(
    ui: &mut egui::Ui,
    id: egui::Id,
    folder: &Folder,
    (depth, expanded): (u16, bool),
    state: RowState,
    (pane, files): (Pane, usize),
) -> egui::Response {
    let selected = state.selected;
    let (rect, response, fg) = row(ui, id, state);
    let p = Palette::current(ui);
    let left = rect.left() + f32::from(depth) * INDENT;
    let y = rect.center().y;
    // A caret pointing right when closed and down when open, then a folder.
    let caret = if expanded { icon::CARET_DOWN } else { icon::CARET_RIGHT };
    paint_icon(ui, egui::pos2(left + 8., y), caret, 12., if selected || response.hovered() { fg } else { p.muted });
    paint_icon(ui, egui::pos2(left + 24., y), icon::FOLDER, 18., if selected { fg } else { p.muted });
    paint_text(ui, rect, left + 37., &folder.label, fg);
    let pane = text(match pane {
        Pane::Staged => "ChangesStaged",
        Pane::Unstaged | Pane::Combined => "ChangesUnstaged",
    });
    let label = strings::plural("CommitFolderRow", files as u64, &[&pane, &folder.path, &files.to_string()]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, ui.is_enabled(), &label));
    crate::workspace_style::report_selected(ui.ctx(), response.id, selected);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(expanded));
    response.on_hover_text(&folder.path)
}
