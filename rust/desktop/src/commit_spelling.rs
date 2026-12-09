//! Spell check of the commit message with Windows' own spell checker, in English
//! ("en-US", else any installed "en-*"; with none, spell check is quietly off).
//!
//! One worker thread per app owns the COM objects and checks a field's text once typing
//! pauses ([`DEBOUNCE`]); a newer text of the same field replaces a waiting one, and a
//! result is drawn only while the field still holds the text it was made for. Misspelled
//! words get a red wavy underline; a right click on one lists up to five suggestions and
//! "Add to dictionary", which keeps the word in Shovel's own list (next to the drafts,
//! shared by every repository). Never flagged: the changed files' names and paths and the
//! diff's identifiers (the autocomplete words), the user's words, text in `backticks`,
//! URLs and e-mail addresses, paths and dotted names, words with digits or underscores,
//! ALL-CAPS words and camelCase or PascalCase identifiers.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{Mutex, Weak, mpsc},
    time::{Duration, Instant},
};

/// How long typing pauses before a field is checked.
const DEBOUNCE: Duration = Duration::from_millis(250);
/// Suggestions listed for a word.
const SUGGESTIONS: usize = 5;
/// Words the worker remembers the verdict of.
const CACHE: usize = 5000;
/// Misspellings reported for one text, at most.
const FLAGGED: usize = 400;

/// A spell checker for one language. Lives on the worker thread only.
pub(super) trait Checker {
    /// Whether `word` is spelled right.
    fn correct(&mut self, word: &str) -> bool;
    /// Replacements for `word`, best first.
    fn suggest(&mut self, word: &str) -> Vec<String>;
}

/// Opens a checker on the worker thread; `None` turns spell check off.
type Factory = Arc<dyn Fn() -> Option<Box<dyn Checker>> + Send + Sync>;

/// A field of one message box.
type Key = (egui::Id, suggest::Field);

/// The window a field is in, repainted when its check is done: nothing polls for results.
type Wake = (egui::Context, egui::ViewportId);

/// A field's text to check, and whom to wake with the result.
type Request = (Key, String, Wake);

/// A misspelled word: its characters in the text, the word and its suggestions.
#[derive(Clone, Debug)]
struct Miss {
    range: Range<usize>,
    word: String,
    suggestions: Vec<String>,
}

/// One field's text: as typed, as sent to the worker, and as checked.
struct Slot {
    typed: String,
    changed: Instant,
    sent: Option<String>,
    checked: Option<(String, Arc<Vec<Miss>>)>,
}

/// The right-click menu of a misspelled word.
#[derive(Clone)]
struct Target {
    key: Key,
    miss: Miss,
}

#[derive(Default)]
struct State {
    sender: Option<mpsc::Sender<Request>>,
    /// No English spell checker: nothing is checked.
    unavailable: bool,
    fields: HashMap<Key, Slot>,
    /// The user's words, in lowercase.
    words: HashSet<String>,
    words_read: bool,
    save_error: Option<String>,
    menu: Option<Target>,
    /// The underlined words of the last pass and where they are.
    painted: Vec<(String, egui::Rect)>,
    /// The last pass had a result for every field's text.
    complete: bool,
}

/// The app's spell checker, kept in egui memory.
#[derive(Clone)]
struct Speller {
    shared: Arc<Mutex<State>>,
    factory: Factory,
}

fn speller_id() -> egui::Id {
    egui::Id::unique("commit_message_speller")
}

fn speller(ctx: &egui::Context) -> Speller {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_insert_with(speller_id(), || Speller {
            shared: Arc::default(),
            factory: Arc::new(default_checker),
        })
        .clone()
    })
}

/// Windows' English checker; tests use none unless they install a word list.
#[cfg(not(test))]
fn default_checker() -> Option<Box<dyn Checker>> {
    system::open().map(|checker| Box::new(checker) as Box<dyn Checker>)
}
#[cfg(test)]
fn default_checker() -> Option<Box<dyn Checker>> {
    None
}

