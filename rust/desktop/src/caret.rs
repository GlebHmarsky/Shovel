//! The text caret blinks at Windows' rate and, as Windows' own carets do, holds still once
//! nothing was typed or clicked for Windows' caret timeout (5 s by default). egui paints a
//! whole frame for every blink, so a focused field left alone kept an idle window painting
//! twice a second; a still caret lets it paint nothing.
use eframe::egui;
use std::{cell::Cell, time::Duration};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCaretBlinkTime, SPI_GETCARETTIMEOUT, SystemParametersInfoW};

/// Windows' caret settings: the blink half-period (`None`: blinking is off in Settings) and
/// how long the caret blinks after the last input.
#[derive(Clone, Copy, Debug, PartialEq)]
struct System {
    half: Option<Duration>,
    timeout: Duration,
}

const DEFAULT_HALF: Duration = Duration::from_millis(530);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

impl System {
    fn read() -> Self {
        // SAFETY: both calls only read system settings into a caller-owned integer.
        let blink = unsafe { GetCaretBlinkTime() };
        let mut timeout = 0u32;
        let read = unsafe { SystemParametersInfoW(SPI_GETCARETTIMEOUT, 0, (&raw mut timeout).cast(), 0) } != 0;
        Self::from(blink, read.then_some(timeout))
    }
    /// `blink` from `GetCaretBlinkTime` (0 on failure, `INFINITE` when off) and the caret
    /// timeout in milliseconds, when Windows gave one.
    fn from(blink: u32, timeout: Option<u32>) -> Self {
        let half = match blink {
            u32::MAX => None,
            0 => Some(DEFAULT_HALF),
            ms => Some(Duration::from_millis(ms.into())),
        };
        let timeout = timeout.filter(|ms| *ms > 0).map_or(DEFAULT_TIMEOUT, |ms| Duration::from_millis(ms.into()));
        Self { half, timeout }
    }
}

thread_local! {
    static SYSTEM: Cell<Option<System>> = const { Cell::new(None) };
    /// Input time (seconds) of the last key, click, scroll or focus change.
    static LAST_INPUT: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Whether this frame's input should wake the caret: anything but the pointer moving.
fn wakes(event: &egui::Event) -> bool {
    !matches!(
        event,
        egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_) | egui::Event::PointerGone | egui::Event::WindowFocused(false)
    )
}

/// Call at the top of every root frame, after any theme change, with `system_changed` when
/// Windows reported a settings change. Sets whether carets blink in this frame and later ones.
pub(crate) fn settle(ui: &mut egui::Ui, system_changed: bool) {
    let ctx = ui.ctx().clone();
    if system_changed || SYSTEM.get().is_none() {
        SYSTEM.set(Some(if cfg!(test) { System::from(0, None) } else { System::read() }));
    }
    let system = SYSTEM.get().unwrap_or(System::from(0, None));
    let (now, woke) = ctx.input(|input| (input.time, input.raw.events.iter().any(wakes)));
    let last = match LAST_INPUT.get() {
        Some(last) if !woke => last,
        _ => now,
    };
    LAST_INPUT.set(Some(last));
    let blink = system.half.filter(|_| now - last < system.timeout.as_secs_f64());
    let wanted = |cursor: &mut egui::style::TextCursorStyle| {
        cursor.blink = blink.is_some();
        if let Some(half) = blink {
            cursor.on_duration = half.as_secs_f32();
            cursor.off_duration = half.as_secs_f32();
        }
    };
    let current = ctx.global_style().visuals.text_cursor.clone();
    let mut next = current.clone();
    wanted(&mut next);
    if next != current {
        ctx.all_styles_mut(|style| wanted(&mut style.visuals.text_cursor));
        // A caret that starts blinking again needs the frame that hides it.
        if next.blink {
            ctx.request_repaint();
        }
    }
    wanted(&mut ui.visuals_mut().text_cursor);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_caret_settings_and_their_fallbacks() {
        let ms = Duration::from_millis;
        assert_eq!(System::from(530, Some(5000)), System { half: Some(ms(530)), timeout: ms(5000) });
        assert_eq!(System::from(u32::MAX, Some(5000)).half, None, "blinking off in Settings");
        assert_eq!(System::from(0, None), System { half: Some(DEFAULT_HALF), timeout: DEFAULT_TIMEOUT });
        assert_eq!(System::from(400, Some(0)).timeout, DEFAULT_TIMEOUT);
    }

    /// The delay before the next frame egui asks for after one frame at `time` with a focused
    /// field; `Duration::MAX` when it asks for none.
    fn frame(ctx: &egui::Context, text: &mut String, time: f64, events: Vec<egui::Event>) -> Duration {
        let id = egui::Id::unique("field");
        let input = egui::RawInput { time: Some(time), focused: true, events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            settle(ui, false);
            ui.add(egui::TextEdit::singleline(text).id(id));
            ui.memory_mut(|memory| memory.request_focus(id));
        });
        output.textures_delta.clear();
        let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        output.drop_without_applying_deltas();
        delay
    }

    #[test]
    fn a_focused_field_blinks_after_input_then_holds_still() {
        let ctx = egui::Context::default();
        let mut text = String::from("message");
        let key = egui::Event::Key {
            key: egui::Key::ArrowLeft,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut text, 0., vec![]);
        frame(&ctx, &mut text, 0.1, vec![]);
        assert!(frame(&ctx, &mut text, 0.2, vec![key.clone()]) <= DEFAULT_HALF, "blinks after a key");
        assert!(frame(&ctx, &mut text, 4.9, vec![]) <= DEFAULT_HALF, "still blinking");
        // Moving the pointer does not count as input: egui repaints for it once more, then
        // the caret holds still once its five seconds are up.
        assert!(frame(&ctx, &mut text, 4.95, vec![egui::Event::PointerMoved(egui::pos2(5., 5.))]) <= DEFAULT_HALF);
        frame(&ctx, &mut text, 5.1, vec![]);
        assert_eq!(frame(&ctx, &mut text, 5.3, vec![]), Duration::MAX, "a still caret asks for no frame");
        assert_eq!(frame(&ctx, &mut text, 60., vec![]), Duration::MAX);
        assert!(frame(&ctx, &mut text, 61., vec![key]) <= DEFAULT_HALF, "typing wakes it");
    }
}
