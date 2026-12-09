//! Opt-in frame timing log for slow window drags and resizes.
//!
//! Off unless `SHOVEL_FRAME_LOG` names a file or a folder when Shovel starts; unset, `wrap`
//! returns the app untouched and nothing below runs. Set, it records every root frame (gap
//! since the previous one, `logic` and `ui` time, eframe's CPU time of the previous frame)
//! and the root window's move, size and paint messages. While Windows runs its modal
//! move or size loop, eframe paints on `WM_PAINT` after each position change, so a paint's
//! wall time (update, tessellation, drawing and the wait for a swap-chain image) is what
//! limits how often the window follows the mouse. `window_move` skips those paints during a
//! pure move; the log shows them as `paint skipped`. Records go over a channel to one writer
//! thread, which formats them, writes the file and adds a summary line after every drag.
use eframe::{
    egui,
    egui_wgpu::{SurfaceConfig, wgpu},
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    fmt::Write as _,
    io::Write as _,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            WINDOWPOS, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_GETOBJECT,
            WM_MOVING, WM_NCDESTROY, WM_PAINT, WM_SIZING, WM_WINDOWPOSCHANGED,
        },
    },
};

/// The environment variable that turns the log on: a file path, or a folder for
/// `shovel-frames-<pid>.log`.
pub(crate) const VARIABLE: &str = "SHOVEL_FRAME_LOG";
/// `SetWindowSubclass` id, distinct from the caption's.
const SUBCLASS: usize = 0x5346_5052;
/// Any other root window message handled this slowly is logged by its number.
const SLOW_MESSAGE: Duration = Duration::from_millis(4);

/// The app itself when `SHOVEL_FRAME_LOG` is unset or empty; otherwise the app wrapped in
/// a probe that logs its frames and its root window's messages.
pub(crate) fn wrap(
    app: Box<dyn eframe::App>,
    cc: &eframe::CreationContext<'_>,
    attempt: &crate::renderer::Attempt,
    surface: SurfaceConfig,
) -> Box<dyn eframe::App> {
    let Some(target) = std::env::var_os(VARIABLE).filter(|value| !value.is_empty()) else {
        return app;
    };
    let start = Instant::now();
    let (sender, receiver) = mpsc::channel();
    let watched = watch(cc, sender.clone(), start);
    let mut header = header(cc.wgpu_render_state.as_ref(), attempt, surface);
    if !watched {
        header.push("window messages: not watched (no Win32 window handle)".into());
    }
    let target = PathBuf::from(target);
    let spawned = std::thread::Builder::new()
        .name("frame-log".into())
        .spawn(move || write_log(&target, header, receiver));
    if spawned.is_err() {
        return app;
    }
    Box::new(Probed { app, sender, start, last_ui: None, logic: None })
}

/// A record from the UI thread; the writer thread formats it.
enum Record {
    Frame(Frame),
    Message { at: Duration, message: Message, rect: Option<[i32; 4]>, took: Duration },
    /// Write everything so far, then answer.
    Flush(Sender<()>),
}

#[derive(Clone, Copy)]
struct Frame {
    at: Duration,
    gap: Option<Duration>,
    logic: Option<Duration>,
    ui: Duration,
    /// eframe's CPU time of the previous frame, without its swap-chain wait.
    previous_cpu: Option<f32>,
    accesskit: bool,
    in_size_move: bool,
    size: egui::Vec2,
    pixels_per_point: f32,
    viewports: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Message {
    Paint,
    /// A WM_PAINT that `window_move` skipped because the window was only moving.
    SkippedPaint,
    EnterSizeMove,
    ExitSizeMove,
    Moving,
    Sizing,
    Position,
    DpiChanged,
    DisplayChange,
    /// A UI Automation client (screen reader or other assistive tool) asked for the window's provider.
    GetObject,
    /// Another message that took at least `SLOW_MESSAGE`.
    Other(u32),
}

struct Probed {
    app: Box<dyn eframe::App>,
    sender: Sender<Record>,
    start: Instant,
    last_ui: Option<Instant>,
    logic: Option<Duration>,
}

impl eframe::App for Probed {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let began = Instant::now();
        self.app.logic(ctx, frame);
        self.logic = Some(began.elapsed());
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let began = Instant::now();
        let gap = self.last_ui.replace(began).map(|last| began - last);
        self.app.ui(ui, frame);
        let took = began.elapsed();
        let ctx = ui.ctx();
        let (size, pixels_per_point, viewports) =
            ctx.input(|input| (input.content_rect().size(), input.pixels_per_point(), input.raw.viewports.len()));
        let _ = self.sender.send(Record::Frame(Frame {
            at: began - self.start,
            gap,
            logic: self.logic.take(),
            ui: took,
            previous_cpu: frame.info().cpu_usage,
            accesskit: ctx.has_accesskit_node(egui::accesskit_root_id()),
            in_size_move: IN_SIZE_MOVE.get(),
            size,
            pixels_per_point,
            viewports,
        }));
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.app.save(storage);
    }
    fn on_exit(&mut self) {
        self.app.on_exit();
        // The writer flushes on its own every half second; this keeps the last frames.
        let (done, wait) = mpsc::channel();
        if self.sender.send(Record::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(1));
        }
    }
    fn auto_save_interval(&self) -> Duration {
        self.app.auto_save_interval()
    }
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(visuals)
    }
    fn persist_egui_memory(&self) -> bool {
        self.app.persist_egui_memory()
    }
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.app.raw_input_hook(ctx, raw_input);
    }
}

