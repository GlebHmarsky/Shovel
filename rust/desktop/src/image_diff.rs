//! Image previews in binary diffs. A PNG, JPEG, GIF (first frame), BMP or ICO change shows its
//! old and new images side by side, scaled to fit and never past 100%, on a checkerboard.
//! Bytes are read and decoded on read workers; textures are kept per side (blob id, or working
//! file and stamp) for the shown file only and dropped when another file is shown.
use crate::{
    diff_view::binary_size,
    read_workers::Workers,
    strings::{self, text},
    workspace_style::Palette,
};
use eframe::egui::{self, Color32, ColorImage, RichText, TextureHandle};
use shovel_core::{
    diff::FileDiff,
    git::Git,
    image_bytes::{Content, MAX_BYTES, Side, Sources},
    process::Cancellation,
};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

/// Decoded images are scaled down to fit this many pixels per edge before upload.
const MAX_TEXTURE_EDGE: u32 = 2048;
/// Pixel memory a decoder may allocate for one image.
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
const CHECKER_CELL: f32 = 8.;
/// The image box height where the pane gives no bound (an inline diff in a scroll area).
const UNBOUNDED_HEIGHT: f32 = 360.;
const MIN_HEIGHT: f32 = 120.;

/// A decoded side, ready for upload. `width` and `height` are the image's own size.
struct Picture {
    image: ColorImage,
    width: u32,
    height: u32,
    bytes: u64,
    lfs: bool,
}
enum Loaded {
    Picture(Picture),
    TooLarge(u64),
    LfsMissing(String),
    Failed(String),
}
enum State {
    /// Waiting for the read with this serial number.
    Loading(u64),
    Ready { texture: TextureHandle, width: u32, height: u32, bytes: u64, lfs: bool },
    TooLarge(u64),
    LfsMissing(String),
    Failed(String),
}

pub struct Previews {
    git: Option<Arc<Git>>,
    workers: Workers,
    shown: Option<Sources>,
    sides: HashMap<Side, State>,
    serial: u64,
    cancel: Cancellation,
    sender: Sender<(u64, Side, Loaded)>,
    receiver: Receiver<(u64, Side, Loaded)>,
    /// Shows the binary details cards instead of the images.
    pub details: bool,
    checker: Option<TextureHandle>,
}
impl Default for Previews {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            git: None,
            workers: Workers::default(),
            shown: None,
            sides: HashMap::new(),
            serial: 0,
            cancel: Cancellation::default(),
            sender,
            receiver,
            details: false,
            checker: None,
        }
    }
}
impl Previews {
    /// Where reads run. Without it a view shows only the details cards.
    pub fn bind(&mut self, git: &Arc<Git>, workers: &Workers) {
        if !self.git.as_ref().is_some_and(|known| Arc::ptr_eq(known, git)) {
            self.git = Some(git.clone());
        }
        self.workers = workers.clone();
    }

    /// Forgets the shown file: cancels its reads and drops its textures.
    pub fn clear(&mut self) {
        if self.shown.take().is_some() || !self.sides.is_empty() {
            self.cancel.cancel();
            self.sides.clear();
        }
    }

    /// Draws the Image and Details switch and, in Image mode, the images. Returns whether the
    /// caller should draw the details cards instead.
    pub fn show(&mut self, ui: &mut egui::Ui, diff: &FileDiff, sources: &Sources) -> bool {
        if self.git.is_none() {
            return true;
        }
        self.receive(ui.ctx());
        self.select(diff, sources, ui.ctx());
        ui.horizontal(|ui| {
            for (details, key) in [(false, "ImageViewImage"), (true, "ImageViewDetails")] {
                ui.selectable_value(&mut self.details, details, text(key));
            }
        });
        if self.details {
            return true;
        }
        let checker = self
            .checker
            .get_or_insert_with(|| {
                let (light, dark) = (Color32::WHITE, Color32::from_gray(214));
                let pixels = vec![light, dark, dark, light];
                ui.ctx().load_texture("image checkerboard", ColorImage::new([2, 2], pixels), egui::TextureOptions::NEAREST_REPEAT)
            })
            .id();
        let sides = [(true, &sources.old), (false, &sources.new)]
            .into_iter()
            .filter(|(_, side)| **side != Side::Absent)
            .collect::<Vec<_>>();
        // Room for the heading and caption around each box; the box never resizes with its state.
        let line = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let room = ui.available_height() - 3. * line - 8.;
        let height = if room.is_finite() && room < 100_000. { room.max(MIN_HEIGHT) } else { UNBOUNDED_HEIGHT };
        if let [(old, side)] = sides[..] {
            self.side(ui, old, side, height, checker);
        } else {
            ui.columns(sides.len(), |columns| {
                for (column, (old, side)) in columns.iter_mut().zip(sides) {
                    self.side(column, old, side, height, checker);
                }
            });
        }
        false
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok((serial, side, loaded)) = self.receiver.try_recv() {
            let Some(state) = self.sides.get_mut(&side).filter(|state| matches!(state, State::Loading(s) if *s == serial)) else {
                continue;
            };
            *state = match loaded {
                Loaded::Picture(picture) => State::Ready {
                    texture: ctx.load_texture("diff image", picture.image, egui::TextureOptions::LINEAR),
                    width: picture.width,
                    height: picture.height,
                    bytes: picture.bytes,
                    lfs: picture.lfs,
                },
                Loaded::TooLarge(bytes) => State::TooLarge(bytes),
                Loaded::LfsMissing(pointer) => State::LfsMissing(pointer),
                Loaded::Failed(error) => State::Failed(error),
            };
        }
    }

