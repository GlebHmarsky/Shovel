//! The main window's saved size, position and maximized state, read before the window exists.
//!
//! eframe creates the root window hidden and shows it after the first painted frame, while
//! the full settings load on a worker much later. `main` reads just this layout from
//! settings.json before the event loop starts (bounded in size by the settings store and in
//! time by a deadline), and the app creator moves the still-hidden window there. The worker
//! load then finds the window already in place and leaves it alone.
use super::placement::{self, Bounds, Monitor, Placement};
use eframe::egui;
use shovel_core::settings::{Settings, SettingsStore};
use std::{path::PathBuf, sync::mpsc, time::Duration};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute},
    UI::WindowsAndMessaging::{IsWindowVisible, SW_HIDE, SW_MAXIMIZE, ShowWindow},
};

/// How long startup waits for settings.json before it opens at the default placement.
pub const READ_DEADLINE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MainLayout {
    /// Client size in Windows logical pixels (zoom-independent).
    pub size: egui::Vec2,
    /// Saved outer rectangle and the monitor it was on, when the profile has one.
    pub saved: Option<(Placement, Option<Bounds>)>,
    pub maximized: bool,
}

impl Default for MainLayout {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl MainLayout {
    pub fn from_settings(settings: &Settings) -> Self {
        let layout = super::saved_layout(settings, "MainWindow");
        let dimension = |key, legacy, default, min| {
            layout
                .and_then(|v| v.get(key))
                .or_else(|| settings.get(legacy))
                .and_then(|v| v.as_f64())
                .unwrap_or(default)
                .clamp(min, 8192.) as f32
        };
        Self {
            size: egui::vec2(
                dimension("Width", "WindowWidth", 1200., 900.),
                dimension("Height", "WindowHeight", 800., 620.),
            ),
            saved: layout.and_then(placement::saved),
            maximized: layout
                .and_then(|v| v.get("Maximized"))
                .or_else(|| settings.get("IsMaximized"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        }
    }

    /// The layout saved in `directory`, or the default one when settings.json is missing,
    /// unreadable, invalid or slower than `deadline`. Never writes anything.
    pub fn read(directory: PathBuf, deadline: Duration) -> Self {
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::Builder::new()
            .name("Shovel startup layout".into())
            .spawn(move || {
                let settings = SettingsStore::new(directory).load().unwrap_or_default();
                let _ = sender.send(Self::from_settings(&settings));
            });
        reader
            .ok()
            .and_then(|_| receiver.recv_timeout(deadline).ok())
            .unwrap_or_default()
    }

    /// Where the window goes. Without a saved position it is centered on the primary
    /// monitor; `current` gives the window's present outer rectangle for a client `size`.
    pub fn target(
        &self,
        current: impl FnOnce(egui::Vec2) -> Option<Placement>,
        monitors: &[Monitor],
    ) -> Option<Bounds> {
        let (saved, monitor) = self.saved.or_else(|| Some((current(self.size)?, None)))?;
        placement::restore(saved, monitor, monitors)
    }
}

/// Move the root window, still hidden before its first frame, to `layout`. Returns false
/// (and changes nothing) when there is no root window, it is already visible, or no
/// monitor is known; the post-load restore then places it as before.
pub fn place_hidden(window: HWND, layout: &MainLayout) -> bool {
    // SAFETY: IsWindowVisible only reads the state of a window handle.
    if window.is_null() || unsafe { IsWindowVisible(window) } != 0 {
        return false;
    }
    let Some(bounds) = layout.target(|size| placement::sized(window, size), &placement::monitors())
    else {
        return false;
    };
    placement::apply(window, bounds);
    if layout.maximized {
        maximize_hidden(window);
    }
    true
}

/// Maximize on the window's current monitor without showing it: `SW_MAXIMIZE` also shows
/// a window, so it is cloaked (never composited) until it is hidden again. winit sees the
/// `WM_SIZE` and keeps the window maximized when eframe shows it after the first frame.
fn maximize_hidden(window: HWND) {
    let cloak = |cloaked: bool| {
        let value = i32::from(cloaked);
        // SAFETY: `window` is a live window handle and `value` is the BOOL DWMWA_CLOAK expects.
        unsafe {
            DwmSetWindowAttribute(
                window,
                DWMWA_CLOAK as u32,
                (&raw const value).cast(),
                size_of::<i32>() as u32,
            )
        }
    };
    let cloaked = cloak(true) >= 0;
    // SAFETY: plain show-state changes of a live window owned by this thread.
    unsafe {
        ShowWindow(window, SW_MAXIMIZE);
        ShowWindow(window, SW_HIDE);
    }
    if cloaked {
        cloak(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_window_startup_layout_reads_placement_before_the_window_exists() {
        let primary = Monitor {
            area: Bounds::new(0, 0, 1920, 1080),
            work: Bounds::new(0, 0, 1920, 1032),
            scale: 1.,
            primary: true,
        };
        let side = Monitor {
            area: Bounds::new(-2560, 0, 2560, 1440),
            work: Bounds::new(-2560, 0, 2560, 1392),
            scale: 1.25,
            primary: false,
        };
        let monitors = [side, primary];
        // A created-but-hidden window at the OS default spot with a 16 x 8 pixel frame.
        let current = |size: egui::Vec2| {
            Some(Placement {
                bounds: Bounds::new(77, 55, size.x as i32 + 16, size.y as i32 + 8),
                scale: 1.,
            })
        };
        let centered = Some(Bounds::new(352, 112, 1216, 808));
        let temp = tempfile::tempdir().unwrap();
        let read = || MainLayout::read(temp.path().into(), Duration::from_secs(20));

        // Missing, corrupt and oversized settings: default size, centered on the primary.
        assert_eq!(read(), MainLayout::default());
        let path = temp.path().join("settings.json");
        for corrupt in [b"{ not json".to_vec(), vec![b' '; 70 * 1024]] {
            std::fs::write(&path, corrupt).unwrap();
            let layout = read();
            assert_eq!(layout, MainLayout::default());
            assert_eq!(layout.size, egui::vec2(1200., 800.));
            assert!(!layout.maximized);
            assert_eq!(layout.target(current, &monitors), centered);
        }
        std::fs::remove_file(&path).unwrap();

        // A saved rectangle on the side monitor comes back exactly, with its maximized state.
        let exact = Bounds::new(-2201, 97, 1801, 1213);
        let mut store = SettingsStore::new(temp.path().into());
        let mut settings = store.load().unwrap();
        super::super::update_layout(
            &mut settings,
            "MainWindow",
            [
                ("Width", serde_json::json!(1433)),
                ("Height", serde_json::json!(963)),
                ("Maximized", serde_json::json!(true)),
            ],
        );
        super::super::update_layout(
            &mut settings,
            "MainWindow",
            placement::fields(Placement { bounds: exact, scale: 1.25 }, Some(side.area)),
        );
        store.save(&settings).unwrap();
        let layout = read();
        assert_eq!(layout, MainLayout::from_settings(&store.load().unwrap()));
        assert_eq!(layout.size, egui::vec2(1433., 963.));
        assert!(layout.maximized);
        assert_eq!(layout.target(|_| None, &monitors), Some(exact));
        // Without a root window nothing moves; the post-load restore places it instead.
        assert!(!place_hidden(std::ptr::null_mut(), &layout));
    }
}