thread_local! {
    /// The probe's channel and start time, for the window subclass on the UI thread.
    static SINK: RefCell<Option<(Sender<Record>, Instant)>> = const { RefCell::new(None) };
    static IN_SIZE_MOVE: Cell<bool> = const { Cell::new(false) };
}

fn watch(cc: &eframe::CreationContext<'_>, sender: Sender<Record>, start: Instant) -> bool {
    let Ok(handle) = cc.window_handle() else { return false };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else { return false };
    let hwnd = raw.hwnd.get() as HWND;
    SINK.replace(Some((sender, start)));
    // Installed after the caption's subclass, so it runs first and its time covers the
    // caption, winit and eframe's handling. No Rust pointers are handed to Windows.
    unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, 0) != 0 }
}

unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    let message = match msg {
        WM_PAINT => Message::Paint,
        WM_ENTERSIZEMOVE => Message::EnterSizeMove,
        WM_EXITSIZEMOVE => Message::ExitSizeMove,
        WM_MOVING => Message::Moving,
        WM_SIZING => Message::Sizing,
        WM_WINDOWPOSCHANGED => Message::Position,
        WM_DPICHANGED => Message::DpiChanged,
        WM_DISPLAYCHANGE => Message::DisplayChange,
        WM_GETOBJECT => Message::GetObject,
        WM_NCDESTROY => {
            SINK.replace(None);
            unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS) };
            return unsafe { DefSubclassProc(hwnd, msg, w, l) };
        }
        _ => Message::Other(msg),
    };
    match message {
        Message::EnterSizeMove => IN_SIZE_MOVE.set(true),
        Message::ExitSizeMove => IN_SIZE_MOVE.set(false),
        _ => {}
    }
    let skipped = crate::window_move::skipped_paints();
    let began = Instant::now();
    let result = unsafe { DefSubclassProc(hwnd, msg, w, l) };
    let took = began.elapsed();
    let message =
        if message == Message::Paint && crate::window_move::skipped_paints() != skipped { Message::SkippedPaint } else { message };
    if matches!(message, Message::Other(_)) && took < SLOW_MESSAGE {
        return result;
    }
    // WM_MOVING and WM_SIZING carry the proposed RECT, WM_WINDOWPOSCHANGED a WINDOWPOS.
    let rect = match message {
        Message::Moving | Message::Sizing if l != 0 => {
            let r = unsafe { *(l as *const RECT) };
            Some([r.left, r.top, r.right - r.left, r.bottom - r.top])
        }
        Message::Position if l != 0 => {
            let p = unsafe { *(l as *const WINDOWPOS) };
            Some([p.x, p.y, p.cx, p.cy])
        }
        _ => None,
    };
    SINK.with_borrow(|sink| {
        if let Some((sender, start)) = sink {
            let _ = sender.send(Record::Message { at: began - *start, message, rect, took });
        }
    });
    result
}