    /// Shows `sources`: keeps sides it shares with the previous file and starts reads for the rest.
    fn select(&mut self, diff: &FileDiff, sources: &Sources, ctx: &egui::Context) {
        if self.shown.as_ref() == Some(sources) {
            return;
        }
        self.cancel.cancel();
        self.cancel = Cancellation::default();
        self.sides.retain(|side, state| (*side == sources.old || *side == sources.new) && !matches!(state, State::Loading(_)));
        self.shown = Some(sources.clone());
        let Some(git) = self.git.clone() else {
            return;
        };
        for (side, summary) in [(&sources.old, &diff.old), (&sources.new, &diff.new)] {
            if *side == Side::Absent || self.sides.contains_key(side) || self.workers.stopping() {
                continue;
            }
            // The diff already knows the size (LFS: the object's), so an oversized side reads nothing.
            if let Some(bytes) = summary.bytes.filter(|bytes| *bytes > MAX_BYTES) {
                self.sides.insert(side.clone(), State::TooLarge(bytes));
                continue;
            }
            self.serial += 1;
            let serial = self.serial;
            self.sides.insert(side.clone(), State::Loading(serial));
            let (git, root, side, cancel) = (git.clone(), sources.root.clone(), side.clone(), self.cancel.clone());
            let (tx, ctx) = (self.sender.clone(), ctx.clone());
            let lease = self.workers.start(cancel.clone());
            thread::spawn(move || {
                let _lease = lease;
                let git = git.as_ref().clone().with_foreground_reads(true);
                let loaded = match git.image_content(&root, &side, &cancel) {
                    Ok(Content::Bytes { data, lfs }) => {
                        let decoded = std::panic::catch_unwind(|| decode(&data)).unwrap_or_else(|_| Err(String::new()));
                        match decoded {
                            Ok((image, width, height)) => {
                                Loaded::Picture(Picture { image, width, height, bytes: data.len() as u64, lfs })
                            }
                            Err(error) => Loaded::Failed(error),
                        }
                    }
                    Ok(Content::TooLarge(bytes)) => Loaded::TooLarge(bytes),
                    Ok(Content::LfsMissing(pointer)) => Loaded::LfsMissing(pointer),
                    Err(error) => Loaded::Failed(crate::operations::error_log(&error.into())),
                };
                let _ = tx.send((serial, side, loaded));
                ctx.request_repaint();
            });
        }
    }

