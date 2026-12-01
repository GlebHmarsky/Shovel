//! Main window position and monitor, kept in physical screen pixels.
//!
//! Saving reads the outer window rectangle (winit reports `GetWindowRect`; egui's
//! `outer_rect` times `pixels_per_point` gives it back exactly) and restoring writes
//! the same rectangle with `SetWindowPos`. Both sides use one coordinate space, so a
//! close and reopen cannot shift the window by a caption, border, DPI or zoom offset.
use eframe::egui;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
    UI::{
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            GetClientRect, GetWindowRect, MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_NOZORDER,
            SetWindowPos,
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    pub fn new(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
    fn width(self) -> i32 {
        self.right - self.left
    }
    fn height(self) -> i32 {
        self.bottom - self.top
    }
    fn overlap(self, other: Self) -> i64 {
        let width = (self.right.min(other.right) - self.left.max(other.left)).max(0);
        let height = (self.bottom.min(other.bottom) - self.top.max(other.top)).max(0);
        i64::from(width) * i64::from(height)
    }
    fn to_json(self) -> serde_json::Value {
        serde_json::json!([self.left, self.top, self.right, self.bottom])
    }
    fn from_json(value: &serde_json::Value) -> Option<Self> {
        let values = value.as_array()?;
        let number = |i: usize| -> Option<i32> { i32::try_from(values.get(i)?.as_i64()?).ok() };
        let bounds = Self {
            left: number(0)?,
            top: number(1)?,
            right: number(2)?,
            bottom: number(3)?,
        };
        (values.len() == 4 && bounds.width() > 0 && bounds.height() > 0).then_some(bounds)
    }
}

impl From<RECT> for Bounds {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub area: Bounds,
    pub work: Bounds,
    /// Effective DPI / 96.
    pub scale: f32,
    pub primary: bool,
}

/// The normal (not maximized) outer rectangle and the monitor scale it was measured at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub bounds: Bounds,
    pub scale: f32,
}

impl Placement {
    /// egui's outer rectangle is winit's physical `GetWindowRect` divided by
    /// `pixels_per_point` (monitor scale times zoom); undo exactly that.
    pub fn from_viewport(outer: egui::Rect, pixels_per_point: f32, scale: f32) -> Option<Self> {
        let min = outer.min * pixels_per_point;
        let max = outer.max * pixels_per_point;
        let bounds = Bounds {
            left: min.x.round() as i32,
            top: min.y.round() as i32,
            right: max.x.round() as i32,
            bottom: max.y.round() as i32,
        };
        (outer.is_finite()
            && scale.is_finite()
            && scale > 0.
            && bounds.width() > 0
            && bounds.height() > 0)
            .then_some(Self { bounds, scale })
    }
}

/// The monitor that shows most of `bounds`.
pub fn monitor_of(bounds: Bounds, monitors: &[Monitor]) -> Option<&Monitor> {
    monitors
        .iter()
        .filter(|monitor| monitor.area.overlap(bounds) > 0)
        .max_by_key(|monitor| monitor.area.overlap(bounds))
}

/// Saved `Bounds`, `Scale` and `Monitor` (the monitor's full rectangle) of a layout.
pub fn saved(layout: &serde_json::Value) -> Option<(Placement, Option<Bounds>)> {
    let bounds = Bounds::from_json(layout.get("Bounds")?)?;
    let scale = layout.get("Scale")?.as_f64()? as f32;
    (scale.is_finite() && (0.5..=8.).contains(&scale)).then_some((
        Placement { bounds, scale },
        layout.get("Monitor").and_then(Bounds::from_json),
    ))
}