/// Lines about the build and the renderer, gathered on the UI thread from values in memory.
fn header(
    state: Option<&eframe::egui_wgpu::RenderState>,
    attempt: &crate::renderer::Attempt,
    surface: SurfaceConfig,
) -> Vec<String> {
    use crate::renderer::Attempt;
    let mut lines = vec![format!(
        "Shovel {} ({}) frame log, pid {}, started {}",
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) { "debug build" } else { "release build" },
        std::process::id(),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
    )];
    lines.push(match state {
        Some(state) => {
            let info = state.adapter.get_info();
            format!(
                "graphics: {} | backend {:?} | device {:?} | driver {} {} | surface format {:?}",
                info.name, info.backend, info.device_type, info.driver, info.driver_info, state.target_format
            )
        }
        None => "graphics: no wgpu render state".into(),
    });
    let (attempt, power) = match attempt {
        Attempt::Default => (
            "default".to_owned(),
            format!("{:?}", wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance)),
        ),
        Attempt::Fallback(reason) => (format!("fallback after \"{reason}\""), "None".to_owned()),
    };
    lines.push(format!(
        "renderer: {attempt} attempt | present mode {:?} (AutoVsync is FifoRelaxed where supported, else Fifo) | max frame latency {:?} | power preference {power}",
        surface.present_mode, surface.desired_maximum_frame_latency,
    ));
    let environment = ["WGPU_BACKEND", "WGPU_POWER_PREF", "WGPU_ADAPTER_NAME"]
        .iter()
        .map(|name| format!("{name}={}", std::env::var(name).unwrap_or_else(|_| "unset".into())))
        .collect::<Vec<_>>();
    lines.push(format!("environment: {}", environment.join(" ")));
    lines
}

/// `target` itself, or `shovel-frames-<pid>.log` in it when it is a folder.
fn log_path(target: &Path) -> PathBuf {
    let folder = target.is_dir() || target.as_os_str().to_string_lossy().ends_with(['\\', '/']);
    if folder { target.join(format!("shovel-frames-{}.log", std::process::id())) } else { target.to_owned() }
}

/// The writer thread: resolves and creates the file (falling back to the temporary folder),
/// writes the header and every record, and flushes whenever it is idle for half a second.
fn write_log(target: &Path, mut header: Vec<String>, receiver: Receiver<Record>) {
    let path = log_path(target);
    let file = match std::fs::File::create(&path) {
        Ok(file) => file,
        Err(error) => {
            let fallback = std::env::temp_dir().join(format!("shovel-frames-{}.log", std::process::id()));
            header.push(format!("could not create {}: {error}; writing here instead", path.display()));
            match std::fs::File::create(&fallback) {
                Ok(file) => file,
                Err(_) => return,
            }
        }
    };
    let mut out = std::io::BufWriter::new(file);
    header.push(format!("monitors: {}", monitors()));
    let mut log = Log::default();
    for line in header {
        log.push(&format!("# {line}"));
    }
    log.push("# Times in ms since start. frame: one root update (gap since the previous one, logic, ui, and");
    log.push("# eframe's CPU time of the previous frame). paint: WM_PAINT wall time, drawing and present included.");
    log.push("# pos: WM_WINDOWPOSCHANGED (x,y wxh) and its handling time. moving/sizing: mouse steps of a drag.");
    log.push("# ui-automation: WM_GETOBJECT from an assistive tool. message 0x....: any other message slower than 4 ms.");
    let mut write = |log: &mut Log, flush: bool| {
        let _ = out.write_all(log.take().as_bytes());
        if flush {
            let _ = out.flush();
        }
    };
    loop {
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(Record::Flush(done)) => {
                write(&mut log, true);
                let _ = done.send(());
            }
            Ok(record) => {
                log.record(&record);
                if log.text.len() > 64 * 1024 {
                    write(&mut log, false);
                }
            }
            Err(RecvTimeoutError::Timeout) => write(&mut log, true),
            Err(RecvTimeoutError::Disconnected) => {
                write(&mut log, true);
                return;
            }
        }
    }
}

/// Formatted lines not yet written, and the drag in progress.
#[derive(Default)]
struct Log {
    text: String,
    gesture: Option<Gesture>,
}

