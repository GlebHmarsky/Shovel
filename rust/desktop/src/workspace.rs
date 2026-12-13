//! Workspace state: open tabs, background events and shared helpers.
use super::*;

pub(crate) enum Event {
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
    InitialHistory(u64, u64, Box<HistoryIndex>),
    CachedIdentity(u64, u64, Result<(), history_view::Failure>),
    /// A history read; its rows keep streaming as `Rows` of the same generation
    /// unless they are complete.
    Loaded(u64, u64, history_view::Read, bool),
    /// Sent just before the `Loaded` of the same read; `Loaded` then uses it
    /// instead of reading the remote configuration again.
    Remotes(u64, u64, history_view::Remotes),
    /// The first rows of a changed History filter; the rest stream as `Rows`.
    Filtered(u64, u64, Box<HistoryIndex>),
    /// The next rows of the stream started by read generation `u64`.
    Rows(u64, u64, Box<HistoryIndex>),
    /// That stream ended: every row was listed, or the error that stopped it.
    RowsDone(u64, u64, Result<(), String>),
    /// Rows that stream will list in all, counted by Git while it runs.
    RowCount(u64, u64, usize),
    /// The whole message of a commit past the rows that keep theirs.
    Message(u64, String, Option<String>),
    Failed(u64, u64, history_view::Failure),
    Saved(Box<SettingsStore>, Result<(), String>),
    PreferencesSaved(Box<SettingsStore>, Box<Settings>, Result<(), String>, u64),
    ToolFinished(Result<(), String>),
    /// An Open In launch finished starting (or failed to start).
    ToolLaunched(Box<repository_tools::Launched>),
    /// A started Open In process ended, with its exit code.
    ToolExited(u64, Option<i32>),
}
pub(crate) struct Tab {
    pub(crate) id: u64,
    pub(crate) path: PathBuf,
    pub(crate) qualified_name: Option<String>,
    pub(crate) local_changes: bool,
    pub(crate) history: Option<History>,
    pub(crate) owner_snapshot: Option<shovel_core::git::Snapshot>,
    pub(crate) divergence: divergence::Counter,
    pub(crate) remotes: remotes::Cache,
    pub(crate) sidebar: sidebar::Cache,
    pub(crate) rows: Option<history_rows::Rows>,
    pub(crate) selected: Option<String>,
    pub(crate) view: history_view::State,
    pub(crate) loading: bool,
    pub(crate) refresh_again: bool,
    /// A commit to select once the stream lists it, and whether it is a stash.
    pub(crate) locating: Option<(String, bool)>,
    pub(crate) scroll_selected: bool,
    pub(crate) error: Option<String>,
    pub(crate) comparison: Option<comparison::Pane>,
}
pub(crate) struct ReferenceMenu {
    pub(crate) owner: u64,
    pub(crate) snapshot: shovel_core::git::Snapshot,
    pub(crate) reference: shovel_core::git::Reference,
    pub(crate) stash_targets: Vec<shovel_core::stashes::Target>,
}
pub(crate) struct Workspace {
    pub(crate) settings: Settings,
    pub(crate) store: Option<SettingsStore>,
    pub(crate) git: Option<Arc<Git>>,
    pub(crate) git_selection: git_selection::Controller,
    pub(crate) repository_picker: Option<Receiver<Option<PathBuf>>>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) retained_tabs: Vec<Tab>,
    pub(crate) restore_window_layout: bool,
    pub(crate) main_geometry: window_geometry::Geometry,
    /// The layout startup applied to the still-hidden window, until settings load.
    pub(crate) startup_layout: Option<window_geometry::startup::MainLayout>,
    pub(crate) selected: usize,
    pub(crate) next_id: u64,
    pub(crate) sender: Sender<Event>,
    pub(crate) receiver: Receiver<Event>,
    /// A close's waiting text, a line in a fixed place (`notice_dialog::show_wait_line`).
    pub(crate) notice: Option<String>,
    /// Errors and refusals, shown one at a time in a modal with OK.
    pub(crate) errors: notice_dialog::Queue,
    /// An Open In tool failed to start; shown in a modal, never as header text.
    pub(crate) tool_error: Option<String>,
    pub(crate) initialized: bool,
    pub(crate) saving: bool,
    pub(crate) preferences_dirty: bool,
    pub(crate) closing: bool,
    pub(crate) pending_exit: bool,
    pub(crate) discard_settings_on_exit: bool,
    pub(crate) read_workers: read_workers::Workers,
    pub(crate) exit_ready: bool,
    pub(crate) confirm_exit_without_save: bool,
    pub(crate) activity_open: bool,
    pub(crate) activity_all: bool,
    pub(crate) auto_fetch: auto_fetch::Controller,
    /// The rare Git LFS store checks behind the toolbar's LFS bar.
    pub(crate) lfs: lfs_status::Controller,
    pub(crate) settings_dialog: Option<settings_ui::Dialog>,
    /// The Workspaces dialog (toolbar → Workspaces → Configure…), while open.
    pub(crate) workspaces_dialog: Option<crate::workspaces::Dialog>,
    /// The window title last sent to Windows.
    pub(crate) window_title: String,
    /// Repository settings for one tab, while open.
    pub(crate) repository_settings: Option<crate::repository_settings::Dialog>,
    pub(crate) updater: updater::Controller,
    pub(crate) external_tools_opened: bool,
    pub(crate) tab_drag: Option<(u64, Vec<u64>)>,
    pub(crate) scheduler: shovel_core::scheduler::Scheduler,
    pub(crate) editors: Vec<commit::Editor>,
    pub(crate) file_windows: Vec<file_history::Inspector>,
    pub(crate) draft_store: Option<shovel_core::drafts::Store>,
    pub(crate) operations: operations::Controller,
    pub(crate) branches: branches::Dialogs,
    pub(crate) repository_dialog: Option<repository_menu::Dialog>,
    pub(crate) rebase_editor: Option<Box<rebase_editor::Editor>>,
    /// Closed editors whose plans wait or run, kept until Git rewrites the branch.
    pub(crate) parked_rebase_editors: Vec<rebase_editor::Parked>,
    pub(crate) remotes: remotes::Dialogs,
    pub(crate) initialization: repository_init::Controller,
    pub(crate) stash_views: Vec<stashes::View>,
    pub(crate) reflog_views: Vec<reflog::View>,
    pub(crate) history_menu: Option<HistoryMenu>,
    pub(crate) reference_menu: Option<ReferenceMenu>,
    pub(crate) deferred_history: std::collections::VecDeque<Event>,
    pub(crate) tab_markers: tab_markers::Controller,
}
/// The profile folder: an explicit `--data-directory`, or the per-user default.
pub(crate) fn profile_directory(profile: Option<PathBuf>) -> PathBuf {
    profile.unwrap_or_else(|| {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("ShovelRust/Foundation")
    })
}
impl Workspace {
    #[cfg(test)]
    pub(crate) fn new(context: &eframe::CreationContext<'_>, profile: Option<PathBuf>) -> Self {
        Self::starting(context, workspace_startup::Startup::begin(profile))
    }