/// The words of `text` worth checking, with their character ranges. See the module notes
/// for what is left out.
fn candidates(text: &str) -> Vec<(Range<usize>, String)> {
    let chars: Vec<char> = text.chars().collect();
    // Text between backticks, per line; an unclosed one runs to the line's end.
    let mut code = vec![false; chars.len()];
    let mut open = None;
    for (index, &c) in chars.iter().enumerate() {
        if c == '\n' {
            if let Some(start) = open.take() {
                code[start..index].fill(true);
            }
        } else if c == '`' {
            match open.take() {
                Some(start) => code[start..=index].fill(true),
                None => open = Some(index),
            }
        }
    }
    if let Some(start) = open {
        code[start..].fill(true);
    }
    let mut found = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index].is_whitespace() || code[index] {
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && !chars[index].is_whitespace() && !code[index] {
            index += 1;
        }
        let chunk: String = chars[start..index].iter().collect();
        let lower = chunk.to_lowercase();
        if lower.contains("://") || lower.starts_with("www.") || chunk.contains('@') {
            continue;
        }
        // Without the punctuation around it: "(word)," is "word".
        let Some(first) = chars[start..index].iter().position(|c| c.is_alphanumeric()) else {
            continue;
        };
        let last = chars[start..index].iter().rposition(|c| c.is_alphanumeric()).unwrap();
        let core = start + first..start + last + 1;
        // Paths, dotted names, calls and the like are code, not words.
        if chars[core.clone()].iter().any(|&c| !(c.is_alphanumeric() || matches!(c, '\'' | '’' | '-'))) {
            continue;
        }
        let mut part = core.start;
        for end in (core.start..=core.end).filter(|&i| i == core.end || chars[i] == '-') {
            let range = trim_apostrophes(&chars, part..end);
            part = end + 1;
            if worth_checking(&chars[range.clone()]) {
                found.push((range.clone(), chars[range].iter().collect()));
            }
        }
    }
    found
}

fn trim_apostrophes(chars: &[char], mut range: Range<usize>) -> Range<usize> {
    let apostrophe = |c: char| matches!(c, '\'' | '’');
    while range.start < range.end && apostrophe(chars[range.start]) {
        range.start += 1;
    }
    while range.end > range.start && apostrophe(chars[range.end - 1]) {
        range.end -= 1;
    }
    range
}

/// Two letters or more, no digits or underscores, not ALL-CAPS and no capital after the
/// first letter (camelCase, PascalCase).
fn worth_checking(word: &[char]) -> bool {
    word.iter().filter(|c| c.is_alphabetic()).count() >= 2
        && word.iter().all(|&c| c.is_alphabetic() || matches!(c, '\'' | '’'))
        && !word[1..].iter().any(|c| c.is_uppercase())
}

/// The misspelled words of `text`.
fn check(checker: &mut dyn Checker, cache: &mut HashMap<String, Option<Vec<String>>>, text: &str) -> Vec<Miss> {
    let mut misses = Vec::new();
    for (range, word) in candidates(text) {
        if misses.len() >= FLAGGED {
            break;
        }
        if cache.len() >= CACHE && !cache.contains_key(&word) {
            cache.clear();
        }
        let verdict = cache.entry(word.clone()).or_insert_with(|| {
            (!checker.correct(&word)).then(|| {
                let mut suggestions = checker.suggest(&word);
                suggestions.retain(|s| !s.is_empty() && *s != word);
                suggestions.truncate(SUGGESTIONS);
                suggestions
            })
        });
        if let Some(suggestions) = verdict {
            misses.push(Miss { range, word, suggestions: suggestions.clone() });
        }
    }
    misses
}

