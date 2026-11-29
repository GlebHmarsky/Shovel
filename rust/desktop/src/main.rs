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

/// Per-frame state computed once at the top of `Workspace::ui` and read by each panel.
#[derive(Clone, Copy)]
struct FrameFlags {
    popup_was_open: bool,
    activity_was_open: bool,
    sidebar_commit: bool,
    inline_prompt: bool,
    authenticating: bool,
    modal_open: bool,
    shortcuts_blocked: bool,
    shutdown_prompt: bool,
    palette: workspace_style::Palette,
}

impl eframe::App for Workspace {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let activity_was_open = self.activity_open;
        let ctx = ui.ctx().clone();
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        self.branches.read_workers = self.read_workers.clone();
        self.sync_ui_scale(&ctx);
        self.main_geometry.observe(&ctx);
        let sidebar_commit = self.settings.commit_in_workspace();
        let native_editor = self.editors.iter().any(|editor| editor.open && !editor.inline);
        let stash_confirmation = self.stash_views.iter().any(stashes::View::confirming);
        let inline_prompt = self.inline_editor().is_some_and(|i| self.editors[i].has_prompt());
        let authenticating = self.operations.authentication_open();
        let choosing = self.git_selection.busy() || self.repository_picker.is_some()
            || self.editors.iter().any(commit::Editor::native_picker_open);
        let workspace_modal = self.closing
            || self.pending_exit
            || self.confirm_exit_without_save
            || choosing
            || self.settings_dialog.is_some()
            || self.initialization.is_open()
            || native_editor
            || inline_prompt
            || self.updater.open
            || stash_confirmation;
        let file_review = self.tabs.iter().any(|tab| tab.comparison.as_ref().is_some_and(|pane| pane.actions.modal()));
        let workspace_modal = workspace_modal || file_review;
        if !workspace_modal && !self.repository_form_open() {
            self.repository_shortcuts(&ctx);
        }
        let modal_open = workspace_modal || self.repository_form_open();
        let shortcuts_blocked = modal_open;
        if modal_open {
            ui.disable();
        }
        workspace_style::modal_focus(&ctx, modal_open);
        caption::set_modal(modal_open && !self.closing);
        let shutdown_prompt = self.confirm_exit_without_save;
        if authenticating || shutdown_prompt || !native_editor && !stash_confirmation {
            native_windows::block_root(false);
        }
        let workspace_protected = native_editor || stash_confirmation || choosing || self.pending_exit;
        if workspace_protected && !authenticating && !shutdown_prompt && !inline_prompt {
            workspace_style::dim_owner(&ctx);
        }
        if shutdown_prompt {
            let title = strings::text("SettingsSaveFailedStatus");
            let ((exit, stay), dismissed) = workspace_style::show_dialog(
                &ctx, egui::Id::unique("exit-save-failed"), &title, 420., !authenticating, !authenticating, |ui| {
                    workspace_style::dialog_body(ui, |ui| ui.label(strings::text("SettingsSaveFailedQuestion")));
                    workspace_style::dialog_actions(ui, |ui| {
                        let stay = ui.button(strings::text("RustStayOpen")).clicked();
                        let exit = ui.button(strings::text("RustExitWithoutSaving")).clicked();
                        (exit, stay)
                    })
                }
            );
            if exit {
                self.exit_without_saving(&ctx);
            } else if stay || dismissed {
                self.confirm_exit_without_save = false;
                self.pending_exit = false;
                self.discard_settings_on_exit = false;
                self.updater.restart_requested = false;
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if modal_open && !self.closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.close(&ctx);
            }
        }
        if !shortcuts_blocked
            && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::PageDown))
        {
            self.page(true, &ctx);
        }
        if !shortcuts_blocked && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::PageUp))
        {
            self.page(false, &ctx);
        }
        let focused = ctx.input(|i| {
            i.events.iter().any(|event| matches!(event, egui::Event::WindowFocused(true)))
        });
        if focused {
            for tab in &self.tabs {
                self.tab_markers.invalidate(tab.id);
            }
            if self.tabs.get(self.selected).is_some_and(|tab| {
                tab.view
                    .validated
                    .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(30))
                    || tab.view.watch.as_ref().is_none_or(|watch| !watch.available())
            }) {
                self.activate_history(self.selected, &ctx);
            }
        }
        let system_changed = caption::take_system_change();
        if system_changed {
            numbers::refresh();
            dates::invalidate(&ctx);
        }
        if system_changed || focused {
            theme(&ctx, &self.settings);
        }
        if !shortcuts_blocked && !self.tabs.is_empty() {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::W)) {
                self.close_tab(self.tabs[self.selected].id, &ctx);
            } else if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Tab)) {
                let count = self.tabs.len();
                let step = if ctx.input(|i| i.modifiers.shift) {
                    count - 1
                } else {
                    1
                };
                self.select_tab((self.selected + step) % count, &ctx);
            }
        }
        let palette = workspace_style::Palette::current(ui);
        let flags = FrameFlags { popup_was_open, activity_was_open, sidebar_commit, inline_prompt, authenticating, modal_open, shortcuts_blocked, shutdown_prompt, palette };
        self.show_toolbar(ui, ctx.clone(), flags);
        self.show_repository_tabs(ui, ctx.clone(), flags);
        let width = ui.available_width();
        self.show_sidebar(ui, ctx.clone(), flags, width);
        self.show_recovery_banner(ui, !modal_open && !inline_prompt);
        let height = ui.available_height();
        let inline_editor = self.inline_editor();
        self.show_details(ui, ctx.clone(), flags, height, inline_editor);
        self.show_history_panel(ui, ctx.clone(), flags, inline_editor);
        let forms_open = self.closing || self.pending_exit || shutdown_prompt || choosing
            || self.settings_dialog.is_some() || self.initialization.is_open()
            || self.operations.active_modal_open() || self.branches.is_open() || self.remotes.is_open()
            || self.repository_dialog.is_some() || self.updater.open;
        let stash_input = !forms_open && !native_editor && !inline_prompt;
        let root_owner = crate::native_windows::handle(&ctx, egui::ViewportId::ROOT);
        let mut more_windows = vec![];
        for inspector in &mut self.file_windows {
            inspector.configure(self.scheduler.clone(), Some(self.sender.clone()));
            inspector.show(&ctx, root_owner, !forms_open && !authenticating && !shutdown_prompt);
            more_windows.append(&mut inspector.take_windows());
        }
        self.file_windows.retain(|window| window.open);
        self.file_windows.append(&mut more_windows);
        let mut native_owner_blocks = false;
        self.sync_inspector_layouts(false);
        for view in &mut self.stash_views {
            let enabled = stash_input && (!stash_confirmation || view.confirming());
            view.show(&ctx, &mut self.operations, &self.scheduler, enabled);
            native_owner_blocks |= enabled && view.native_modal_visible(&ctx);
        }
        let failure_editor = self.operations.failure_path().and_then(|path| {
            self.editors.iter().position(|editor| {
                editor.open && !editor.inline && Self::same_path(&editor.path, path)
            })
        });
        for (index, editor) in self.editors.iter_mut().enumerate() {
            for inspector in editor.inspector.iter_mut().chain(editor.additional_inspectors.iter_mut()) {
                inspector.configure(self.scheduler.clone(), Some(self.sender.clone()));
            }
            let open = editor.open;
            let enabled = (!forms_open || editor.exit_prompt_open() || editor.native_picker_open())
                && !stash_confirmation && !authenticating && !shutdown_prompt;
            let show_failure = enabled && !editor.has_prompt()
                && !editor.native_picker_open() && failure_editor == Some(index);
            if !authenticating && editor.inline && editor.exit_prompt_open() {
                editor.show_leave_prompt(&ctx);
            }
            editor.show(
                &ctx,
                enabled,
                |ctx| {
                    if show_failure {
                        self.operations.show_failure(ctx);
                    }
                },
            );
            for inspector in editor.inspector.iter_mut().chain(editor.additional_inspectors.iter_mut()) {
                self.file_windows.append(&mut inspector.take_windows());
            }
            native_owner_blocks |= enabled && editor.native_modal_visible(&ctx);
            if open && !editor.open {
                editor.save_layout(&mut self.settings);
                self.preferences_dirty = true;
            }
        }
        native_windows::block_root(native_owner_blocks);
        for editor in &mut self.editors {
            if let Some(context) = editor.take_continue_request()
                && let Some(git) = &self.git
            {
                recovery_ui::submit_continue(&mut self.operations, &context.repository, git, &self.scheduler, &ctx);
            }
        }
        if !self.closing && !authenticating && !shutdown_prompt {
            self.initialization.show(
                &ctx,
                self.git.as_ref(),
                &self.scheduler,
                self.tabs.get(self.selected).map(|t| t.id),
                &self.operations,
            );
            self.settings_window(&ctx);
        }
        let update_blocked = self.initialization.picking
            || self.scheduler.has_accepted_work()
            || self.saving
            || self
                .editors
                .iter()
                .any(|e| e.blocks_exit() || e.unsaved_conflict() || e.native_picker_open());
        if !authenticating && !shutdown_prompt {
            self.show_repository_dialog(&ctx);
        }
        if !modal_open {
            repository_menu::show_help(&ctx);
        }
        let can_show_update = !authenticating && !shutdown_prompt && !choosing
            && !native_editor && !stash_confirmation && !inline_prompt
            && self.settings_dialog.is_none() && !self.initialization.is_open()
            && !self.branches.is_open() && !self.remotes.is_open()
            && self.repository_dialog.is_none() && !self.operations.modal_open();
        if can_show_update || !self.updater.open {
            self.updater.show(&ctx, update_blocked, self.external_tools_opened);
        }
        if self.updater.restart_requested && !self.closing {
            self.close(&ctx);
        }

        let can_show_options = !self.closing && !self.pending_exit && !shutdown_prompt && !authenticating
            && !choosing && !native_editor && !inline_prompt && !stash_confirmation
            && self.settings_dialog.is_none() && !self.initialization.is_open()
            && self.repository_dialog.is_none();
        if can_show_options && !self.remotes.is_open() {
            self.operations.open_ready_branch(&mut self.branches);
            if !self.branches.is_open() {
                self.preferences_dirty |= self.operations.options_dialog(
                    &ctx,
                    &mut self.settings,
                    self.git.as_ref(),
                    &self.scheduler,
                );
            }
        }
        if can_show_options && !self.operations.active_modal_open() {
            let remotes_open = self.remotes.is_open();
            if remotes_open {
                self.remotes.show(&ctx, self.git.as_ref(), &mut self.operations, &self.scheduler, true);
            } else {
                self.branches.show(&ctx, self.git.as_ref(), &mut self.operations, &self.scheduler, true);
            }
        }
        if !modal_open && failure_editor.is_none() {
            self.operations.show_failure(&ctx);
        }
        self.operations.show_prompt(&ctx);
        if popup_was_open && !egui::Popup::is_any_open(&ctx) {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod workspace_tests;

#[cfg(test)]
mod submodule_tests;
#[cfg(test)]
mod workspace_interaction_tests;