    /// One side: heading, a fixed box with the image or its state, and a caption line.
    fn side(&self, ui: &mut egui::Ui, old: bool, side: &Side, height: f32, checker: egui::TextureId) {
        let palette = Palette::current(ui);
        let name = text(if old { "DiffOldSide" } else { "DiffNewSide" });
        let color = if old { palette.diff_removed_text } else { palette.diff_added_text };
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(&name).strong().color(color));
            let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let mut caption = String::new();
            let mut detail = None;
            match self.sides.get(side) {
                Some(State::Ready { texture, width, height, bytes, lfs }) => {
                    // 100% is one image pixel per screen pixel.
                    let natural = egui::vec2(*width as f32, *height as f32) / ui.ctx().pixels_per_point();
                    let scale = (rect.width() / natural.x).min(rect.height() / natural.y).min(1.);
                    let shown = egui::Rect::from_center_size(rect.center(), natural * scale);
                    let tint = if ui.visuals().dark_mode { Color32::from_gray(84) } else { Color32::WHITE };
                    let cells = egui::pos2(shown.width() / (2. * CHECKER_CELL), shown.height() / (2. * CHECKER_CELL));
                    painter.image(checker, shown, egui::Rect::from_min_max(egui::Pos2::ZERO, cells), tint);
                    let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
                    painter.image(texture.id(), shown, whole, Color32::WHITE);
                    painter.rect_stroke(shown, 0., egui::Stroke::new(1., palette.border), egui::StrokeKind::Outside);
                    let key = if *lfs { "ImageCaptionLfs" } else { "ImageCaption" };
                    caption = strings::format(key, &[&width.to_string(), &height.to_string(), &binary_size(*bytes)]);
                }
                None | Some(State::Loading(_)) => message(ui, &painter, rect, &text("ImageLoading"), None),
                Some(State::TooLarge(bytes)) => {
                    let limit = strings::format("BinaryUnitValue", &[&(MAX_BYTES >> 20).to_string(), &text("BinaryMiB")]);
                    message(ui, &painter, rect, &strings::format("ImageTooLarge", &[&binary_size(*bytes), &limit]), None);
                }
                Some(State::LfsMissing(pointer)) => message(ui, &painter, rect, &text("ImageLfsMissing"), Some((pointer, true))),
                Some(State::Failed(error)) => {
                    message(ui, &painter, rect, &text("ImageUnavailable"), Some((error, false)));
                    detail = Some(error.clone());
                }
            }
            let spoken = if caption.is_empty() { state_text(self.sides.get(side)) } else { caption.clone() };
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Image, true, strings::format("ImageSideAccessible", &[&name, &spoken]))
            });
            if let Some(detail) = detail.filter(|detail| !detail.is_empty()) {
                response.on_hover_text(detail);
            }
            // The caption line is always there, so a loaded image never moves what is below.
            ui.label(RichText::new(if caption.is_empty() { " ".into() } else { caption }).small().color(palette.muted));
        });
    }
}

/// The spoken state of a side that has no image yet.
fn state_text(state: Option<&State>) -> String {
    match state {
        None | Some(State::Loading(_)) => text("ImageLoading"),
        Some(State::TooLarge(bytes)) => binary_size(*bytes),
        Some(State::LfsMissing(_)) => text("ImageLfsMissing"),
        Some(State::Failed(_)) | Some(State::Ready { .. }) => text("ImageUnavailable"),
    }
}

/// A centered message in an image box, with an optional second block (monospace when asked).
fn message(ui: &egui::Ui, painter: &egui::Painter, rect: egui::Rect, first: &str, second: Option<(&str, bool)>) {
    let palette = Palette::current(ui);
    let wrap = (rect.width() - 16.).max(40.);
    let body = egui::TextStyle::Body.resolve(ui.style());
    let first = painter.layout(first.to_owned(), body.clone(), palette.text, wrap);
    let second = second.filter(|(text, _)| !text.is_empty()).map(|(text, monospace)| {
        let font = if monospace { egui::FontId::monospace(crate::workspace_style::type_scale::MONOSPACE) } else { egui::TextStyle::Small.resolve(ui.style()) };
        painter.layout(text.trim_end().to_owned(), font, palette.muted, wrap)
    });
    let gap = 6.;
    let total = first.size().y + second.as_ref().map_or(0., |galley| gap + galley.size().y);
    let mut top = (rect.center().y - total / 2.).max(rect.top() + 4.);
    for galley in std::iter::once(first).chain(second) {
        let left = rect.center().x - galley.size().x / 2.;
        let height = galley.size().y;
        painter.galley(egui::pos2(left, top), galley, palette.text);
        top += height + gap;
    }
}

/// Decodes PNG, JPEG, GIF (first frame), BMP or ICO into pixels no larger than
/// [`MAX_TEXTURE_EDGE`] per edge, with the image's own size.
fn decode(data: &[u8]) -> Result<(ColorImage, u32, u32), String> {
    use image::ImageFormat;
    let mut reader = image::ImageReader::new(Cursor::new(data)).with_guessed_format().map_err(|error| error.to_string())?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Bmp | ImageFormat::Ico)
    ) {
        return Err(text("ImageUnknownFormat"));
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| error.to_string())?;
    let (width, height) = (image.width(), image.height());
    let image = if width > MAX_TEXTURE_EDGE || height > MAX_TEXTURE_EDGE {
        image.thumbnail(MAX_TEXTURE_EDGE, MAX_TEXTURE_EDGE)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let pixels = ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Ok((pixels, width, height))
}

#[cfg(test)]
#[path = "image_diff_tests.rs"]
mod tests;