pub fn fields(
    placement: Placement,
    monitor: Option<Bounds>,
) -> [(&'static str, serde_json::Value); 3] {
    [
        ("Bounds", placement.bounds.to_json()),
        ("Scale", serde_json::json!(placement.scale)),
        (
            "Monitor",
            monitor.map_or(serde_json::Value::Null, Bounds::to_json),
        ),
    ]
}

/// Where the saved window goes now. On its saved monitor and still reachable there,
/// it keeps its exact rectangle (resized only if that monitor's scale changed). When
/// that monitor is gone or the caption would be off-screen, it is centered on the
/// primary monitor's work area at the same logical size.
pub fn restore(saved: Placement, monitor: Option<Bounds>, monitors: &[Monitor]) -> Option<Bounds> {
    let resized = |scale: f32| {
        let factor = scale / saved.scale;
        (
            (saved.bounds.width() as f32 * factor).round() as i32,
            (saved.bounds.height() as f32 * factor).round() as i32,
        )
    };
    if let Some(target) = monitor.and_then(|area| monitors.iter().find(|m| m.area == area)) {
        let (width, height) = resized(target.scale);
        let bounds = Bounds::new(saved.bounds.left, saved.bounds.top, width, height);
        if reachable(bounds, target) {
            return Some(fit(bounds, target.work));
        }
    }
    let primary = monitors.iter().find(|m| m.primary).or(monitors.first())?;
    let work = primary.work;
    let (width, height) = resized(primary.scale);
    let (width, height) = (width.min(work.width()), height.min(work.height()));
    Some(Bounds::new(
        work.left + (work.width() - width) / 2,
        work.top + (work.height() - height) / 2,
        width,
        height,
    ))
}

/// The normal rectangle to save for a window that is `maximized` (its maximized outer
/// rectangle) or not (`None`). Maximized on another monitor than its last normal rectangle
/// (Win+Shift+Arrow moves a maximized window without restoring it), it moves there as
/// Windows moves its restore position: the same offset from the work area's corner and
/// the same logical size at that monitor's scale, inside its work area. Reopened, it is
/// maximized on the monitor it was closed on, and restoring it stays there.
pub fn follow_maximized(normal: Placement, maximized: Option<Placement>, monitors: &[Monitor]) -> Placement {
    let Some(maximized) = maximized else { return normal };
    let (Some(from), Some(to)) = (monitor_of(normal.bounds, monitors), monitor_of(maximized.bounds, monitors)) else {
        return normal;
    };
    if from.area == to.area {
        return normal;
    }
    let factor = to.scale / normal.scale;
    let pixels = |value: i32| (value as f32 * factor).round() as i32;
    let (width, height) = (pixels(normal.bounds.width()).min(to.work.width()), pixels(normal.bounds.height()).min(to.work.height()));
    let left = (to.work.left + pixels(normal.bounds.left - from.work.left)).clamp(to.work.left, to.work.right - width);
    let top = (to.work.top + pixels(normal.bounds.top - from.work.top)).clamp(to.work.top, to.work.bottom - height);
    Placement { bounds: Bounds::new(left, top, width, height), scale: to.scale }
}

/// The caption strip must stay on the work area: its top edge inside it (with slack
/// for the invisible resize border) and enough of its width to grab.
fn reachable(bounds: Bounds, monitor: &Monitor) -> bool {
    let work = monitor.work;
    let pixels = |logical: f32| (logical * monitor.scale).round() as i32;
    let overlap = bounds.right.min(work.right) - bounds.left.max(work.left);
    overlap >= bounds.width().min(pixels(120.))
        && bounds.top >= work.top - pixels(8.)
        && bounds.top <= work.bottom - pixels(40.)
}

/// Shrink a rectangle larger than the work area (a lower resolution) and keep it inside.
fn fit(bounds: Bounds, work: Bounds) -> Bounds {
    if bounds.width() <= work.width() && bounds.height() <= work.height() {
        return bounds;
    }
    let (width, height) = (
        bounds.width().min(work.width()),
        bounds.height().min(work.height()),
    );
    Bounds::new(
        bounds.left.clamp(work.left, work.right - width),
        bounds.top.clamp(work.top, work.bottom - height),
        width,
        height,
    )
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows_sys::core::BOOL {
        // EnumDisplayMonitors calls synchronously with the live Vec passed below.
        let monitors = unsafe { &mut *(data as *mut Vec<Monitor>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut unused) = (0, 0);
        unsafe {
            if GetMonitorInfoW(monitor, &mut info) != 0
                && GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused) >= 0
                && dpi > 0
            {
                monitors.push(Monitor {
                    area: info.rcMonitor.into(),
                    work: info.rcWork.into(),
                    scale: dpi as f32 / 96.,
                    primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
                });
            }
        }
        1
    }
    let mut monitors = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            (&mut monitors as *mut Vec<Monitor>) as LPARAM,
        );
    }
    monitors
}

