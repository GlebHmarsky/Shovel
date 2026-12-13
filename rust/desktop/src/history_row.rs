//! The history list has a single focusable target per row. Text columns share
//! their page geometry, including when a ref or subject is unusually long.
use crate::{
    strings,
    workspace_style::{Palette, SELECTION_INSET, radius, type_scale},
};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, Ui};
use sha2::{Digest, Sha256};
use shovel_core::{
    git::{Commit, Entry},
    graph::StashLink,
};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn text(ui: &Ui, rect: Rect, label: &str, font: FontId, color: Color32) {
    if rect.width() <= 0. {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, color);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let top = rect.center().y - galley.size().y / 2.;
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(rect))
        .galley(egui::pos2(rect.left(), top), galley, color);
}

pub(super) const HEIGHT: f32 = 23.;

/// The commit body after the subject, joined into one line; empty when there is none.
fn body(message: &str) -> String {
    message.lines().skip(1).map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Whether [`body`] is not empty, without joining it.
fn has_body(message: &str) -> bool {
    message.lines().skip(1).any(|line| !line.trim().is_empty())
}

/// The subject, then a pale ↩ marker (`message` has a body after its first line) or `- body` in
/// pale gray. The subject is laid out first and keeps its width; only the description is cut,
/// with an ellipsis.
#[allow(clippy::too_many_arguments)]
fn subject_line(ui: &Ui, rect: Rect, subject: &str, message: &str, inline: bool, font: FontId, fg: Color32, p: &Palette) {
    if rect.width() <= 0. {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(subject.to_owned(), font.clone(), fg);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let used = galley.size().x;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    painter.galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.), galley, fg);
    let rest = rect.width() - used - 6.;
    if rest < 12. || !has_body(message) {
        return;
    }
    // High contrast has no in-between grays: the row's own text color, which also suits a highlight.
    let pale = if p.high_contrast { fg } else { p.muted.lerp_to_gamma(p.canvas, 0.35) };
    if !inline {
        // Phosphor's ↩: the text font's own ↩ falls back to Segoe UI Emoji, a blue tile.
        let center = egui::pos2(rect.left() + used + 11., rect.center().y);
        crate::workspace_style::paint_icon(ui, center, crate::workspace_style::icon::ARROW_U_DOWN_LEFT, 12., pale);
        return;
    }
    let (text, color) = (format!("- {}", body(message)), pale);
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap.max_width = rest;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = ui.painter().layout_job(job);
    painter.galley(egui::pos2(rect.left() + used + 6., rect.center().y - galley.size().y / 2.), galley, color);
}

/// Room for the icon inside a local branch label: the cloud after the name when the branch is
/// in sync with its upstream, else the branch icon before it.
const BRANCH_MARK: f32 = 13.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RefKind {
    /// HEAD on no branch: the first label of the checked-out commit's row.
    Detached,
    Current,
    Local,
    Remote,
    Tag,
    Other,
}

#[derive(Debug)]
struct RefLabel<'a> {
    kind: RefKind,
    name: &'a str,
    /// The remote branch merged into this local label (same commit), e.g. `origin/master`.
    remote: Option<&'a str>,
    /// Only drawn while Git creates or renames it: muted, without its kind's fill.
    drawn: bool,
}
impl RefLabel<'_> {
    fn spoken(&self) -> String {
        match self.remote {
            Some(remote) => format!("{} \u{00b7} {remote}", self.name),
            None => self.name.to_owned(),
        }
    }
}

/// A commit's labels in priority order: current branch, local branches, remote branches,
/// tags. A local branch and its upstream on the same commit become one label.
fn ref_labels<'a>(refs: &'a [shovel_core::git::Reference], current: Option<&str>) -> Vec<RefLabel<'a>> {
    // Every History row asks every frame, and most have no refs or a few: no lists in between.
    let visible = || refs.iter().filter(|r| visible_ref(&r.name));
    // An upstream on this commit that one of its local branches tracks joins that label.
    let merged = |name: &str| {
        visible().any(|r| r.name.starts_with("refs/heads/") && r.upstream.as_deref() == Some(name))
            && visible().any(|r| r.name == name)
    };
    let mut labels: Vec<_> = visible()
        .filter(|r| !merged(&r.name))
        .map(|r| {
            let (kind, name) = if let Some(name) = r.name.strip_prefix("refs/heads/") {
                (if current == Some(r.name.as_str()) { RefKind::Current } else { RefKind::Local }, name)
            } else if let Some(name) = r.name.strip_prefix("refs/remotes/") {
                (RefKind::Remote, name)
            } else if let Some(name) = r.name.strip_prefix("refs/tags/") {
                (RefKind::Tag, name)
            } else {
                (RefKind::Other, r.name.as_str())
            };
            let remote = r
                .upstream
                .as_deref()
                .filter(|upstream| merged(upstream))
                .and_then(|upstream| upstream.strip_prefix("refs/remotes/"));
            RefLabel { kind, name, remote, drawn: r.date == crate::operations::ref_optimistic::DRAWN }
        })
        .collect();
    labels.sort_by_key(|label| label.kind);
    labels
}

/// Width of the tag segment at the start of a tag label.
const TAG_ICON: f32 = 17.;

/// Tag segment, like Fork: Phosphor's `tag` icon on a tinted cell,
/// split from the name by a thin line, so a tag never reads as a branch.
fn tag_icon(ui: &Ui, badge: Rect, color: Color32, filled: bool) {
    let cell = Rect::from_min_max(badge.min, egui::pos2(badge.left() + TAG_ICON, badge.bottom()));
    let painter = ui.painter();
    if filled {
        painter.rect_filled(
            cell.shrink(1.),
            egui::CornerRadius { nw: 2, sw: 2, ne: 0, se: 0 },
            color.gamma_multiply(0.18),
        );
    }
    painter.vline(cell.right() - 0.5, (cell.top() + 1.)..=(cell.bottom() - 1.), Stroke::new(1., color.gamma_multiply(0.6)));
    crate::workspace_style::paint_icon(ui, cell.center() - egui::vec2(0.5, 0.), crate::workspace_style::icon::TAG, 12., color);
}

/// Muted blue-violet for tags, distinct from green local, red remote and gray stash labels.
fn tag_colors(dark: bool) -> (Color32, Color32) {
    if dark {
        (Color32::from_rgb(0xBC, 0xB6, 0xF2), Color32::from_rgb(0x3B, 0x38, 0x5E))
    } else {
        (Color32::from_rgb(0x55, 0x4F, 0x9E), Color32::from_rgb(0xE9, 0xE7, 0xF8))
    }
}

/// Width of the point on a Detached label's left end, aimed at the ringed commit dot.
pub(crate) const DETACHED_POINT: f32 = 6.;

/// Amber, unlike the green branch, red remote, violet tag and gray stash labels: HEAD is on
/// no branch.
pub(crate) fn detached_colors(dark: bool) -> (Color32, Color32) {
    if dark {
        (Color32::from_rgb(0xF2, 0xC9, 0x6B), Color32::from_rgb(0x4A, 0x37, 0x10))
    } else {
        (Color32::from_rgb(0x7A, 0x50, 0x00), Color32::from_rgb(0xFB, 0xEE, 0xCC))
    }
}

/// A Detached label's outline: rounded on the right like every label, its left end a point.
pub(crate) fn paint_pointed_label(painter: &egui::Painter, badge: Rect, fill: Option<Color32>, stroke: Color32) {
    // The stroke centred half a point in, as the other labels' inside strokes are.
    let r = badge.shrink(0.5);
    let corner = f32::from(radius::SMALL) - 0.5;
    let mut points = vec![
        egui::pos2(r.left(), r.center().y),
        egui::pos2(r.left() + DETACHED_POINT, r.top()),
    ];
    for (center, from) in [
        (egui::pos2(r.right() - corner, r.top() + corner), -90f32),
        (egui::pos2(r.right() - corner, r.bottom() - corner), 0.),
    ] {
        for step in 0..=4 {
            let angle = (from + 22.5 * step as f32).to_radians();
            points.push(center + corner * egui::vec2(angle.cos(), angle.sin()));
        }
    }
    points.push(egui::pos2(r.left() + DETACHED_POINT, r.bottom()));
    painter.add(egui::Shape::convex_polygon(points, fill.unwrap_or(Color32::TRANSPARENT), Stroke::new(1., stroke)));
}

