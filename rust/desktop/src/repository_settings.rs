//! Repository settings: what one repository does differently from the app's Settings.
//! Opened from a repository tab's menu or the Repository menu; the title names the
//! repository, so the scope is never a switch inside the dialog. Each row starts as
//! "Same as app (…)"; a row the repository changes shows an accent bar and Reset.
//! Edits stay in a draft until Save. Git reads and writes (this repository's identity and
//! credential helper) run on workers.
use crate::operations::{Kind, repository_choice, set_repository_choice};
use crate::settings_ui::{OPTION_GAP, ROW_GAP, choice, form_row, section, tip};
use crate::strings::{format, text};
use crate::tab_markers;
use crate::workspace_style::Palette;
use eframe::egui;
use serde_json::{Value, json};
use shovel_core::{
    git::Git,
    process::{self, Cancellation, Lifetime},
    settings::{AVATAR_SITE, LFS_ALWAYS_SHOW, OVERRIDABLE, Settings},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Page {
    General,
    Network,
    SignIn,
    Identity,
    History,
    Tools,
}
impl Page {
    const ALL: [Self; 6] = [Self::General, Self::Network, Self::SignIn, Self::Identity, Self::History, Self::Tools];
    fn key(self) -> &'static str {
        match self {
            Self::General => "SettingsPageGeneral",
            Self::Network => "SettingsPageNetwork",
            Self::SignIn => "RepoSettingsPageSignIn",
            Self::Identity => "SettingsPageIdentity",
            Self::History => "SettingsPageHistory",
            Self::Tools => "SettingsPageTools",
        }
    }
}

/// The user.name and user.email pair of one Git configuration scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Identity {
    name: String,
    email: String,
}

/// What the workers read about the repository.
#[derive(Default)]
struct Read {
    /// This repository's own identity, if it has one, and the global one.
    local: Option<Identity>,
    global: Identity,
    /// The credential helper Git uses here; empty when Git asks every time.
    helper: String,
    loaded: bool,
    /// A finished identity write: `Ok` or the message to show.
    written: Option<Result<(), String>>,
}

/// What Save hands the workspace.
pub(crate) struct Saved {
    pub path: PathBuf,
    pub tab: u64,
    pub values: Settings,
    pub marker: Option<tab_markers::Color>,
    pub counts: bool,
}

pub(crate) enum Outcome {
    Open,
    Cancelled,
    Saved(Box<Saved>),
    /// Close and open Manage Remotes (only offered with nothing changed).
    ManageRemotes(u64),
}

pub(crate) struct Dialog {
    path: PathBuf,
    tab: u64,
    name: String,
    page: Page,
    /// The app's settings with this repository's edits applied; only its own entries are
    /// copied back on Save.
    values: Settings,
    original: Settings,
    marker: Option<tab_markers::Color>,
    counts: bool,
    original_tab: (Option<tab_markers::Color>, bool),
    /// Remote names and addresses, from the tab's cached configuration.
    remotes: Vec<(String, String)>,
    read: Arc<Mutex<Read>>,
    /// The identity edit: `None` untouched (what the repository has), `Some(None)` same as
    /// the global identity, `Some(Some(_))` this repository's own.
    identity: Option<Option<Identity>>,
    tools: crate::settings_tools::State,
    writing: bool,
    error: Option<String>,
}

fn git_config(git: &Git, directory: &Path, args: &[&str]) -> Result<Option<String>, ()> {
    let request = git.request(directory, args.iter().copied(), Lifetime::Read, 8192);
    let result = process::run(&request, &Cancellation::default(), None).map_err(|_| ())?;
    // `git config --get` exits 1 when the key is not set.
    if result.outcome == process::Outcome::Exited && result.exit_code == 1 {
        return Ok(None);
    }
    if !result.success() {
        return Err(());
    }
    Ok(Some(String::from_utf8_lossy(&result.stdout).trim_end().to_owned()))
}

