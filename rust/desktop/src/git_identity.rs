use crate::strings::text;
use eframe::egui;
use shovel_core::{
    git::Git,
    process::{self, Cancellation, Lifetime},
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
};
#[derive(Default, Clone, PartialEq, Eq)]
struct Identity {
    name: Option<String>,
    email: Option<String>,
}
type Completed = Result<Identity, String>;

/// What a background identity job does with its result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    /// Fill the fields from global Git configuration (when the page first opens).
    Load,
    /// Re-read only the reviewed values after a failed save, keeping what the user typed.
    Review,
    Save,
}

/// Settings > Git identity: the global `user.name` and `user.email`, loaded when the page
/// opens and written by the dialog's Save only when they changed.
pub struct Editor {
    pub busy: bool,
    name: String,
    email: String,
    reviewed: Option<Identity>,
    status: String,
    rx: Option<mpsc::Receiver<Completed>>,
    job: Job,
    loaded: bool,
    review_pending: bool,
    /// Outcome of the last save, for the dialog's Save to continue or stop.
    saved: Option<bool>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            busy: false,
            name: String::new(),
            email: String::new(),
            reviewed: None,
            status: String::new(),
            rx: None,
            job: Job::Load,
            loaded: false,
            review_pending: false,
            saved: None,
        }
    }
}
fn read(git: &Git) -> Result<Identity, String> {
    let value = |key: &str| -> Result<Option<String>, String> {
        let request = git.request(
            &std::env::temp_dir(),
            ["config", "--global", "--get", key],
            Lifetime::Read,
            8192,
        );
        let result = process::run(&request, &Cancellation::default(), None)
            .map_err(|_| text("SettingsIdentityLoadFailed"))?;
        if result.outcome == process::Outcome::Exited && result.exit_code == 1 {
            return Ok(None);
        }
        if !result.success() {
            return Err(text("SettingsIdentityLoadFailed"));
        }
        String::from_utf8(result.stdout)
            .map(|s| Some(s.trim_end_matches(['\n', '\r']).to_owned()))
            .map_err(|_| text("SettingsIdentityLoadFailed"))
    };
    Ok(Identity {
        name: value("user.name")?,
        email: value("user.email")?,
    })
}
fn identity_values(next: &Identity) -> Result<[(&'static str, &str); 2], String> {
    let values = [
        ("user.name", next.name.as_deref().unwrap_or_default()),
        ("user.email", next.email.as_deref().unwrap_or_default()),
    ];
    if values.iter().any(|(_, value)| {
        value.is_empty() || value.chars().count() > 512 || value.chars().any(char::is_control)
    }) {
        return Err(text("SettingsIdentityInvalid"));
    }
    Ok(values)
}
fn apply(git: &Git, expected: &Identity, next: &Identity) -> Result<Identity, String> {
    apply_using(git, expected, next, |key, value| replace(git, key, value))
}
fn replace(git: &Git, key: &str, value: &str) -> Result<(), String> {
    let request = git.request(
        &std::env::temp_dir(),
        ["config", "--global", "--replace-all", key, value],
        Lifetime::AcceptedCommand,
        8192,
    );
    let result = process::run(&request, &Cancellation::default(), None)
        .map_err(|_| text("SettingsIdentitySaveFailed"))?;
    if !result.success() {
        return Err(text("SettingsIdentitySaveFailed"));
    }
    Ok(())
}
fn apply_using(
    git: &Git,
    expected: &Identity,
    next: &Identity,
    mut write: impl FnMut(&str, &str) -> Result<(), String>,
) -> Result<Identity, String> {
    let values = identity_values(next)?;
    if &read(git)? != expected {
        return Err(text("SettingsIdentityChanged"));
    }
    for (key, value) in values {
        write(key, value)?;
    }
    let saved = read(git).map_err(|_| text("SettingsIdentitySaveFailed"))?;
    if &saved != next {
        return Err(text("SettingsIdentitySaveFailed"));
    }
    Ok(saved)
}
impl Editor {
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(text("SettingsIdentityResultLost")),
        };
        self.busy = false;
        self.rx = None;
        match result {
            Ok(value) => {
                match self.job {
                    Job::Load => self.status = text("SettingsIdentityLoaded"),
                    Job::Save => {
                        self.status = text("SettingsIdentitySaved");
                        self.saved = Some(true);
                    }
                    Job::Review => {}
                }
                if self.job != Job::Review {
                    self.name = value.name.clone().unwrap_or_default();
                    self.email = value.email.clone().unwrap_or_default();
                }
                self.reviewed = Some(value);
            }
            Err(error) => {
                self.status = error;
                self.reviewed = None;
                if self.job == Job::Save {
                    self.saved = Some(false);
                    self.review_pending = true;
                }
            }
        }
    }

    /// The fields differ from the reviewed global identity.
    pub fn dirty(&self) -> bool {
        self.reviewed.as_ref().is_some_and(|reviewed| {
            reviewed.name.as_deref().unwrap_or("") != self.name
                || reviewed.email.as_deref().unwrap_or("") != self.email
        })
    }

    /// Starts writing the fields to global Git configuration; false when they are invalid.
    pub fn save(&mut self, git: Arc<Git>, ctx: &egui::Context) -> bool {
        self.saved = None;
        self.submit(git, Job::Save, ctx);
        self.busy
    }

    /// The last save's outcome, taken once.
    pub fn take_saved(&mut self) -> Option<bool> {
        self.saved.take()
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    fn submit(&mut self, git: Arc<Git>, job: Job, ctx: &egui::Context) {
        let save = job == Job::Save;
        let next = Identity {
            name: Some(self.name.clone()),
            email: Some(self.email.clone()),
        };
        if save && let Err(error) = identity_values(&next) {
            self.status = error;
            return;
        }
        self.busy = true;
        self.job = job;
        if job != Job::Review {
            self.status = text("SettingsIdentityWorking");
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let expected = self.reviewed.clone();
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new().spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| {
                if save {
                    let expected = expected
                        .as_ref()
                        .ok_or_else(|| text("SettingsIdentityLoadHelp"))?;
                    apply(&git, expected, &next)
                } else {
                    read(&git)
                }
            }))
            .unwrap_or_else(|_| Err(text("SettingsIdentityResultLost")));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        if worker.is_err() {
            self.poll();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, git: Option<Arc<Git>>) {
        self.poll();
        if !self.busy
            && let Some(git) = &git
        {
            if !self.loaded {
                self.loaded = true;
                self.submit(git.clone(), Job::Load, ui.ctx());
            } else if self.review_pending {
                self.review_pending = false;
                self.submit(git.clone(), Job::Review, ui.ctx());
            }
        }
        crate::settings_ui::section(ui, "SettingsGlobalIdentity");
        crate::settings_ui::note(ui, "SettingsIdentityHelp");
        ui.add_enabled_ui(!self.busy, |ui| {
            crate::settings_ui::form_row(ui, "SettingsIdentityName", |ui, label| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .desired_width(f32::INFINITY)
                        .char_limit(512),
                )
                .labelled_by(label);
            });
            crate::settings_ui::form_row(ui, "SettingsIdentityEmail", |ui, label| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.email)
                        .desired_width(f32::INFINITY)
                        .char_limit(512),
                )
                .labelled_by(label);
            });
        });
        ui.label(&self.status);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str =
        "[user]\nname = Original\nemail = old@example.invalid\n[other]\nvalue = keep\n";

    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Git) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config");
        std::fs::write(&path, CONFIG).unwrap();
        let mut git = Git::discover(None, &Cancellation::default()).unwrap();
        git.environment.insert(
            "GIT_CONFIG_GLOBAL".into(),
            Some(path.clone().into_os_string()),
        );
        git.environment
            .insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        (temp, path, git)
    }

    #[test]
    fn global_identity_validates_both_values_before_writing_and_counts_unicode_characters() {
        let (_temp, path, git) = fixture();
        let old = read(&git).unwrap();
        let invalid = Identity {
            name: Some("Changed name".into()),
            email: Some("invalid\nmail".into()),
        };
        assert_eq!(
            apply(&git, &old, &invalid).err(),
            Some(text("SettingsIdentityInvalid"))
        );
        let git = Arc::new(git);
        let ctx = egui::Context::default();
        let mut editor = Editor {
            name: "ש".repeat(512),
            email: invalid.email.unwrap(),
            reviewed: Some(old.clone()),
            ..Default::default()
        };
        editor.submit(git.clone(), Job::Save, &ctx);
        assert!(!editor.busy && editor.reviewed.as_ref() == Some(&old));
        assert_eq!(editor.status, text("SettingsIdentityInvalid"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), CONFIG);

        editor.email = "edited@example.invalid".into();
        editor.submit(git.clone(), Job::Save, &ctx);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20); // hang guard: parallel tests share the Git process limits
        while editor.busy {
            editor.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(editor.status, text("SettingsIdentitySaved"));
        let saved = read(&git).unwrap();
        assert_eq!(saved.name.as_deref(), Some(editor.name.as_str()));
        assert_eq!(saved.email.as_deref(), Some(editor.email.as_str()));
    }

    #[test]
    fn disconnected_identity_worker_unlocks_the_form_and_preserves_the_entered_values() {
        let (sender, receiver) = mpsc::channel();
        let mut editor = Editor {
            busy: true,
            name: "Edited name".into(),
            email: "edited@example.invalid".into(),
            reviewed: Some(Identity::default()),
            rx: Some(receiver),
            ..Default::default()
        };
        editor.poll();
        assert!(editor.busy);
        drop(sender);
        editor.poll();
        assert!(!editor.busy && editor.rx.is_none());
        assert!(editor.reviewed.is_none());
        assert_eq!(editor.name, "Edited name");
        assert_eq!(editor.email, "edited@example.invalid");
        assert_eq!(editor.status, text("SettingsIdentityResultLost"));
    }

    #[test]
    fn global_identity_preserves_other_config_and_rejects_stale_review() {
        let (_temp, _path, git) = fixture();
        let old = read(&git).unwrap();
        let next = Identity {
            name: Some("New Name".into()),
            email: Some("new@example.invalid".into()),
        };
        assert!(apply(&git, &old, &next).unwrap() == next);
        assert!(apply(&git, &old, &old).is_err());
        let output = git
            .read(
                &std::env::temp_dir(),
                ["config", "--global", "--get", "other.value"],
                &Cancellation::default(),
                1024,
            )
            .unwrap();
        assert_eq!(output.stdout, b"keep\n");
    }

    #[test]
    fn second_native_config_lock_keeps_the_completed_name_and_reports_partial_failure() {
        let (_temp, path, git) = fixture();
        let old = read(&git).unwrap();
        let requested = Identity {
            name: Some("Requested Name".into()),
            email: Some("requested@example.invalid".into()),
        };
        let lock = path.with_extension("lock");
        let error = apply_using(&git, &old, &requested, |key, value| {
            if key == "user.email" {
                std::fs::write(&lock, b"other writer").unwrap();
            }
            replace(&git, key, value)
        });
        assert_eq!(error.err(), Some(text("SettingsIdentitySaveFailed")));
        let saved = read(&git).unwrap();
        assert_eq!(saved.name, requested.name);
        assert_eq!(saved.email, old.email);
        assert_eq!(std::fs::read(&lock).unwrap(), b"other writer");
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("[other]\nvalue = keep")
        );
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn settings_loads_the_identity_on_open_and_save_writes_it_before_the_preferences() {
        use crate::workspace_interaction_tests::{frame, workspace};
        use egui::accesskit::{Action, ActionRequest};

        let (_temp, path, git) = fixture();
        let git = Arc::new(git);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = workspace();
        app.tabs.clear();
        app.git = Some(git.clone());
        let mut store = shovel_core::settings::SettingsStore::new(_temp.path().join("profile"));
        store.load().unwrap();
        app.store = Some(store);
        app.settings.set("DiffFontSize", serde_json::json!(12));
        let mut dialog = crate::settings_ui::Dialog::new(&app.settings);
        dialog.values.set("DiffFontSize", serde_json::json!(21));
        app.settings_dialog = Some(dialog);
        let click = |app: &mut crate::Workspace, key| {
            for _ in 0..3 {
                frame(&ctx, app, vec![]).drop_without_applying_deltas();
            }
            let output = frame(&ctx, app, vec![]);
            let tree = output.platform_output.accesskit_update.as_ref().unwrap();
            let label = text(key);
            let (target, _) = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.label() == Some(label.as_str())
                        && !node.is_disabled()
                        && node.supports_action(Action::Click)
                })
                .unwrap_or_else(|| panic!("missing enabled {label}"));
            frame(
                &ctx,
                app,
                vec![egui::Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Click,
                    target_tree: tree.tree_id,
                    target_node: *target,
                    data: None,
                })],
            )
            .drop_without_applying_deltas();
            output.drop_without_applying_deltas();
        };
        let wait = |app: &mut crate::Workspace| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20); // hang guard: parallel tests share the Git process limits
            while app.settings_dialog.as_ref().unwrap().identity.busy {
                frame(&ctx, app, vec![]).drop_without_applying_deltas();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        // Opening the page loads the global identity without a button.
        click(&mut app, "SettingsPageIdentity");
        frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        wait(&mut app);
        let editor = &mut app.settings_dialog.as_mut().unwrap().identity;
        assert_eq!(editor.name, "Original");
        assert_eq!(editor.email, "old@example.invalid");
        editor.name = "Applied Name".into();
        editor.email = "applied@example.invalid".into();
        // Save while Git's config lock is held: the dialog stays open with the error and the typing.
        let lock = path.with_extension("lock");
        std::fs::write(&lock, b"held by another Git process").unwrap();
        click(&mut app, "SettingsSave");
        wait(&mut app);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
        }
        wait(&mut app);
        let dialog = app.settings_dialog.as_ref().expect("a failed identity save keeps Settings open");
        assert_eq!(dialog.error.as_deref(), Some(text("SettingsIdentitySaveFailed").as_str()));
        assert_eq!(dialog.identity.name, "Applied Name");
        assert_eq!(dialog.identity.email, "applied@example.invalid");
        assert!(dialog.identity.reviewed.is_some(), "the failed save re-reads the reviewed values");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), CONFIG);
        assert_eq!(std::fs::read(&lock).unwrap(), b"held by another Git process");
        assert_eq!(app.settings.get("DiffFontSize"), Some(&serde_json::json!(12)));
        std::fs::remove_file(lock).unwrap();
        // Save again: the identity is written, then the preferences, and Settings closes.
        click(&mut app, "SettingsSave");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.settings_dialog.is_some() {
            app.receive(&ctx);
            frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
            assert!(std::time::Instant::now() < deadline, "Settings did not close after saving");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.settings.get("DiffFontSize").and_then(serde_json::Value::as_f64), Some(21.));
        let saved = read(&git).unwrap();
        assert_eq!(saved.name.as_deref(), Some("Applied Name"));
        assert_eq!(saved.email.as_deref(), Some("applied@example.invalid"));
    }
}