/// The worker: opens the checker, then checks the newest text of each field it is sent.
fn work(factory: Factory, shared: Weak<Mutex<State>>, requests: mpsc::Receiver<Request>) {
    let Some(mut checker) = factory() else {
        if let Some(shared) = shared.upgrade() {
            shared.lock().unwrap().unavailable = true;
        }
        return;
    };
    let mut cache = HashMap::new();
    while let Ok(first) = requests.recv() {
        let mut newest = HashMap::new();
        for (key, text, wake) in std::iter::once(first).chain(requests.try_iter()) {
            newest.insert(key, (text, wake));
        }
        for (key, (text, (ctx, viewport))) in newest {
            let current = |shared: &Mutex<State>| {
                shared.lock().unwrap().fields.get(&key).and_then(|slot| slot.sent.as_ref()) == Some(&text)
            };
            // A text the field no longer holds is not checked.
            if !shared.upgrade().is_some_and(|shared| current(&shared)) {
                continue;
            }
            let misses = Arc::new(check(checker.as_mut(), &mut cache, &text));
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let mut state = shared.lock().unwrap();
            if let Some(slot) = state.fields.get_mut(&key).filter(|slot| slot.sent.as_ref() == Some(&text)) {
                slot.checked = Some((text, misses));
                drop(state);
                ctx.request_repaint_of(viewport);
            }
        }
    }
}

impl State {
    fn send(&mut self, speller: &Speller, key: Key, text: String, wake: Wake) {
        if self.sender.is_none() {
            let (sender, requests) = mpsc::channel();
            let (factory, shared) = (speller.factory.clone(), Arc::downgrade(&speller.shared));
            let started = std::thread::Builder::new()
                .name("spell-check".into())
                .spawn(move || work(factory, shared, requests));
            if started.is_err() {
                self.unavailable = true;
                return;
            }
            self.sender = Some(sender);
        }
        if self.sender.as_ref().is_some_and(|sender| sender.send((key, text, wake)).is_err()) {
            self.unavailable = true;
        }
    }
}

/// A field as the message box drew it.
pub(super) struct Shown {
    pub field: suggest::Field,
    pub id: egui::Id,
    pub galley: Arc<egui::Galley>,
    pub pos: egui::Pos2,
    /// Where its text is visible.
    pub clip: egui::Rect,
    pub response: egui::Response,
}

/// What the user chose in a word's menu.
enum Chosen {
    Replace(Key, Miss, String),
    Add(String),
}

/// A red wavy line under `rect`'s text.
fn underline(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    const STEP: f32 = 2.;
    let y = rect.bottom() - 2.;
    let mut points = Vec::new();
    let mut x = rect.left();
    let mut up = false;
    while x < rect.right() {
        points.push(egui::pos2(x, if up { y - 1. } else { y + 1. }));
        x += STEP;
        up = !up;
    }
    points.push(egui::pos2(rect.right(), if up { y - 1. } else { y + 1. }));
    painter.add(egui::Shape::line(points, egui::Stroke::new(1., color)));
}

impl Editor {
    fn field_text(&self, field: suggest::Field) -> &String {
        match field {
            suggest::Field::Subject => &self.draft.subject,
            suggest::Field::Description => &self.draft.description,
        }
    }