impl Dialog {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        settings: &Settings,
        path: &Path,
        tab: u64,
        name: String,
        tab_state: (Option<tab_markers::Color>, bool),
        remotes: Vec<(String, String)>,
        git: Option<Arc<Git>>,
        ctx: &egui::Context,
    ) -> Self {
        let read = Arc::new(Mutex::new(Read::default()));
        if let Some(git) = git.clone() {
            let (shared, path, ctx) = (read.clone(), path.to_owned(), ctx.clone());
            let _ = std::thread::Builder::new().name("Shovel repository settings".into()).spawn(move || {
                let value = |args: &[&str]| git_config(&git, &path, args).ok().flatten().unwrap_or_default();
                let local = Identity { name: value(&["config", "--local", "--get", "user.name"]), email: value(&["config", "--local", "--get", "user.email"]) };
                let global = Identity { name: value(&["config", "--global", "--get", "user.name"]), email: value(&["config", "--global", "--get", "user.email"]) };
                // The last value wins; an empty one clears the helpers before it.
                let helper = value(&["config", "--get-all", "credential.helper"]).lines().last().unwrap_or("").trim().to_owned();
                let mut read = shared.lock().unwrap();
                read.local = (local != Identity::default()).then_some(local);
                read.global = global;
                read.helper = helper;
                read.loaded = true;
                drop(read);
                ctx.request_repaint();
            });
        } else {
            read.lock().unwrap().loaded = true;
        }
        let mut tools = crate::settings_tools::State::default();
        tools.start(git, ctx);
        Self {
            path: path.to_owned(),
            tab,
            name,
            page: Page::General,
            values: settings.clone(),
            original: settings.clone(),
            marker: tab_state.0,
            counts: tab_state.1,
            original_tab: tab_state,
            remotes,
            read,
            identity: None,
            tools,
            writing: false,
            error: None,
        }
    }

    /// Whether the workers have read the repository's identity and credential helper.
    #[cfg(test)]
    pub(crate) fn loaded(&self) -> bool {
        self.read.lock().unwrap().loaded
    }

    /// Whether anything differs from when the dialog opened.
    fn changed(&self) -> bool {
        let own = |settings: &Settings| {
            let path = self.path.as_path();
            let overrides: Vec<_> = OVERRIDABLE.iter().map(|key| settings.repository_override(path, key).cloned()).collect();
            let choices: Vec<_> = CHOICES.iter().map(|(kind, field)| repository_choice(settings, path, *kind, field)).collect();
            (overrides, choices, settings.repository_sync_button(path))
        };
        own(&self.values) != own(&self.original)
            || (self.marker, self.counts) != self.original_tab
            || self.identity_changed()
    }

    fn identity_changed(&self) -> bool {
        let read = self.read.lock().unwrap();
        read.loaded && self.identity_choice(&read) != read.local
    }

    /// The identity the page shows: the user's edit, else what the repository has.
    fn identity_choice(&self, read: &Read) -> Option<Identity> {
        self.identity.clone().unwrap_or_else(|| read.local.clone())
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, git: Option<Arc<Git>>) -> Outcome {
        let mut outcome = Outcome::Open;
        if let Some(written) = self.read.lock().unwrap().written.take() {
            self.writing = false;
            match written {
                Ok(()) => return Outcome::Saved(self.saved()),
                Err(error) => self.error = Some(error),
            }
        }
        let height = (ctx.content_rect().height() - 95.).clamp(100., 465.);
        let title = format("RepoSettingsTitle", &[&self.name]);
        let (_, dismissed) = crate::workspace_style::show_dialog(ctx, egui::Id::unique(("repository-settings", &self.path)), &title, 710., true, !self.writing, |ui| {
            ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                ui.set_height(height);
                let p = Palette::current(ui);
                let footer_height = 47.;
                let area = ui.max_rect();
                let split = area.bottom() - footer_height;
                let content = egui::Rect::from_x_y_ranges(area.x_range(), area.top()..=split);
                let footer = egui::Rect::from_x_y_ranges(area.x_range(), split..=area.bottom());
                let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(content));
                let nav_width = (content.width() * 0.26).clamp(88., 148.);
                egui::Panel::left("repository-settings-pages")
                    .exact_size(nav_width)
                    .resizable(false)
                    .frame(egui::Frame::new().fill(p.sidebar).inner_margin(5))
                    .show(&mut content_ui, |ui| {
                        ui.add_space(5.);
                        // The tab's color marker beside the name, as on the tab.
                        if let Some(color) = self.marker {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 14.), egui::Sense::hover());
                            ui.painter().circle_filled(egui::pos2(rect.left() + 9., rect.center().y), 4., color.properties().2);
                            ui.add_space(4.);
                        }
                        for page in Page::ALL {
                            if crate::settings_ui::category_tab(ui, text(page.key()), self.page == page, &p).clicked() {
                                self.page = page;
                            }
                        }
                    });
                egui::CentralPanel::default().frame(egui::Frame::new().fill(p.panel).inner_margin(18)).show(&mut content_ui, |ui| {
                    ui.add_enabled_ui(!self.writing, |ui| {
                        egui::ScrollArea::vertical().id_salt(("repository-settings-page", self.page)).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = OPTION_GAP;
                            ui.heading(text(self.page.key()));
                            ui.add_space(5.);
                            match self.page {
                                Page::General => self.general(ui),
                                Page::Network => {
                                    if let Some(manage) = self.network(ui) {
                                        outcome = manage;
                                    }
                                }
                                Page::SignIn => self.sign_in(ui),
                                Page::Identity => self.identity_page(ui),
                                Page::History => self.history(ui),
                                Page::Tools => self.tools_page(ui),
                            }
                        });
                    });
                });
                let mut footer_ui = ui.new_child(egui::UiBuilder::new().max_rect(footer));
                egui::Frame::new().inner_margin(9).show(&mut footer_ui, |ui| {
                    if let Some(error) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    crate::workspace_style::trailing_row(ui, |ui| {
                        if self.writing {
                            ui.label(text("SettingsSaving"));
                        }
                        ui.add_enabled_ui(!self.writing, |ui| {
                            let save = egui::Button::new(egui::RichText::new(text("SettingsSave")).color(p.text))
                                .fill(p.raised)
                                .stroke((1., p.accent))
                                .min_size(egui::vec2(76., 28.));
                            let save = ui.add(save);
                            crate::workspace_style::button_focus(ui, &save, Some(p.accent));
                            if ui.add(egui::Button::new(text("Cancel")).min_size(egui::vec2(70., 28.))).clicked() {
                                outcome = Outcome::Cancelled;
                            }
                            if save.clicked() {
                                outcome = self.save(git.clone(), ui.ctx());
                            }
                        });
                    });
                });
            });
        });
        if dismissed && !matches!(outcome, Outcome::Saved(_)) {
            outcome = Outcome::Cancelled;
        }
        outcome
    }

    fn saved(&self) -> Box<Saved> {
        Box::new(Saved { path: self.path.clone(), tab: self.tab, values: self.values.clone(), marker: self.marker, counts: self.counts })
    }

    /// Validates, writes the identity first when it changed, then hands the draft over.
    fn save(&mut self, git: Option<Arc<Git>>, ctx: &egui::Context) -> Outcome {
        self.error = None;
        let site = self.values.repository_override(&self.path, AVATAR_SITE).and_then(Value::as_str).unwrap_or("");
        if !site.is_empty() && shovel_core::settings::avatar_website(site).is_none() {
            self.error = Some(text("SettingsAvatarInvalid"));
            return Outcome::Open;
        }
        if !self.identity_changed() {
            return Outcome::Saved(self.saved());
        }
        let wanted = self.identity_choice(&self.read.lock().unwrap());
        if let Some(identity) = &wanted
            && [&identity.name, &identity.email].iter().any(|v| v.trim().is_empty() || v.chars().count() > 512 || v.chars().any(char::is_control))
        {
            self.error = Some(text("SettingsIdentityInvalid"));
            return Outcome::Open;
        }
        let Some(git) = git else {
            self.error = Some(text("SettingsIdentityNoGit"));
            return Outcome::Open;
        };
        self.writing = true;
        let (shared, path, ctx) = (self.read.clone(), self.path.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("Shovel repository identity".into()).spawn(move || {
            let write = |key: &str, value: Option<&str>| match value {
                Some(value) => git_config(&git, &path, &["config", "--local", "--replace-all", key, value]).map(|_| ()),
                // Exit 5: the key was not set, which is what Same as global wants.
                None => {
                    let request = git.request(&path, ["config", "--local", "--unset-all", key], Lifetime::Read, 4096);
                    match process::run(&request, &Cancellation::default(), None) {
                        Ok(result) if result.success() || result.exit_code == 5 => Ok(()),
                        _ => Err(()),
                    }
                }
            };
            let result = match &wanted {
                Some(identity) => write("user.name", Some(&identity.name)).and_then(|_| write("user.email", Some(&identity.email))),
                None => write("user.name", None).and_then(|_| write("user.email", None)),
            };
            let mut read = shared.lock().unwrap();
            if result.is_ok() {
                read.local = wanted;
            }
            read.written = Some(result.map_err(|_| text("RepoSettingsIdentityFailed")));
            drop(read);
            ctx.request_repaint();
        });
        Outcome::Open
    }

    /// A row of this repository's: an accent bar on its left while it differs from the
    /// app, and Reset after its control.
    fn row(
        ui: &mut egui::Ui,
        key: &str,
        tip_key: &str,
        changed: bool,
        control: impl FnOnce(&mut egui::Ui, egui::Id) -> egui::Response,
    ) -> bool {
        let top = ui.cursor().top();
        let mut reset = false;
        form_row(ui, key, Some(tip_key), |ui, label| {
            ui.horizontal(|ui| {
                let response = control(ui, label);
                if changed && ui.link(text("RepoSettingsReset")).on_hover_text(text("RepoSettingsResetTip")).clicked() {
                    reset = true;
                }
                response
            })
            .inner
        });
        if changed {
            let bottom = ui.cursor().top() - (ROW_GAP - OPTION_GAP);
            let x = ui.max_rect().left() - 9.;
            let bar = egui::Rect::from_min_max(egui::pos2(x, top), egui::pos2(x + 3., bottom));
            ui.painter().rect_filled(bar, 1., Palette::current(ui).accent);
        }
        reset
    }

    /// A dropdown whose first entry follows the app: `None` is "Same as app (…)".
    fn inherited<T: PartialEq + Clone>(
        ui: &mut egui::Ui,
        label: egui::Id,
        value: &mut Option<T>,
        app: &str,
        options: &[(T, String)],
    ) -> egui::Response {
        let mut all = vec![(None, format("RepoSettingsSameAsApp", &[app]))];
        all.extend(options.iter().map(|(option, name)| (Some(option.clone()), name.clone())));
        choice(ui, label, value, &all)
    }

    fn general(&mut self, ui: &mut egui::Ui) {
        form_row(ui, "RepoSettingsTabColor", Some("RepoSettingsTabColorTip"), |ui, _| {
            ui.horizontal(|ui| {
                let mut all = crate::workspace_style::swatch(ui, None, self.marker.is_none(), &text("TabMarkerNone"));
                if all.clicked() {
                    self.marker = None;
                }
                for color in tab_markers::Color::ALL {
                    let (_, name, fill) = color.properties();
                    let swatch = crate::workspace_style::swatch(ui, Some(fill), self.marker == Some(color), &text(name));
                    if swatch.clicked() {
                        self.marker = Some(color);
                    }
                    all |= swatch;
                }
                all
            })
            .inner
        });
        tip(ui.checkbox(&mut self.counts, text("TabShowCounts")), Some("RepoSettingsCountsTip"));
    }

    /// A repository override of a Settings key, read and written as `T`.
    fn override_value<T>(&self, key: &str, read: impl Fn(&Value) -> Option<T>) -> Option<T> {
        self.values.repository_override(&self.path, key).and_then(read)
    }

    fn set_override(&mut self, key: &str, value: Option<Value>) {
        let path = self.path.clone();
        self.values.set_repository_override(&path, key, value);
    }

    fn on_off(on: bool) -> String {
        text(if on { "RepoSettingsOn" } else { "RepoSettingsOff" })
    }

    fn on_off_options() -> [(bool, String); 2] {
        [(true, text("RepoSettingsOn")), (false, text("RepoSettingsOff"))]
    }

    /// An on/off row for a key Repository settings stores itself.
    fn override_bool(&mut self, ui: &mut egui::Ui, key: &str, label: &str, tip_key: &str, app: bool) {
        let mut value = self.override_value(key, Value::as_bool);
        let reset = Self::row(ui, label, tip_key, value.is_some(), |ui, id| {
            Self::inherited(ui, id, &mut value, &Self::on_off(app), &Self::on_off_options())
        });
        self.set_override(key, if reset { None } else { value.map(Value::Bool) });
    }

    /// An on/off row for a field of the repository's remembered Fetch, Pull or Push form.
    fn choice_bool(&mut self, ui: &mut egui::Ui, kind: Kind, field: &str, label: &str, tip_key: &str, app: bool) {
        let mut value = repository_choice(&self.values, &self.path, kind, field).and_then(|v| v.as_bool());
        let reset = Self::row(ui, label, tip_key, value.is_some(), |ui, id| {
            Self::inherited(ui, id, &mut value, &Self::on_off(app), &Self::on_off_options())
        });
        let path = self.path.clone();
        set_repository_choice(&mut self.values, &path, kind, field, if reset { None } else { value.map(Value::Bool) });
    }

    fn network(&mut self, ui: &mut egui::Ui) -> Option<Outcome> {
        section(ui, "SettingsFetchTitle");
        let app_fetch = self.values.get("AutoFetchEnabled").and_then(Value::as_bool).unwrap_or(true);
        self.override_bool(ui, "AutoFetchEnabled", "RepoSettingsFetch", "SettingsFetchHelp", app_fetch);
        let app_seconds = self
            .values
            .get("AutoFetchIntervalSeconds")
            .and_then(Value::as_u64)
            .unwrap_or(shovel_core::settings::AUTO_FETCH_DEFAULT_SECONDS);
        let mut seconds = self.override_value("AutoFetchIntervalSeconds", Value::as_u64);
        let options: Vec<(u64, String)> =
            crate::settings_ui::FETCH_INTERVALS.iter().map(|&s| (s, crate::settings_ui::interval_name(s))).collect();
        let fetching = self.values.auto_fetch_for(&self.path).0;
        let reset = ui
            .add_enabled_ui(fetching, |ui| {
                Self::row(ui, "SettingsFetchInterval", "SettingsFetchIntervalTip", seconds.is_some(), |ui, id| {
                    Self::inherited(ui, id, &mut seconds, &crate::settings_ui::interval_name(app_seconds), &options)
                })
            })
            .inner;
        self.set_override("AutoFetchIntervalSeconds", if reset { None } else { seconds.map(|s| json!(s)) });

        section(ui, "SettingsPullPushGroup");
        let app_merge = self.values.pull_merge();
        let mut merge = repository_choice(&self.values, &self.path, Kind::Pull, "Strategy").and_then(|v| v.as_u64()).map(|s| s == 1);
        let names = [(false, text("SettingsPullRebase")), (true, text("SettingsPullMerge"))];
        let reset = Self::row(ui, "SettingsPullStrategy", "RepoSettingsRememberedTip", merge.is_some(), |ui, id| {
            Self::inherited(ui, id, &mut merge, &names[usize::from(app_merge)].1, &names)
        });
        let path = self.path.clone();
        set_repository_choice(&mut self.values, &path, Kind::Pull, "Strategy", if reset { None } else { merge.map(|m| json!(u64::from(m))) });
        let app_stash = self.values.pull_auto_stash();
        self.choice_bool(ui, Kind::Pull, "AutoStash", "RepoSettingsAutoStash", "RepoSettingsRememberedTip", app_stash);
        let app_tags = self.values.push_all_tags();
        self.choice_bool(ui, Kind::Push, "AllTags", "RepoSettingsAllTags", "RepoSettingsRememberedTip", app_tags);
        self.choice_bool(ui, Kind::Fetch, "AllRemotes", "RepoSettingsAllRemotes", "RepoSettingsRememberedTip", false);

        section(ui, "SettingsToolbarGroup");
        let mut sync = self.values.repository_sync_button(&self.path);
        let app_sync = self.values.sync_button();
        let buttons = [(true, text("SettingsNetworkSync")), (false, text("SettingsNetworkSeparate"))];
        let reset = Self::row(ui, "SettingsNetworkButtons", "SettingsNetworkHelp", sync.is_some(), |ui, id| {
            Self::inherited(ui, id, &mut sync, &buttons[usize::from(!app_sync)].1, &buttons)
        });
        self.values.set_repository_sync_button(&path, if reset { None } else { sync });
        let app_lfs = self.values.lfs_always_show();
        self.override_bool(ui, LFS_ALWAYS_SHOW, "SettingsLfsAlwaysShow", "SettingsLfsAlwaysShowTip", app_lfs);

        section(ui, "RepoSettingsRemotes");
        let mut manage = None;
        let unchanged = !self.changed();
        let button = ui.add_enabled(unchanged, egui::Button::new(text("RemoteManageMenu")));
        let button = if unchanged { button.on_hover_text(text("RepoSettingsManageTip")) } else { button.on_disabled_hover_text(text("RepoSettingsManageBlocked")) };
        if button.clicked() {
            manage = Some(Outcome::ManageRemotes(self.tab));
        }
        manage
    }

    fn sign_in(&mut self, ui: &mut egui::Ui) {
        if self.remotes.is_empty() {
            ui.label(egui::RichText::new(text("RepoSettingsNoRemotes")).color(Palette::current(ui).muted));
        }
        for (name, address) in &self.remotes {
            let (host, how) = describe_remote(address);
            ui.horizontal(|ui| {
                ui.strong(name);
                ui.label(format!("{host} · {}", text(how)));
            });
            ui.add_space(ROW_GAP - OPTION_GAP);
        }
        let read = self.read.lock().unwrap();
        if read.loaded {
            let helper = if read.helper.is_empty() { text("RepoSettingsNoHelper") } else { read.helper.clone() };
            form_row(ui, "RepoSettingsHelper", Some("RepoSettingsHelperTip"), |ui, _| ui.label(helper));
        }
    }

    fn identity_page(&mut self, ui: &mut egui::Ui) {
        let read = self.read.lock().unwrap();
        if !read.loaded {
            return;
        }
        let global = read.global.clone();
        let current = self.identity_choice(&read);
        drop(read);
        let global_name = if global.name.is_empty() { text("RepoSettingsIdentityNone") } else { format!("{} <{}>", global.name, global.email) };
        let mut separate = current.is_some();
        form_row(ui, "RepoSettingsIdentityUse", Some("RepoSettingsIdentityTip"), |ui, _| {
            crate::settings_ui::radios(
                ui,
                &mut separate,
                &[(false, format("RepoSettingsIdentityGlobal", &[&global_name])), (true, text("RepoSettingsIdentityOwn"))],
            )
        });
        // Choosing its own identity starts from the global one.
        let mut fields = current.clone().unwrap_or(global);
        ui.add_enabled_ui(separate, |ui| {
            for (key, value) in [("SettingsIdentityName", &mut fields.name), ("SettingsIdentityEmail", &mut fields.email)] {
                form_row(ui, key, Some("RepoSettingsIdentityTip"), |ui, label| {
                    crate::workspace_style::text_field(ui, egui::TextEdit::singleline(value).desired_width(f32::INFINITY).char_limit(512))
                        .labelled_by(label)
                });
            }
        });
        let wanted = separate.then_some(fields);
        if wanted != current {
            self.identity = Some(wanted);
        }
    }

    fn history(&mut self, ui: &mut egui::Ui) {
        let mut site = self.override_value(AVATAR_SITE, |v| v.as_str().map(str::to_owned)).unwrap_or_default();
        let app = shovel_core::settings::AvatarPreferences::from_settings(&self.values).site;
        let hint = if app.is_empty() { text("RepoSettingsSiteHint") } else { format("RepoSettingsSameAsApp", &[&app]) };
        let reset = Self::row(ui, "SettingsGiteaServer", "SettingsAvatarServerTip", !site.is_empty(), |ui, label| {
            crate::workspace_style::text_field(ui, egui::TextEdit::singleline(&mut site).desired_width(320.).hint_text(hint).char_limit(2048))
                .labelled_by(label)
        });
        let site = site.trim();
        self.set_override(AVATAR_SITE, (!reset && !site.is_empty()).then(|| json!(site)));
    }

    fn tools_page(&mut self, ui: &mut egui::Ui) {
        use shovel_core::conflicts::ToolSettings;
        let app: ToolSettings = crate::settings_tools::merge_tool(&self.values);
        let mut value: Option<ToolSettings> = self.override_value("ExternalMergeTool", |v| serde_json::from_value(v.clone()).ok());
        let mut options = crate::settings_tools::merge_options(&self.tools);
        if let Some(own) = &value
            && !options.iter().any(|(tool, _)| tool == own)
        {
            options.push((own.clone(), crate::settings_tools::merge_label(own, &self.tools)));
        }
        let app_label = crate::settings_tools::merge_label(&app, &self.tools);
        let reset = Self::row(ui, "SettingsMergeWith", "RepoSettingsMergeTip", value.is_some(), |ui, id| {
            Self::inherited(ui, id, &mut value, &app_label, &options)
        });
        self.set_override("ExternalMergeTool", if reset { None } else { value.map(|tool| serde_json::to_value(tool).unwrap()) });
    }
}