    /// The workspace with the saved settings, tabs and fonts applied before its first
    /// frame when `startup` delivers them within its bounded wait (see `workspace_startup`).
    pub(crate) fn starting(
        context: &eframe::CreationContext<'_>,
        mut startup: workspace_startup::Startup,
    ) -> Self {
        caption::install(context);
        window_move::install(caption::root(), &context.egui_ctx);
        let (sender, receiver) = mpsc::channel();
        let ctx = context.egui_ctx.clone();
        // The saved look even for frames before Git is known; never the default theme.
        match startup.settings() {
            Some(settings) => {
                ui_scale::set(&ctx, settings.ui_scale() as f32);
                theme(&ctx, settings);
            }
            None => theme(&ctx, &Settings::default()),
        }
        let font_ctx = ctx.clone();
        let read_workers = read_workers::Workers::default();
        avatars::install(&ctx, read_workers.clone());
        let font_lease = read_workers.start_required();
        let (fonts_done, fonts) = mpsc::channel();
        thread::spawn(move || {
            let _lease = font_lease;
            workspace_style::install_windows_font(&font_ctx);
            let _ = fonts_done.send(());
        });
        startup.wait_for(&fonts);
        let ready = match startup.finish() {
            Ok(ready) => Some(ready),
            Err(startup) => {
                let output = sender.clone();
                let ctx = ctx.clone();
                let startup_lease = read_workers.start_required();
                thread::spawn(move || {
                    let _lease = startup_lease;
                    let (loaded, git) = startup.complete();
                    let _ = output.send(Event::Initialized(
                        Box::new(loaded.settings),
                        Box::new(loaded.store),
                        git,
                        loaded.notice,
                    ));
                    ctx.request_repaint();
                });
                None
            }
        };
        let mut workspace = Self::empty(sender, receiver, read_workers);
        if let Some((loaded, git)) = ready {
            workspace.initialize(loaded.settings, loaded.store, git, loaded.notice, &ctx);
        }
        workspace
    }