    /// Reads the user's words once, on a worker.
    fn read_spelling_words(&self, speller: &Speller, ctx: &egui::Context) {
        {
            let mut state = speller.shared.lock().unwrap();
            if state.words_read {
                return;
            }
            state.words_read = true;
        }
        let (store, shared, ctx) = (self.store.clone(), Arc::downgrade(&speller.shared), ctx.clone());
        let cancel = Cancellation::default();
        let lease = self.read_workers.start(cancel.clone());
        let _ = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let words = store.spelling_words(&cancel).unwrap_or_default();
            if let Some(shared) = shared.upgrade() {
                shared.lock().unwrap().words.extend(words.iter().map(|word| word.to_lowercase()));
            }
            ctx.request_repaint();
        });
    }

    /// Checks the fields `shown` after a pause in typing, underlines their misspelled
    /// words, and shows a word's menu on a right click; `keys` are the keys the menu took
    /// (Escape closes it).
    pub(super) fn spell(&mut self, ui: &egui::Ui, owner: egui::Id, shown: &[Shown], keys: &[egui::Event]) {
        let ctx = ui.ctx().clone();
        let speller = speller(&ctx);
        self.read_spelling_words(&speller, &ctx);
        let known = self.known_words(&ctx);
        let mut state = speller.shared.lock().unwrap();
        if state.unavailable {
            return;
        }
        if state.fields.len() > 32 {
            state.fields.retain(|key, _| key.0 == owner);
        }
        state.painted.clear();
        state.complete = true;
        let now = Instant::now();
        let color = ui.visuals().error_fg_color;
        let mut chosen = None;
        for field in shown {
            let key = (owner, field.field);
            let typed = self.field_text(field.field);
            let slot = state.fields.entry(key).or_insert_with(|| Slot {
                typed: String::new(),
                changed: now,
                sent: Some(String::new()),
                checked: None,
            });
            if slot.typed != *typed {
                slot.typed.clone_from(typed);
                slot.changed = now;
            }
            let mut send = false;
            if slot.sent.as_ref() != Some(typed) {
                let waited = now - slot.changed;
                if typed.trim().is_empty() {
                    slot.sent = Some(typed.clone());
                    slot.checked = Some((typed.clone(), Arc::default()));
                } else if waited >= DEBOUNCE {
                    slot.sent = Some(typed.clone());
                    send = true;
                } else {
                    ctx.request_repaint_after(DEBOUNCE - waited);
                }
            }
            let misses = slot.checked.as_ref().filter(|(checked, _)| checked == typed).map(|(_, misses)| misses.clone());
            state.complete &= misses.is_some();
            let misses = misses.unwrap_or_default();
            if send {
                state.send(&speller, key, typed.clone(), (ctx.clone(), ctx.viewport_id()));
            }
            // The words still flagged, where they are on screen.
            let mut flagged = Vec::new();
            for miss in misses.iter() {
                let lower = miss.word.to_lowercase();
                if known.contains(&lower) || state.words.contains(&lower) {
                    continue;
                }
                let from = field.galley.pos_from_cursor(egui::text::CCursor::new(miss.range.start));
                let to = field.galley.pos_from_cursor(egui::text::CCursor::new(miss.range.end));
                if (from.top() - to.top()).abs() > 0.5 {
                    continue;
                }
                let rect = egui::Rect::from_min_max(from.min, egui::pos2(to.left(), from.bottom()))
                    .translate(field.pos.to_vec2());
                if !rect.intersects(field.clip) {
                    continue;
                }
                underline(&ui.painter().with_clip_rect(field.clip), rect, color);
                state.painted.push((miss.word.clone(), rect));
                flagged.push((rect, miss));
            }
            if field.response.secondary_clicked() {
                let at = field.response.interact_pointer_pos();
                state.menu = at
                    .and_then(|at| flagged.iter().find(|(rect, _)| rect.expand2(egui::vec2(0., 2.)).contains(at)))
                    .map(|(_, miss)| Target { key, miss: (*miss).clone() });
            }
            if state.menu.as_ref().is_some_and(|target| target.key == key) {
                if keys::pressed(keys, egui::Key::Escape, false) {
                    state.menu = None;
                    continue;
                }
                let target = state.menu.clone().unwrap();
                let save_error = state.save_error.clone();
                let menu = crate::context_menu::show(&field.response, |ui| {
                    let mut chosen = None;
                    for suggestion in &target.miss.suggestions {
                        if crate::context_menu::item(ui, suggestion, None, true).clicked() {
                            chosen = Some(Chosen::Replace(key, target.miss.clone(), suggestion.clone()));
                        }
                    }
                    if target.miss.suggestions.is_empty() {
                        crate::context_menu::header(ui, text("CommitSpellingNone"));
                    }
                    crate::context_menu::separator(ui);
                    if crate::context_menu::item(ui, text("CommitSpellingAdd"), None, true).clicked() {
                        chosen = Some(Chosen::Add(target.miss.word.clone()));
                    }
                    if let Some(error) = save_error {
                        crate::context_menu::note(ui, egui::RichText::new(error).color(ui.visuals().error_fg_color));
                    }
                    chosen
                });
                match menu {
                    Some(choice) => {
                        chosen = choice.or(chosen);
                        keys::claim(&ctx, owner, keys::Popup::Spelling);
                    }
                    None => state.menu = None,
                }
            }
        }
        let Some(chosen) = chosen else {
            return;
        };
        state.menu = None;
        match chosen {
            Chosen::Add(word) => {
                state.words.insert(word.to_lowercase());
                drop(state);
                self.save_spelling_word(&speller, word, &ctx);
            }
            Chosen::Replace(key, miss, replacement) => {
                drop(state);
                if let Some(field) = shown.iter().find(|field| field.field == key.1) {
                    self.replace_word(&ctx, field.field, field.id, &miss, &replacement);
                }
            }
        }
    }

    /// Keeps `word` in the user's list, on a worker.
    fn save_spelling_word(&self, speller: &Speller, word: String, ctx: &egui::Context) {
        let (store, shared, ctx) = (self.store.clone(), speller.shared.clone(), ctx.clone());
        let lease = self.read_workers.start_required();
        let _ = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let result = store.add_spelling_word(&word, &Cancellation::default());
            shared.lock().unwrap().save_error = result.err().map(|error| {
                strings::format("CommitSpellingSaveFailed", &[&strings::format(&error.to_string(), &[&store.directory.to_string_lossy()])])
            });
            ctx.request_repaint();
        });
    }

    /// Puts `replacement` in place of the misspelled word; one Ctrl+Z in the field puts the
    /// word back.
    fn replace_word(&mut self, ctx: &egui::Context, field: suggest::Field, id: egui::Id, miss: &Miss, replacement: &str) {
        let text = self.field_text(field);
        let mut chars: Vec<char> = text.chars().collect();
        if chars.get(miss.range.clone()).is_none_or(|word| word.iter().copied().ne(miss.word.chars())) {
            return;
        }
        let old = text.clone();
        chars.splice(miss.range.clone(), replacement.chars());
        let new: String = chars.into_iter().collect();
        let caret = miss.range.start + replacement.chars().count();
        let at = |index| egui::text::CCursorRange::one(egui::text::CCursor::new(index));
        // Two undo points, so the field's own Ctrl+Z goes from the new text to the old.
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let mut undoer = state.undoer();
        undoer.add_undo(&(at(miss.range.end), old));
        undoer.add_undo(&(at(caret), new.clone()));
        state.set_undoer(undoer);
        state.store(ctx, id);
        match field {
            suggest::Field::Subject => self.draft.subject = new,
            suggest::Field::Description => self.draft.description = new,
        }
        place_caret(ctx, id, caret);
        self.edited();
        ctx.request_repaint();
    }

    /// Spell check with a word list instead of Windows' checker: words not in `words` are
    /// misspelled, with `suggestions` for some.
    #[cfg(test)]
    pub(crate) fn spell_with_list(ctx: &egui::Context, words: &[&str], suggestions: &[(&str, &[&str])]) {
        let words: HashSet<String> = words.iter().map(|word| word.to_lowercase()).collect();
        let suggestions: HashMap<String, Vec<String>> = suggestions
            .iter()
            .map(|(word, list)| (word.to_string(), list.iter().map(|s| s.to_string()).collect()))
            .collect();
        let factory: Factory = Arc::new(move || {
            Some(Box::new(ListChecker { words: words.clone(), suggestions: suggestions.clone() }) as Box<dyn Checker>)
        });
        ctx.data_mut(|data| data.insert_temp(speller_id(), Speller { shared: Arc::default(), factory }));
    }

    /// The words underlined in the last pass and where they are, if that pass had the
    /// result for every field's text.
    #[cfg(test)]
    pub(crate) fn misspelled(ctx: &egui::Context) -> Option<Vec<(String, egui::Rect)>> {
        let speller = speller(ctx);
        let state = speller.shared.lock().unwrap();
        (state.complete && !state.fields.is_empty()).then(|| state.painted.clone())
    }
}

