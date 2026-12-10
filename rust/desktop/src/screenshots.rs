//! Offscreen screenshots of real Shovel frames, for people and agents to look at the UI
//! without a visible window. `scripts/Test-Screenshots.ps1` runs [`render_scenes`]; the
//! scenes themselves live in `screenshot_scenes.rs`.
//!
//! A [`Shot`] drives a headless `Workspace` like the interaction tests do, keeps every
//! texture update the frames send, then draws the last frame with egui-wgpu into an
//! offscreen texture and reads it back. Fonts are Shovel's own (Segoe UI and Phosphor).
//! The adapter is WARP, the Windows software renderer, when present: no GPU driver is
//! involved and the pixels are the same on every machine. Test-only code: Shovel.exe
//! is unchanged.
use super::*;
use eframe::App;
use eframe::egui_wgpu::{self, wgpu};
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

/// One look a scene is rendered in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Variant {
    pub(crate) name: &'static str,
    pub(crate) light: bool,
    pub(crate) scale: f32,
    /// Windows high contrast simulated with these system colors, or off.
    pub(crate) contrast: Option<workspace_style::ContrastColors>,
}
pub(crate) const VARIANTS: [Variant; 3] = [
    Variant { name: "light", light: true, scale: 1., contrast: None },
    Variant { name: "dark", light: false, scale: 1., contrast: None },
    Variant { name: "dark-150", light: false, scale: 1.5, contrast: None },
];
/// Windows high contrast, rendered only when the filter asks for "hc".
pub(crate) const CONTRAST_VARIANTS: [Variant; 2] = [
    Variant { name: "hc-aquatic", light: false, scale: 1., contrast: Some(workspace_style::ContrastColors::AQUATIC) },
    Variant { name: "hc-desert", light: true, scale: 1., contrast: Some(workspace_style::ContrastColors::DESERT) },
];
/// The main window's logical size unless a scene asks for another.
pub(crate) const WINDOW: egui::Vec2 = egui::vec2(1280., 800.);

/// Runs `future` to completion. Native wgpu futures are ready when first polled.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        assert!(Instant::now() < deadline, "a wgpu request did not finish");
        thread::yield_now();
    }
}

/// An offscreen egui-wgpu renderer.
pub(crate) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    pub(crate) adapter: String,
}
impl Gpu {
    /// WARP first, then any other adapter. Fails, never hangs, when there is none.
    pub(crate) fn new() -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(Self::create());
        });
        receiver
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "no graphics adapter answered within 30 s".to_owned())?
    }
    fn create() -> Result<Self, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = BACKENDS;
        let instance = wgpu::Instance::new(descriptor);
        let adapters = block_on(instance.enumerate_adapters(BACKENDS));
        let adapter = adapters
            .into_iter()
            .min_by_key(|adapter| {
                let info = adapter.get_info();
                match (info.backend, info.device_type) {
                    (wgpu::Backend::Dx12, wgpu::DeviceType::Cpu) => 0,
                    (_, wgpu::DeviceType::Cpu) => 2,
                    _ => 1,
                }
            })
            .ok_or_else(|| "no DX12, Vulkan or OpenGL adapter, not even WARP".to_owned())?;
        let info = adapter.get_info();
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Shovel screenshots"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| format!("{} ({}): {e}", info.name, info.backend))?;
        let renderer = egui_wgpu::Renderer::new(
            &device,
            wgpu::TextureFormat::Rgba8Unorm,
            egui_wgpu::RendererOptions::PREDICTABLE,
        );
        Ok(Self {
            device,
            queue,
            renderer,
            adapter: format!("{} ({})", info.name, info.backend),
        })
    }

    /// Draws `primitives` over `size` physical pixels and reads the image back.
    fn draw(
        &mut self,
        textures: &Textures,
        primitives: &[egui::ClippedPrimitive],
        size: [u32; 2],
        pixels_per_point: f32,
        clear: [f32; 4],
    ) -> Result<image::RgbaImage, String> {
        for (id, (image, options)) in &textures.0 {
            let delta = egui::epaint::ImageDelta::full(image.clone(), *options);
            self.renderer.update_texture(&self.device, &self.queue, *id, &delta);
        }
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screenshot"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let row = size[0] * 4;
        let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screenshot readback"),
            size: u64::from(padded) * u64::from(size[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut commands = self.renderer.update_buffers(&self.device, &self.queue, &mut encoder, primitives, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("screenshot"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear[0]),
                            g: f64::from(clear[1]),
                            b: f64::from(clear[2]),
                            a: 1.,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.renderer.render(&mut pass.forget_lifetime(), primitives, &screen);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size[1]),
                },
            },
            extent,
        );
        commands.push(encoder.finish());
        self.queue.submit(commands);
        let (sender, receiver) = mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(30)) })
            .map_err(|e| format!("rendering did not finish: {e}"))?;
        receiver
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "the readback never mapped".to_owned())?
            .map_err(|e| format!("readback: {e}"))?;
        let mut pixels = Vec::with_capacity((row * size[1]) as usize);
        {
            let mapped = buffer.slice(..).get_mapped_range().map_err(|e| format!("readback: {e}"))?;
            for line in mapped.chunks(padded as usize) {
                pixels.extend_from_slice(&line[..row as usize]);
            }
        }
        buffer.unmap();
        for id in textures.0.keys() {
            self.renderer.free_texture(id);
        }
        // The window is opaque; egui's coverage alpha means nothing in a file.
        pixels.chunks_mut(4).for_each(|pixel| pixel[3] = 255);
        image::RgbaImage::from_raw(size[0], size[1], pixels).ok_or_else(|| "readback size".to_owned())
    }
}
const BACKENDS: wgpu::Backends = wgpu::Backends::DX12.union(wgpu::Backends::VULKAN).union(wgpu::Backends::GL);

