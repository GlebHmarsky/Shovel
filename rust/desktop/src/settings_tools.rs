//! Settings → Tools: the Open in applications and the external merge tool. What is
//! installed is found on a worker when Settings opens (file checks and one `git config`
//! read), never on the UI thread; until it arrives the page shows the saved values.
use crate::settings_ui::{form_row, section};
use crate::strings::text;
use eframe::egui;
use serde_json::json;
use shovel_core::{
    conflicts::ToolSettings,
    git::Git,
    process::{self, Cancellation, Lifetime},
    settings::Settings,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

/// The Open in applications: settings key, label and the kind `repository_tools` launches.
const OPEN_IN: [(&str, &str, &str); 4] = [
    ("RiderExecutable", "SettingsRiderApp", "Rider"),
    ("CodeExecutable", "SettingsCodeApp", "Code"),
    ("BashExecutable", "SettingsBashApp", "Bash"),
    ("VisualStudioExecutable", "RustVisualStudio", "VisualStudio"),
];

/// A merge tool Shovel knows how to start: Git's own support for it (`git mergetool
/// --tool=<id>`) or, for editors Git does not know, a command. `id` marks a saved choice
/// as this preset, in `ToolSettings::tool_name`.
struct Preset {
    id: &'static str,
    label: &'static str,
    /// `Some(arguments)` for a command preset; `{exe}` is the executable.
    command: Option<&'static str>,
}

const PRESETS: [Preset; 9] = [
    Preset { id: "vscode", label: "Visual Studio Code", command: Some("\"{exe}\" --wait --merge \"$REMOTE\" \"$LOCAL\" \"$BASE\" \"$MERGED\"") },
    Preset { id: "rider", label: "Rider", command: Some("\"{exe}\" merge \"$LOCAL\" \"$REMOTE\" \"$BASE\" \"$MERGED\"") },
    Preset { id: "vsdiffmerge", label: "Visual Studio", command: Some("\"{exe}\" \"$REMOTE\" \"$LOCAL\" \"$BASE\" \"$MERGED\" //m") },
    Preset { id: "winmerge", label: "WinMerge", command: None },
    Preset { id: "kdiff3", label: "KDiff3", command: None },
    Preset { id: "bc", label: "Beyond Compare", command: None },
    Preset { id: "meld", label: "Meld", command: None },
    Preset { id: "p4merge", label: "P4Merge", command: None },
    Preset { id: "tortoisemerge", label: "TortoiseGitMerge", command: None },
];

/// Where each preset's executable usually is, first match wins.
fn preset_candidates(id: &str, open_in: &[(String, PathBuf)]) -> Vec<PathBuf> {
    let program = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_default();
    let program_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from).unwrap_or_default();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("Programs");
    let open = |kind: &str| open_in.iter().find(|(k, _)| k == kind).map(|(_, path)| path.clone());
    match id {
        // VS Code's `bin/code` script waits for the merge; Code.exe alone does not.
        "vscode" => open("Code").and_then(|exe| exe.parent().map(|dir| dir.join("bin/code"))).into_iter().collect(),
        "rider" => open("Rider").into_iter().collect(),
        "vsdiffmerge" => open("VisualStudio")
            .and_then(|exe| exe.parent().map(|ide| ide.join("CommonExtensions/Microsoft/TeamFoundation/Team Explorer/vsDiffMerge.exe")))
            .into_iter()
            .collect(),
        "winmerge" => vec![program.join("WinMerge/WinMergeU.exe"), local.join("WinMerge/WinMergeU.exe")],
        "kdiff3" => vec![program.join("KDiff3/kdiff3.exe"), program.join("KDiff3/bin/kdiff3.exe")],
        "bc" => vec![program.join("Beyond Compare 5/BComp.exe"), program.join("Beyond Compare 4/BComp.exe")],
        "meld" => vec![program.join("Meld/Meld.exe"), program_x86.join("Meld/Meld.exe"), local.join("Meld/Meld.exe")],
        "p4merge" => vec![program.join("Perforce/p4merge.exe")],
        "tortoisemerge" => vec![program.join("TortoiseGit/bin/TortoiseGitMerge.exe")],
        _ => vec![],
    }
}

/// The saved settings for `preset` at `exe`.
fn preset_settings(preset: &Preset, exe: &Path) -> ToolSettings {
    // Git's shell reads forward slashes; quoting keeps spaces.
    let exe = exe.display().to_string().replace('\\', "/");
    match preset.command {
        Some(command) => ToolSettings { mode: 2, tool_name: preset.id.into(), command: command.replace("{exe}", &exe), ..Default::default() },
        None => ToolSettings { mode: 1, tool_name: preset.id.into(), executable_path: exe.replace('/', "\\"), ..Default::default() },
    }
}