/// How far a label's text is lifted to centre its capitals: [`label_text`] needs it for
/// every chip, and it depends only on the font.
fn capital_lift(ui: &Ui, font: &FontId) -> f32 {
    let capital = ui.painter().layout_no_wrap("H".to_owned(), font.clone(), Color32::PLACEHOLDER);
    capital.mesh_bounds.center().y - capital.size().y / 2.
}

/// Ref label text centred in its chip: across by width, down by the capital height
/// (`lift`, from [`capital_lift`]), so labels with and without descenders sit on one line
/// and never touch the border. `galley` is the label laid out whole, as measured for the
/// chip's width; a label cut to fit is laid out again.
#[allow(clippy::too_many_arguments)]
fn label_text(ui: &Ui, chip: Rect, label: &str, font: FontId, color: Color32, lift: f32, galley: Option<std::sync::Arc<egui::Galley>>) {
    let inner = chip.shrink2(egui::vec2(4., 0.));
    if inner.width() <= 0. {
        return;
    }
    let galley = galley.filter(|galley| galley.size().x <= inner.width()).unwrap_or_else(|| {
        let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, Color32::PLACEHOLDER);
        job.wrap.max_width = inner.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.painter().layout_job(job)
    });
    let left = (chip.center().x - galley.size().x / 2.).max(inner.left());
    let top = chip.center().y - galley.size().y / 2. - lift;
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(chip))
        .galley(egui::pos2(left, top).round(), galley, color);
}

pub(super) fn author_details(ctx: &egui::Context, commit: &Commit) -> String {
    strings::format(
        "RustCommitAuthorDetails",
        &[
            &commit.author,
            &commit.email,
            &crate::dates::original(ctx, &commit.authored),
        ],
    )
}

pub(super) fn committer_details(ctx: &egui::Context, commit: &Commit) -> String {
    strings::format(
        "RustCommitterDetails",
        &[
            &commit.committer,
            &commit.committer_email,
            &crate::dates::original(ctx, &commit.committed),
        ],
    )
}

pub(super) fn visible_ref(name: &str) -> bool {
    name != "HEAD"
        && !name
            .strip_prefix("refs/remotes/")
            .and_then(|name| name.split_once('/'))
            .is_some_and(|(_, branch)| branch == "HEAD")
}

#[derive(Clone, Copy)]
pub(super) struct Style<'a> {
    pub list_focused: bool,
    pub worktree: &'a std::path::Path,
    pub selected: bool,
    pub peer: bool,
    pub incoming: bool,
    /// The checked-out branch (`refs/heads/…`): its label is listed first.
    pub current_ref: Option<&'a str>,
    /// The checked-out commit: its dot is ringed, and with no current branch it is labelled
    /// Detached.
    pub head: Option<&'a str>,
    /// Settings → History → Commit description in list: the body inline instead of a ↩ marker.
    pub inline_description: bool,
    pub current_lane_color: Option<usize>,
    pub refs_right: bool,
}

/// Width of the graph's lane lines, in points.
const LINE_WIDTH: f32 = 1.7;

/// A lane-line color that renders like `text` on `background`. A line under two pixels
/// wide never covers a pixel fully, so antialiasing blends it toward the background and
/// it reads lighter than text of the same color; this pushes it as far the other way.
fn stroke_matching(text: Color32, background: Color32, pixels_per_point: f32) -> Color32 {
    let coverage = (LINE_WIDTH * pixels_per_point / 2.).min(1.);
    let reach = |text: u8, background: u8| {
        (f32::from(background) + (f32::from(text) - f32::from(background)) / coverage).round().clamp(0., 255.) as u8
    };
    Color32::from_rgb(reach(text.r(), background.r()), reach(text.g(), background.g()), reach(text.b(), background.b()))
}

/// `foreground` is the row's text color. `line` replaces it for this commit's own lane
/// lines on a muted (incoming) row, so they read as the same gray as its text.
fn graph(ui: &Ui, entry: &Entry, rect: Rect, p: &Palette, foreground: Color32, line: Color32, style: &Style<'_>) {
    let lane_color = |i: usize| lane_color(ui, p, style, i, entry.graph.color, foreground);
    let point = |lane: usize, y: f32| lane_point(rect, lane, y);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let curve = |a: Pos2, b: Pos2, stroke: Stroke| {
        if a.x == b.x {
            painter.line_segment([a, b], stroke);
        } else {
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [a, Pos2::new(a.x, b.y), Pos2::new(b.x, a.y), b],
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
        }
    };
    let center = point(entry.graph.node, 0.5);
    let stash_color = if p.high_contrast {
        foreground
    } else {
        Color32::from_gray(if ui.visuals().dark_mode { 168 } else { 102 })
    };
    let stash_stroke = Stroke::new(1.7, stash_color);
    let rail = |lane, y, shared| point(lane, y) - egui::vec2(if shared { 8. } else { 0. }, 0.);
    match entry.graph.stash_link {
        Some(StashLink::Leaf { first, shared }) => {
            let lane = entry.graph.node;
            if shared {
                curve(rail(lane, 0.5, shared), center, stash_stroke);
            }
            curve(
                rail(lane, if first { 0.5 } else { 0. }, shared),
                rail(lane, 1., shared),
                stash_stroke,
            );
        }
        Some(StashLink::Base { lane, shared }) => {
            curve(rail(lane, 0., shared), center, stash_stroke)
        }
        None => {}
    }
    for segment in &entry.graph.lines {
        let muted = style.incoming && !p.high_contrast && segment.color == entry.graph.color;
        curve(
            point(segment.from, segment.from_y),
            point(segment.to, segment.to_y),
            Stroke::new(LINE_WIDTH, if muted { line } else { lane_color(segment.color) }),
        );
    }
    let color = lane_color(entry.graph.color);
    if style.head == Some(entry.commit.hash.as_str()) {
        // "You are here": a ring around the checked-out commit, white in Dark and the row's
        // text color in Light (white on a selected row there too).
        let ring = if ui.visuals().dark_mode && !p.high_contrast { Color32::WHITE } else { foreground };
        painter.circle_stroke(center, 6.3, Stroke::new(1.6, ring));
    }
    if entry.graph.is_stash() {
        painter.circle_filled(center, 3.3, stash_color);
    } else if entry.graph.is_merge {
        painter.circle_stroke(center, 4., Stroke::new(1.5, color));
        painter.circle_filled(center, 1.3, color);
    } else {
        painter.circle_filled(center, 3.3, color);
    }
}

/// The color of lane color `i` in a row whose own commit has color `own`.
fn lane_color(ui: &Ui, p: &Palette, style: &Style<'_>, i: usize, own: usize, foreground: Color32) -> Color32 {
    let colors = if ui.visuals().dark_mode {
        [0xdba24a, 0xd78279, 0x82b787, 0x7eabe0, 0xb398d5]
    } else {
        [0x855812, 0x9a3836, 0x387348, 0x355f99, 0x75538e]
    };
    let value = colors[i % colors.len()];
    if p.high_contrast || (style.incoming && i == own) {
        foreground
    } else if style.current_lane_color == Some(i) {
        p.accent_control(ui.visuals().dark_mode).0
    } else {
        Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }
}

/// Where lane `lane` crosses height `y` (0 top, 1 bottom) of a row's graph column `rect`.
fn lane_point(rect: Rect, lane: usize, y: f32) -> Pos2 {
    egui::pos2(rect.left() + 8. + 16. * lane as f32, rect.top() + rect.height() * y)
}

