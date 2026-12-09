//! Keep window drags and resizes of the main window off the GPU's clock.
//!
//! Windows moves and sizes a window in its own modal loop (WM_ENTERSIZEMOVE to
//! WM_EXITSIZEMOVE) and handles the next mouse step only after the window's messages
//! return. winit reports every position change as `Moved`, eframe answers each with a full
//! frame (update, tessellation, every open native window, AccessKit, and a vsync-paced
//! present), so the window followed the mouse only as fast as Shovel could paint.
//!
//! - **Pure move** (the size never changed since the loop began): nothing needs drawing, since
//!   the compositor moves the last presented frame. Paints are skipped until the loop ends;
//!   worker results are still applied by eframe's logic-only passes. One full frame follows.
//! - **Resize** (or a DPI change): every step paints at the new size, as before, but presents
//!   without waiting for vsync (`AutoNoVsync`) until the loop ends, then restores the normal
//!   present mode. Frames stay driven by mouse steps, never a free-running loop.
use eframe::{egui, egui_wgpu::SurfaceConfig, egui_wgpu::wgpu::PresentMode};
use std::cell::{Cell, RefCell};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::ValidateRect,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetWindowRect, SWP_NOSIZE, WINDOWPOS, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY,
            WM_PAINT, WM_WINDOWPOSCHANGED,
        },
    },
};

/// `SetWindowSubclass` id, distinct from the caption's and the frame probe's.
const SUBCLASS: usize = 0x5348_4d56;

/// One modal move or size loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Gesture {
    /// The window's outer size when the loop began.
    size: (i32, i32),
    /// The size or DPI changed: frames must be drawn for the rest of the loop.
    resized: bool,
}

thread_local! {
    static GESTURE: Cell<Option<Gesture>> = const { Cell::new(None) };
    static REPAINT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
    /// Paints skipped so far, read by `frame_probe`.
    static SKIPPED: Cell<u64> = const { Cell::new(0) };
    /// The present mode to restore after a resize, while the resize one is active.
    static NORMAL: Cell<Option<SurfaceConfig>> = const { Cell::new(None) };
}

/// Watch `window` (the root window) for move and size loops; repaint `ctx` after each.
pub fn install(window: HWND, ctx: &egui::Context) {
    if window.is_null() {
        return;
    }
    // No Rust pointers are retained by Windows. The subclass lives on the window thread.
    if unsafe { SetWindowSubclass(window, Some(subclass), SUBCLASS, 0) } != 0 {
        GESTURE.set(None);
        REPAINT.replace(Some(ctx.clone()));
    }
}

/// Paints skipped during pure moves since start-up.
pub fn skipped_paints() -> u64 {
    SKIPPED.get()
}

/// Call once per root frame: switches all surfaces to the resize present mode while a live
/// resize runs and back afterwards. Without wgpu (tests) it does nothing.
pub fn present(frame: &mut eframe::Frame) {
    let Some(current) = frame.wgpu_surface_config() else { return };
    let resizing = GESTURE.get().is_some_and(|gesture| gesture.resized);
    let mut normal = NORMAL.get();
    if let Some(config) = surface_for(resizing, current, &mut normal) {
        frame.set_wgpu_surface_config(config);
    }
    NORMAL.set(normal);
}

/// The surface configuration to switch to, if any. `normal` holds the configuration to
/// restore while the resize one is in use.
fn surface_for(resizing: bool, current: SurfaceConfig, normal: &mut Option<SurfaceConfig>) -> Option<SurfaceConfig> {
    match (resizing, *normal) {
        (true, None) => {
            *normal = Some(current);
            Some(SurfaceConfig { present_mode: PresentMode::AutoNoVsync, ..current })
        }
        (false, Some(restore)) => {
            *normal = None;
            Some(restore)
        }
        _ => None,
    }
}