/// A remote's host and how Git reaches it, from its address.
fn describe_remote(address: &str) -> (String, &'static str) {
    let address = address.trim();
    if let Some((scheme, rest)) = address.split_once("://") {
        let host = rest.split(['/', '?']).next().unwrap_or(rest);
        let host = host.rsplit('@').next().unwrap_or(host).to_owned();
        let how = match scheme.to_ascii_lowercase().as_str() {
            "https" | "http" => "RepoSettingsHttps",
            "ssh" | "git+ssh" => "RepoSettingsSsh",
            "file" => "RepoSettingsLocal",
            _ => "RepoSettingsOther",
        };
        return (host, how);
    }
    // `user@host:path`, Git's short SSH form; a drive letter or a path is a local folder.
    match address.split_once(':') {
        Some((host, _)) if host.len() > 1 && !host.contains(['/', '\\']) => {
            (host.rsplit('@').next().unwrap_or(host).to_owned(), "RepoSettingsSsh")
        }
        _ => (address.to_owned(), "RepoSettingsLocal"),
    }
}

/// The Fetch/Pull/Push form fields Repository settings changes.
const CHOICES: [(Kind, &str); 4] = [(Kind::Pull, "Strategy"), (Kind::Pull, "AutoStash"), (Kind::Push, "AllTags"), (Kind::Fetch, "AllRemotes")];