    fn empty(sender: Sender<Event>, receiver: Receiver<Event>, read_workers: read_workers::Workers) -> Self {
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
            startup_layout: None,
            selected: 0,
            next_id: 1,
            sender,
            receiver,
            notice: None,
            errors: Default::default(),
            tool_error: None,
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
            lfs: Default::default(),
            settings_dialog: None,
            workspaces_dialog: None,
            window_title: String::new(),
            repository_settings: None,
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
            rebase_editor: None,
            parked_rebase_editors: vec![],
            remotes: Default::default(),
            initialization: Default::default(),
            stash_views: vec![],
            reflog_views: vec![],
            history_menu: None,
            reference_menu: None,
            deferred_history: Default::default(),
            tab_markers: Default::default(),
        }
    }

}
pub(crate) fn error_text(error: shovel_core::git::Error) -> String {
    match error {
        shovel_core::git::Error::Command { output, .. } => {
            operations::git_error_message(&strings::text("HistoryFailed"), &output)
        }
        shovel_core::git::Error::MissingGit => strings::text("GitErrorMissingGit"),
        shovel_core::git::Error::Invalid => strings::text("GitErrorInvalidOutput"),
        shovel_core::git::Error::Changed => strings::text("GitErrorChangedDuringRead"),
        shovel_core::git::Error::Io(_) => strings::text("IdentityUnavailable"),
        shovel_core::git::Error::Graph(shovel_core::graph::GraphError::TooWide) => {
            strings::text("GitErrorHistoryTooWide")
        }
        _ => strings::text("HistoryFailed"),
    }
}
pub(crate) fn theme(ctx: &egui::Context, settings: &Settings) {
    ui_scale::install(ctx);
    let light = settings.get("Appearance").and_then(|v| v.as_u64()) == Some(1);
    workspace_style::apply_accent(ctx, light, workspace_style::AccentPreset::from_settings(settings));
}
pub(crate) fn prime_comparison(tab: &mut Tab, git: &Arc<Git>, settings: &Settings, workers: &read_workers::Workers, ctx: &egui::Context) {
    if tab.comparison.is_some() {
        return;
    }
    let Some(commit) = tab.rows.as_ref().zip(tab.selected.as_ref()).and_then(|(rows, hash)| rows.commit(hash))
    else { return; };
    let mut pane = comparison::Pane::new(tab.path.clone(), git.clone()).with_read_workers(workers.clone());
    pane.details_index = settings.get("RustDetailsTab").and_then(|value| value.as_u64()).unwrap_or(0).min(1) as usize;
    pane.view.side_by_side = settings.get("DiffSideBySide").and_then(|value| value.as_bool()).unwrap_or(false);
    pane.view.font_size = settings.get("DiffFontSize").and_then(|value| value.as_f64()).unwrap_or(12.) as f32;
    pane.select(&commit, ctx);
    tab.comparison = Some(pane);
}
