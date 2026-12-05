//! Suggestions while typing the commit message: the changed files' paths and names, and
//! identifiers from the changed lines of the diff on screen. Nothing runs Git for them:
//! they come from the snapshot and the diff already read, and follow every new snapshot
//! (stage, unstage, discard) and diff.
use super::*;
use std::sync::Mutex;

/// Characters typed before suggestions appear.
const MIN_TYPED: usize = 2;
/// Suggestions shown at once.
const SHOWN: usize = 8;
/// Identifiers taken from one diff, at most.
const IDENTIFIERS: usize = 4000;
/// The popup's widest row, in points.
const MAX_WIDTH: f32 = 420.;

/// Which field a caret is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Field {
    Subject,
    Description,
}

/// The focused field's caret, from the message box.
#[derive(Clone, Copy, Debug)]
pub(super) struct Caret {
    pub field: Field,
    /// The caret's character index; set only for a caret without a selection.
    pub index: usize,
    /// The bottom left of the caret on screen.
    pub at: egui::Pos2,
    /// The caret's top.
    pub top: f32,
}

/// A word that can be suggested, with its lowercase form for matching.
struct Word {
    text: String,
    lower: String,
}

/// The snapshot (by address) and the displayed diff (file, lines, added, removed).
type Source = (usize, Option<(Group, String)>, usize, u32, u32);

#[derive(Default)]
struct Inner {
    /// What the words were built from: the snapshot and the diff.
    source: Option<Source>,
    words: Vec<Word>,
    /// The words in lowercase, with each path's folder names and each file name's stem:
    /// spell check never flags them.
    known: Arc<std::collections::HashSet<String>>,
    selected: usize,
    /// The word whose suggestions Escape closed: (field, start, typed).
    dismissed: Option<(Field, usize, String)>,
    /// The suggestions shown in the last pass, to keep the selection on the same word.
    shown: Vec<String>,
}

#[derive(Clone, Default)]
pub(super) struct Suggestions(Arc<Mutex<Inner>>);

/// A character of a path or an identifier.
fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\')
}

/// Common keywords that are not worth suggesting.
const KEYWORDS: &[&str] = &[
    "and", "break", "case", "catch", "class", "const", "continue", "def", "default", "else", "enum", "false", "final",
    "for", "from", "function", "impl", "import", "let", "match", "mod", "mut", "new", "null", "pub", "public",
    "return", "self", "static", "struct", "super", "switch", "this", "throw", "true", "try", "type", "use", "var",
    "void", "where", "while", "with",
];

/// The identifiers in `line`: a letter or underscore, then letters, digits and underscores.
fn identifiers(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| {
            word.chars().count() >= 3
                && word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && !KEYWORDS.contains(word)
        })
}

/// The words of the changed files in `context` and of the changed lines of `diff`.
fn collect(context: Option<&Context>, diff: Option<&shovel_core::diff::FileDiff>) -> Vec<Word> {
    let mut words = std::collections::BTreeSet::new();
    if let Some(context) = context {
        for entry in &context.entries {
            if entry.group == Group::Ignored {
                continue;
            }
            let path = entry.path.trim_end_matches('/');
            words.insert(path.to_owned());
            if let Some((_, name)) = path.rsplit_once('/') {
                words.insert(name.to_owned());
            }
        }
    }
    if let Some(diff) = diff {
        let changed = diff.lines.iter().filter(|line| {
            matches!(line.kind, shovel_core::diff::LineKind::Added | shovel_core::diff::LineKind::Removed)
        });
        let mut taken = 0;
        'lines: for line in changed {
            for word in identifiers(&line.text) {
                words.insert(word.to_owned());
                taken += 1;
                if taken >= IDENTIFIERS {
                    break 'lines;
                }
            }
        }
    }
    words.into_iter().map(|text| Word { lower: text.to_lowercase(), text }).collect()
}