/// Copies `saved`'s entries for its repository into `settings`, leaving every other
/// repository's as they are now.
pub(crate) fn apply(settings: &mut Settings, saved: &Saved) {
    let path = saved.path.as_path();
    for key in OVERRIDABLE {
        settings.set_repository_override(path, key, saved.values.repository_override(path, key).cloned());
    }
    for (kind, field) in CHOICES {
        set_repository_choice(settings, path, kind, field, repository_choice(&saved.values, path, kind, field));
    }
    settings.set_repository_sync_button(path, saved.values.repository_sync_button(path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_are_described_by_host_and_how_git_reaches_them() {
        for (address, host, how) in [
            ("https://github.com/owner/project.git", "github.com", "RepoSettingsHttps"),
            ("https://user@git.example.com:8443/x", "git.example.com:8443", "RepoSettingsHttps"),
            ("git@github.com:owner/project.git", "github.com", "RepoSettingsSsh"),
            ("ssh://git@host.example/repo", "host.example", "RepoSettingsSsh"),
            (r"C:\Work\remote.git", r"C:\Work\remote.git", "RepoSettingsLocal"),
            ("../remote.git", "../remote.git", "RepoSettingsLocal"),
        ] {
            assert_eq!(describe_remote(address), (host.to_owned(), how), "{address}");
        }
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn its_own_identity_goes_to_the_repository_config_and_same_as_global_removes_it() {
        let temp = tempfile::tempdir().unwrap();
        let global = temp.path().join("global");
        std::fs::write(&global, "[user]\nname = Global\nemail = global@example.invalid\n").unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(global.clone().into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let repo = temp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git_config(&git, &repo, &["init", "--quiet"]).unwrap();
        let git = Arc::new(git);
        let ctx = egui::Context::default();
        let local = |key: &str| git_config(&git, &repo, &["config", "--local", "--get", key]).unwrap();
        let settle = |dialog: &mut Dialog, wait: fn(&Read) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !wait(&dialog.read.lock().unwrap()) {
                assert!(std::time::Instant::now() < deadline, "worker hang guard");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        for wanted in [Some(Identity { name: "Own".into(), email: "own@example.invalid".into() }), None] {
            let mut dialog = Dialog::new(&Settings::default(), &repo, 1, "repo".into(), (None, false), vec![], Some(git.clone()), &ctx);
            settle(&mut dialog, |read| read.loaded);
            dialog.identity = Some(wanted.clone());
            assert!(matches!(dialog.save(Some(git.clone()), &ctx), Outcome::Open));
            settle(&mut dialog, |read| read.written.is_some());
            assert_eq!(dialog.read.lock().unwrap().written, Some(Ok(())));
            assert_eq!(local("user.name"), wanted.as_ref().map(|w| w.name.clone()));
            assert_eq!(local("user.email"), wanted.map(|w| w.email));
        }
        // The global identity is never touched.
        assert!(std::fs::read_to_string(&global).unwrap().contains("name = Global"));
    }

    #[test]
    fn save_copies_only_this_repository_and_reset_returns_to_the_app() {
        let repo = Path::new(r"C:\Work\Harbor");
        let other = Path::new(r"C:\Work\Compass");
        let mut app = Settings::default();
        app.set_repository_override(other, "AutoFetchEnabled", Some(json!(false)));
        set_repository_choice(&mut app, other, Kind::Pull, "Strategy", Some(json!(1)));
        let mut draft = app.clone();
        draft.set_repository_override(repo, "AutoFetchIntervalSeconds", Some(json!(60)));
        set_repository_choice(&mut draft, repo, Kind::Push, "AllTags", Some(json!(true)));
        draft.set_repository_sync_button(repo, Some(false));
        // Meanwhile another repository's Pull form saved a choice in the app's settings.
        set_repository_choice(&mut app, other, Kind::Pull, "AutoStash", Some(json!(false)));
        let saved = Saved { path: repo.to_owned(), tab: 1, values: draft, marker: None, counts: false };
        apply(&mut app, &saved);
        assert_eq!(app.auto_fetch_for(repo).1, 60);
        assert_eq!(repository_choice(&app, repo, Kind::Push, "AllTags"), Some(json!(true)));
        assert_eq!(app.repository_sync_button(repo), Some(false));
        assert_eq!(repository_choice(&app, other, Kind::Pull, "AutoStash"), Some(json!(false)));
        assert_eq!(app.repository_override(other, "AutoFetchEnabled"), Some(&json!(false)));
        // Reset: the form's field goes, so it starts from the app's Network setting again.
        set_repository_choice(&mut app, repo, Kind::Push, "AllTags", None);
        assert_eq!(repository_choice(&app, repo, Kind::Push, "AllTags"), None);
    }
}
