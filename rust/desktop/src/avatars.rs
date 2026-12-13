//! Session-only author pictures. Visible rows admit at most two background reads.
use crate::{
    avatar_provider::{self, Request, Source},
    read_workers::Workers,
};
use eframe::egui::{self, ColorImage, TextureHandle};
use shovel_core::{
    git::Commit,
    process::Cancellation,
    settings::{AvatarPreferences, AvatarProvider, avatar_website},
};
use std::{
    borrow::{Borrow, Cow},
    collections::HashMap,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: Source,
    author: String,
}

/// A [`Key`] by reference, so History can look a row's picture up every frame without
/// copying its source or author. Hashes and compares as the derived [`Key`] does.
trait KeyView {
    fn parts(&self) -> (&Source, &str);
}
impl KeyView for Key {
    fn parts(&self) -> (&Source, &str) {
        (&self.source, &self.author)
    }
}
impl KeyView for (&Source, &str) {
    fn parts(&self) -> (&Source, &str) {
        (self.0, self.1)
    }
}
impl<'a> Borrow<dyn KeyView + 'a> for Key {
    fn borrow(&self) -> &(dyn KeyView + 'a) {
        self
    }
}
impl Hash for dyn KeyView + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (source, author) = self.parts();
        source.hash(state);
        author.hash(state);
    }
}
impl PartialEq for dyn KeyView + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}
impl Eq for dyn KeyView + '_ {}

static GRAVATAR: Source = Source::Gravatar;

/// The author part of a picture's key: the email in lower case, else the commit. Most
/// emails are already lower-case ASCII and are borrowed as written.
fn author_key<'a>(email: &'a str, hash: &'a str) -> Cow<'a, str> {
    if email.is_empty() {
        Cow::Borrowed(hash)
    } else if email.is_ascii() && !email.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Borrowed(email)
    } else {
        Cow::Owned(email.to_lowercase())
    }
}

struct Cached {
    created: Instant,
    image: Option<TextureHandle>,
}
struct Active {
    cancel: Cancellation,
    // A row and a separate Commit overview can share the same request.
    visible: HashMap<egui::ViewportId, (u64, u64)>,
}
#[derive(Default)]
struct State {
    prefs: AvatarPreferences,
    website: Option<Url>,
    sources: HashMap<PathBuf, Source>,
    cache: HashMap<Key, Cached>,
    generation: u64,
    active: HashMap<(u64, Key), Active>,
}
#[derive(Clone)]
struct Session {
    state: Arc<Mutex<State>>,
    workers: Workers,
}
fn session(ctx: &egui::Context) -> Option<Session> {
    ctx.data(|d| d.get_temp(egui::Id::unique("author-pictures")))
}
pub fn install(ctx: &egui::Context, workers: Workers) {
    let session = Session {
        state: Default::default(),
        workers,
    };
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("author-pictures"), session.clone()));
    ctx.on_end_pass(
        "Release offscreen author pictures",
        Arc::new(move |ui| {
            let ctx = ui.ctx();
            let mut state = session.state.lock().unwrap();
            if state.active.is_empty() {
                return;
            }
            let viewport = ctx.viewport_id();
            let pass = ctx.cumulative_pass_nr();
            let root_pass = ctx.cumulative_pass_nr_for(egui::ViewportId::ROOT);
            for active in state.active.values_mut() {
                active.visible.retain(|id, (seen, root_seen)| {
                    if *id == viewport {
                        return *seen == pass;
                    }
                    // A new child may first paint before the root receives its OS viewport list.
                    root_pass.saturating_sub(*root_seen) <= 1
                        || ctx.input(|i| i.raw.viewports.contains_key(id))
                });
                if active.visible.is_empty() {
                    active.cancel.cancel();
                }
            }
        }),
    );
}
impl crate::Workspace {
    pub(super) fn refresh_avatar_sources(&self, ctx: &egui::Context) {
        let Some(session) = session(ctx) else {
            return;
        };
        let mut state = session.state.lock().unwrap();
        let prefs = AvatarPreferences::from_settings(&self.settings);
        if state.prefs != prefs {
            for active in state.active.values() {
                active.cancel.cancel();
            }
            state.generation = state.generation.wrapping_add(1);
            state.cache.clear();
            state.website = avatar_website(&prefs.site);
            state.prefs = prefs;
        }
        state.sources.clear();
        if state.prefs.provider != AvatarProvider::Repository {
            return;
        }
        for tab in self
            .tabs
            .iter()
            .chain(&self.retained_tabs)
            .filter(|t| !t.view.identity_blocked)
        {
            let Some(remotes) = &tab.remotes.value else {
                continue;
            };
            let remote = remotes
                .remotes
                .iter()
                .find(|r| r.name == "origin")
                .or_else(|| remotes.remotes.first());
            // Repository settings may name this repository's own server address.
            let own = self
                .settings
                .repository_override(&tab.path, shovel_core::settings::AVATAR_SITE)
                .and_then(serde_json::Value::as_str)
                .and_then(avatar_website);
            let website = own.as_ref().or(state.website.as_ref());
            let Some(source) = remote
                .and_then(|r| avatar_provider::repository(&r.location, website))
            else {
                continue;
            };
            state.sources.insert(tab.path.clone(), source.clone());
            if let Some(snapshot) = tab.observed_snapshot() {
                state.sources.insert(snapshot.worktree.clone(), source);
            }
        }
    }
}