/// Every texture the frames have set so far, with their partial updates applied.
#[derive(Default)]
struct Textures(HashMap<egui::TextureId, (egui::ColorImage, egui::TextureOptions)>);
impl Textures {
    fn apply(&mut self, delta: &egui::TexturesDelta) {
        for (id, set) in delta.set.iter().flat_map(|(id, sets)| sets.iter().map(move |set| (id, set))) {
            let egui::ImageData::Color(patch) = &set.image;
            match set.pos {
                None => {
                    self.0.insert(*id, (patch.as_ref().clone(), set.options));
                }
                Some([x, y]) => {
                    let Some((image, _)) = self.0.get_mut(id) else { continue };
                    let width = image.size[0];
                    for row in 0..patch.size[1] {
                        let from = row * patch.size[0];
                        let to = (y + row) * width + x;
                        image.pixels[to..to + patch.size[0]]
                            .copy_from_slice(&patch.pixels[from..from + patch.size[0]]);
                    }
                }
            }
        }
        for id in &delta.free {
            self.0.remove(id);
        }
    }
}

/// A headless Workspace being set up for one screenshot.
pub(crate) struct Shot {
    pub(crate) ctx: egui::Context,
    pub(crate) app: Workspace,
    pub(crate) size: egui::Vec2,
    textures: Textures,
    /// Fixtures that must outlive the frames: temporary repositories and the like.
    keep: Vec<Box<dyn std::any::Any>>,
    _profile: tempfile::TempDir,
    /// The start of the accessible label the pointer rests on in the capture; none moves it away.
    pub(crate) hover: Option<String>,
}
impl Shot {
    pub(crate) fn new(variant: Variant, size: egui::Vec2) -> Self {
        let profile = tempfile::tempdir().unwrap();
        // A scene before this one may have pinned the header.
        crate::header_status::pin(None);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(true);
        workspace_style::install_windows_font(&ctx);
        let mut app = crate::workspace_interaction_tests::workspace();
        app.tabs.clear();
        app.selected = 0;
        app.settings = Settings::default();
        app.settings.set("AutoFetchEnabled", serde_json::json!(false));
        app.settings.set("CheckUpdatesPeriodically", serde_json::json!(false));
        app.draft_store = Some(shovel_core::drafts::Store { directory: profile.path().join("drafts") });
        let mut shot = Self { ctx, app, size, textures: Textures::default(), keep: vec![], _profile: profile, hover: None };
        shot.look(variant);
        shot
    }
    /// Switches to `variant`'s theme and scale, as Settings → Appearance does.
    pub(crate) fn look(&mut self, variant: Variant) {
        self.app.settings.set("Appearance", serde_json::json!(u64::from(variant.light)));
        self.app.settings.set("UiScale", serde_json::json!(variant.scale));
        // An open Settings draft previews its own theme; it follows the variant too.
        if let Some(dialog) = &mut self.app.settings_dialog {
            dialog.values.set("Appearance", serde_json::json!(u64::from(variant.light)));
            dialog.values.set("UiScale", serde_json::json!(variant.scale));
        }
        workspace_style::force_contrast(variant.contrast);
        theme(&self.ctx, &self.app.settings);
        ui_scale::set(&self.ctx, variant.scale);
    }
    /// Keeps `value` (a fixture) alive until the shot is dropped.
    pub(crate) fn keep(&mut self, value: impl std::any::Any) {
        self.keep.push(Box::new(value));
    }
    /// One frame with `events`; its textures are kept for the capture. Results are
    /// received first, as eframe runs `App::logic` before `App::ui`: frames that only
    /// painted never delivered a read's result, so their reads looked stuck.
    pub(crate) fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        app.receive(&self.ctx);
        let mut output = self.ctx.run_ui(input, |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()));
        self.textures.apply(&output.textures_delta);
        output.textures_delta.clear();
        output
    }
    pub(crate) fn paint(&mut self, events: Vec<egui::Event>) {
        self.frame(events).drop_without_applying_deltas();
    }
    /// What is still running: reads, accepted work and operations waiting to start.
    fn busy(&self) -> Vec<&'static str> {
        let app = &self.app;
        [
            ("accepted work", app.scheduler.has_accepted_work()),
            ("read workers", !app.read_workers.idle()),
            ("history read", app.tabs.iter().any(|t| t.loading || t.locating.is_some() || t.view.checking_identity)),
            ("sidebar read", app.tabs.iter().any(|t| t.sidebar.pending())),
            ("filter read", app.tabs.iter().any(|t| t.view.filter.pending(&t.path))),
            ("pending operation", app.tabs.iter().any(|t| app.operations.has_pending(&t.path))),
        ]
        .into_iter()
        .filter_map(|(name, busy)| busy.then_some(name))
        .collect()
    }
    /// Paints a frame about every 10 ms, as a busy window does, until nothing runs and
    /// nothing asks for an immediate repaint (20 s at most).
    pub(crate) fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let (mut quiet, mut frames) = (0, 0);
        while quiet < 3 || frames < 8 {
            let output = self.frame(vec![]);
            let repaint = output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.repaint_delay.is_zero());
            output.drop_without_applying_deltas();
            frames += 1;
            let mut busy = self.busy();
            if repaint {
                busy.push("repaint");
            }
            quiet = if busy.is_empty() { quiet + 1 } else { 0 };
            if Instant::now() > deadline {
                eprintln!("note: the scene was still busy after 20 s ({}); capturing it as it is", busy.join(", "));
                return;
            }
            if !busy.is_empty() {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    /// Waits until `ready` holds (60 s at most): on events, with a frame every 100 ms
    /// for work that starts or finishes in one.
    pub(crate) fn until(&mut self, what: &str, ready: impl Fn(&Workspace) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let ctx = self.ctx.clone();
        let mut next_frame = Instant::now();
        while !ready(&self.app) {
            assert!(
                Instant::now() < deadline,
                "{what} did not happen in 60 s; busy: {:?}, {} editors",
                self.busy(),
                self.app.editors.len()
            );
            if Instant::now() >= next_frame {
                self.paint(vec![]);
                next_frame = Instant::now() + Duration::from_millis(100);
            } else {
                self.app.receive(&ctx);
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
    /// The whole AccessKit tree of the next frame.
    pub(crate) fn tree(&mut self) -> egui::accesskit::TreeUpdate {
        let mut output = self.frame(vec![]);
        let tree = output.platform_output.accesskit_update.take();
        output.drop_without_applying_deltas();
        tree.expect("AccessKit is on")
    }
    /// The bounds of the lowest accessible node `matches` accepts, in points.
    pub(crate) fn find(&mut self, matches: impl Fn(&egui::accesskit::Node) -> bool) -> Option<egui::Rect> {
        self.paint(vec![]);
        let mut output = self.frame(vec![]);
        let tree = output.platform_output.accesskit_update.take();
        output.drop_without_applying_deltas();
        tree?
            .nodes
            .iter()
            .filter(|(_, node)| node.role() != egui::accesskit::Role::Window && matches(node))
            .filter_map(|(_, node)| node.bounds())
            .max_by(|a, b| a.y0.total_cmp(&b.y0))
            .map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)))
    }
    /// Clicks the control with this accessible label.
    pub(crate) fn click(&mut self, label: &str) {
        self.click_with(label, egui::PointerButton::Primary);
    }
    pub(crate) fn right_click(&mut self, label: &str) {
        self.click_with(label, egui::PointerButton::Secondary);
    }
    fn click_with(&mut self, label: &str, button: egui::PointerButton) {
        // A menu item's accessible label ends with its shortcut: "Filter Ctrl+F".
        let shortcut = format!("{label} Ctrl+");
        let rect = self
            .find(|node| node.label() == Some(label))
            .or_else(|| self.find(|node| node.label().is_some_and(|l| l.starts_with(&shortcut))))
            .unwrap_or_else(|| {
            let mut output = self.frame(vec![]);
            let tree = output.platform_output.accesskit_update.take();
            output.drop_without_applying_deltas();
            let labels: Vec<String> = tree
                .map(|tree| tree.nodes.iter().filter_map(|(_, n)| n.label().map(str::to_owned)).collect())
                .unwrap_or_default();
            panic!("no control labelled {label:?} among {labels:?}")
        });
        self.click_at(rect.center(), button);
    }
    pub(crate) fn click_at(&mut self, pos: egui::Pos2, button: egui::PointerButton) {
        self.paint(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            self.paint(vec![egui::Event::PointerButton { pos, button, pressed, modifiers }]);
        }
    }
    /// Moves the pointer out of the way so no hover highlight lands in the picture.
    pub(crate) fn pointer_away(&mut self) {
        self.paint(vec![egui::Event::PointerGone]);
    }
    pub(crate) fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.paint(vec![
                egui::Event::ModifiersChanged(if pressed { modifiers } else { egui::Modifiers::NONE }),
                egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers },
            ]);
        }
    }
    pub(crate) fn type_text(&mut self, text: &str) {
        self.paint(vec![egui::Event::Text(text.into())]);
    }
    /// Opens `root` in a new tab with `git` and waits for its history.
    pub(crate) fn open(&mut self, root: &Path, git: &Arc<Git>) {
        self.app.git = Some(git.clone());
        let ctx = self.ctx.clone();
        self.app.open(root.to_path_buf(), &ctx);
        self.until("its history", |app| app.tabs.iter().all(|t| !t.loading && !t.sidebar.pending()));
        self.settle();
        assert!(self.app.tabs[self.app.selected].error.is_none(), "{:?}", self.app.tabs[self.app.selected].error);
    }
    /// Settles, then draws the next frame into an image of `size × scale` pixels.
    pub(crate) fn capture(&mut self, gpu: &mut Gpu) -> Result<image::RgbaImage, String> {
        match self.hover.clone() {
            Some(label) => {
                let rect = self
                    .find(|node| node.label().is_some_and(|l| l.starts_with(&label)))
                    .unwrap_or_else(|| panic!("nothing labelled {label:?} to hover"));
                self.paint(vec![egui::Event::PointerMoved(rect.center())]);
            }
            None => self.pointer_away(),
        }
        self.settle();
        let mut output = self.frame(vec![]);
        let shapes = std::mem::take(&mut output.shapes);
        let pixels_per_point = output.pixels_per_point;
        output.drop_without_applying_deltas();
        let primitives = self.ctx.tessellate(shapes, pixels_per_point);
        let size = [
            (self.size.x * pixels_per_point).round() as u32,
            (self.size.y * pixels_per_point).round() as u32,
        ];
        // What eframe clears the window to before painting, where no panel covers it.
        let clear = self.app.clear_color(&self.ctx.global_style().visuals);
        gpu.draw(&self.textures, &primitives, size, pixels_per_point, clear)
    }
}

