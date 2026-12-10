use crate::{strings::text, workspace_style::Palette};
use eframe::egui;
use shovel_core::settings::Settings;
use std::{
    collections::HashMap,
    ffi::OsString,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
};
/// What an Open In launch handed off: the started process, when Shovel can wait for it.
pub struct Handoff {
    pub command: String,
    pub child: Option<Child>,
    /// Git for Windows' `git-bash.exe` waits for its terminal, so its exit is the
    /// end of the console session. Editors may hand off to an existing instance.
    pub tracked: bool,
}
pub struct Launched {
    pub id: u64,
    pub kind: &'static str,
    pub path: PathBuf,
    /// A [`crate::workspace::Event::ToolExited`] follows when the process ends.
    pub watched: bool,
    pub result: Result<Handoff, String>,
}
pub struct Session {
    pub kind: &'static str,
    pub path: PathBuf,
    pub sequence: u64,
    pub tracked: bool,
}
/// Open In handoffs: launches still starting (one per tool and repository, so a
/// repeated click does not open a second window) and started processes still waited on.
#[derive(Default)]
pub struct Sessions {
    next: u64,
    launching: HashMap<u64, (&'static str, String)>,
    running: HashMap<u64, Session>,
}
impl Sessions {
    pub fn begin(&mut self, kind: &'static str, path: &Path) -> Option<u64> {
        let key = (kind, shovel_core::case::path_key(path));
        if self.launching.values().any(|launching| *launching == key) {
            return None;
        }
        self.next += 1;
        self.launching.insert(self.next, key);
        Some(self.next)
    }
    pub fn launched(&mut self, id: u64) {
        self.launching.remove(&id);
    }
    pub fn watch(&mut self, id: u64, session: Session) {
        self.running.insert(id, session);
    }
    pub fn exited(&mut self, id: u64) -> Option<Session> {
        self.running.remove(&id)
    }
    /// A console Shovel opened is still open, so Git may still be running in it.
    pub fn consoles_open(&self) -> bool {
        self.running.values().any(|session| session.tracked)
    }
}
/// The Activity label of an Open In destination.
pub fn label(kind: &str) -> &'static str {
    if kind == "Bash" {
        return "ConsoleCaption";
    }
    TOOLS
        .iter()
        .find(|(tool, _)| *tool == kind)
        .map_or("WorkspaceOpenIn", |(_, label)| label)
}
const TOOLS: &[(&str, &str)] = &[
    ("Explorer", "WorkspaceExplorer"),
    ("Rider", "WorkspaceRider"),
    ("Code", "WorkspaceCode"),
    ("VisualStudio", "RustVisualStudio"),
];

pub fn toolbar(ui: &mut egui::Ui, enabled: bool) -> Option<&'static str> {
    let mut target = None;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            let button = |key| {
                let width = ui
                    .painter()
                    .layout_no_wrap(
                        text(key),
                        egui::FontId::proportional(crate::workspace_style::type_scale::SMALL),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x;
                egui::Button::new("")
                    .min_size(egui::vec2(width + 2. * crate::workspace_style::spacing::BUTTON_PADDING.x, crate::workspace_style::TOOLBAR_HEIGHT))
                    .frame_when_inactive(false)
            };
            let console_button = button("ConsoleCaption");
            let open_button = button("WorkspaceOpenIn").min_size(egui::vec2(
                ui.painter().layout_no_wrap(text("WorkspaceOpenIn"), egui::FontId::proportional(crate::workspace_style::type_scale::SMALL), egui::Color32::WHITE).size().x + 2. * crate::workspace_style::spacing::BUTTON_PADDING.x + 14.,
                crate::workspace_style::TOOLBAR_HEIGHT,
            ));
            let console = ui.add(console_button);
            icon(
                ui,
                &console,
                "WorkspaceConsole",
                "ConsoleCaption",
                crate::workspace_style::icon::TERMINAL_WINDOW,
                false,
            );
            if console.clicked() && !repeated_click(ui, &console) {
                target = Some("Bash");
            }
            let (open, _) =
                egui::containers::menu::MenuButton::from_button(open_button).ui(ui, |ui| {
                    for &(kind, label) in TOOLS {
                        if ui.button(text(label)).clicked() {
                            target = Some(kind);
                            ui.close();
                        }
                    }
                });
            icon(
                ui,
                &open,
                "WorkspaceOpenIn",
                "WorkspaceOpenIn",
                crate::workspace_style::icon::ARROW_BEND_UP_RIGHT,
                true,
            );
        });
    });
    target
}

/// The second and third clicks of a double or triple click on the same button
/// would open another console window; only the first one launches.
fn repeated_click(ui: &egui::Ui, response: &egui::Response) -> bool {
    let id = response.id.with("last-click");
    let now = ui.input(|input| input.time);
    let delay = ui.ctx().options(|options| options.input_options.max_double_click_delay);
    let last = ui.data_mut(|data| data.get_temp::<f64>(id));
    ui.data_mut(|data| data.insert_temp(id, now));
    last.is_some_and(|last| now - last < delay)
}

