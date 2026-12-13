#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod activity_output;
mod activity_record;
mod git_progress;
mod auto_fetch;
mod avatar_provider;
mod avatars;
mod branches;
mod caption;
mod caret;
mod commit;
mod commit_summary;
mod comparison;
mod context_menu;
mod conflict;
mod dates;
mod diff_view;
mod divergence;
mod file_history;
mod file_picker;
mod file_shell;
mod frame_probe;
mod git_identity;
mod git_selection;
mod header_status;
mod history_cache;
mod history_filter;
mod history_menu;
mod history_review;
use history_menu::HistoryMenu;
mod history_row;
mod history_rows;
mod history_view;
mod image_diff;
mod historical_files;
mod lfs_status;
mod management;
mod notice_dialog;
mod numbers;
mod operations;
mod path_text;
mod read_workers;
mod remotes;
mod renderer;
mod repository_init;
mod repository_menu;
mod rebase_editor;
mod recovery_ui;
mod reflog;
mod repository_tools;
mod repository_watch;
mod repository_settings;
mod settings_tools;
mod settings_ui;
mod sidebar;
mod stashes;
mod strings;
mod ui_scale;
mod updater;
mod update_check;
mod update_download;
mod update_offer;
mod update_restart;
mod update_transfer;
mod native_windows;
mod window_geometry;
mod window_move;
mod tab_markers;
mod tab_memory;
mod workspace_split;
mod workspace_style;
mod workspace_tabs;
mod workspaces;

#[cfg(test)]
mod native_navigation_tests;
mod workspace_events;
mod workspace_history;
mod workspace_lifecycle;
mod workspace_startup;
mod workspace_open;
mod toolbar;
mod tab_strip;
mod sidebar_panel;
mod details_panel;
mod history_panel;
mod workspace_ui;
mod workspace;
use workspace::{Event, ReferenceMenu, Tab, Workspace, error_text, prime_comparison, theme};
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
    // Before the event loop exists: start the settings and Git reads and wait (bounded,
    // see `workspace_startup`) for the settings, so the hidden window gets its saved layout
    // and the first frame already has the saved look and tabs.
    let mut startup = workspace_startup::Startup::begin(profile.clone());
    let layout = startup
        .settings()
        .map(window_geometry::startup::MainLayout::from_settings)
        .unwrap_or_default();
    let startup = std::rc::Rc::new(std::cell::RefCell::new(Some(startup)));
    renderer::run(|attempt| {
        let (profile, attempt) = (profile.clone(), attempt.clone());
        let startup = startup.clone();
        let mut options = native_options(&attempt);
        options.viewport = options.viewport.with_inner_size(layout.size);
        let surface = options.wgpu_options.surface;
        eframe::run_native(
            &strings::text("AppTitle"),
            options,
            Box::new(move |context| {
                renderer::created();
                // A renderer fallback after a failed first attempt starts the reads again.
                let startup = startup.borrow_mut().take();
                let startup = startup.unwrap_or_else(|| workspace_startup::Startup::begin(profile));
                let mut app = Workspace::starting(context, startup);
                app.place_main_window_before_show(layout);
                let (status, output) = renderer::describe(context.wgpu_render_state.as_ref(), &attempt);
                app.operations.record_graphics(status, output);
                let keys = shovel_core::updates::keys::built_in();
                if let Some((status, output)) = update_check::ignored_keys_report(keys) {
                    app.operations.record_update_keys(status, output);
                }
                Ok(frame_probe::wrap(Box::new(app), context, &attempt, surface))
            }),
        )
    })
}

fn native_options(attempt: &renderer::Attempt) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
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
    };
    renderer::configure(&mut options, attempt);
    options
}

use eframe::egui::{self, RichText};
use shovel_core::{
    git::{Entry, Git, History},
    history_index::HistoryIndex,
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

#[cfg(test)]
mod dialog_keyboard_tests;
#[cfg(test)]
mod workspace_tests;

#[cfg(test)]
mod submodule_tests;
#[cfg(test)]
mod workspace_interaction_tests;
/// ShovelAskPass.exe beside the test binaries (`<target>/debug`), wherever `CARGO_TARGET_DIR` puts them.
#[cfg(test)]
pub(crate) fn test_askpass() -> std::path::PathBuf {
    let test = std::env::current_exe().unwrap();
    test.parent().and_then(std::path::Path::parent).unwrap().join("ShovelAskPass.exe")
}
#[cfg(test)]
mod workspace_tabs_tests;
#[cfg(test)]
mod workspace_layout_tests;
#[cfg(test)]
mod menu_bar_tests;
#[cfg(test)]
mod workspace_sidebar_tests;
#[cfg(test)]
mod workspace_history_actions_tests;
#[cfg(test)]
mod workspace_conflict_tests;
#[cfg(test)]
mod workspace_shutdown_tests;
#[cfg(test)]
mod screenshots;
#[cfg(test)]
mod screenshot_scenes;
#[cfg(test)]
mod accessibility_audit_tests;
#[cfg(test)]
mod windows10_tests;
#[cfg(test)]
mod idle_tests;