fn outer_size(window: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    // SAFETY: GetWindowRect fills a caller-owned RECT for a window of this thread.
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return (0, 0);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

unsafe extern "system" fn subclass(window: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    match msg {
        WM_ENTERSIZEMOVE => GESTURE.set(Some(Gesture { size: outer_size(window), resized: false })),
        WM_WINDOWPOSCHANGED if l != 0 => {
            // SAFETY: WM_WINDOWPOSCHANGED carries a WINDOWPOS for the duration of the call.
            let position = unsafe { *(l as *const WINDOWPOS) };
            if let Some(mut gesture) = GESTURE.get()
                && position.flags & SWP_NOSIZE == 0
                && (position.cx, position.cy) != gesture.size
            {
                gesture.resized = true;
                GESTURE.set(Some(gesture));
            }
        }
        WM_DPICHANGED => {
            if let Some(gesture) = GESTURE.get() {
                GESTURE.set(Some(Gesture { resized: true, ..gesture }));
            }
        }
        WM_PAINT if GESTURE.get().is_some_and(|gesture| !gesture.resized) => {
            // The compositor already shows the last frame wherever the window goes. Validating
            // ends this WM_PAINT; the frame after the loop draws whatever changed meanwhile.
            unsafe { ValidateRect(window, std::ptr::null()) };
            SKIPPED.set(SKIPPED.get() + 1);
            return 0;
        }
        WM_EXITSIZEMOVE => {
            if GESTURE.take().is_some() {
                REPAINT.with_borrow(|ctx| {
                    if let Some(ctx) = ctx {
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                });
            }
        }
        WM_NCDESTROY => {
            GESTURE.set(None);
            REPAINT.replace(None);
            unsafe { RemoveWindowSubclass(window, Some(subclass), SUBCLASS) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(window, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindowVisible, RegisterClassW, SWP_NOACTIVATE,
        SWP_NOZORDER, SendMessageW, SetWindowPos, UnregisterClassW, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    thread_local! {
        /// WM_PAINT and position changes that reached the window procedure under the subclass,
        /// where winit and eframe would draw a frame.
        static REACHED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    unsafe extern "system" fn counting(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let (paints, positions) = REACHED.get();
        match msg {
            WM_PAINT => REACHED.set((paints + 1, positions)),
            WM_WINDOWPOSCHANGED => REACHED.set((paints, positions + 1)),
            _ => {}
        }
        unsafe { DefWindowProcW(window, msg, w, l) }
    }

    /// A hidden window on this thread drives the move loop's messages by hand: no window is
    /// shown, no pointer or desktop input is used.
    #[test]
    fn a_pure_move_draws_nothing_until_it_ends_and_a_resize_draws_every_step() {
        unsafe {
            let class: Vec<u16> = "ShovelWindowMoveTest".encode_utf16().chain([0]).collect();
            let wc = WNDCLASSW { lpszClassName: class.as_ptr(), lpfnWndProc: Some(counting), ..Default::default() };
            assert_ne!(RegisterClassW(&wc), 0);
            struct Owned(HWND, Vec<u16>);
            impl Drop for Owned {
                fn drop(&mut self) {
                    unsafe {
                        DestroyWindow(self.0);
                        UnregisterClassW(self.1.as_ptr(), std::ptr::null_mut());
                    }
                }
            }
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                900,
                620,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let _owned = Owned(window, class.clone());
            let ctx = egui::Context::default();
            let repaints = Arc::new(AtomicUsize::new(0));
            ctx.set_request_repaint_callback({
                let repaints = repaints.clone();
                move |_| {
                    repaints.fetch_add(1, Ordering::SeqCst);
                }
            });
            install(window, &ctx);
            let paint = || {
                SendMessageW(window, WM_PAINT, 0, 0);
            };
            let place = |x, y, width, height| {
                SetWindowPos(window, std::ptr::null_mut(), x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
            };
            let skipped = skipped_paints();

            // Outside a loop every paint reaches eframe.
            paint();
            assert_eq!(REACHED.get().0, 1);

            // A drag: winit still hears about each position, but no step paints.
            SendMessageW(window, WM_ENTERSIZEMOVE, 0, 0);
            let before = repaints.load(Ordering::SeqCst);
            for step in 1..=5 {
                place(100 + step * 7, 100 + step * 3, 900, 620);
                paint();
            }
            assert_eq!(REACHED.get(), (1, 5), "positions reach winit, paints do not");
            assert_eq!(skipped_paints() - skipped, 5);
            SendMessageW(window, WM_EXITSIZEMOVE, 0, 0);
            assert!(repaints.load(Ordering::SeqCst) > before, "one frame follows the drag");
            paint();
            assert_eq!(REACHED.get().0, 2, "paints reach eframe again after the loop");

            // A resize paints every step, presenting without vsync until it ends.
            SendMessageW(window, WM_ENTERSIZEMOVE, 0, 0);
            paint();
            assert_eq!(REACHED.get().0, 2, "nothing changed size yet");
            place(140, 120, 960, 660);
            paint();
            place(140, 120, 940, 660);
            paint();
            assert_eq!(REACHED.get().0, 4);
            assert!(GESTURE.get().is_some_and(|gesture| gesture.resized));
            SendMessageW(window, WM_EXITSIZEMOVE, 0, 0);
            assert_eq!(GESTURE.get(), None);
            paint();
            assert_eq!(REACHED.get().0, 5);
            assert_eq!(IsWindowVisible(window), 0);
        }
    }

    #[test]
    fn a_live_resize_presents_without_vsync_and_restores_the_present_mode_after() {
        let normal = SurfaceConfig { present_mode: PresentMode::AutoVsync, desired_maximum_frame_latency: Some(2) };
        let mut saved = None;
        assert_eq!(surface_for(false, normal, &mut saved), None, "no loop, no change");
        let resizing = surface_for(true, normal, &mut saved).expect("a resize switches");
        assert_eq!(resizing, SurfaceConfig { present_mode: PresentMode::AutoNoVsync, ..normal });
        assert_eq!(surface_for(true, resizing, &mut saved), None, "switched once per resize");
        assert_eq!(surface_for(false, resizing, &mut saved), Some(normal));
        assert_eq!(saved, None);
        assert_eq!(surface_for(false, normal, &mut saved), None, "idle frames stay untouched");
    }
}