/// A row the History stream has not reached yet: the row's place, with faint
/// bars where its subject, author and date will be.
pub fn placeholder(ui: &mut Ui, lanes: usize, p: &Palette) {
    let graph_width = lanes as f32 * 16.;
    let width = ui.available_width().max(graph_width + 599.);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let bar = p.muted.gamma_multiply(0.18);
    let painter = ui.painter();
    painter.rect_filled(rect, 0., p.canvas);
    let block = |left: f32, width: f32| {
        Rect::from_min_size(egui::pos2(left, rect.center().y - 4.), egui::vec2(width.max(0.), 8.))
    };
    let author = rect.right() - 76. - 154. - 134.;
    painter.rect_filled(block(rect.left() + graph_width + 6., (author - rect.left() - graph_width - 12.) * 0.45), f32::from(radius::SMALL), bar);
    painter.rect_filled(block(author + 25., 80.), f32::from(radius::SMALL), bar);
    painter.rect_filled(block(rect.right() - 76. - 154., 96.), f32::from(radius::SMALL), bar);
}

pub fn show(ui: &mut Ui, entry: &Entry, lanes: usize, style: Style<'_>, p: &Palette) -> egui::Response {
    use crate::commit::pending;
    let Some(at) = entry.references.iter().position(|r| r.name == pending::MARKER) else {
        return row(ui, entry, lanes, style, p, false);
    };
    let mut entry = entry.clone();
    entry.references.remove(at);
    let Some(commit) = pending::find(style.worktree, &entry.commit.hash) else {
        return row(ui, &entry, lanes, style, p, false);
    };
    pending_row(ui, &commit, &entry, lanes, &style, p);
    let response = row(ui, &entry, lanes, style, p, false);
    // HEAD's own lane now continues up into the pending commit's dot.
    let graph = Rect::from_min_size(response.rect.min, egui::vec2(lanes as f32 * 16., HEIGHT));
    let color = lane_color(ui, p, &style, entry.graph.color, entry.graph.color, p.history_text);
    ui.painter().with_clip_rect(ui.clip_rect().intersect(graph)).line_segment(
        [lane_point(graph, entry.graph.node, 0.), lane_point(graph, entry.graph.node, 0.5)],
        Stroke::new(LINE_WIDTH, color),
    );
    response
}

/// The temporary row of a commit Local Changes accepted, above `head`, the HEAD row it will
/// follow: its subject, author and "now", with "Committing…" for the hash and a hollow dot on
/// HEAD's lane until Git created it, then the hash and a filled dot until History lists the
/// real row. Lanes passing HEAD's row from above pass this one too. Nothing to click: it is
/// not a commit yet.
fn pending_row(ui: &mut Ui, commit: &crate::commit::pending::Pending, head: &Entry, lanes: usize, style: &Style<'_>, p: &Palette) {
    let graph_width = lanes as f32 * 16.;
    let width = ui.available_width().max(graph_width + 599.);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::hover());
    let created = commit.created.as_deref();
    let subject = if commit.subject.is_empty() { strings::text("EmptyCommitSubject") } else { commit.subject.clone() };
    let state = strings::text(if created.is_some() { "HistoryCommitted" } else { "HistoryCommitting" });
    response.widget_info(|| {
        let description = strings::format("HistoryPendingAccessible", &[&subject, &commit.author, &state]);
        egui::WidgetInfo::labeled(egui::Role::Row, true, description)
    });
    if !ui.is_rect_visible(rect) {
        return;
    }
    let fg = p.history_text;
    ui.painter().rect_filled(rect, 0., if response.hovered() { p.row_hover } else { p.canvas });
    let column = |x: f32, w: f32| Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, rect.height()));
    let graph = column(rect.left(), graph_width);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(graph));
    for segment in head.graph.lines.iter().filter(|segment| segment.from_y == 0.) {
        let color = lane_color(ui, p, style, segment.color, head.graph.color, fg);
        painter.line_segment([lane_point(graph, segment.from, 0.), lane_point(graph, segment.from, 1.)], Stroke::new(LINE_WIDTH, color));
    }
    if let Some(StashLink::Base { lane, shared }) = head.graph.stash_link {
        let gray = if p.high_contrast { fg } else { Color32::from_gray(if ui.visuals().dark_mode { 168 } else { 102 }) };
        let rail = |y| lane_point(graph, lane, y) - egui::vec2(if shared { 8. } else { 0. }, 0.);
        painter.line_segment([rail(0.), rail(1.)], Stroke::new(1.7, gray));
    }
    let color = lane_color(ui, p, style, head.graph.color, head.graph.color, fg);
    let center = lane_point(graph, head.graph.node, 0.5);
    painter.line_segment([center, lane_point(graph, head.graph.node, 1.)], Stroke::new(LINE_WIDTH, color));
    if created.is_some() {
        painter.circle_filled(center, 3.3, color);
    } else {
        // Hollow, on the row's background, so the lane line stops at its ring.
        painter.circle(center, 3.3, p.canvas, Stroke::new(1.5, color));
    }
    let hash = column(rect.right() - 76., 72.);
    let date = column(hash.left() - 154., 150.);
    let author = column(date.left() - 134., 130.);
    let font = FontId::proportional(type_scale::BODY);
    match created {
        Some(hash_text) => text(ui, hash, &hash_text[..hash_text.len().min(8)], FontId::monospace(type_scale::MONOSPACE), p.muted),
        None => text(ui, hash, &strings::text("HistoryCommitting"), FontId::proportional(type_scale::SMALL), p.muted),
    }
    text(ui, date, &strings::text("HistoryCommitNow"), font.clone(), p.muted);
    let now = chrono::Local::now().fixed_offset();
    let shown = Commit {
        hash: created.unwrap_or_default().to_owned(),
        parents: vec![commit.parent.clone()],
        author: commit.author.clone(),
        email: commit.email.clone(),
        authored: now,
        committer: commit.author.clone(),
        committer_email: commit.email.clone(),
        committed: now,
        message: commit.subject.clone(),
    };
    if !commit.author.is_empty() {
        let avatar = Rect::from_center_size(egui::pos2(author.left() + 10., author.center().y), egui::vec2(20., 20.));
        paint_avatar(ui, avatar, &shown, p, style.worktree);
        text(ui, column(author.left() + 25., author.width() - 25.), &commit.author, font.clone(), fg);
    }
    let subject_rect = column(rect.left() + graph_width + 6., author.left() - rect.left() - graph_width - 12.);
    subject_line(ui, subject_rect, &subject, "", style.inline_description, font, fg, p);
    response.on_hover_text(state);
}

/// A row read ahead of the History stream: its text with a placeholder graph,
/// and nothing to click until the stream lists it.
pub fn provisional(ui: &mut Ui, entry: &Entry, lanes: usize, style: Style<'_>, p: &Palette) -> egui::Response {
    row(ui, entry, lanes, style, p, true)
}