/// What the worker found.
#[derive(Default)]
struct Found {
    /// Each Open in kind's discovered executable.
    open_in: Vec<(String, PathBuf)>,
    /// Installed merge tools, as the settings that choose them.
    merge: Vec<(&'static str, ToolSettings)>,
    /// Git's own `merge.tool`, from global configuration.
    git_tool: Option<String>,
}

fn find(git: Option<Arc<Git>>) -> Found {
    let open_in: Vec<(String, PathBuf)> = OPEN_IN
        .iter()
        .filter_map(|(_, _, kind)| crate::repository_tools::discover(kind).map(|path| ((*kind).to_owned(), path)))
        .collect();
    let merge = PRESETS
        .iter()
        .filter_map(|preset| {
            let exe = preset_candidates(preset.id, &open_in).into_iter().find(|path| path.is_file())?;
            Some((preset.label, preset_settings(preset, &exe)))
        })
        .collect();
    let git_tool = git.and_then(|git| {
        let request = git.request(&std::env::temp_dir(), ["config", "--global", "--get", "merge.tool"], Lifetime::Read, 4096);
        let result = process::run(&request, &Cancellation::default(), None).ok()?;
        let success = result.success();
        let name = String::from_utf8(result.stdout).ok()?.trim().to_owned();
        (success && !name.is_empty()).then_some(name)
    });
    Found { open_in, merge, git_tool }
}

/// Which merge-tool entry the dropdown shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MergeEntry {
    Git,
    Preset(&'static str),
    OtherTool,
    Command,
}

fn entry_of(tool: &ToolSettings) -> MergeEntry {
    let preset = PRESETS.iter().find(|p| p.id == tool.tool_name && (p.command.is_some()) == (tool.mode == 2));
    match (tool.mode, preset) {
        (0, _) => MergeEntry::Git,
        (_, Some(preset)) => MergeEntry::Preset(preset.id),
        (2, None) => MergeEntry::Command,
        _ => MergeEntry::OtherTool,
    }
}

/// The Tools page's state while Settings is open.
#[derive(Default)]
pub struct State {
    found: Option<Arc<Mutex<Option<Found>>>>,
    /// A Browse… picker's answer: the settings key and the chosen file.
    picked: Option<mpsc::Receiver<(String, Option<PathBuf>)>>,
    /// "Other Git tool…" or "Custom command…" was chosen, so its fields stay open while
    /// they are edited, even when they match a preset.
    fields_open: Option<bool>,
}

impl State {
    /// Starts looking for installed tools, once per Settings window.
    pub fn start(&mut self, git: Option<Arc<Git>>, ctx: &egui::Context) {
        if self.found.is_some() {
            return;
        }
        let shared = Arc::new(Mutex::new(None));
        self.found = Some(shared.clone());
        // Tests never depend on what this computer has installed.
        if cfg!(test) {
            *shared.lock().unwrap() = Some(Found::default());
            return;
        }
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("Shovel settings tools".into()).spawn(move || {
            let found = find(git);
            *shared.lock().unwrap() = Some(found);
            ctx.request_repaint();
        });
    }

    fn with_found<R>(&self, read: impl FnOnce(Option<&Found>) -> R) -> R {
        match &self.found {
            Some(shared) => read(shared.lock().unwrap().as_ref()),
            None => read(None),
        }
    }

    fn browse(&mut self, key: &str, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        self.picked = Some(receiver);
        let picker = crate::file_picker::owned(
            rfd::FileDialog::new()
                .set_title(text("SettingsBrowseTitle"))
                .add_filter(text("SettingsMergeExecutableFilter").split('|').next().unwrap_or("exe"), &["exe"]),
        );
        let (key, ctx) = (key.to_owned(), ctx.clone());
        let _ = std::thread::Builder::new().name("Shovel settings browse".into()).spawn(move || {
            let _ = sender.send((key, picker.pick_file()));
            ctx.request_repaint();
        });
    }