/// A named screen: a window size and the steps that build it.
pub(crate) struct Scene {
    pub(crate) name: &'static str,
    pub(crate) size: egui::Vec2,
    pub(crate) build: fn(&mut Shot),
}

/// Builds `scene` once and writes `<out>/<scene>-<variant>.png` for each of `variants`.
pub(crate) fn render(gpu: &mut Gpu, scene: &Scene, variants: &[Variant], out: &Path) -> Vec<Result<PathBuf, String>> {
    let started = Instant::now();
    let mut shot = Shot::new(variants[0], scene.size);
    shot.settle();
    (scene.build)(&mut shot);
    eprintln!("{}: built in {:.1} s", scene.name, started.elapsed().as_secs_f32());
    variants
        .iter()
        .map(|variant| {
            shot.look(*variant);
            let image = shot.capture(gpu)?;
            let path = out.join(format!("{}-{}.png", scene.name, variant.name));
            image.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(path)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screenshot_scenes::SCENES;

    /// Every scene in every variant, or those whose file name (`<scene>-<variant>`)
    /// contains SHOVEL_SCREENSHOT_FILTER, into SHOVEL_SCREENSHOT_OUT. Run by scripts/Test-Screenshots.ps1.
    #[test]
    #[ignore = "renders PNG files: scripts/Test-Screenshots.ps1"]
    fn render_scenes() {
        let out = PathBuf::from(std::env::var_os("SHOVEL_SCREENSHOT_OUT").expect("SHOVEL_SCREENSHOT_OUT names the folder"));
        let filter = std::env::var("SHOVEL_SCREENSHOT_FILTER").unwrap_or_default();
        std::fs::create_dir_all(&out).unwrap();
        let mut gpu = Gpu::new().unwrap_or_else(|e| panic!("no renderer: {e}"));
        println!("adapter: {}", gpu.adapter);
        let mut chosen = 0;
        let mut failures = vec![];
        for scene in SCENES {
            let contrast = if filter.contains("hc") { &CONTRAST_VARIANTS[..] } else { &[] };
            let variants: Vec<Variant> = VARIANTS
                .iter()
                .chain(contrast)
                .copied()
                .filter(|variant| format!("{}-{}", scene.name, variant.name).contains(filter.as_str()))
                .collect();
            if variants.is_empty() {
                continue;
            }
            chosen += variants.len();
            let started = Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(&mut gpu, scene, &variants, &out)));
            match result {
                Ok(results) => {
                    for (variant, result) in variants.iter().zip(results) {
                        match result {
                            Ok(path) => println!("wrote {}", path.display()),
                            Err(error) => failures.push(format!("{}-{}: {error}", scene.name, variant.name)),
                        }
                    }
                }
                Err(panic) => {
                    let message = panic
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                        .unwrap_or_default();
                    failures.push(format!("{}: {message}", scene.name));
                }
            }
            println!("{}: {:.1} s", scene.name, started.elapsed().as_secs_f32());
        }
        assert!(chosen > 0, "no scene matches {filter:?}");
        assert!(failures.is_empty(), "scenes failed:\n{}", failures.join("\n"));
    }

    /// One scene reaches a PNG of the window's size with real content. Without a graphics
    /// adapter it says so and passes: the screenshots are a tool, not a product check.
    #[test]
    fn a_scene_renders_to_a_png_of_the_window_size() {
        let mut gpu = match Gpu::new() {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("SKIPPED: screenshots need a GPU or WARP adapter: {error}");
                return;
            }
        };
        let out = tempfile::tempdir().unwrap();
        let scene = SCENES.iter().find(|s| s.name == "settings").unwrap();
        let path = render(&mut gpu, scene, &VARIANTS[..1], out.path()).pop().unwrap().unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 1000);
        let image = image::open(&path).unwrap().to_rgba8();
        assert_eq!((image.width(), image.height()), (WINDOW.x as u32, WINDOW.y as u32));
        let mut colors: Vec<[u8; 4]> = image.pixels().map(|p| p.0).collect();
        colors.sort_unstable();
        colors.dedup();
        assert!(colors.len() > 50, "only {} colors: blank or garbled", colors.len());
    }
}