fn row(ui: &mut Ui, entry: &Entry, lanes: usize, style: Style<'_>, p: &Palette, provisional: bool) -> egui::Response {
    let Style {
        list_focused,
        worktree,
        selected,
        peer,
        incoming,
        refs_right,
        current_ref,
        head,
        inline_description,
        ..
    } = style;
    let detached = (current_ref.is_none() && head == Some(entry.commit.hash.as_str()))
        .then(|| strings::text("HistoryDetached"));
    let graph_width = lanes as f32 * 16.;
    let width = ui.available_width().max(graph_width + 599.);
    let sense = if provisional { egui::Sense::hover() } else { egui::Sense::click() };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), sense);
    let c = &entry.commit;
    let committed = crate::dates::local(ui.ctx(), &c.committed);
    let empty_subject = c
        .subject()
        .is_empty()
        .then(|| strings::text("EmptyCommitSubject"));
    let subject_text = empty_subject.as_deref().unwrap_or_else(|| c.subject());
    response.widget_info(|| {
        let mut description = strings::format(
            "RustHistoryRowAccessible",
            &[subject_text, &c.author, &committed, &c.hash],
        );
        let refs = detached
            .iter()
            .map(String::as_str)
            .chain(entry.references.iter().filter(|r| visible_ref(&r.name)).map(|r| r.name.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        if !refs.is_empty() {
            description = strings::format("RustHistoryRowWithRefs", &[&description, &refs]);
        }
        if incoming {
            description = strings::format("RustHistoryRowIncoming", &[&description]);
        }
        if peer {
            description = strings::format("SameAuthorAccessible", &[&description]);
        }
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &description)
    });
    let background = if selected {
        p.canvas
    } else if response.hovered() {
        p.row_hover
    } else if peer {
        p.author_peer
    } else {
        p.canvas
    };
    // A hovered row keeps its resting text in Light, where hover is only a quiet tint.
    let inverted = selected || response.hovered() && !p.row_hover_keeps_text;
    let fg = if incoming && !p.high_contrast {
        if inverted {
            Color32::from_gray(235)
        } else {
            p.muted.lerp_to_gamma(p.canvas, 0.16)
        }
    } else if inverted {
        p.selection_text
    } else {
        p.history_text
    };
    ui.painter().rect_filled(rect, 0., background);
    let selection = rect.shrink2(egui::vec2(SELECTION_INSET, 0.));
    let corner = crate::workspace_style::radius::MEDIUM;
    let mut under_graph = background;
    if selected {
        under_graph = if response.has_focus() || list_focused { p.active_selection } else { p.selected };
        ui.painter().rect_filled(selection, corner, under_graph);
    }
    if response.has_focus() {
        let (outline, corner) = if selected { (selection, corner) } else { (rect, 0) };
        ui.painter().rect_stroke(
            outline,
            corner,
            Stroke::new(1., if p.high_contrast { fg } else { p.focus }),
            egui::StrokeKind::Inside,
        );
    }
    let column = |x: f32, w: f32| {
        Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, rect.height()))
    };
    if provisional {
        let bar = Rect::from_min_size(
            egui::pos2(rect.left() + 6., rect.center().y - 4.),
            egui::vec2((graph_width - 12.).max(8.), 8.),
        );
        ui.painter().rect_filled(bar, f32::from(radius::SMALL), p.muted.gamma_multiply(0.18));
    } else {
        let graph_line = if incoming && !p.high_contrast {
            stroke_matching(fg, under_graph, ui.ctx().pixels_per_point())
        } else {
            fg
        };
        graph(ui, entry, column(rect.left(), graph_width), p, fg, graph_line, &style);
    }
    let hash = column(rect.right() - 76., 72.);
    let date = column(hash.left() - 154., 150.);
    let author = column(date.left() - 134., 130.);
    let font = FontId::proportional(type_scale::BODY);
    let secondary = if inverted || incoming {
        fg
    } else {
        p.muted
    };
    text(
        ui,
        hash,
        &c.hash[..c.hash.len().min(8)],
        FontId::monospace(type_scale::MONOSPACE),
        secondary,
    );
    text(ui, date, &committed, font.clone(), secondary);
    let avatar = Rect::from_center_size(
        egui::pos2(author.left() + 10., author.center().y),
        egui::vec2(20., 20.),
    );
    paint_avatar(ui, avatar, c, p, worktree);
    text(
        ui,
        column(author.left() + 25., author.width() - 25.),
        &c.author,
        font.clone(),
        fg,
    );
    let mut subject = column(
        rect.left() + graph_width + 6.,
        author.left() - rect.left() - graph_width - 12.,
    );
    // Whole labels only, at most 40% of the row; what does not fit becomes one +N chip.
    let budget = subject.width() * 0.4;
    let mut labels = ref_labels(&entry.references, current_ref);
    if let Some(name) = &detached {
        labels.insert(0, RefLabel { kind: RefKind::Detached, name, remote: None, drawn: false });
    }
    let body_font = font;
    let font = FontId::proportional(type_scale::SMALL);
    // Each label is laid out once: its width sizes the chip, then the same galley is painted
    // in the chip's color.
    let chip_width = |label: &RefLabel| {
        let galley = ui.painter().layout_no_wrap(label.name.to_owned(), font.clone(), Color32::PLACEHOLDER);
        let width = galley.size().x
            + 12.
            + if matches!(label.kind, RefKind::Current | RefKind::Local) { BRANCH_MARK } else { 0. }
            + if label.kind == RefKind::Tag { TAG_ICON } else { 0. }
            + if label.kind == RefKind::Detached { DETACHED_POINT } else { 0. };
        (width, galley)
    };
    let more_width = |hidden: usize| {
        ui.painter().layout_no_wrap(format!("+{hidden}"), font.clone(), Color32::PLACEHOLDER).size().x + 12.
    };
    let mut shown = Vec::with_capacity(labels.len());
    let mut used = 0.;
    for (index, label) in labels.iter().enumerate() {
        let (width, galley) = chip_width(label);
        let rest = labels.len() - index - 1;
        let more = if rest > 0 { more_width(rest) + 4. } else { 0. };
        if used + width + more > budget {
            if shown.is_empty() {
                // One very long name: show it cut rather than nothing.
                shown.push((label, (budget - more).max(24.), None));
                used += (budget - more).max(24.) + 4.;
            }
            break;
        }
        shown.push((label, width, Some(galley)));
        used += width + 4.;
    }
    let hidden = labels.len() - shown.len();
    let overflow = (hidden > 0).then(|| more_width(hidden));
    if let Some(width) = overflow {
        used += width + 4.;
    }
    let lift = if labels.is_empty() { 0. } else { capital_lift(ui, &font) };
    let mut x = if refs_right {
        subject.right() - used
    } else {
        subject.left()
    };
    for (label, width, galley) in shown {
        // Incoming commits keep their label colors; only their text and graph are muted.
        let (badge_fg, badge_bg) = if label.drawn {
            (secondary, None)
        } else if p.high_contrast || entry.graph.is_stash() {
            (fg, None)
        } else {
            match label.kind {
                RefKind::Current | RefKind::Local => (p.diff_added_text, Some(p.diff_added_background)),
                RefKind::Remote => (p.diff_removed_text, Some(p.diff_removed_background)),
                RefKind::Tag => {
                    let (text, fill) = tag_colors(ui.visuals().dark_mode);
                    (text, Some(fill))
                }
                RefKind::Detached => {
                    let (text, fill) = detached_colors(ui.visuals().dark_mode);
                    (text, Some(fill))
                }
                RefKind::Other => (fg, None),
            }
        };
        let badge = Rect::from_min_size(egui::pos2(x, rect.top() + 3.), egui::vec2(width, 17.));
        let outline = badge_bg.map_or(secondary, |_| badge_fg);
        let mut text_rect = badge;
        if label.kind == RefKind::Detached {
            // Its point aims left, at the ringed commit dot.
            paint_pointed_label(ui.painter(), badge, badge_bg, outline);
            text_rect.min.x += DETACHED_POINT;
        } else {
            if let Some(bg) = badge_bg {
                ui.painter().rect_filled(badge, f32::from(radius::SMALL), bg);
            }
            ui.painter().rect_stroke(badge, f32::from(radius::SMALL), Stroke::new(1., outline), egui::StrokeKind::Inside);
        }
        if label.kind == RefKind::Tag && badge.width() > TAG_ICON + 8. {
            text_rect.min.x += TAG_ICON;
            tag_icon(ui, badge, badge_fg, badge_bg.is_some());
        }
        if matches!(label.kind, RefKind::Current | RefKind::Local) && badge.width() > BRANCH_MARK + 12. {
            use crate::workspace_style::{Icon, icon, paint_icon};
            if label.remote.is_some() {
                // In sync with its upstream: the name, then the cloud the sidebar gives remotes.
                text_rect.max.x -= BRANCH_MARK;
                let center = egui::pos2(badge.right() - 3. - BRANCH_MARK / 2., badge.center().y);
                paint_icon(ui, center, icon::CLOUD, 12., badge_fg);
            } else {
                // Ahead, behind or with no upstream: the branch icon, then the name.
                text_rect.min.x += BRANCH_MARK;
                let center = egui::pos2(badge.left() + 3. + BRANCH_MARK / 2., badge.center().y);
                Icon::Branch.paint(ui, center, 12., badge_fg);
            }
        }
        label_text(ui, text_rect, label.name, font.clone(), badge_fg, lift, galley);
        x += width + 4.;
    }
    if let Some(width) = overflow {
        let chip = Rect::from_min_size(egui::pos2(x, rect.top() + 3.), egui::vec2(width, 17.));
        ui.painter().rect_stroke(chip, f32::from(radius::SMALL), Stroke::new(1., secondary), egui::StrokeKind::Inside);
        label_text(ui, chip, &format!("+{hidden}"), font.clone(), fg, lift, None);
        let more = crate::workspace_style::lazy_hover_text(
            ui.interact(chip, response.id.with("more-refs"), egui::Sense::click()),
            || labels.iter().map(RefLabel::spoken).collect::<Vec<_>>().join("\n"),
        );
        egui::Popup::from_toggle_button_response(&more).show(|ui| {
            for label in &labels {
                ui.label(label.spoken());
            }
        });
    }
    if refs_right {
        subject.max.x -= used;
    } else {
        subject.min.x += used;
    }
    subject_line(ui, subject, subject_text, &c.message, inline_description, body_font, fg, p);
    response.on_hover_ui(|ui| hover_card(ui, c, subject_text, incoming, worktree, p))
}

