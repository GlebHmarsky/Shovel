//! The Commit tab of the History details pane, laid out like Fork: the author (and the
//! committer beside it when its name, email or date differ), then the SHA and the parents
//! as links under small uppercase labels, a divider, the subject large and the description
//! in monospace. The changed files below it belong to [`crate::comparison`].
use crate::{
    dates,
    history_row::paint_avatar,
    strings::{self, text},
    workspace_style::{Palette, bold_font, icon, paint_icon, radius, type_scale},
};
use chrono::{DateTime, FixedOffset};
use eframe::egui::{self, RichText};
use shovel_core::git::Commit;
use std::path::Path;

/// Parent hashes show this many characters.
pub(crate) const SHORT_HASH: usize = 7;
/// The author's and committer's pictures.
const AVATAR: f32 = 44.;
/// Between a label and its value, and between a picture and its text.
const GAP: f32 = 10.;
/// Between the header's rows and around its dividers.
pub(crate) const ROW_GAP: f32 = 8.;
/// The Commit tab's inset from the pane's edges.
pub(crate) const MARGIN: i8 = 12;

/// Whether the committer gets its own block beside the author: its name, email or date
/// differs. A rebase, amend or cherry-pick keeps the author and gives a new commit date.
pub(crate) fn shows_committer(commit: &Commit) -> bool {
    commit.committer != commit.author
        || commit.committer_email != commit.email
        || commit.committed != commit.authored
        || commit.committed.offset() != commit.authored.offset()
}

/// The first [`SHORT_HASH`] characters of a hexadecimal object name.
pub(crate) fn short(hash: &str) -> &str {
    hash.get(..SHORT_HASH).unwrap_or(hash)
}

struct Person<'a> {
    caption: String,
    name: &'a str,
    email: &'a str,
    date: &'a DateTime<FixedOffset>,
}
impl Person<'_> {
    /// What the shared avatar painter reads: the name and email that pick its color.
    fn avatar(&self) -> Commit {
        Commit {
            hash: String::new(),
            parents: vec![],
            author: self.name.to_owned(),
            email: self.email.to_owned(),
            authored: *self.date,
            committer: String::new(),
            committer_email: String::new(),
            committed: *self.date,
            message: String::new(),
        }
    }
}

/// The header above the message; returns the parent whose link was clicked. Its height
/// depends only on the type sizes, never on the commit, so the subject below stays put
/// while arrowing through History.
pub(crate) fn header(ui: &mut egui::Ui, commit: &Commit, parents: &[Commit], worktree: &Path) -> Option<String> {
    let p = Palette::current(ui);
    let captions = [text("HistoryAuthor"), text("CommitSha"), text("CommitParents")].map(|c| c.to_uppercase());
    let column = captions.iter().map(|caption| caption_width(ui, caption)).fold(0., f32::max);
    let author = Person { caption: captions[0].clone(), name: &commit.author, email: &commit.email, date: &commit.authored };
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), identity_height(ui)), egui::Sense::hover());
    if shows_committer(commit) {
        let committer = Person {
            caption: text("Committer").to_uppercase(),
            name: &commit.committer,
            email: &commit.committer_email,
            date: &commit.committed,
        };
        let middle = row.center().x;
        let (left, right) = (row.with_max_x(middle - GAP), row.with_min_x(middle + GAP));
        identity(ui, left, column, &author, worktree, &p);
        let width = caption_width(ui, &committer.caption);
        identity(ui, right, width, &committer, worktree, &p);
    } else {
        identity(ui, row, column, &author, worktree, &p);
    }
    ui.add_space(ROW_GAP);
    labelled(ui, column, &captions[1], |ui| {
        let sha = ui.add(egui::Label::new(RichText::new(&commit.hash).monospace().size(type_scale::DETAILS).color(p.text)).selectable(true));
        // A bare hash is no name for a screen reader: say the caption first.
        let spoken = format!("{} {}", captions[1], commit.hash);
        ui.ctx().accesskit_node_builder(sha.id, |node| node.set_label(spoken));
    });
    let mut jump = None;
    labelled(ui, column, &captions[2], |ui| {
        if commit.parents.is_empty() {
            ui.label(RichText::new(text("CommitNoParents")).size(type_scale::DETAILS).color(p.muted));
        }
        for hash in &commit.parents {
            let known = parents.iter().find(|parent| parent.hash == *hash);
            if parent_link(ui, hash, known, worktree, &p).clicked() {
                jump = Some(hash.clone());
            }
        }
    });
    jump
}