fn icon(
    ui: &egui::Ui,
    response: &egui::Response,
    label: &str,
    caption: &str,
    glyph: char,
    menu: bool,
) {
    let same = label == caption;
    let label = text(label);
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    // A tooltip only when it says more than the caption under the icon.
    if !same {
        response.clone().on_hover_text(label);
    }
    let color = if enabled {
        ui.style().interact(response).fg_stroke.color
    } else {
        Palette::current(ui).disabled
    };
    crate::workspace_style::paint_icon(ui, egui::pos2(response.rect.center().x, response.rect.top() + 11.), glyph, 20., color);
    let caption = ui.painter().text(
        egui::pos2(response.rect.center().x, response.rect.bottom() - 1.),
        egui::Align2::CENTER_BOTTOM,
        text(caption),
        egui::FontId::proportional(crate::workspace_style::type_scale::SMALL),
        color,
    );
    if menu {
        // Like Fork: a small chevron after the caption marks the dropdown.
        let chevron = egui::pos2(caption.right() + 6., caption.center().y);
        crate::workspace_style::paint_icon(ui, chevron, crate::workspace_style::icon::CARET_DOWN, 9., color);
    }
}

/// Starts the tool on a worker. The started process is returned, not waited on.
pub fn launch(kind: &str, root: &Path, settings: &Settings) -> Result<Handoff, String> {
    if !root.is_dir() {
        return Err(crate::strings::text("RepositoryUnavailable"));
    }
    if kind == "Explorer" {
        crate::file_shell::launch(&crate::file_shell::Target {
            path: root.to_owned(),
            select_in_explorer: false,
            missing_file_folder: false,
        })
        .map_err(crate::strings::text)?;
        return Ok(Handoff {
            command: root.display().to_string(),
            child: None,
            tracked: false,
        });
    }
    let key = format!("{kind}Executable");
    let configured = settings.get(&key).and_then(|v| v.as_str()).unwrap_or("");
    let executable = if !configured.is_empty() {
        Some(PathBuf::from(configured))
    } else {
        discover(kind)
    };
    let exe = executable
        .filter(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| crate::strings::text("RustToolMissing"))?;
    let target = if matches!(kind, "Rider" | "VisualStudio") {
        let mut solutions = std::fs::read_dir(root)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "sln" || x == "slnx"))
            .collect::<Vec<_>>();
        solutions.sort();
        if solutions.len() == 1 {
            solutions.remove(0)
        } else {
            root.to_owned()
        }
    } else {
        root.to_owned()
    };
    let tracked = kind == "Bash"
        && exe
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("git-bash.exe"));
    let mut command = Command::new(&exe);
    command.current_dir(root);
    let argument = if kind == "Bash" {
        let mut directory = OsString::from("--cd=");
        directory.push(root);
        directory
    } else {
        target.into_os_string()
    };
    let description = format!(
        "\"{}\" \"{}\"",
        exe.display(),
        argument.to_string_lossy()
    );
    command.arg(argument);
    command.creation_flags(0x00000008);
    let child = shovel_core::process::spawn_external(&mut command)
        .map_err(|_| crate::strings::text("RustToolFailed"))?;
    Ok(Handoff {
        command: description,
        child: Some(child),
        tracked,
    })
}
pub(crate) fn discover(kind: &str) -> Option<PathBuf> {
    let program = std::env::var_os("ProgramFiles").map(PathBuf::from)?;
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut candidates = match kind {
        "Code" => vec![
            local.join("Programs/Microsoft VS Code/Code.exe"),
            program.join("Microsoft VS Code/Code.exe"),
        ],
        "Bash" => vec![
            program.join("Git/git-bash.exe"),
            local.join("Programs/Git/git-bash.exe"),
        ],
        "Rider" => vec![local.join("Programs/Rider/bin/rider64.exe")],
        _ => vec![],
    };
    if kind == "Rider" {
        for base in [program.join("JetBrains"), local.join("Programs")] {
            if let Ok(entries) = std::fs::read_dir(base) {
                let mut dirs = entries
                    .filter_map(Result::ok)
                    .filter(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .starts_with("rider")
                    })
                    .map(|e| e.path().join("bin/rider64.exe"))
                    .collect::<Vec<_>>();
                dirs.sort();
                dirs.reverse();
                candidates.extend(dirs);
            }
        }
    }
    if kind == "VisualStudio" {
        for year in ["2026", "2022", "2019"] {
            for edition in ["Enterprise", "Professional", "Community"] {
                candidates.push(program.join(format!(
                    "Microsoft Visual Studio/{year}/{edition}/Common7/IDE/devenv.exe"
                )));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_in_asks_for_a_destination_and_console_selects_bash() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let frame = |events| {
            let mut target = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| target = toolbar(ui, true),
            );
            let buttons = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    Some((
                        node.label()?.to_owned(),
                        egui::pos2(
                            (bounds.x0 + bounds.x1) as f32 / 2.,
                            (bounds.y0 + bounds.y1) as f32 / 2.,
                        ),
                    ))
                })
                .collect::<std::collections::HashMap<_, _>>();
            output.drop_without_applying_deltas();
            (buttons, target)
        };
        let click = |pos| {
            frame(vec![egui::Event::PointerMoved(pos)]);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![button(true)]);
            frame(vec![button(false)]).1
        };
        let (buttons, _) = frame(vec![]);
        let open_in = buttons["Open In..."];
        let console = buttons["Console (Git Bash)"];
        assert!(open_in.x < console.x && console.x > 850.);
        assert_eq!(click(open_in), None);
        let (choices, _) = frame(vec![]);
        assert!(choices.contains_key("Open in Visual Studio Code"));
        assert_eq!(click(choices["Open in File Explorer"]), Some("Explorer"));
        assert_eq!(click(console), Some("Bash"));
        // The second click of a double click opens no second console; a later click does.
        assert_eq!(click(console), None);
        for _ in 0..20 {
            frame(vec![]);
        }
        assert_eq!(click(console), Some("Bash"));
    }

    /// A stand-in tool: this test binary, waiting for `release` in its directory.
    #[test]
    fn tool_fixture() {
        let Some(directory) = std::env::var_os("SHOVEL_TOOL_FIXTURE").map(PathBuf::from) else {
            return;
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !directory.join("release").exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::process::exit(std::fs::read_to_string(directory.join("code")).unwrap().parse().unwrap());
    }

    fn fake_tool(directory: &Path, code: i32) -> Child {
        std::fs::write(directory.join("code"), code.to_string()).unwrap();
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "repository_tools::tests::tool_fixture"])
            .env("SHOVEL_TOOL_FIXTURE", directory)
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn only_git_bash_consoles_are_tracked_sessions() {
        let directory = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        for (kind, name, tracked) in [("Bash", "git-bash.exe", true), ("Bash", "wt.exe", false), ("Code", "Code.exe", false)] {
            // The test binary under a tool's name; its test harness exits at once.
            let tool = directory.path().join(name);
            std::fs::hard_link(std::env::current_exe().unwrap(), &tool).unwrap();
            settings.set(format!("{kind}Executable"), serde_json::json!(tool));
            let mut handoff = launch(kind, directory.path(), &settings).unwrap();
            assert_eq!(handoff.tracked, tracked, "{name}");
            assert!(handoff.command.contains(name));
            handoff.child.take().unwrap().wait().unwrap();
        }
    }

    #[test]
    fn open_in_absorbs_repeats_tracks_consoles_and_reports_failing_exits() {
        let ctx = egui::Context::default();
        let mut app = crate::workspace_interaction_tests::workspace();
        app.tabs.clear();
        let (console, editor) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let until = |app: &mut crate::Workspace, done: &dyn Fn(&crate::Workspace) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !done(app) {
                assert!(std::time::Instant::now() < deadline, "tool session did not settle");
                app.receive(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let (release, starting) = std::sync::mpsc::channel::<()>();
        let directory = console.path().to_owned();
        assert!(app.open_tool_with("Bash", console.path().into(), &ctx, move || {
            starting.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
            let child = Some(fake_tool(&directory, 1));
            Ok(Handoff { command: "git-bash.exe".into(), child, tracked: true })
        }));
        // A repeated click while the console is still starting opens nothing.
        assert!(!app.open_tool_with("Bash", console.path().into(), &ctx, || unreachable!()));
        release.send(()).unwrap();
        until(&mut app, &|app| app.operations.tools.consoles_open());
        assert!(app.tools_opened() && !app.external_tools_opened);
        let summary = |app: &crate::Workspace, path: &Path| app.operations.summary(path).unwrap();
        assert_eq!(summary(&app, console.path()), format!("{} · {}", text("ConsoleCaption"), text("ToolSessionOpen")));

        let directory = editor.path().to_owned();
        assert!(app.open_tool_with("Code", editor.path().into(), &ctx, move || {
            let child = Some(fake_tool(&directory, 3));
            Ok(Handoff { command: "Code.exe".into(), child, tracked: false })
        }));
        until(&mut app, &|app| app.external_tools_opened);
        std::fs::write(console.path().join("release"), "").unwrap();
        std::fs::write(editor.path().join("release"), "").unwrap();
        until(&mut app, &|app| {
            !app.operations.tools.consoles_open()
                && app.operations.summary(editor.path()).is_some_and(|s| s.contains('3'))
        });
        // A console's exit code is its last command's status, not a failure.
        assert_eq!(summary(&app, console.path()), format!("{} · {}", text("ConsoleCaption"), strings_format_exit(1)));
        assert_eq!(app.operations.failures(), vec![text("WorkspaceCode")]);
        assert!(app.tools_opened(), "an editor may still run Git elsewhere");
    }

    fn strings_format_exit(code: i32) -> String {
        crate::strings::format("ToolSessionExited", &[&code.to_string()])
    }
}