/// Width of the commit hover card; the subject and description wrap inside it.
const CARD_WIDTH: f32 = 340.;
/// At most this many description lines in the card; the details pane has the rest.
const CARD_LINES: usize = 8;

/// The description under the subject with its paragraphs, cut to [`CARD_LINES`] lines.
fn card_description(message: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in message.lines().skip(1).map(str::trim_end) {
        let blank = line.trim().is_empty();
        if blank && lines.last().is_none_or(|last| last.is_empty()) {
            continue;
        }
        lines.push(if blank { "" } else { line });
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    let mut cut = lines.len() > CARD_LINES;
    lines.truncate(CARD_LINES);
    let mut text = lines.join("\n");
    if text.chars().count() > 600 {
        text = text.chars().take(600).collect();
        cut = true;
    }
    if cut {
        text.push('\u{2026}');
    }
    text
}

/// The History commit hover card: author picture and name, friendly date, the subject
/// large and the description smaller and muted. It reads only the row's loaded commit,
/// never Git; rows past the newest `FULL_MESSAGES` hold just their subject, so their
/// card has no description. No hash, UTC offset or ref paths (docs/style-guide.md).
fn hover_card(ui: &mut Ui, c: &Commit, subject: &str, incoming: bool, worktree: &std::path::Path, p: &Palette) {
    ui.set_max_width(CARD_WIDTH);
    ui.spacing_mut().item_spacing.y = 2.;
    ui.horizontal(|ui| {
        let (avatar, _) = ui.allocate_exact_size(egui::vec2(32., 32.), egui::Sense::hover());
        paint_avatar(ui, avatar, c, p, worktree);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(&c.author).size(type_scale::BODY).color(p.text));
            ui.label(egui::RichText::new(crate::dates::friendly(ui.ctx(), &c.committed)).size(type_scale::SMALL).color(p.muted));
        });
    });
    ui.add_space(6.);
    ui.label(egui::RichText::new(subject).size(type_scale::SECTION).color(p.text));
    let description = card_description(&c.message);
    if !description.is_empty() {
        ui.add_space(2.);
        ui.label(egui::RichText::new(description).size(type_scale::BODY).color(p.muted));
    }
    if incoming {
        ui.add_space(4.);
        ui.label(egui::RichText::new(strings::text("HistoryIncoming")).size(type_scale::SMALL).color(p.muted));
    }
}

pub fn paint_avatar(
    ui: &Ui,
    avatar: Rect,
    c: &shovel_core::git::Commit,
    p: &Palette,
    worktree: &std::path::Path,
) {
    if let Some(texture) = crate::avatars::picture(ui.ctx(), worktree, c) {
        let size = texture.size_vec2();
        let uv = Rect::from_center_size(
            egui::pos2(0.5, 0.5),
            egui::Vec2::splat(size.min_elem()) / size,
        );
        egui::Image::new(&texture)
            .uv(uv)
            .corner_radius(radius::SMALL)
            .paint_at(ui, avatar);
        return;
    }
    let bottom = avatar_color(c);
    paint_avatar_gradient(
        ui,
        avatar,
        bottom.lerp_to_gamma(Color32::BLACK, 0.26),
        bottom,
    );
    let painter = ui.painter().with_clip_rect(avatar);
    if p.high_contrast {
        painter.rect_stroke(
            avatar,
            f32::from(radius::SMALL),
            Stroke::new(1., p.border),
            egui::StrokeKind::Inside,
        );
    }
    let font = crate::workspace_style::avatar_bold_font(ui.ctx(), avatar.height() * 0.52);
    let label = remembered_initials(&c.author);
    if let Some(font) = font {
        painter.text(
            avatar.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            Color32::WHITE,
        );
    } else {
        let font = FontId::proportional(avatar.height() * 0.52);
        let galley = painter.layout_no_wrap(label, font, Color32::WHITE);
        let origin = avatar.center() - galley.size() * 0.5;
        for x in [-0.28, 0.28] {
            painter.galley(origin + egui::vec2(x, 0.), galley.clone(), Color32::WHITE);
        }
    }
}

const AVATAR_COLORS: [u32; 22] = [
    0xb33f57, 0xb3461d, 0xa85717, 0x93620e, 0x756911, 0x5f7715, 0x357b28, 0x177d49, 0x007f58,
    0x007b6a, 0x007a75, 0x007787, 0x006f9e, 0x1e69b4, 0x3160c6, 0x5451c8, 0x6c49bf, 0x8244b0,
    0x983b9c, 0xa73585, 0xaa3e65, 0xb4374d,
];

/// How many identities [`avatar_color`] remembers before it starts over.
const AVATAR_COLOR_CACHE: usize = 4096;

thread_local! {
    /// [`avatar_color`] by the email as written, or by the author when the email is blank:
    /// History paints a row's avatar every frame, and a few people write most commits.
    static AVATAR_COLOR_BY: std::cell::RefCell<[std::collections::HashMap<String, Color32>; 2]> = Default::default();
}

fn avatar_color(commit: &Commit) -> Color32 {
    let blank = commit.email.trim().is_empty();
    let key = if blank { &commit.author } else { &commit.email };
    AVATAR_COLOR_BY.with_borrow_mut(|known| {
        let known = &mut known[usize::from(blank)];
        if let Some(color) = known.get(key.as_str()) {
            return *color;
        }
        if known.len() >= AVATAR_COLOR_CACHE {
            known.clear();
        }
        let color = identity_color(commit);
        known.insert(key.clone(), color);
        color
    })
}