/// The current outer rectangle for a client area of `client` logical pixels, for
/// profiles saved before positions were kept.
pub fn sized(window: HWND, client: egui::Vec2) -> Option<Placement> {
    let (mut outer, mut inner) = (RECT::default(), RECT::default());
    let dpi = unsafe {
        if GetWindowRect(window, &mut outer) == 0 || GetClientRect(window, &mut inner) == 0 {
            return None;
        }
        GetDpiForWindow(window)
    };
    let scale = dpi as f32 / 96.;
    let frame = (
        outer.right - outer.left - inner.right,
        outer.bottom - outer.top - inner.bottom,
    );
    (dpi > 0).then(|| Placement {
        bounds: Bounds::new(
            outer.left,
            outer.top,
            (client.x * scale).round() as i32 + frame.0,
            (client.y * scale).round() as i32 + frame.1,
        ),
        scale,
    })
}

pub fn apply(window: HWND, bounds: Bounds) {
    // Crossing to a monitor with another scale lets WM_DPICHANGED resize the window
    // inside SetWindowPos. Apply the bounds again once it is on the target monitor.
    for _ in 0..3 {
        unsafe {
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            let mut actual = RECT::default();
            if GetWindowRect(window, &mut actual) == 0 || Bounds::from(actual) == bounds {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(area: Bounds, taskbar: i32, scale: f32, primary: bool) -> Monitor {
        let work = Bounds {
            bottom: area.bottom - taskbar,
            ..area
        };
        Monitor {
            area,
            work,
            scale,
            primary,
        }
    }

    fn frame(
        ctx: &egui::Context,
        geometry: &mut crate::window_geometry::Geometry,
        outer: Bounds,
        scale: f32,
        maximized: bool,
    ) {
        // What egui-winit reports: physical GetWindowRect over pixels_per_point.
        let ppp = scale * ctx.zoom_factor();
        let rect = egui::Rect::from_min_max(
            egui::pos2(outer.left as f32, outer.top as f32) / ppp,
            egui::pos2(outer.right as f32, outer.bottom as f32) / ppp,
        );
        let mut input = crate::window_geometry::fixture_input(rect.size(), scale, maximized);
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .outer_rect = Some(rect);
        ctx.run_ui(input, |ui| geometry.observe(ui.ctx()))
            .drop_without_applying_deltas();
    }

    #[test]
    fn native_window_position_survives_repeated_close_and_reopen_at_each_scale() {
        let monitors = [
            monitor(Bounds::new(0, 0, 1920, 1080), 48, 1., true),
            monitor(Bounds::new(-1920, 0, 1920, 1200), 60, 1.25, false),
            monitor(Bounds::new(1920, -200, 2880, 1620), 72, 1.5, false),
        ];
        // Odd offsets that do not divide evenly by the monitor scale or the app zoom.
        for (scale, expected) in [
            (1., Bounds::new(333, 217, 1217, 803)),
            (1.25, Bounds::new(-1517, 141, 1503, 991)),
            (1.5, Bounds::new(2201, 97, 1801, 1213)),
        ] {
            let display = *monitor_of(expected, &monitors).unwrap();
            assert_eq!(display.scale, scale);
            for zoom in [0.8, 0.9, 1., 1.1, 1.3] {
                let mut window = expected;
                // Every other session ends maximized; the normal rectangle must survive it.
                for (cycle, maximized) in [false, true, false, true, false].into_iter().enumerate()
                {
                    let ctx = egui::Context::default();
                    ctx.set_zoom_factor(zoom);
                    let mut geometry = crate::window_geometry::Geometry::default();
                    for _ in 0..2 {
                        frame(&ctx, &mut geometry, window, scale, false);
                    }
                    if maximized {
                        frame(&ctx, &mut geometry, display.work, scale, true);
                    }
                    let mut layout = serde_json::Map::new();
                    let placement = geometry.outer.unwrap();
                    let area = monitor_of(placement.bounds, &monitors).map(|m| m.area);
                    layout.extend(fields(placement, area).map(|(k, v)| (k.to_owned(), v)));
                    let (placement, area) = saved(&serde_json::Value::Object(layout)).unwrap();
                    window = restore(placement, area, &monitors).unwrap();
                    assert_eq!(
                        window, expected,
                        "scale {scale}, zoom {zoom}, cycle {cycle}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_window_maximized_onto_another_scale_monitor_reopens_there() {
        let left = monitor(Bounds::new(0, 0, 1920, 1080), 48, 1., true);
        let right = monitor(Bounds::new(1920, -200, 2880, 1620), 72, 1.5, false);
        let monitors = [left, right];
        let normal = Bounds::new(100, 80, 1200, 800);
        let ctx = egui::Context::default();
        let mut geometry = crate::window_geometry::Geometry::default();
        for _ in 0..2 {
            frame(&ctx, &mut geometry, normal, 1., false);
        }
        // Win+Shift+Right: still maximized, now on the 150 % monitor.
        frame(&ctx, &mut geometry, right.work, 1.5, true);
        assert_eq!(geometry.outer.unwrap().bounds, normal, "a maximized frame keeps the normal rectangle");
        let closed = follow_maximized(geometry.outer.unwrap(), geometry.maximized_on, &monitors);
        // The same offset from the work area's corner and the same logical size, in 150 % pixels.
        let moved = Bounds::new(1920 + 150, -200 + 120, 1800, 1200);
        assert_eq!((closed.bounds, closed.scale), (moved, 1.5));
        let area = monitor_of(closed.bounds, &monitors).map(|m| m.area);
        assert_eq!(area, Some(right.area));
        let mut layout = serde_json::Map::new();
        layout.extend(fields(closed, area).map(|(k, v)| (k.to_owned(), v)));
        let (placement, area) = saved(&serde_json::Value::Object(layout)).unwrap();
        assert_eq!(restore(placement, area, &monitors), Some(moved));
        // Maximized on its own monitor, or restored, the normal rectangle stays.
        frame(&ctx, &mut geometry, left.work, 1., true);
        assert_eq!(follow_maximized(geometry.outer.unwrap(), geometry.maximized_on, &monitors).bounds, normal);
        frame(&ctx, &mut geometry, normal, 1., false);
        assert_eq!(geometry.maximized_on, None);
        // A normal rectangle that would hang off the smaller work area is pulled inside it.
        let edge = Placement { bounds: Bounds::new(4000, 300, 1600, 1000), scale: 1.5 };
        let back = follow_maximized(edge, Some(Placement { bounds: left.work, scale: 1. }), &monitors);
        assert_eq!((back.bounds, back.scale), (Bounds::new(1920 - 1067, 333, 1067, 667), 1.));
    }

    #[test]
    fn native_window_position_falls_back_to_the_primary_work_area() {
        let primary = monitor(Bounds::new(0, 0, 2560, 1440), 48, 1.25, true);
        let monitors = [
            monitor(Bounds::new(-1920, 0, 1920, 1080), 40, 1., false),
            primary,
        ];
        let centered = Bounds::new(480, 116, 1600, 1160);
        // The window was on a 150 % monitor that is now unplugged.
        let gone = Placement {
            bounds: Bounds::new(2700, 100, 1920, 1392),
            scale: 1.5,
        };
        let away = Bounds::new(2560, 0, 2880, 1620);
        assert_eq!(restore(gone, Some(away), &monitors), Some(centered));
        // Same monitor, but only a sliver of the window or its caption is left on it.
        let primary_area = Some(primary.area);
        for bounds in [
            Bounds::new(2500, 100, 1600, 1160),
            Bounds::new(100, 1380, 1600, 1160),
            Bounds::new(100, -300, 1600, 1160),
        ] {
            assert_eq!(
                restore(
                    Placement {
                        bounds,
                        scale: 1.25
                    },
                    primary_area,
                    &monitors
                ),
                Some(centered)
            );
        }
        // A window larger than the work area fits inside it; no monitors, no move.
        let large = Placement {
            bounds: Bounds::new(-100, 0, 3000, 1600),
            scale: 1.25,
        };
        assert_eq!(restore(large, primary_area, &monitors), Some(primary.work));
        assert_eq!(restore(gone, Some(away), &[]), None);
        // A saved monitor whose scale changed keeps the logical size at the same spot.
        let rescaled = [
            Monitor {
                scale: 1.5,
                ..monitors[0]
            },
            primary,
        ];
        let left = Placement {
            bounds: Bounds::new(-1800, 50, 1000, 600),
            scale: 1.,
        };
        assert_eq!(
            restore(left, Some(monitors[0].area), &rescaled),
            Some(Bounds::new(-1800, 50, 1500, 900))
        );
    }
}