/// The subject large and bold, then the description in monospace; both can be selected.
pub(crate) fn message(ui: &mut egui::Ui, commit: &Commit) {
    let p = Palette::current(ui);
    let (subject, body) = commit.message.split_once('\n').unwrap_or((&commit.message, ""));
    let bold = bold_font(ui.ctx(), type_scale::TITLE);
    ui.add(egui::Label::new(RichText::new(subject).font(bold).color(p.text)).selectable(true));
    let body = body.trim_start_matches(['\r', '\n']).trim_end();
    if !body.is_empty() {
        ui.add_space(ROW_GAP / 2.);
        ui.add(egui::Label::new(RichText::new(body).monospace().size(type_scale::DETAILS).color(p.text)).selectable(true));
    }
}

fn caption_width(ui: &egui::Ui, caption: &str) -> f32 {
    let font = egui::FontId::proportional(type_scale::SMALL);
    ui.painter().layout_no_wrap(caption.to_owned(), font, egui::Color32::WHITE).size().x
}

fn caption(ui: &mut egui::Ui, caption: &str) -> egui::Response {
    let muted = Palette::current(ui).muted;
    ui.add(egui::Label::new(RichText::new(caption).size(type_scale::SMALL).color(muted)).selectable(false))
}

fn line_height(ui: &egui::Ui, size: f32) -> f32 {
    ui.ctx().fonts_mut(|fonts| fonts.row_height(&egui::FontId::proportional(size)))
}

/// The name, email and date lines, or the picture when it is taller.
fn identity_height(ui: &egui::Ui) -> f32 {
    let lines = line_height(ui, type_scale::SECTION) + 2. * line_height(ui, type_scale::DETAILS) + 4.;
    lines.max(AVATAR)
}

/// A small uppercase label right-aligned in a `column` wide column, its value beside it.
fn labelled(ui: &mut egui::Ui, column: f32, label: &str, value: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let height = line_height(ui, type_scale::DETAILS).max(ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(egui::vec2(column, height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_min_size(egui::vec2(column, height));
            caption(ui, label);
        });
        ui.add_space(GAP - ui.spacing().item_spacing.x);
        ui.spacing_mut().item_spacing.x = GAP;
        value(ui);
    });
}

/// One person: the label right-aligned beside the name, the picture, then the name in bold,
/// the email with a chevron for copying, and the date with its time zone.
fn identity(ui: &mut egui::Ui, rect: egui::Rect, column: f32, person: &Person, worktree: &Path, p: &Palette) {
    let name_height = line_height(ui, type_scale::SECTION);
    let label = egui::Rect::from_min_size(rect.min, egui::vec2(column, name_height));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(label).layout(egui::Layout::right_to_left(egui::Align::Center)));
    caption(&mut child, &person.caption);
    let avatar = egui::Rect::from_min_size(egui::pos2(label.right() + GAP, rect.top()), egui::vec2(AVATAR, AVATAR));
    paint_avatar(ui, avatar, &person.avatar(), p, worktree);
    let lines = rect.with_min_x((avatar.right() + GAP).min(rect.right()));
    let mut text = ui.new_child(egui::UiBuilder::new().max_rect(lines).layout(egui::Layout::top_down(egui::Align::Min)));
    text.set_clip_rect(text.clip_rect().intersect(lines));
    text.spacing_mut().item_spacing.y = 2.;
    let strong = RichText::new(person.name).font(bold_font(ui.ctx(), type_scale::SECTION)).color(p.text);
    text.add(egui::Label::new(strong).truncate());
    text.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        if !person.email.is_empty() {
            let email = RichText::new(person.email).size(type_scale::DETAILS).color(p.muted);
            ui.add(egui::Label::new(email).truncate().selectable(true));
        }
        identity_menu(ui, person, p);
    });
    let date = RichText::new(dates::original(ui.ctx(), person.date)).size(type_scale::DETAILS).color(p.muted);
    text.add(egui::Label::new(date).truncate());
}

