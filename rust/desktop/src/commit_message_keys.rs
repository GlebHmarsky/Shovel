//! Keys an open commit-message popup (the recent-messages list, the suggestions or a
//! misspelled word's menu) takes
//! before anything else sees them: the subject's Enter-to-description, the description's
//! new line, Ctrl+Enter's Commit and the Commit window's Escape all run before the message
//! box is drawn, so the popup removes its keys from the window's input as the pass begins.
//! A popup claims its keys in each pass it is shown; the claim holds for the next pass of
//! that window only, so a popup that is no longer drawn takes nothing.
use eframe::egui;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Popup {
    /// The recent-messages list: Up, Down, Enter and Escape.
    Recent,
    /// The suggestions: also Tab.
    Suggestions,
    /// A misspelled word's right-click menu: Escape only.
    Spelling,
}

#[derive(Default)]
pub(super) struct Claims {
    /// Claims made in the pass being drawn, per window.
    drawing: HashMap<egui::ViewportId, (egui::Id, Popup)>,
    /// Claims of each window's last finished pass, honored by its next input.
    active: HashMap<egui::ViewportId, (egui::Id, Popup)>,
    /// The keys taken from each window's current pass.
    taken: HashMap<egui::ViewportId, (egui::Id, Popup, Vec<egui::Event>)>,
}

impl egui::Plugin for Claims {
    fn debug_name(&self) -> &'static str {
        "commit_message_keys"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let viewport = input.viewport_id;
        self.taken.remove(&viewport);
        let Some(&(owner, popup)) = self.active.get(&viewport) else {
            return;
        };
        let mut taken = Vec::new();
        input.events.retain(|event| {
            let claimed = claims(popup, event);
            if claimed {
                taken.push(event.clone());
            }
            !claimed
        });
        self.taken.insert(viewport, (owner, popup, taken));
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let viewport = ui.ctx().viewport_id();
        match self.drawing.remove(&viewport) {
            Some(claim) => self.active.insert(viewport, claim),
            None => self.active.remove(&viewport),
        };
    }
}

/// Whether an open `popup` takes `event`: presses and releases of its keys.
fn claims(popup: Popup, event: &egui::Event) -> bool {
    let egui::Event::Key { key, modifiers, .. } = event else {
        return false;
    };
    match key {
        egui::Key::Escape => modifiers.is_none(),
        _ if popup == Popup::Spelling => false,
        egui::Key::ArrowUp | egui::Key::ArrowDown => modifiers.is_none(),
        // Plain Enter chooses; Ctrl+Enter closes the popup instead of committing.
        egui::Key::Enter => !modifiers.alt,
        egui::Key::Tab => popup == Popup::Suggestions && modifiers.is_none(),
        _ => false,
    }
}

/// `popup` of the message box `owner` is shown in this pass: it takes its keys in the next.
pub(super) fn claim(ctx: &egui::Context, owner: egui::Id, popup: Popup) {
    let viewport = ctx.viewport_id();
    ctx.plugin_or_default::<Claims>().lock().drawing.insert(viewport, (owner, popup));
}

/// The keys `owner`'s popup took from this pass, and which popup took them.
pub(super) fn take(ctx: &egui::Context, owner: egui::Id) -> Option<(Popup, Vec<egui::Event>)> {
    let viewport = ctx.viewport_id();
    let handle = ctx.plugin_or_default::<Claims>();
    let mut claims = handle.lock();
    match claims.taken.get(&viewport) {
        Some((taken_by, _, _)) if *taken_by == owner => {
            claims.taken.remove(&viewport).map(|(_, popup, events)| (popup, events))
        }
        _ => None,
    }
}

/// Takes Ctrl+Space (which opens the suggestions) from this pass's input and whether it
/// was pressed. egui types no text for a key held with Ctrl; a space some keyboard layer
/// still sends alongside it is dropped too, so the field never gets one.
pub(super) fn take_summon(ctx: &egui::Context) -> bool {
    let summon = |event: &egui::Event| {
        matches!(event, egui::Event::Key { key: egui::Key::Space, modifiers, .. }
            if modifiers.ctrl && !modifiers.alt && !modifiers.shift)
    };
    ctx.input_mut(|input| {
        let pressed = input.events.iter().any(|event| summon(event) && matches!(event, egui::Event::Key { pressed: true, .. }));
        input.events.retain(|event| !summon(event) && !(pressed && matches!(event, egui::Event::Text(text) if text == " ")));
        pressed
    })
}

/// Whether `events` hold a press of `key` with `modifiers`.
pub(super) fn pressed(events: &[egui::Event], key: egui::Key, ctrl: bool) -> bool {
    events.iter().any(|event| matches!(event, egui::Event::Key { key: k, pressed: true, modifiers, .. }
        if *k == key && modifiers.ctrl == ctrl))
}

/// How many times `events` press `key`, held repeats included.
pub(super) fn presses(events: &[egui::Event], key: egui::Key) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, egui::Event::Key { key: k, pressed: true, .. } if *k == key))
        .count()
}

/// Where a popup `wanted` points tall opens for an anchor spanning `top` to `bottom` at
/// `left`: below it, or above it when only there it fits (or there is more room), and
/// the height it has there.
pub(super) fn place(ctx: &egui::Context, left: f32, top: f32, bottom: f32, wanted: f32) -> (egui::Align2, egui::Pos2, f32) {
    const GAP: f32 = 2.;
    let screen = ctx.content_rect();
    let below = screen.bottom() - bottom - 2. * GAP;
    let above = top - screen.top() - 2. * GAP;
    if wanted <= below || below >= above {
        (egui::Align2::LEFT_TOP, egui::pos2(left, bottom + GAP), below)
    } else {
        (egui::Align2::LEFT_BOTTOM, egui::pos2(left, top - GAP), above)
    }
}