/// One modal move or size loop, from WM_ENTERSIZEMOVE to WM_EXITSIZEMOVE.
#[derive(Default)]
struct Gesture {
    began: Duration,
    resized: bool,
    steps: usize,
    positions: usize,
    automation: usize,
    skipped: usize,
    slow: Vec<Duration>,
    paints: Vec<Duration>,
    ui: Vec<Duration>,
    logic: Vec<Duration>,
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

impl Log {
    fn push(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push_str("\r\n");
    }
    fn take(&mut self) -> String {
        std::mem::take(&mut self.text)
    }
    fn record(&mut self, record: &Record) {
        match record {
            Record::Frame(frame) => self.frame(frame),
            Record::Message { at, message, rect, took } => self.message(*at, *message, *rect, *took),
            Record::Flush(_) => {}
        }
    }
    fn frame(&mut self, f: &Frame) {
        let optional = |value: Option<f64>| value.map_or("-".to_owned(), |value| format!("{value:.1}"));
        let mut line = format!(
            "{:>10.1} frame  gap {:>7}  logic {:>6}  ui {:>7.1}  prev_cpu {:>6}  {:.0}x{:.0} pt @{:.2}  windows {}  a11y {}",
            ms(f.at),
            optional(f.gap.map(ms)),
            optional(f.logic.map(ms)),
            ms(f.ui),
            optional(f.previous_cpu.map(|cpu| f64::from(cpu) * 1000.)),
            f.size.x,
            f.size.y,
            f.pixels_per_point,
            f.viewports,
            if f.accesskit { "on" } else { "off" },
        );
        if f.in_size_move {
            line.push_str("  [in move/size loop]");
        }
        self.push(&line);
        if let Some(gesture) = &mut self.gesture {
            gesture.ui.push(f.ui);
            gesture.logic.extend(f.logic);
        }
    }
    fn message(&mut self, at: Duration, message: Message, rect: Option<[i32; 4]>, took: Duration) {
        let name = match message {
            Message::Paint => "paint",
            Message::SkippedPaint => "paint skipped",
            Message::EnterSizeMove => "enter-size-move",
            Message::ExitSizeMove => "exit-size-move",
            Message::Moving => "moving",
            Message::Sizing => "sizing",
            Message::Position => "pos",
            Message::DpiChanged => "dpi-changed",
            Message::DisplayChange => "display-change",
            Message::GetObject => "ui-automation",
            Message::Other(number) => &format!("message 0x{number:04X}"),
        };
        let mut line = format!("{:>10.1} {name}", ms(at));
        if let Some([x, y, w, h]) = rect {
            let _ = write!(line, "  {x},{y} {w}x{h}");
        }
        if matches!(message, Message::Paint | Message::Position | Message::Other(_)) || ms(took) >= 1. {
            let _ = write!(line, "  took {:.1}", ms(took));
        }
        self.push(&line);
        if message == Message::EnterSizeMove {
            self.gesture = Some(Gesture { began: at, ..Default::default() });
        } else if message == Message::ExitSizeMove {
            if let Some(gesture) = self.gesture.take() {
                let summary = gesture.summary(at);
                self.push(&summary);
            }
        } else if let Some(gesture) = &mut self.gesture {
            match message {
                Message::Paint => gesture.paints.push(took),
                Message::SkippedPaint => gesture.skipped += 1,
                Message::Moving => gesture.steps += 1,
                Message::Sizing => {
                    gesture.steps += 1;
                    gesture.resized = true;
                }
                Message::Position => gesture.positions += 1,
                Message::GetObject => gesture.automation += 1,
                Message::Other(_) => gesture.slow.push(took),
                _ => {}
            }
        }
    }
}

impl Gesture {
    fn summary(mut self, ended: Duration) -> String {
        let seconds = (ended - self.began).as_secs_f64();
        let rate = |count: usize| if seconds > 0. { count as f64 / seconds } else { 0. };
        let (paints, frames) = (self.paints.len(), self.ui.len());
        format!(
            "## {} took {seconds:.2} s: {} mouse steps, {} position changes, {paints} paints ({:.1}/s), {} skipped, {frames} frames ({:.1}/s); paint {}; ui {}; logic {}; {} UI Automation requests; {} other slow messages ({:.0} ms)",
            if self.resized { "resize" } else { "move" },
            self.steps,
            self.positions,
            rate(paints),
            self.skipped,
            rate(frames),
            spread(&mut self.paints),
            spread(&mut self.ui),
            spread(&mut self.logic),
            self.automation,
            self.slow.len(),
            self.slow.iter().map(|took| ms(*took)).sum::<f64>(),
        )
    }
}

/// "median X ms, p95 Y ms, max Z ms" of `values`, or "none".
fn spread(values: &mut [Duration]) -> String {
    if values.is_empty() {
        return "none".into();
    }
    values.sort_unstable();
    let at = |fraction: f64| values[((values.len() - 1) as f64 * fraction).round() as usize];
    format!("median {:.1} ms, p95 {:.1} ms, max {:.1} ms", ms(at(0.5)), ms(at(0.95)), ms(values[values.len() - 1]))
}

/// Each monitor's resolution, position, refresh rate and scale, read on the writer thread.
fn monitors() -> String {
    use windows_sys::Win32::{
        Graphics::Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR,
            MONITORINFO, MONITORINFOEXW,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::MONITORINFOF_PRIMARY,
        },
    };
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> windows_sys::core::BOOL {
        // EnumDisplayMonitors calls back synchronously with the live Vec passed below.
        let lines = unsafe { &mut *(data as *mut Vec<String>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // Windows fills the caller-owned structure; MONITORINFOEXW starts with a MONITORINFO.
        if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) } == 0 {
            return 1;
        }
        let area = info.monitorInfo.rcMonitor;
        let (mut dpi, mut unused) = (0, 0);
        let scale = if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused) } >= 0 {
            format!("{}%", dpi * 100 / 96)
        } else {
            "scale unknown".into()
        };
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let refresh = if unsafe { EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0 {
            format!("{} Hz", mode.dmDisplayFrequency)
        } else {
            "refresh unknown".into()
        };
        let primary = if info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 { " primary" } else { "" };
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        lines.push(format!("{width}x{height} at {},{} {refresh} {scale}{primary}", area.left, area.top));
        1
    }
    let mut lines: Vec<String> = Vec::new();
    unsafe {
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(collect), (&raw mut lines) as LPARAM);
    }
    format!("{}: {}", lines.len(), lines.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn millis(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn the_log_lists_frames_and_messages_and_sums_up_each_drag() {
        let temp = tempfile::tempdir().unwrap();
        let named = temp.path().join(format!("shovel-frames-{}.log", std::process::id()));
        assert_eq!(log_path(temp.path()), named);
        let file = temp.path().join("frames.log");
        assert_eq!(log_path(&file), file);
        let (sender, receiver) = mpsc::channel();
        let writer = std::thread::spawn({
            let file = file.clone();
            move || write_log(&file, vec!["header line".into()], receiver)
        });
        let message = |at, message, rect, took| Record::Message { at: millis(at), message, rect, took: millis(took) };
        let frame = |at, ui| {
            Record::Frame(Frame {
                at: millis(at),
                gap: Some(millis(200)),
                logic: Some(millis(1)),
                ui: millis(ui),
                previous_cpu: Some(0.19),
                accesskit: false,
                in_size_move: true,
                size: egui::vec2(1200., 800.),
                pixels_per_point: 1.5,
                viewports: 1,
            })
        };
        for record in [
            message(1000, Message::EnterSizeMove, None, 0),
            message(1001, Message::Moving, Some([10, 10, 1200, 800]), 0),
            message(1002, Message::Position, Some([10, 10, 1200, 800]), 0),
            frame(1003, 180),
            message(1003, Message::Paint, None, 200),
            message(1203, Message::Moving, Some([20, 10, 1200, 800]), 0),
            message(1204, Message::Position, Some([20, 10, 1200, 800]), 0),
            frame(1205, 170),
            message(1205, Message::Paint, None, 190),
            message(1250, Message::SkippedPaint, None, 0),
            message(1300, Message::Other(0x113), None, 30),
            message(1400, Message::ExitSizeMove, None, 0),
        ] {
            sender.send(record).unwrap();
        }
        drop(sender);
        writer.join().unwrap();
        let log = std::fs::read_to_string(&file).unwrap();
        assert!(log.starts_with("# header line\r\n# monitors: "), "{log}");
        assert!(
            log.contains("    1003.0 frame  gap   200.0  logic    1.0  ui   180.0  prev_cpu  190.0  1200x800 pt @1.50  windows 1  a11y off  [in move/size loop]"),
            "{log}"
        );
        assert!(log.contains("    1204.0 pos  20,10 1200x800  took 0.0"), "{log}");
        assert!(log.contains("    1300.0 message 0x0113  took 30.0"), "{log}");
        assert!(log.contains("    1250.0 paint skipped\r\n"), "{log}");
        assert!(
            log.contains("## move took 0.40 s: 2 mouse steps, 2 position changes, 2 paints (5.0/s), 1 skipped, 2 frames (5.0/s); paint median 200.0 ms, p95 200.0 ms, max 200.0 ms; ui median 180.0 ms, p95 180.0 ms, max 180.0 ms; logic median 1.0 ms, p95 1.0 ms, max 1.0 ms; 0 UI Automation requests; 1 other slow messages (30 ms)"),
            "{log}"
        );
    }

    /// Times whole headless workspace frames over a large, merge-heavy history with a commit
    /// selected, as a window drag repaints them: no input, only the window position changes.
    /// Prints the numbers (`--nocapture`); compare them between releases on one machine.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn frame_time_over_a_large_history() {
        use crate::history_view::tests::{Fixture, run_git};
        const COMMITS: usize = 20_000;
        let fixture = Fixture::from("frame-time-history", |git, root| {
            let mut stream = String::new();
            let mut mark = 0;
            let mut previous = "refs/heads/main^0".to_owned();
            for index in 1..=COMMITS {
                let time = 1_700_000_000 + index * 60;
                let person = index % 37;
                let mut commit = |branch: &str, from: &str, merge: Option<&str>, subject: String| {
                    mark += 1;
                    let message = format!("{subject}\n\nBody line for commit {index}.");
                    let content = format!("line {index}\n");
                    let _ = write!(
                        stream,
                        "commit refs/heads/{branch}\nmark :{mark}\nauthor Person {person} <p{person}@example.invalid> {time} +0000\ncommitter Fixture <fixture@example.invalid> {time} +0000\ndata {}\n{message}\nfrom {from}\n",
                        message.len()
                    );
                    if let Some(merge) = merge {
                        let _ = writeln!(stream, "merge {merge}");
                    }
                    let _ = write!(stream, "M 100644 inline src/file{}.txt\ndata {}\n{content}\n", index % 50, content.len());
                    format!(":{mark}")
                };
                previous = if index % 25 == 0 {
                    let side = commit("side", &previous, None, format!("Side work before {index}"));
                    let side = commit("side", &side, None, format!("More side work before {index}"));
                    commit("main", &previous, Some(&side), format!("Merge side work {index}"))
                } else {
                    commit("main", &previous, None, format!("Change {index} to the large fixture"))
                };
                if index % 200 == 0 {
                    let _ = write!(stream, "reset refs/heads/topic/{index}\nfrom {previous}\n\nreset refs/tags/v{index}\nfrom {previous}\n\n");
                }
            }
            stream.push_str("done\n");
            run_git(git, root, &["fast-import", "--quiet", "--done"], stream.as_bytes());
        });
        let ctx = egui::Context::default();
        let mut app = fixture.app(&ctx);
        let rows = app.tabs[0].rows.as_ref().unwrap();
        let commits = rows.len();
        assert!(commits > COMMITS, "{commits}");
        app.tabs[0].selected = rows.hash(2);
        let size = egui::vec2(1600., 1000.);
        let input = |shift: f32| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                focused: true,
                ..Default::default()
            };
            let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            viewport.native_pixels_per_point = Some(1.);
            viewport.inner_rect = Some(egui::Rect::from_min_size(egui::pos2(100. + shift, 100.), size));
            viewport.outer_rect =
                Some(egui::Rect::from_min_size(egui::pos2(92. + shift, 69.), size + egui::vec2(16., 39.)));
            viewport.focused = Some(true);
            input
        };
        // One frame as eframe runs it: the update, then tessellation.
        let run = |app: &mut crate::Workspace, shift: f32| {
            let began = Instant::now();
            let mut output =
                ctx.run_ui(input(shift), |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
            let ui = began.elapsed();
            let shapes = std::mem::take(&mut output.shapes);
            let painted = shapes.len();
            let began = Instant::now();
            let primitives = ctx.tessellate(shapes, output.pixels_per_point);
            let tessellate = began.elapsed();
            output.textures_delta.clear();
            output.drop_without_applying_deltas();
            assert!(!primitives.is_empty());
            (ui, tessellate, painted)
        };
        // Let the details read, avatars and fonts settle.
        for shift in 0..60 {
            app.receive(&ctx);
            run(&mut app, shift as f32);
            std::thread::sleep(millis(5));
        }
        let mut report = vec![];
        for accesskit in [false, true] {
            if accesskit {
                ctx.enable_accesskit();
                run(&mut app, 0.);
            }
            let (mut ui, mut tessellate, mut shapes) = (vec![], vec![], 0);
            for shift in 0..200 {
                app.receive(&ctx);
                let (u, t, s) = run(&mut app, shift as f32 * 4.);
                ui.push(u);
                tessellate.push(t);
                shapes = s;
            }
            assert!(shapes > 300, "a full workspace was painted: {shapes} shapes");
            report.push(format!(
                "FRAME-TIME {commits} commits, 1600x1000 pt, AccessKit {}: ui {}; tessellate {}; {shapes} shapes",
                if accesskit { "on" } else { "off" },
                spread(&mut ui),
                spread(&mut tessellate),
            ));
        }
        for line in report {
            println!("{line}");
        }
    }
}
