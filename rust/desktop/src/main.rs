#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod activity_output;
mod auto_fetch;
mod avatar_provider;
mod avatars;
mod branches;
mod caption;
mod commit;
mod comparison;
mod conflict;
mod dates;
mod diff_view;
mod divergence;
mod file_history;
mod file_picker;
mod file_shell;
mod git_identity;
mod git_selection;
mod history_cache;
mod history_menu;
mod history_review;
use history_menu::HistoryMenu;
mod history_row;
mod history_view;
mod historical_files;
mod numbers;
mod operations;
mod path_text;
mod read_workers;
mod remotes;
mod repository_init;
mod repository_menu;
mod recovery_ui;
mod repository_tools;
mod repository_watch;
mod settings_ui;
mod sidebar;
mod stashes;
mod strings;
mod ui_scale;
mod updater;
mod update_restart;
mod native_windows;
mod window_geometry;
mod tab_markers;
mod workspace_split;
mod workspace_style;
mod workspace_tabs;

#[cfg(test)]
mod native_navigation_tests;
mod workspace_events;
mod workspace_history;
mod workspace_lifecycle;
mod workspace_open;
mod toolbar;
mod tab_strip;
mod sidebar_panel;
mod details_panel;
mod history_panel;
mod workspace_ui;
use workspace_ui::FrameFlags;

fn main() -> eframe::Result {
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .run();
    let profile = std::env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .windows(2)
        .find(|a| a[0] == "--data-directory")
        .map(|a| PathBuf::from(&a[1]))
        .filter(|p| p.is_absolute());
    eframe::run_native(
        &strings::text("AppTitle"),
        native_options(),
        Box::new(move |context| Ok(Box::new(Workspace::new(context, profile)))),
    )
}

fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../assets/Shovel.png"
                ))
                .expect("checked application icon"),
            )
            .with_inner_size([1200., 800.])
            .with_min_inner_size([900., 620.]),
        ..Default::default()
    }
}