/// Frees the cached pictures of the repositories at `released` unless a
/// repository at `kept` uses the same source. Gravatar pictures are shared by
/// every repository and stay within the cache's own bound.
pub fn release(ctx: &egui::Context, released: &[&Path], kept: &[&Path]) {
    let Some(session) = session(ctx) else {
        return;
    };
    let mut state = session.state.lock().unwrap();
    let kept: Vec<Source> = kept.iter().filter_map(|path| state.sources.get(*path).cloned()).collect();
    let free: Vec<Source> = released
        .iter()
        .filter_map(|path| state.sources.get(*path).cloned())
        .filter(|source| !kept.contains(source))
        .collect();
    if !free.is_empty() {
        state.cache.retain(|key, _| !free.contains(&key.source));
    }
}

pub fn picture(ctx: &egui::Context, worktree: &Path, commit: &Commit) -> Option<TextureHandle> {
    session(ctx)?.picture(ctx, worktree, commit, |request, cancel| {
        request.load(cancel)
    })
}
impl Session {
    fn picture(
        &self,
        ctx: &egui::Context,
        worktree: &Path,
        commit: &Commit,
        load: impl FnOnce(&Request, &Cancellation) -> Option<ColorImage> + Send + 'static,
    ) -> Option<TextureHandle> {
        let mut state = self.state.lock().unwrap();
        // Every History row asks every frame: a cached answer is found by reference.
        let email = commit.email.trim();
        let author = author_key(email, &commit.hash);
        let source = match state.prefs.provider {
            AvatarProvider::Repository => state.sources.get(worktree)?,
            AvatarProvider::Gravatar if !email.is_empty() => &GRAVATAR,
            _ => return None,
        };
        if let Some(item) = state.cache.get(&(source, author.as_ref()) as &dyn KeyView)
            && item.created.elapsed() < Duration::from_secs(3600)
        {
            return item.image.clone();
        }
        let key = Key {
            source: source.clone(),
            author: author.into_owned(),
        };
        let source = key.source.clone();
        let id = (state.generation, key);
        let viewport = ctx.viewport_id();
        let seen = (
            ctx.cumulative_pass_nr(),
            ctx.cumulative_pass_nr_for(egui::ViewportId::ROOT),
        );
        if let Some(active) = state.active.get_mut(&id) {
            active.visible.insert(viewport, seen);
            return None;
        }
        if state.active.len() >= 2 || self.workers.stopping() {
            return None;
        }
        let request = Request {
            source,
            email: email.to_owned(),
            commit: commit.hash.clone(),
        };
        let cancel = Cancellation::default();
        state.active.insert(
            id.clone(),
            Active {
                cancel: cancel.clone(),
                visible: HashMap::from([(viewport, seen)]),
            },
        );
        let lease = self.workers.start(cancel.clone());
        let shared = self.state.clone();
        let ctx = ctx.clone();
        drop(state);
        std::thread::spawn(move || {
            let _lease = lease;
            let image = load(&request, &cancel);
            let mut state = shared.lock().unwrap();
            state.active.remove(&id);
            if !cancel.is_cancelled() && state.generation == id.0 {
                if state.cache.len() >= 128
                    && !state.cache.contains_key(&id.1)
                    && let Some(oldest) = state
                        .cache
                        .iter()
                        .min_by_key(|(_, v)| v.created)
                        .map(|(k, _)| k.clone())
                {
                    state.cache.remove(&oldest);
                }
                let image = image.map(|pixels| {
                    ctx.load_texture("author picture", pixels, egui::TextureOptions::LINEAR)
                });
                state.cache.insert(
                    id.1,
                    Cached {
                        created: Instant::now(),
                        image,
                    },
                );
            }
            drop(state);
            ctx.request_repaint();
        });
        None
    }
}

#[cfg(test)]
#[path = "avatar_tests.rs"]
mod tests;
