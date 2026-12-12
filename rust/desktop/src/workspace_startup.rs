//! The bounded startup read: settings, Git and fonts before the first frame.
//!
//! `main` starts the settings and Git reads before eframe creates the window and waits for
//! the settings, so the still-hidden window gets its saved layout. `Workspace::new` then waits
//! for Git and the fonts and applies everything before the first frame: saved theme, zoom,
//! accent and tabs, never the default look or the welcome screen. All waits together block
//! at most `WAIT`; after that the window shows anyway, draws only its background until the
//! settings arrive, and the reads finish on their own threads.
use super::*;
use std::time::{Duration, Instant};

/// The most startup blocks the UI thread for these reads, in all.
pub(crate) const WAIT: Duration = Duration::from_millis(300);

pub(crate) struct Loaded {
    pub(crate) settings: Settings,
    pub(crate) store: SettingsStore,
    pub(crate) notice: Option<String>,
}

pub(crate) type Discovered = Result<Git, String>;

pub(crate) struct Startup {
    directory: PathBuf,
    settings: Receiver<Loaded>,
    git: Receiver<Discovered>,
    loaded: Option<Loaded>,
    discovered: Option<Discovered>,
    blocked: Duration,
}

/// The settings in `directory`; invalid or unreadable ones give the defaults and a notice.
fn load(directory: PathBuf) -> Loaded {
    let mut store = SettingsStore::new(directory);
    let (mut settings, notice) = match store.load() {
        Ok(settings) => (settings, None),
        Err(_) => (Settings::default(), Some(strings::text("SettingsInvalid"))),
    };
    // Read here, on the startup worker: the package manifest is a file read.
    settings.settle_channel(!store.existed() && notice.is_none(), crate::update_check::installed_channel());
    Loaded { settings, store, notice }
}

impl Startup {
    pub(crate) fn begin(profile: Option<PathBuf>) -> Self {
        let directory = workspace::profile_directory(profile);
        let settings = directory.clone();
        Self::spawn(directory, move || load(settings), || {
            Git::discover(None, &Cancellation::default()).map_err(workspace::error_text)
        })
    }

    pub(crate) fn spawn(
        directory: PathBuf,
        settings: impl FnOnce() -> Loaded + Send + 'static,
        git: impl FnOnce() -> Discovered + Send + 'static,
    ) -> Self {
        let (settings_sender, settings_receiver) = mpsc::channel();
        let (git_sender, git_receiver) = mpsc::channel();
        // A failed spawn drops its sender; `complete` then reads on the fallback worker.
        let _ = thread::Builder::new()
            .name("Shovel startup settings".into())
            .spawn(move || drop(settings_sender.send(settings())));
        let _ = thread::Builder::new()
            .name("Shovel startup Git".into())
            .spawn(move || drop(git_sender.send(git())));
        Self {
            directory,
            settings: settings_receiver,
            git: git_receiver,
            loaded: None,
            discovered: None,
            blocked: Duration::ZERO,
        }
    }

    /// Blocks on `receiver` for what is left of `WAIT`.
    fn within<T>(&mut self, receiver: &Receiver<T>) -> Option<T> {
        let started = Instant::now();
        let value = receiver.recv_timeout(WAIT.saturating_sub(self.blocked)).ok();
        self.blocked += started.elapsed();
        value
    }

    /// The saved settings, when they arrive within the startup wait.
    pub(crate) fn settings(&mut self) -> Option<&Settings> {
        if self.loaded.is_none() {
            let receiver = std::mem::replace(&mut self.settings, mpsc::channel().1);
            self.loaded = self.within(&receiver);
            self.settings = receiver;
        }
        self.loaded.as_ref().map(|loaded| &loaded.settings)
    }

    /// Waits for `done` (the fonts) within what is left of the startup wait.
    pub(crate) fn wait_for(&mut self, done: &Receiver<()>) {
        let _ = self.within(done);
    }

    /// Settings and Git when both arrived within the startup wait; otherwise the startup
    /// back, for `complete` on a worker.
    pub(crate) fn finish(mut self) -> Result<(Loaded, Discovered), Box<Self>> {
        self.settings();
        if self.discovered.is_none() {
            let receiver = std::mem::replace(&mut self.git, mpsc::channel().1);
            self.discovered = self.within(&receiver);
            self.git = receiver;
        }
        match (self.loaded.take(), self.discovered.take()) {
            (Some(loaded), Some(git)) => Ok((loaded, git)),
            (loaded, discovered) => {
                self.loaded = loaded;
                self.discovered = discovered;
                Err(Box::new(self))
            }
        }
    }

    /// Settings and Git without a deadline; only on a worker thread.
    pub(crate) fn complete(self) -> (Loaded, Discovered) {
        let directory = self.directory;
        let loaded = self
            .loaded
            .or_else(|| self.settings.recv().ok())
            .unwrap_or_else(|| load(directory));
        let git = self
            .discovered
            .or_else(|| self.git.recv().ok())
            .unwrap_or_else(|| Err(strings::text("GitErrorMissingGit")));
        (loaded, git)
    }

    /// How long startup has blocked so far.
    #[cfg(test)]
    pub(crate) fn blocked(&self) -> Duration {
        self.blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_reads_block_at_most_the_startup_wait_and_finish_on_a_worker() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().to_path_buf();
        let mut saved = SettingsStore::new(directory.clone());
        let mut settings = saved.load().unwrap();
        settings.set("Appearance", serde_json::json!(1));
        saved.save(&settings).unwrap();

        // Fast reads: both arrive within the wait, nothing left for a worker.
        let fast = directory.clone();
        let mut startup = Startup::spawn(directory.clone(), move || load(fast), || Err("no Git".into()));
        assert_eq!(startup.settings().and_then(|s| s.get("Appearance")).and_then(|v| v.as_u64()), Some(1));
        let (loaded, git) = startup.finish().ok().expect("both reads within the wait");
        assert!(loaded.notice.is_none() && git.is_err());

        // Slow reads: every wait together stays near WAIT, then the worker gets the rest.
        let slow = directory.clone();
        let started = Instant::now();
        let mut startup = Startup::spawn(
            directory,
            move || {
                thread::sleep(Duration::from_millis(900));
                load(slow)
            },
            || {
                thread::sleep(Duration::from_millis(1200));
                Err("late Git".into())
            },
        );
        assert!(startup.settings().is_none());
        let (_fonts_pending, fonts) = mpsc::channel::<()>();
        startup.wait_for(&fonts);
        let startup = startup.finish().err().expect("reads slower than the wait");
        let blocked = started.elapsed();
        // Generous slack for a loaded machine: both bounds stay below the 900 ms settings read,
        // so passing still proves the wait was cut short.
        assert!(startup.blocked() <= WAIT + Duration::from_millis(300), "{:?}", startup.blocked());
        assert!(blocked < Duration::from_millis(880), "startup blocked {blocked:?}");
        let (loaded, git) = startup.complete();
        assert_eq!(loaded.settings.get("Appearance").and_then(|v| v.as_u64()), Some(1));
        assert_eq!(git.unwrap_err(), "late Git");
    }
}