/// The color of the commit's normalized author identity: its email in lower case, else its name.
fn identity_color(commit: &Commit) -> Color32 {
    let email = commit.email.trim().to_lowercase();
    let identity = if email.is_empty() {
        commit.author.trim()
    } else {
        &email
    };
    let digest = Sha256::digest(identity.as_bytes());
    let color = AVATAR_COLORS[usize::from(digest[0]) * AVATAR_COLORS.len() / 256];
    Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

thread_local! {
    /// [`initials`] by author: History paints a row's avatar every frame.
    static INITIALS: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
}

/// [`initials`], worked out once per author name (at most [`AVATAR_COLOR_CACHE`] remembered).
fn remembered_initials(author: &str) -> String {
    INITIALS.with_borrow_mut(|known| {
        if let Some(initials) = known.get(author) {
            return initials.clone();
        }
        if known.len() >= AVATAR_COLOR_CACHE {
            known.clear();
        }
        let label = initials(author);
        known.insert(author.to_owned(), label.clone());
        label
    })
}

fn initials(author: &str) -> String {
    let mut initials = String::new();
    for word in author.split_whitespace().take(2) {
        if let Some(initial) = word.graphemes(true).next()
            && let Some(upper) = initial.to_uppercase().graphemes(true).next()
        {
            initials.push_str(upper);
        }
    }
    if initials.is_empty() {
        "?".into()
    } else {
        initials
    }
}

fn paint_avatar_gradient(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let radius = f32::from(radius::SMALL).min(rect.width().min(rect.height()) / 2.);
    let corners = [
        (rect.left_top() + egui::vec2(radius, radius), PI),
        (
            rect.right_top() + egui::vec2(-radius, radius),
            PI + FRAC_PI_2,
        ),
        (rect.right_bottom() - egui::vec2(radius, radius), 0.),
        (rect.left_bottom() + egui::vec2(radius, -radius), FRAC_PI_2),
    ];
    // Every History row paints one every frame: the mesh is sized once, and the corner
    // directions are the same each time.
    let mut mesh = egui::epaint::Mesh::default();
    mesh.reserve_vertices(17);
    mesh.reserve_triangles(16);
    mesh.colored_vertex(rect.center(), top.lerp_to_gamma(bottom, 0.5));
    for (center, start) in corners {
        for step in 0..=3 {
            let angle = start + FRAC_PI_2 * step as f32 / 3.;
            let point = center + egui::Vec2::angled(angle) * radius;
            let tint = (point.y - rect.top()) / rect.height();
            mesh.colored_vertex(point, top.lerp_to_gamma(bottom, tint));
        }
    }
    let edge_count = mesh.vertices.len() as u32 - 1;
    for edge in 0..edge_count {
        mesh.add_triangle(0, 1 + edge, 1 + (edge + 1) % edge_count);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        let hash = "a".repeat(40);
        Entry {
            commit: Commit {
                hash: hash.clone(),
                parents: vec![],
                message: String::new(),
                author: "First".into(),
                email: "one@example.invalid".into(),
                authored: "2023-05-05T22:17:00-08:00".parse().unwrap(),
                committer: "Second".into(),
                committer_email: "two@example.invalid".into(),
                committed: "2026-11-18T22:59:33+14:00".parse().unwrap(),
            },
            graph: shovel_core::graph::Row {
                node: 0,
                color: 0,
                width: 1,
                is_merge: false,
                stash_link: None,
                lines: vec![],
            },
            references: vec![shovel_core::git::Reference {
                name: "refs/heads/topic".into(),
                hash,
                upstream: None,
                date: 0,
            }],
        }
    }

    #[test]
    fn ref_labels_keep_their_kind_colors_and_center_their_text() {
        let mut entry = entry();
        let hash = entry.references[0].hash.clone();
        for name in ["refs/remotes/origin/topic", "refs/tags/V1"] {
            entry.references.push(shovel_core::git::Reference { name: name.into(), hash: hash.clone(), upstream: None, date: 0 });
        }
        for (dark, zoom) in [(false, 1.), (true, 1.5)] {
            let ctx = egui::Context::default();
            crate::workspace_style::install_icon_font(&ctx);
            ctx.set_zoom_factor(zoom);
            ctx.set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
            let palette = Palette::for_mode(dark);
            let out = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(900.);
                show(ui, &entry, 1, Style {
                    list_focused: false,
                    worktree: std::path::Path::new(""),
                    selected: false,
                    peer: false,
                    incoming: false,
                    current_ref: None,
                    head: None,
                    inline_description: false,
                    current_lane_color: None,
                    refs_right: false,
                }, &palette);
            });
            let chip = |fill: Color32| out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == fill && rect.rect.height() == 17. => Some(rect.rect),
                _ => None,
            });
            let local = chip(palette.diff_added_background);
            let remote = chip(palette.diff_removed_background);
            let tag = chip(tag_colors(dark).1);
            let ink = out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "V1" => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            let icon = out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == crate::workspace_style::icon::TAG.to_string() => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            out.drop_without_applying_deltas();
            assert!(local.is_some() && remote.is_some(), "local green and remote red labels");
            let (tag, ink) = (tag.expect("blue-violet tag label"), ink.expect("tag text"));
            let icon = icon.expect("tag icon");
            assert!(tag.contains_rect(icon) && icon.right() < ink.left(), "the tag icon leads the label: {icon:?} {ink:?}");
            let text_area = Rect::from_min_max(egui::pos2(tag.left() + TAG_ICON, tag.top()), tag.max);
            let off = ink.center() - text_area.center();
            assert!(off.x.abs() <= 0.75 && off.y.abs() <= 0.75, "tag text is {off:?} off its chip centre at {zoom}");
            assert!(ink.left() - text_area.left() >= 3. && tag.right() - ink.right() >= 3., "tag text touches its border");
        }
    }

    fn reference(name: &str, upstream: Option<&str>) -> shovel_core::git::Reference {
        shovel_core::git::Reference { name: name.into(), hash: "a".repeat(40), upstream: upstream.map(str::to_owned), date: 0 }
    }

    #[test]
    fn labels_merge_tracked_pairs_and_follow_priority() {
        let refs = [
            reference("refs/tags/v1", None),
            reference("refs/remotes/origin/feature", None),
            reference("refs/heads/feature", Some("refs/remotes/origin/elsewhere")),
            reference("refs/remotes/origin/master", None),
            reference("refs/heads/master", Some("refs/remotes/origin/master")),
            reference("refs/heads/work", None),
        ];
        let labels = ref_labels(&refs, Some("refs/heads/work"));
        let shown: Vec<_> = labels.iter().map(|label| (label.kind, label.name, label.remote)).collect();
        assert_eq!(shown, [
            (RefKind::Current, "work", None),
            (RefKind::Local, "feature", None),
            (RefKind::Local, "master", Some("origin/master")),
            (RefKind::Remote, "origin/feature", None),
            (RefKind::Tag, "v1", None),
        ]);
    }

    #[test]
    fn in_sync_branches_end_in_a_cloud_and_other_local_branches_lead_with_the_branch_icon() {
        let mut entry = entry();
        entry.references = vec![
            reference("refs/remotes/origin/master", None),
            reference("refs/heads/master", Some("refs/remotes/origin/master")),
            // Its upstream is on another commit: diverged, so its own label stays elsewhere.
            reference("refs/heads/feature", Some("refs/remotes/origin/feature")),
            reference("refs/heads/work", None),
        ];
        let ctx = egui::Context::default();
        crate::workspace_style::install_icon_font(&ctx);
        let palette = Palette::for_mode(false);
        let out = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(900.);
            show(ui, &entry, 1, Style {
                list_focused: false,
                worktree: std::path::Path::new(""),
                selected: false,
                peer: false,
                incoming: false,
                current_ref: Some("refs/heads/work"),
                head: None,
                inline_description: false,
                current_lane_color: None,
                refs_right: false,
            }, &palette);
        });
        let bounds = |wanted: &str| -> Vec<Rect> {
            out.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => Some(text.galley.mesh_bounds.translate(text.pos.to_vec2())),
                _ => None,
            }).collect()
        };
        let clouds = bounds(&crate::workspace_style::icon::CLOUD.to_string());
        // The branch icon is Shovel's own outline, one flat mesh no bigger than its 12 points.
        let branches: Vec<Rect> = out.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) => Some(Rect::from_points(&mesh.vertices.iter().filter(|v| v.color.a() > 0).map(|v| v.pos).collect::<Vec<_>>())),
            _ => None,
        }).filter(|ink| ink.width() <= 12. && ink.height() <= 12.).collect();
        let names = ["master", "feature", "work"].map(|name| bounds(name).first().copied().unwrap_or_else(|| panic!("no {name} text")));
        // Only the graph's commit dot is a circle; ref labels have none.
        let circles = out.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Circle(c) if (c.radius - 3.3).abs() > 0.01)).count();
        out.drop_without_applying_deltas();
        assert_eq!(circles, 0, "a ref label drew a circle");
        let [master, feature, work] = names;
        assert_eq!(clouds.len(), 1, "one cloud, on the in-sync master: {clouds:?}");
        assert!(clouds[0].left() > master.right() && (clouds[0].center().y - master.center().y).abs() < 3., "the cloud follows master");
        assert_eq!(branches.len(), 2, "feature and work lead with the branch icon: {branches:?}");
        for name in [feature, work] {
            // Measured from the icon's ink, which stops short of a glyph's box.
            assert!(branches.iter().any(|icon| icon.right() < name.left() && name.left() - icon.right() < 8.), "branch icon before {name:?}");
        }
    }

    #[test]
    fn the_checked_out_commit_is_ringed_and_a_detached_one_is_labelled_first() {
        let mut entry = entry();
        entry.references = vec![reference("refs/heads/work", None)];
        let ctx = egui::Context::default();
        crate::workspace_style::install_icon_font(&ctx);
        let palette = Palette::for_mode(true);
        for (current, head, detached) in [
            (None, Some(entry.commit.hash.clone()), true),
            (Some("refs/heads/work"), Some(entry.commit.hash.clone()), false),
            (None, Some("f".repeat(40)), false),
        ] {
            let out = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(900.);
                show(ui, &entry, 1, Style {
                    list_focused: false,
                    worktree: std::path::Path::new(""),
                    selected: false,
                    peer: false,
                    incoming: false,
                    current_ref: current,
                    head: head.as_deref(),
                    inline_description: false,
                    current_lane_color: None,
                    refs_right: false,
                }, &palette);
            });
            let rings = out.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Circle(c) if (c.radius - 6.3).abs() < 0.01 && c.stroke.color == Color32::WHITE)).count();
            let text_left = |wanted: &str| out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => Some(text.pos.x),
                _ => None,
            });
            let pointed = out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Path(path) if path.closed && path.points.len() == 13));
            let (label, branch) = (text_left(&strings::text("HistoryDetached")), text_left("work"));
            out.drop_without_applying_deltas();
            let here = head.as_deref() == Some(entry.commit.hash.as_str());
            assert_eq!(rings, usize::from(here), "ring only on the checked-out commit");
            assert_eq!(label.is_some(), detached, "Detached only with no current branch");
            assert_eq!(pointed, detached, "the Detached label is the pointed one");
            if let (Some(label), Some(branch)) = (label, branch) {
                assert!(label < branch, "Detached comes before the branch labels");
            }
        }
    }

    #[test]
    fn crowded_rows_keep_whole_labels_and_collapse_the_rest() {
        let mut entry = entry();
        entry.references = (0..12).map(|i| reference(&format!("refs/heads/feature/long-name-{i}"), None)).collect();
        let ctx = egui::Context::default();
        let palette = Palette::for_mode(true);
        let out = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(900.);
            show(ui, &entry, 1, Style {
                list_focused: false,
                worktree: std::path::Path::new(""),
                selected: false,
                peer: false,
                incoming: false,
                current_ref: None,
                head: None,
                inline_description: false,
                current_lane_color: None,
                refs_right: false,
            }, &palette);
        });
        let chips: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.rect.height() == 17. && rect.fill == palette.diff_added_background => Some(rect.rect),
            _ => None,
        }).collect();
        let texts: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.galley.size().x)),
            _ => None,
        }).collect();
        out.drop_without_applying_deltas();
        assert!(!chips.is_empty() && chips.len() < 12, "some labels fit, the rest collapse: {}", chips.len());
        let hidden = 12 - chips.len();
        assert!(texts.iter().any(|(text, _)| *text == format!("+{hidden}")), "a +{hidden} chip: {texts:?}");
        let full = |i: usize| ctx.fonts_mut(|fonts| fonts.layout_no_wrap(format!("feature/long-name-{i}"), FontId::proportional(type_scale::SMALL), Color32::WHITE).size().x);
        for (i, chip) in chips.iter().enumerate() {
            assert!(chip.width() >= full(i) + 12. - 0.5, "label {i} was shrunk to {}", chip.width());
        }
        let area = chips.last().unwrap().right() - chips[0].left();
        assert!(area < 900. * 0.4, "labels take {area} px of the row");
    }

    #[test]
    fn rows_mark_or_inline_the_commit_description_without_cutting_the_subject() {
        let mut entry = entry();
        entry.commit.message = "Subject line\n\nBody line one\nline two".into();
        for inline in [false, true] {
            let ctx = egui::Context::default();
            crate::workspace_style::install_icon_font(&ctx);
            ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
            let out = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(900.);
                show(ui, &entry, 1, Style {
                    list_focused: false,
                    worktree: std::path::Path::new(""),
                    selected: false,
                    peer: false,
                    incoming: false,
                    current_ref: None,
                    head: None,
                    inline_description: inline,
                    current_lane_color: None,
                    refs_right: false,
                }, &Palette::for_mode(true));
            });
            let texts: Vec<String> = out.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            }).collect();
            out.drop_without_applying_deltas();
            assert!(texts.iter().any(|text| text == "Subject line"), "{texts:?}");
            if inline {
                assert!(texts.iter().any(|text| text == "- Body line one line two"), "{texts:?}");
            } else {
                // A gray Phosphor ↩, never the emoji glyph on a blue tile.
                let hook = crate::workspace_style::icon::ARROW_U_DOWN_LEFT.to_string();
                assert!(texts.contains(&hook), "{texts:?}");
                assert!(!texts.iter().any(|text| text.contains('\u{21a9}')), "{texts:?}");
                assert!(!texts.iter().any(|text| text.contains("Body line")), "{texts:?}");
            }
        }
    }

    #[test]
    fn fallback_avatar_uses_the_first_two_words_and_a_color_gradient() {
        assert_eq!(initials("Gleb"), "G");
        assert_eq!(initials("Konstantinos Xenitidis"), "KX");
        assert_eq!(initials("  alice  bob  charlie "), "AB");
        assert_eq!(initials("éva 研究"), "É研");
        assert_eq!(initials(" "), "?");
        assert_eq!(remembered_initials("éva 研究"), "É研");
        assert_eq!(remembered_initials("éva 研究"), "É研");
        let mut entry = entry();
        entry.commit.author = "Alice Bob Charlie".into();
        let ctx = egui::Context::default();
        let out = ctx.run_ui(Default::default(), |ui| {
            let (avatar, _) = ui.allocate_exact_size(egui::vec2(24., 24.), egui::Sense::hover());
            paint_avatar(
                ui,
                avatar,
                &entry.commit,
                &Palette::current(ui),
                std::path::Path::new(""),
            );
        });
        assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if {
                let top = mesh.vertices.iter().min_by(|a, b| a.pos.y.total_cmp(&b.pos.y)).unwrap().color;
                let bottom = mesh.vertices.iter().max_by(|a, b| a.pos.y.total_cmp(&b.pos.y)).unwrap().color;
                u16::from(top.r()) + u16::from(top.g()) + u16::from(top.b()) <
                    u16::from(bottom.r()) + u16::from(bottom.g()) + u16::from(bottom.b())
            }
        )));
        assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "AB" && text.fallback_color == Color32::WHITE
        )));
        out.drop_without_applying_deltas();
    }

    #[test]
    fn avatar_colors_keep_aliases_stable_and_white_initials_legible() {
        let original = entry().commit;
        let mut alias = original.clone();
        alias.email = "  ONE@example.invalid  ".into();
        alias.author = "Another display name".into();
        assert_eq!(avatar_color(&original), avatar_color(&alias));
        alias.email = "two@example.invalid".into();
        alias.author.clone_from(&original.author);
        assert_ne!(avatar_color(&original), avatar_color(&alias));
        for color in AVATAR_COLORS {
            let linear = egui::Rgba::from(Color32::from_rgb(
                (color >> 16) as u8,
                (color >> 8) as u8,
                color as u8,
            ));
            let luminance = 0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b();
            assert!(
                1.05 / (luminance + 0.05) >= 4.5,
                "avatar color #{color:06x}"
            );
        }
    }

    #[test]
    fn high_contrast_graph_uses_the_visible_foreground_on_selected_and_plain_rows() {
        let entry = entry();
        let ctx = egui::Context::default();
        let mut palette = Palette::for_mode(true);
        palette.high_contrast = true;
        palette.text = Color32::YELLOW;
        palette.history_text = Color32::YELLOW;
        palette.selected = Color32::YELLOW;
        palette.active_selection = Color32::YELLOW;
        palette.selection_text = Color32::BLACK;
        for (selected, expected) in [(false, Color32::YELLOW), (true, Color32::BLACK)] {
            let out = ctx.run_ui(Default::default(), |ui| {
                show(
                    ui,
                    &entry,
                    1,
                    Style {
                        list_focused: false,
                        worktree: std::path::Path::new(""),
                        selected,
                        peer: false,
                        incoming: false,
                        current_ref: None,
                        head: None,
                        inline_description: false,
                        current_lane_color: None,
                        refs_right: false,
                    },
                    &palette,
                );
            });
            assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,egui::Shape::Circle(node) if (node.radius-3.3).abs()<0.01 && node.fill==expected)));
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn selected_incoming_row_keeps_muted_text_and_graph_marker() {
        let entry = entry();
        let ctx = egui::Context::default();
        for dark in [false, true] {
            let out = ctx.run_ui(Default::default(), |ui| {
                show(
                    ui,
                    &entry,
                    1,
                    Style {
                        list_focused: true,
                        worktree: std::path::Path::new(""),
                        selected: true,
                        peer: false,
                        incoming: true,
                        current_ref: None,
                        head: None,
                        inline_description: false,
                        current_lane_color: None,
                        refs_right: false,
                    },
                    &Palette::for_mode(dark),
                );
            });
            let muted = Color32::from_gray(235);
            assert!(out.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Circle(node) if node.radius == 3.3 && node.fill == muted)
            }));
            assert!(out.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "First"
                    && text.galley.job.sections.iter().any(|section| section.format.color == muted))
            }));
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn incoming_rows_mute_text_and_graph_alike_but_keep_ref_label_colors() {
        let mut entry = entry();
        let hash = entry.references[0].hash.clone();
        for name in ["refs/remotes/origin/master", "refs/tags/v2"] {
            entry.references.push(shovel_core::git::Reference { name: name.into(), hash: hash.clone(), upstream: None, date: 0 });
        }
        entry.graph.lines = vec![shovel_core::graph::Line { from: 0, from_y: 0.5, to: 0, to_y: 1., color: 0 }];
        for dark in [false, true] {
            let ctx = egui::Context::default();
            ctx.set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
            let palette = Palette::for_mode(dark);
            let out = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(900.);
                show(ui, &entry, 1, Style {
                    list_focused: false,
                    worktree: std::path::Path::new(""),
                    selected: false,
                    peer: false,
                    incoming: true,
                    current_ref: None,
                    head: None,
                    inline_description: false,
                    current_lane_color: None,
                    refs_right: false,
                }, &palette);
            });
            let author = out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "First" => Some(text.galley.job.sections[0].format.color),
                _ => None,
            }).expect("author text");
            let dot = out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Circle(node) if (node.radius - 3.3).abs() < 0.01 => Some(node.fill),
                _ => None,
            }).expect("graph dot");
            let line = out.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { stroke, .. } => Some(stroke.color),
                _ => None,
            }).expect("graph line");
            // A label is its fill, then its outline over the same rectangle.
            let chip = |fill: Color32| {
                let rects: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.rect.height() == 17. => Some(rect),
                    _ => None,
                }).collect();
                let filled = rects.iter().find(|rect| rect.fill == fill)?;
                rects.iter().find(|rect| rect.rect == filled.rect && rect.stroke.width > 0.).map(|rect| rect.stroke.color)
            };
            let (local, remote, tag) = (chip(palette.diff_added_background), chip(palette.diff_removed_background), chip(tag_colors(dark).1));
            out.drop_without_applying_deltas();
            assert_eq!(dot, author, "the incoming dot matches the commit text");
            assert_eq!(line, stroke_matching(author, palette.canvas, 1.), "thin incoming lines read as the text gray");
            assert_eq!(stroke_matching(author, palette.canvas, 1.5), author, "wide enough lines take the text color as is");
            assert_ne!(author, palette.history_text, "incoming text stays muted");
            assert!(local.is_some() && tag.is_some(), "local and tag labels keep their fills");
            assert_eq!(remote, Some(palette.diff_removed_text), "origin/master keeps its red outline");
        }
    }

    #[test]
    fn hover_card_shows_who_when_and_what_without_hash_offset_or_ref_paths() {
        let mut commit = entry().commit;
        commit.message = "Tune the beacon\n\nFive seconds keeps the beam visible.\n\n\nMeasured at night.\n".into();
        let ctx = egui::Context::default();
        for (message, description) in [(commit.message.clone(), true), ("Tune the beacon".to_owned(), false)] {
            // A deep row holds only its subject: the card shows no description and reads nothing.
            let commit = Commit { message, ..commit.clone() };
            let out = ctx.run_ui(Default::default(), |ui| {
                hover_card(ui, &commit, commit.subject(), true, std::path::Path::new(""), &Palette::for_mode(true));
            });
            let texts: Vec<String> = out.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            }).collect();
            out.drop_without_applying_deltas();
            let friendly = crate::dates::friendly(&ctx, &commit.committed);
            for expected in ["First", "Tune the beacon", friendly.as_str(), "Waiting to pull"] {
                assert!(texts.iter().any(|text| text == expected), "{expected:?} in {texts:?}");
            }
            let body = "Five seconds keeps the beam visible.\n\nMeasured at night.";
            assert_eq!(texts.iter().any(|text| text == body), description, "{texts:?}");
            for hidden in [&commit.hash[..7], "+14:00", "UTC", "refs/", "Second"] {
                assert!(!texts.iter().any(|text| text.contains(hidden)), "{hidden:?} in {texts:?}");
            }
        }
    }

    #[test]
    fn history_paints_the_local_commit_time_and_exposes_the_original_identities() {
        let entry = entry();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let local = crate::dates::local(&ctx, &entry.commit.committed);
        let authored = crate::dates::local(&ctx, &entry.commit.authored);
        assert_ne!(local, authored);
        let author = author_details(&ctx, &entry.commit);
        let committer = committer_details(&ctx, &entry.commit);
        assert!(author.contains("First") && author.contains("-08:00"));
        assert!(committer.contains("Second") && committer.contains("+14:00"));
        for dark in [false, true] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                show(
                    ui,
                    &entry,
                    1,
                    Style {
                        list_focused: false,
                        worktree: std::path::Path::new(""),
                        selected: false,
                        peer: true,
                        incoming: true,
                        current_ref: None,
                        head: None,
                        inline_description: false,
                        current_lane_color: None,
                        refs_right: false,
                    },
                    &Palette::for_mode(dark),
                );
            });
            let (shapes, tree) = (std::mem::take(&mut out.shapes), out.platform_output.accesskit_update.take());
            out.drop_without_applying_deltas();
            assert!(
                shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == local))
            );
            let nodes = &tree.unwrap().nodes;
            let label = nodes
                .iter()
                .filter_map(|(_, n)| n.label())
                .find(|label| label.contains(&entry.commit.hash))
                .unwrap();
            for expected in [
                &local,
                &strings::text("EmptyCommitSubject"),
                "refs/heads/topic",
                "Waiting to pull",
                "Same author",
            ] {
                assert!(label.contains(expected), "{label}");
            }
            assert!(!label.contains(&authored));
        }
    }
}