use eframe::egui::{self, RichText};
use shovel_core::{
    git::{Cursor, Git, History, Page},
    process::Cancellation,
    settings::{Settings, SettingsStore},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

enum Event {
    RestoreHistorical(Box<shovel_core::historical::Restore>),
    RevealFile(PathBuf, String),
    Initialized(
        Box<Settings>,
        Box<SettingsStore>,
        Result<Git, String>,
        Option<String>,
    ),
    SubmoduleOpened(u64, PathBuf, Result<PathBuf, String>),
    Preview(u64, u64, Option<Box<shovel_core::history_cache::Preview>>),
    InitialHistory(u64, u64, Box<Page>),
    CachedIdentity(u64, u64, Result<(), history_view::Failure>),
    Loaded(u64, u64, history_view::Read, bool, Vec<Cursor>),
    Page(u64, u64, Box<Page>, bool, Option<f32>),
    Located(u64, u64, String, bool, Result<Option<(Page, Vec<Cursor>)>, String>),
    Failed(u64, u64, history_view::Failure),
    Saved(Box<SettingsStore>, Result<(), String>),
    PreferencesSaved(Box<SettingsStore>, Box<Settings>, Result<(), String>, u64),
    ToolFinished(Result<(), String>),
}
struct Tab {
    id: u64,
    path: PathBuf,
    qualified_name: Option<String>,
    local_changes: bool,
    history: Option<History>,
    owner_snapshot: Option<shovel_core::git::Snapshot>,
    divergence: divergence::Counter,
    remotes: remotes::Cache,
    sidebar: sidebar::Cache,
    page: Option<Page>,
    selected: Option<String>,
    previous: Vec<Cursor>,
    view: history_view::State,
    loading: bool,
    refresh_again: bool,
    locating: Option<String>,
    locate_cancel: Cancellation,
    scroll_selected: bool,
    error: Option<String>,
    comparison: Option<comparison::Pane>,
}
struct ReferenceMenu {
    owner: u64,
    snapshot: shovel_core::git::Snapshot,
    reference: shovel_core::git::Reference,
    stash_targets: Vec<shovel_core::stashes::Target>,
}
struct Workspace {
    settings: Settings,
    store: Option<SettingsStore>,
    git: Option<Arc<Git>>,
    git_selection: git_selection::Controller,
    repository_picker: Option<Receiver<Option<PathBuf>>>,
    tabs: Vec<Tab>,
    retained_tabs: Vec<Tab>,
    restore_window_layout: bool,
    main_geometry: window_geometry::Geometry,
    selected: usize,
    next_id: u64,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    notice: Option<String>,
    initialized: bool,
    saving: bool,
    preferences_dirty: bool,
    closing: bool,
    pending_exit: bool,
    discard_settings_on_exit: bool,
    read_workers: read_workers::Workers,
    exit_ready: bool,
    confirm_exit_without_save: bool,
    activity_open: bool,
    activity_all: bool,
    auto_fetch: auto_fetch::Controller,
    settings_dialog: Option<settings_ui::Dialog>,
    updater: updater::Controller,
    external_tools_opened: bool,
    tab_drag: Option<(u64, Vec<u64>)>,
    scheduler: shovel_core::scheduler::Scheduler,
    editors: Vec<commit::Editor>,
    file_windows: Vec<file_history::Inspector>,
    draft_store: Option<shovel_core::drafts::Store>,
    operations: operations::Controller,
    branches: branches::Dialogs,
    repository_dialog: Option<repository_menu::Dialog>,
    remotes: remotes::Dialogs,
    initialization: repository_init::Controller,
    stash_views: Vec<stashes::View>,
    history_menu: Option<HistoryMenu>,
    reference_menu: Option<ReferenceMenu>,
    deferred_history: std::collections::VecDeque<Event>,
    tab_markers: tab_markers::Controller,
}
impl Workspace {
    fn new(context: &eframe::CreationContext<'_>, profile: Option<PathBuf>) -> Self {
        caption::install(context);
        let (sender, receiver) = mpsc::channel();
        let output = sender.clone();
        let ctx = context.egui_ctx.clone();
        theme(&ctx, &Settings::default());
        let font_ctx = ctx.clone();
        let read_workers = read_workers::Workers::default();
        avatars::install(&ctx, read_workers.clone());
        let font_lease = read_workers.start_required();
        thread::spawn(move || {
            let _lease = font_lease;
            workspace_style::install_windows_font(&font_ctx);
        });
        let startup_lease = read_workers.start_required();
        thread::spawn(move || {
            let _lease = startup_lease;
            let local = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let directory = profile.unwrap_or_else(|| local.join("ShovelRust/Foundation"));
            let mut store = SettingsStore::new(directory);
            let (settings, notice) = match store.load() {
                Ok(settings) => (settings, None),
                Err(_) => (Settings::default(), Some(strings::text("SettingsInvalid"))),
            };
            let git = Git::discover(None, &Cancellation::default()).map_err(error_text);
            let _ = output.send(Event::Initialized(
                Box::new(settings),
                Box::new(store),
                git,
                notice,
            ));
            ctx.request_repaint();
        });
        Self {
            settings: Settings::default(),
            store: None,
            git: None,
            git_selection: Default::default(),
            repository_picker: None,
            tabs: vec![],
            retained_tabs: vec![],
            restore_window_layout: false,
            main_geometry: Default::default(),
            selected: 0,
            next_id: 1,
            sender,
            receiver,
            notice: None,
            initialized: false,
            saving: false,
            preferences_dirty: false,
            closing: false,
            pending_exit: false,
            discard_settings_on_exit: false,
            read_workers,
            exit_ready: false,
            confirm_exit_without_save: false,
            activity_open: false,
            activity_all: false,
            auto_fetch: Default::default(),
            settings_dialog: None,
            updater: Default::default(),
            external_tools_opened: false,
            tab_drag: None,
            scheduler: Default::default(),
            editors: vec![],
            file_windows: vec![],
            draft_store: None,
            operations: Default::default(),
            branches: Default::default(),
            repository_dialog: None,
            remotes: Default::default(),
            initialization: Default::default(),
            stash_views: vec![],
            history_menu: None,
            reference_menu: None,
            deferred_history: Default::default(),
            tab_markers: Default::default(),
        }
    }

}
fn error_text(error: shovel_core::git::Error) -> String {
    match error {
        shovel_core::git::Error::Command { output, .. } => {
            operations::git_error_message(&strings::text("HistoryFailed"), &output)
        }
        shovel_core::git::Error::MissingGit => strings::text("GitErrorMissingGit"),
        shovel_core::git::Error::Invalid => strings::text("GitErrorInvalidOutput"),
        shovel_core::git::Error::Changed => strings::text("GitErrorChangedDuringRead"),
        shovel_core::git::Error::Io(_) => strings::text("IdentityUnavailable"),
        _ => strings::text("HistoryFailed"),
    }
}
fn theme(ctx: &egui::Context, settings: &Settings) {
    ui_scale::install(ctx);
    let light = settings.get("Appearance").and_then(|v| v.as_u64()) == Some(1);
    workspace_style::apply_accent(ctx, light, workspace_style::AccentPreset::from_settings(settings));
}
fn prime_comparison(tab: &mut Tab, git: &Arc<Git>, settings: &Settings, workers: &read_workers::Workers, ctx: &egui::Context) {
    if tab.comparison.is_some() {
        return;
    }
    let Some(commit) = tab.page.as_ref().and_then(|page| page.entries.iter()
        .find(|entry| Some(&entry.commit.hash) == tab.selected.as_ref()))
    else { return; };
    let mut pane = comparison::Pane::new(tab.path.clone(), git.clone()).with_read_workers(workers.clone());
    pane.details_index = settings.get("RustDetailsTab").and_then(|value| value.as_u64()).unwrap_or(0).min(1) as usize;
    pane.view.side_by_side = settings.get("DiffSideBySide").and_then(|value| value.as_bool()).unwrap_or(false);
    pane.view.font_size = settings.get("DiffFontSize").and_then(|value| value.as_f64()).unwrap_or(12.) as f32;
    pane.select(&commit.commit, ctx);
    tab.comparison = Some(pane);
}

#[cfg(test)]
mod workspace_tests;

#[cfg(test)]
mod submodule_tests;
#[cfg(test)]
mod workspace_interaction_tests;