/// A checker from a fixed word list, for tests and screenshots.
#[cfg(test)]
struct ListChecker {
    words: HashSet<String>,
    suggestions: HashMap<String, Vec<String>>,
}

#[cfg(test)]
impl Checker for ListChecker {
    fn correct(&mut self, word: &str) -> bool {
        self.words.contains(&word.to_lowercase())
    }
    fn suggest(&mut self, word: &str) -> Vec<String> {
        self.suggestions.get(word).cloned().unwrap_or_default()
    }
}

/// Windows' spell checker (`ISpellCheckerFactory`), on the thread that opened it.
#[cfg_attr(test, allow(dead_code))]
mod system {
    use super::Checker;
    use ::windows::{
        Win32::{
            Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize, IEnumString,
            },
        },
        core::{PCWSTR, PWSTR},
    };

    /// COM on this thread, released last.
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    pub(super) struct Windows {
        checker: ISpellChecker,
        _com: Com,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// The strings of `list`.
    fn strings(list: &IEnumString) -> Vec<String> {
        let mut found = Vec::new();
        loop {
            let mut item = [PWSTR::null()];
            let mut fetched = 0u32;
            let result = unsafe { list.Next(&mut item, Some(&mut fetched as *mut u32)) };
            if result.is_err() || fetched != 1 || item[0].is_null() {
                break;
            }
            found.push(unsafe { item[0].to_string() }.unwrap_or_default());
            unsafe { CoTaskMemFree(Some(item[0].0 as *const _)) };
            if found.len() >= 256 {
                break;
            }
        }
        found
    }

    /// The English checker: "en-US", else the first installed "en-*".
    pub(super) fn open() -> Option<Windows> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let com = Com;
            let factory: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let us = wide("en-US");
            let tag = if factory.IsSupported(PCWSTR(us.as_ptr())).is_ok_and(|supported| supported.as_bool()) {
                "en-US".to_owned()
            } else {
                let languages = factory.SupportedLanguages().ok()?;
                strings(&languages).into_iter().find(|tag| tag.to_ascii_lowercase().starts_with("en-"))?
            };
            let tag = wide(&tag);
            let checker = factory.CreateSpellChecker(PCWSTR(tag.as_ptr())).ok()?;
            Some(Windows { checker, _com: com })
        }
    }

    impl Checker for Windows {
        fn correct(&mut self, word: &str) -> bool {
            let word = wide(word);
            let Ok(errors) = (unsafe { self.checker.Check(PCWSTR(word.as_ptr())) }) else {
                return true;
            };
            let mut error = None;
            let result = unsafe { errors.Next(&mut error) };
            !(result.is_ok() && error.is_some())
        }

        fn suggest(&mut self, word: &str) -> Vec<String> {
            let word = wide(word);
            match unsafe { self.checker.Suggest(PCWSTR(word.as_ptr())) } {
                Ok(list) => strings(&list).into_iter().take(super::SUGGESTIONS).collect(),
                Err(_) => Vec::new(),
            }
        }
    }

    #[test]
    #[ignore = "needs Windows' English spell checker: cargo test -- --ignored windows_checker"]
    fn windows_checker_flags_a_misspelling_and_suggests_the_word() {
        let mut checker = open().expect("an English spell checker");
        assert!(checker.correct("beacon"));
        assert!(!checker.correct("beacno"));
        assert!(checker.suggest("teh").iter().any(|s| s == "the"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_plain_words_outside_code_urls_and_identifiers_are_checked() {
        let text = "Fix teh `wrold` parser, see https://exmaple.com/x and mail a@b.cd.\n\
                    Don't re-use src/beacon.rs self.draft pulse_rate v2 HTTP camelCase PascalCase (Thier)";
        let words: Vec<String> = candidates(text).into_iter().map(|(_, word)| word).collect();
        assert_eq!(words, ["Fix", "teh", "parser", "see", "and", "mail", "Don't", "re", "use", "Thier"]);
        let (range, _) = candidates("a teh").pop().unwrap();
        assert_eq!(range, 2..5);
    }
}