    fn take_picked(&mut self, values: &mut Settings) {
        let Some(receiver) = &self.picked else { return };
        match receiver.try_recv() {
            Ok((key, path)) => {
                self.picked = None;
                if let Some(path) = path {
                    if key == "ExternalMergeTool" {
                        let mut tool = merge_tool(values);
                        tool.executable_path = path.display().to_string();
                        values.set(key, serde_json::to_value(tool).unwrap());
                    } else {
                        values.set(key, json!(path.display().to_string()));
                    }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => self.picked = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}

/// Git's setting's label: the tool Git has configured once the worker has read it.
fn git_label(state: &State) -> String {
    match state.with_found(|found| found.map(|f| f.git_tool.clone())) {
        Some(Some(name)) => crate::strings::format("SettingsMergeGitTool", &[&name]),
        Some(None) => text("SettingsMergeGitNone"),
        None => text("SettingsMergeGit"),
    }
}

/// What `tool` is called in a dropdown.
pub(crate) fn merge_label(tool: &ToolSettings, state: &State) -> String {
    match entry_of(tool) {
        MergeEntry::Git => git_label(state),
        MergeEntry::Preset(id) => PRESETS.iter().find(|p| p.id == id).map_or(id, |p| p.label).to_owned(),
        MergeEntry::OtherTool => tool.tool_name.clone(),
        MergeEntry::Command => text("SettingsMergeModeCustomCommand"),
    }
}

/// The merge tools Repository settings offers: Git's setting and each installed one.
pub(crate) fn merge_options(state: &State) -> Vec<(ToolSettings, String)> {
    let mut options = vec![(ToolSettings::default(), git_label(state))];
    options.extend(state.with_found(|found| {
        found.map(|f| f.merge.iter().map(|(label, tool)| (tool.clone(), (*label).to_owned())).collect::<Vec<_>>()).unwrap_or_default()
    }));
    options
}

pub(crate) fn merge_tool(values: &Settings) -> ToolSettings {
    values
        .get("ExternalMergeTool")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

/// A text field and a Browse… button after it, on one line.
fn path_field(ui: &mut egui::Ui, state: &mut State, key: &str, path: &mut String, hint: String, label: egui::Id) -> egui::Response {
    ui.horizontal(|ui| {
        let browse_width = 76.;
        let field = crate::workspace_style::text_field(
            ui,
            egui::TextEdit::singleline(path)
                .desired_width((ui.available_width() - browse_width - ui.spacing().item_spacing.x).max(80.))
                .hint_text(hint)
                .char_limit(32767),
        )
        .labelled_by(label);
        let browse = ui.add_enabled(state.picked.is_none(), egui::Button::new(text("SettingsMergeBrowse")).min_size(egui::vec2(browse_width, 0.)));
        if browse.clicked() {
            state.browse(key, ui.ctx());
        }
        field | browse
    })
    .inner
}

pub(crate) fn page(ui: &mut egui::Ui, values: &mut Settings, state: &mut State) {
    state.take_picked(values);
    section(ui, "SettingsOpenInGroup");
    for (key, name, kind) in OPEN_IN {
        let mut path = values.get(key).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        // An empty field shows what Shovel would start; typing a path overrides it.
        let hint = state.with_found(|found| match found {
            None => text("SettingsAutoDetect"),
            Some(found) => found
                .open_in
                .iter()
                .find(|(k, _)| k == kind)
                .map_or_else(|| text("SettingsNotFound"), |(_, p)| p.display().to_string()),
        });
        form_row(ui, name, Some("SettingsToolHelp"), |ui, label| path_field(ui, state, key, &mut path, hint, label));
        values.set(key, json!(path));
    }
    section(ui, "SettingsMergeTitle");
    let mut tool = merge_tool(values);
    let installed: Vec<(&'static str, ToolSettings)> = state.with_found(|found| found.map(|f| f.merge.clone()).unwrap_or_default());
    // None while the worker still looks; then Git's own choice, if any.
    let git_tool = state.with_found(|found| found.map(|f| f.git_tool.clone()));
    let open = *state.fields_open.get_or_insert_with(|| matches!(entry_of(&tool), MergeEntry::OtherTool | MergeEntry::Command));
    let current = match entry_of(&tool) {
        MergeEntry::Preset(_) if open => if tool.mode == 2 { MergeEntry::Command } else { MergeEntry::OtherTool },
        entry => entry,
    };
    let git_label = match &git_tool {
        Some(Some(name)) => crate::strings::format("SettingsMergeGitTool", &[name]),
        Some(None) => text("SettingsMergeGitNone"),
        None => text("SettingsMergeGit"),
    };
    let label_of = |entry: MergeEntry| match entry {
        MergeEntry::Git => git_label.clone(),
        MergeEntry::Preset(id) => PRESETS.iter().find(|p| p.id == id).map_or(id, |p| p.label).to_owned(),
        MergeEntry::OtherTool => text("SettingsMergeOtherTool"),
        MergeEntry::Command => text("SettingsMergeModeCustomCommand"),
    };
    let mut chosen = None;
    let note = crate::settings_ui::counted("SettingsMergeHelp", crate::settings_ui::overriding(values, "ExternalMergeTool"));
    crate::settings_ui::form_row_text(ui, "SettingsMergeWith", Some(note), |ui, label| {
        egui::ComboBox::from_id_salt(label.with("merge-tool"))
            .icon(crate::workspace_style::combo_caret)
            .width(260.)
            .selected_text(label_of(current))
            .show_ui(ui, |ui| {
                if ui.selectable_label(current == MergeEntry::Git, label_of(MergeEntry::Git)).clicked() {
                    chosen = Some((MergeEntry::Git, None));
                }
                // The saved preset stays listed even when it is not found now.
                let mut presets = installed.clone();
                if let MergeEntry::Preset(id) = entry_of(&tool)
                    && !presets.iter().any(|(_, s)| s.tool_name == id)
                {
                    presets.insert(0, (PRESETS.iter().find(|p| p.id == id).map_or(id, |p| p.label), tool.clone()));
                }
                for (name, settings) in presets {
                    let entry = MergeEntry::Preset(PRESETS.iter().find(|p| p.id == settings.tool_name).map_or("", |p| p.id));
                    if ui.selectable_label(current == entry, name).clicked() {
                        chosen = Some((entry, Some(settings)));
                    }
                }
                for entry in [MergeEntry::OtherTool, MergeEntry::Command] {
                    if ui.selectable_label(current == entry, label_of(entry)).clicked() {
                        chosen = Some((entry, None));
                    }
                }
            })
            .response
            .labelled_by(label)
    });
    if let Some((entry, settings)) = chosen {
        state.fields_open = Some(matches!(entry, MergeEntry::OtherTool | MergeEntry::Command));
        match entry {
            MergeEntry::Git => tool.mode = 0,
            MergeEntry::Preset(_) => tool = settings.expect("a preset carries its settings"),
            MergeEntry::OtherTool => {
                if tool.mode != 1 {
                    tool.tool_name.clear();
                    tool.executable_path.clear();
                }
                tool.mode = 1;
            }
            MergeEntry::Command => {
                tool.mode = 2;
                tool.tool_name.clear();
            }
        }
    }
    if state.fields_open == Some(true) && tool.mode == 1 {
        form_row(ui, "SettingsMergeName", Some("SettingsMergeNameHelp"), |ui, label| {
            crate::workspace_style::text_field(ui, egui::TextEdit::singleline(&mut tool.tool_name).desired_width(f32::INFINITY))
                .labelled_by(label)
        });
        form_row(ui, "SettingsMergeExecutable", Some("SettingsMergeNameHelp"), |ui, label| {
            path_field(ui, state, "ExternalMergeTool", &mut tool.executable_path, String::new(), label)
        });
    } else if state.fields_open == Some(true) && tool.mode == 2 {
        form_row(ui, "SettingsMergeCommand", Some("SettingsMergeCommandHelp"), |ui, label| {
            crate::workspace_style::text_field(
                ui,
                egui::TextEdit::multiline(&mut tool.command)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3),
            )
            .labelled_by(label)
        });
    }
    values.set("ExternalMergeTool", serde_json::to_value(tool).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_merge_tool_reads_back_as_its_dropdown_entry() {
        let exe = Path::new(r"C:\Program Files\Tools\tool.exe");
        for preset in &PRESETS {
            let saved = preset_settings(preset, exe);
            assert_eq!(entry_of(&saved), MergeEntry::Preset(preset.id));
            assert!(saved.validate().is_ok(), "{}", preset.id);
        }
        // Commands name the executable with forward slashes for Git's shell.
        assert!(preset_settings(&PRESETS[0], exe).command.starts_with("\"C:/Program Files/Tools/tool.exe\" --wait"));
        assert_eq!(entry_of(&ToolSettings::default()), MergeEntry::Git);
        let other = ToolSettings { mode: 1, tool_name: "araxis".into(), ..Default::default() };
        assert_eq!(entry_of(&other), MergeEntry::OtherTool);
        let command = ToolSettings { mode: 2, command: "merge \"$MERGED\"".into(), ..Default::default() };
        assert_eq!(entry_of(&command), MergeEntry::Command);
    }
}