/// `words` in lowercase, with every path segment and file name stem (`beacon` of
/// `src/beacon.rs`).
fn known(words: &[Word]) -> std::collections::HashSet<String> {
    let mut known = std::collections::HashSet::new();
    for word in words {
        for segment in word.lower.split(['/', '\\']) {
            known.insert(segment.split('.').next().unwrap_or(segment).to_owned());
            known.insert(segment.to_owned());
        }
        known.insert(word.lower.clone());
    }
    known
}

/// The words matching `typed`: those starting with it first, then those containing it,
/// shorter ones first. A word equal to what is typed is left out.
fn matching(words: &[Word], typed: &str) -> Vec<String> {
    let typed = typed.to_lowercase();
    let mut found: Vec<(bool, usize, &str)> = words
        .iter()
        .filter(|word| word.lower != typed)
        .filter_map(|word| {
            if word.lower.starts_with(&typed) {
                Some((false, word.text.len(), word.text.as_str()))
            } else if word.lower.contains(&typed) {
                Some((true, word.text.len(), word.text.as_str()))
            } else {
                None
            }
        })
        .collect();
    found.sort();
    found.into_iter().take(SHOWN).map(|(_, _, text)| text.to_owned()).collect()
}

impl Editor {
    fn suggestions(&self, ctx: &egui::Context) -> Suggestions {
        let id = egui::Id::unique(("commit_message_suggestions", &self.path));
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Suggestions>(id).clone())
    }

    /// Builds the words again when the snapshot or the diff on screen changed.
    fn refresh_words(&self, inner: &mut Inner) {
        let source = (
            self.context.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize),
            self.displayed_file.clone(),
            self.diff.as_ref().map_or(0, |d| d.lines.len()),
            self.diff.as_ref().map_or(0, |d| d.added),
            self.diff.as_ref().map_or(0, |d| d.removed),
        );
        if inner.source.as_ref() != Some(&source) {
            inner.words = collect(self.context.as_deref(), self.diff.as_ref());
            inner.known = Arc::new(known(&inner.words));
            inner.source = Some(source);
        }
    }

    /// The changed files' paths, names and folders and the diff's identifiers, in
    /// lowercase: the words spell check never flags.
    pub(super) fn known_words(&self, ctx: &egui::Context) -> Arc<std::collections::HashSet<String>> {
        let state = self.suggestions(ctx);
        let mut inner = state.0.lock().unwrap();
        self.refresh_words(&mut inner);
        inner.known.clone()
    }

    /// Shows the suggestions for the word before `caret`, takes `keys` (Up, Down, Tab or
    /// Enter to insert, Escape to close) and inserts a chosen one.
    pub(super) fn suggest(
        &mut self,
        ui: &egui::Ui,
        owner: egui::Id,
        caret: Option<Caret>,
        keys: &[egui::Event],
        ids: (egui::Id, egui::Id),
    ) {
        let ctx = ui.ctx().clone();
        let state = self.suggestions(&ctx);
        let mut inner = state.0.lock().unwrap();
        let Some(caret) = caret else {
            inner.shown.clear();
            return;
        };
        let value = match caret.field {
            Field::Subject => &self.draft.subject,
            Field::Description => &self.draft.description,
        };
        let chars: Vec<char> = value.chars().collect();
        if caret.index > chars.len() || chars.get(caret.index).is_some_and(|&c| word_char(c)) {
            inner.shown.clear();
            return;
        }
        let start = chars[..caret.index].iter().rposition(|&c| !word_char(c)).map_or(0, |i| i + 1);
        let typed: String = chars[start..caret.index].iter().collect();
        if typed.chars().count() < MIN_TYPED
            || inner.dismissed.as_ref().is_some_and(|d| *d == (caret.field, start, typed.clone()))
        {
            inner.shown.clear();
            return;
        }
        inner.dismissed = None;
        self.refresh_words(&mut inner);
        let shown = matching(&inner.words, &typed);
        if shown.is_empty() {
            inner.shown.clear();
            return;
        }
        if shown != inner.shown {
            inner.selected = 0;
            inner.shown = shown.clone();
        }
        for _ in 0..keys::presses(keys, egui::Key::ArrowDown) {
            inner.selected = (inner.selected + 1) % shown.len();
        }
        for _ in 0..keys::presses(keys, egui::Key::ArrowUp) {
            inner.selected = (inner.selected + shown.len() - 1) % shown.len();
        }
        let dismiss = keys::pressed(keys, egui::Key::Escape, false) || keys::pressed(keys, egui::Key::Enter, true);
        let mut chosen = (keys::pressed(keys, egui::Key::Tab, false) || keys::pressed(keys, egui::Key::Enter, false))
            .then(|| shown[inner.selected].clone());
        if dismiss {
            inner.dismissed = Some((caret.field, start, typed));
            inner.shown.clear();
            return;
        }
        if chosen.is_none() {
            let palette = crate::workspace_style::Palette::current(ui);
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let row = ui.text_style_height(&egui::TextStyle::Monospace) + 6.;
            let wanted = shown.len() as f32 * row + 2. * ui.spacing().menu_margin.sum().y;
            let (pivot, at, _) = keys::place(&ctx, caret.at.x, caret.top, caret.at.y, wanted);
            egui::Area::new(owner.with("suggestions"))
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(at)
                .show(&ctx, |ui| {
                    egui::Frame::menu(ui.style()).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        let galleys: Vec<_> = shown
                            .iter()
                            .map(|word| {
                                let mut job = egui::text::LayoutJob::simple_singleline(word.clone(), font.clone(), egui::Color32::PLACEHOLDER);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(MAX_WIDTH);
                                ui.fonts_mut(|fonts| fonts.layout_job(job))
                            })
                            .collect();
                        let width = galleys.iter().map(|g| g.size().x).fold(120., f32::max) + 16.;
                        for (index, galley) in galleys.into_iter().enumerate() {
                            let (rect, response) = ui.allocate_exact_size(egui::vec2(width, row), egui::Sense::click());
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::Button, true, index == inner.selected, &shown[index])
                            });
                            if response.hovered() && ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO) {
                                inner.selected = index;
                            }
                            let color = if index == inner.selected {
                                ui.painter().rect_filled(rect, crate::workspace_style::radius::SMALL, palette.row_hover);
                                palette.row_hover_text(palette.text)
                            } else {
                                palette.text
                            };
                            let pos = egui::pos2(rect.left() + 8., rect.center().y - galley.size().y / 2.);
                            ui.painter().galley(pos, galley, color);
                            if response.clicked() {
                                chosen = Some(shown[index].clone());
                            }
                        }
                    });
                });
        }
        let Some(word) = chosen else {
            keys::claim(&ctx, owner, keys::Popup::Suggestions);
            return;
        };
        inner.shown.clear();
        drop(inner);
        let value = match caret.field {
            Field::Subject => &mut self.draft.subject,
            Field::Description => &mut self.draft.description,
        };
        let mut chars: Vec<char> = value.chars().collect();
        chars.splice(start..caret.index, word.chars());
        *value = chars.into_iter().collect();
        let (subject, description) = ids;
        let id = if caret.field == Field::Subject { subject } else { description };
        place_caret(&ctx, id, start + word.chars().count());
        self.edited();
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_starting_with_the_typed_text_come_before_words_containing_it() {
        let words: Vec<Word> = ["src/beacon.rs", "beacon.rs", "Beacon", "rebeacon", "other"]
            .map(|text| Word { lower: text.to_lowercase(), text: text.into() })
            .into();
        assert_eq!(matching(&words, "beac"), ["Beacon", "beacon.rs", "rebeacon", "src/beacon.rs"]);
        assert_eq!(identifiers("let pulse_rate = beacon.pulse(2);").collect::<Vec<_>>(), ["pulse_rate", "beacon", "pulse"]);
    }
}
