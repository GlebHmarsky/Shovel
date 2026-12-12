//! Extend only the root window's client area into the native caption.
//! Windows still owns the resize frame, drag, system menu and maximize behavior.
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
thread_local! {static REGION:Cell<Option<[i32;4]>>=const{Cell::new(None)};static ACTIVE:Cell<bool>=const{Cell::new(false)};}
thread_local! {
    static TOP_RESIZE: Cell<i32> = const { Cell::new(0) };
    static SYSTEM_CHANGED: Cell<bool> = const { Cell::new(false) };
    static REPAINT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
    static MODAL: Cell<bool> = const { Cell::new(false) };
    static ROOT: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}
pub fn root() -> HWND {
    ROOT.get()
}
pub fn set_modal(blocking: bool) {
    MODAL.set(blocking);
}
pub fn take_system_change() -> bool {
    SYSTEM_CHANGED.replace(false)
}
pub fn install(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    attach(raw.hwnd.get() as HWND);
    if ACTIVE.get() {
        REPAINT.replace(Some(cc.egui_ctx.clone()));
    }
}
fn attach(hwnd: HWND) {
    // No Rust pointers are retained by Windows. The subclass lives on the window thread.
    unsafe {
        if SetWindowSubclass(hwnd, Some(proc), 1, 0) != 0 {
            ACTIVE.set(true);
            ROOT.set(hwnd);
            MODAL.set(false);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
}
unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // WM_NCCALCSIZE supplies either a RECT or NCCALCSIZE_PARAMS whose first member is a RECT.
    unsafe {
        if matches!(
            msg,
            WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_TIMECHANGE
        ) {
            SYSTEM_CHANGED.set(true);
            REPAINT.with_borrow(|context| {
                if let Some(ctx) = context {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            });
        }
        if msg == WM_NCCALCSIZE && l != 0 {
            let r = l as *mut RECT;
            let old = *r;
            DefSubclassProc(hwnd, msg, w, l);
            let resize = ((*r).left - old.left).max(0);
            let maximized = IsZoomed(hwnd) != 0;
            TOP_RESIZE.set(if maximized { 0 } else { resize });
            (*r).top = if maximized { old.top + resize } else { old.top };
            return 0;
        }
        if msg == WM_NCDESTROY {
            ACTIVE.set(false);
            ROOT.set(std::ptr::null_mut());
            REGION.set(None);
            TOP_RESIZE.set(0);
            SYSTEM_CHANGED.set(false);
            MODAL.set(false);
            REPAINT.replace(None);
            RemoveWindowSubclass(hwnd, Some(proc), 1);
        }
        let hit = DefSubclassProc(hwnd, msg, w, l);
        if MODAL.get() && msg == WM_NCHITTEST && hit != HTNOWHERE as isize {
            return HTCLIENT as isize;
        }
        if msg == WM_NCHITTEST
            && matches!(
                hit as u32,
                HTCLIENT | HTCAPTION | HTMAXBUTTON | HTMINBUTTON | HTCLOSE | HTSYSMENU
            )
        {
            let mut point = POINT {
                x: l as i16 as i32,
                y: (l >> 16) as i16 as i32,
            };
            if ScreenToClient(hwnd, &mut point) != 0 {
                if (0..TOP_RESIZE.get()).contains(&point.y) {
                    return HTTOP as isize;
                }
                if REGION.get().is_some_and(|[x, y, r, b]| {
                    point.x >= x && point.x < r && point.y >= y && point.y < b
                }) {
                    return HTCAPTION as isize;
                }
            }
            return HTCLIENT as isize;
        }
        hit
    }
}
/// The client rectangle, in physical pixels, that Windows treats as the caption (window drag).
#[cfg(test)]
pub fn drag_region() -> Option<[i32; 4]> {
    REGION.get()
}
/// The caption buttons after the menu bar, with `title` (the workspace name, when Settings
/// asks for it) centered in the drag strip before them.
pub fn controls(ui: &mut egui::Ui, title: Option<&str>) {
    if !ACTIVE.get() && !cfg!(test) {
        return;
    }
    let ctx = ui.ctx().clone();
    let height = 24.;
    let w = (ui.available_width() - 3. * 44. - 3. * ui.spacing().item_spacing.x).max(0.);
    let (drag, _) = ui.allocate_exact_size(egui::vec2(w, height), egui::Sense::hover());
    if let Some(title) = title {
        let color = crate::workspace_style::Palette::current(ui).muted;
        let font = egui::FontId::proportional(crate::workspace_style::type_scale::BODY);
        let galley = ui.painter().layout_no_wrap(title.to_owned(), font, color);
        // Centered in the window where the strip allows, else at the strip's own center.
        let x = ui.ctx().content_rect().center().x.clamp(
            drag.left() + galley.size().x / 2.,
            (drag.right() - galley.size().x / 2.).max(drag.left() + galley.size().x / 2.),
        );
        let pos = egui::pos2(x - galley.size().x / 2., drag.center().y - galley.size().y / 2.);
        ui.painter().with_clip_rect(drag).galley(pos, galley, color);
    }
    let scale = ctx.pixels_per_point();
    // While a menu (or any popup) is open, the strip is client area: Windows would otherwise
    // take a press there for a window drag, egui would never see it, and the menu stayed open.
    // The menu bar's menus are shown before this, so their state is current.
    let popup_open = egui::Popup::is_any_open(&ctx);
    REGION.set((ui.is_enabled() && !popup_open).then(|| {
        [drag.left(), drag.top(), drag.right(), drag.bottom()].map(|x| (x * scale).round() as i32)
    }));
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    for (i, key) in ["WindowMinimize", "WindowMaximizeRestore", "WindowClose"]
        .iter()
        .enumerate()
    {
        let label = crate::strings::text(key);
        let r = ui
            .add_sized(
                [44., height],
                egui::Button::new("").frame_when_inactive(false),
            )
            .on_hover_text(&label);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        use crate::workspace_style::icon;
        let (glyph, size) = match i {
            0 => (icon::MINUS, 14.),
            1 if max => (icon::COPY, 14.),
            1 => (icon::SQUARE, 14.),
            _ => (icon::X, 16.),
        };
        let color = ui.style().interact(&r).fg_stroke.color;
        crate::workspace_style::paint_icon(ui, r.rect.center(), glyph, size, color);
        if r.clicked() {
            ctx.send_viewport_cmd(match i {
                0 => egui::ViewportCommand::Minimized(true),
                1 => egui::ViewportCommand::Maximized(!max),
                _ => egui::ViewportCommand::Close,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    #[test]
    fn hidden_window_extends_client_area_and_separates_drag_from_buttons() {
        // An invisible test window on this thread. No app launch, focus, pointer or desktop input.
        unsafe {
            let class: Vec<_> = "ShovelRustCaptionTest".encode_utf16().chain([0]).collect();
            let wc = WNDCLASSW {
                lpszClassName: class.as_ptr(),
                lpfnWndProc: Some(DefWindowProcW),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            struct Registered(Vec<u16>);
            impl Drop for Registered {
                fn drop(&mut self) {
                    unsafe {
                        UnregisterClassW(self.0.as_ptr(), std::ptr::null_mut());
                    }
                }
            }
            let _registered = Registered(class.clone());
            let hwnd = CreateWindowExW(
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
            assert!(!hwnd.is_null());
            struct Owner(HWND);
            impl Drop for Owner {
                fn drop(&mut self) {
                    unsafe {
                        DestroyWindow(self.0);
                    }
                }
            }
            let _owner = Owner(hwnd);
            let mut before = RECT::default();
            GetClientRect(hwnd, &mut before);
            attach(hwnd);
            take_system_change();
            for message in [
                WM_SETTINGCHANGE,
                WM_SYSCOLORCHANGE,
                WM_THEMECHANGED,
                WM_TIMECHANGE,
            ] {
                SendMessageW(hwnd, message, 0, 0);
                assert!(take_system_change());
                assert!(!take_system_change());
            }
            let mut after = RECT::default();
            GetClientRect(hwnd, &mut after);
            assert!(after.bottom > before.bottom && after.right == before.right);
            let mut origin = POINT { x: 0, y: 0 };
            assert_ne!(ClientToScreen(hwnd, &mut origin), 0);
            let mut window = RECT::default();
            assert_ne!(GetWindowRect(hwnd, &mut window), 0);
            assert_eq!(origin.y, window.top);
            REGION.set(Some([240, 0, 700, 24]));
            for (x, y, expected) in [
                (350, 1, HTTOP),
                (350, 16, HTCAPTION),
                (40, 16, HTCLIENT),
                (800, 16, HTCLIENT),
            ] {
                let mut pos = POINT { x, y };
                assert_ne!(ClientToScreen(hwnd, &mut pos), 0);
                let packed = ((pos.y as u16 as usize) << 16) | (pos.x as u16 as usize);
                assert_eq!(
                    SendMessageW(hwnd, WM_NCHITTEST, 0, packed as isize),
                    expected as isize
                );
            }
            assert_eq!(IsWindowVisible(hwnd), 0);
        }
    }
}