/// The small chevron beside an email: copy the name or the address.
fn identity_menu(ui: &mut egui::Ui, person: &Person, p: &Palette) {
    let size = egui::vec2(16., line_height(ui, type_scale::DETAILS));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = strings::format("CommitIdentityMenu", &[person.name]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
    if response.hovered() || response.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, f32::from(radius::SMALL), p.row_hover);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, f32::from(radius::SMALL), egui::Stroke::new(1., p.focus), egui::StrokeKind::Inside);
    }
    let ink = if response.hovered() { p.row_hover_text(p.text) } else { p.muted };
    paint_icon(ui, rect.center(), icon::CARET_DOWN, 11., ink);
    crate::context_menu::dropdown(&response, |ui| {
        if crate::context_menu::item(ui, text("CommitCopyName"), None, true).clicked() {
            ui.ctx().copy_text(person.name.to_owned());
        }
        if crate::context_menu::item(ui, text("CommitCopyEmail"), None, !person.email.is_empty()).clicked() {
            ui.ctx().copy_text(person.email.to_owned());
        }
    });
}

/// A parent's short hash in the accent color. A click selects it in History; hovering
/// shows its subject, author and date once they are known.
fn parent_link(ui: &mut egui::Ui, hash: &str, known: Option<&Commit>, worktree: &Path, p: &Palette) -> egui::Response {
    let font = egui::FontId::monospace(type_scale::DETAILS);
    let galley = ui.painter().layout_no_wrap(short(hash).to_owned(), font, p.accent);
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    let label = strings::format("CommitParentLink", &[short(hash)]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, ui.is_enabled(), &label));
    let color = if ui.is_enabled() { p.accent } else { p.disabled };
    if response.hovered() || response.has_focus() {
        let y = rect.bottom() - 0.5;
        ui.painter().line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1., color));
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.), f32::from(radius::SMALL), egui::Stroke::new(1., p.focus), egui::StrokeKind::Outside);
    }
    ui.painter().galley_with_override_text_color(rect.min, galley, color);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.on_hover_ui(|ui| parent_card(ui, hash, known, worktree, p))
}

/// The parent's hover card: its short hash, subject, author and date.
fn parent_card(ui: &mut egui::Ui, hash: &str, known: Option<&Commit>, worktree: &Path, p: &Palette) {
    ui.set_max_width(320.);
    ui.spacing_mut().item_spacing.y = 2.;
    ui.label(RichText::new(short(hash)).monospace().size(type_scale::MONOSPACE).color(p.muted));
    let Some(parent) = known else { return };
    ui.label(RichText::new(parent.subject()).font(bold_font(ui.ctx(), type_scale::BODY)).color(p.text));
    ui.add_space(2.);
    ui.horizontal(|ui| {
        let (avatar, _) = ui.allocate_exact_size(egui::vec2(20., 20.), egui::Sense::hover());
        paint_avatar(ui, avatar, parent, p, worktree);
        ui.label(RichText::new(&parent.author).size(type_scale::BODY).color(p.text));
        ui.label(RichText::new(dates::friendly(ui.ctx(), &parent.committed)).size(type_scale::SMALL).color(p.muted));
    });
}

#[cfg(test)]
#[path = "commit_summary_tests.rs"]
mod tests;
