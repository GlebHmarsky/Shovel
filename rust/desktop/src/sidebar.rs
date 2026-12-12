//! Repository-owned secondary sidebar data. Menus consume only published values.
use crate::{strings::text, workspace_style::Tracking};
use eframe::egui;
use shovel_core::{
    git::{Git, Snapshot},
    process::Cancellation,
    sidebar::Sidebar,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    thread,
};
struct Read {
    sidebar: Result<Sidebar, String>,
    superproject: Option<Option<PathBuf>>,
}
#[derive(Default)]
pub struct Cache {
    pub value: Option<Sidebar>,
    /// Each local branch's [`Tracking`] in `value`, by full ref name, parsed once per read.
    tracking: std::collections::HashMap<String, Tracking>,
    /// The sorted ref sections the sidebar draws.
    pub(crate) lists: crate::sidebar_panel::Lists,
    pub error: Option<String>,
    pub submodule_name: Option<String>,
    known_superproject: bool,
    receiver: Option<Receiver<Read>>,
    /// The identity and ref fingerprints the read in flight was started for.
    reading: Option<(String, String)>,
    cancel: Cancellation,
}
impl Drop for Cache {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
impl Cache {
    pub fn set_superproject(&mut self, child: &Path, parent: Option<&Path>) {
        self.known_superproject = true;
        self.submodule_name = parent.map(|parent| {
            let project = parent.file_name().unwrap_or(parent.as_os_str());
            let module = child.file_name().unwrap_or(child.as_os_str());
            format!(
                "{} :: {}",
                project.to_string_lossy(),
                module.to_string_lossy()
            )
        });
    }
    /// A real change (watcher event, finished action) drops the read in flight.
    /// A History refresh does not: its result restarts the read through
    /// [`Self::start`] only when the refs fingerprint moved.
    pub fn invalidate(&mut self) {
        self.cancel.cancel();
        self.receiver = None;
        self.reading = None;
    }
    /// Reads the lists for `snapshot`. A read already running for the same
    /// snapshot is kept, not restarted: asking again without a change in
    /// between must not keep a read from ever finishing.
    pub fn start(
        &mut self,
        git: Arc<Git>,
        snapshot: &Snapshot,
        ctx: &egui::Context,
        workers: &crate::read_workers::Workers,
    ) {
        let key = (snapshot.identity.fingerprint.clone(), snapshot.fingerprint.clone());
        // Keep an identical read only while it can still answer; a cancelled one
        // (shutdown drain, eviction) must be replaced.
        if self.receiver.is_some() && self.reading.as_ref() == Some(&key) && !self.cancel.is_cancelled() {
            return;
        }
        self.invalidate();
        self.reading = Some(key);
        self.cancel = Cancellation::default();
        let cancel = self.cancel.clone();
        let snapshot = crate::history_cache::metadata(snapshot);
        let discover_superproject = !self.known_superproject;
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        let ctx = ctx.clone();
        let lease = workers.start(cancel.clone());
        thread::spawn(move || {
            let _lease = lease;
            // Always answer, so a joined read can never be one that died silently.
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                #[cfg(test)]
                crate::history_cache::tests::wait_for_read(&snapshot.worktree);
                let sidebar = git.sidebar(&snapshot, &cancel).map_err(|e| text(&e.code()));
                // The history read's rev-parse already answered; ask Git only for a
                // snapshot that did not come from it.
                let superproject = if discover_superproject {
                    snapshot
                        .superproject
                        .clone()
                        .or_else(|| git.superproject_worktree(&snapshot, &cancel).ok())
                } else {
                    None
                };
                Read {
                    sidebar,
                    superproject,
                }
            }))
            .unwrap_or_else(|_| Read {
                sidebar: Err(text("SidebarFailed")),
                superproject: None,
            });
            let _ = sender.send(read);
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        let mut changed = false;
        if let Some(result) = self.receiver.as_ref().and_then(|r| r.try_recv().ok()) {
            self.receiver = None;
            self.reading = None;
            if let Some(parent) = result.superproject {
                self.set_superproject(path, parent.as_deref());
            }
            match result.sidebar {
                Ok(value) => {
                    self.tracking.clear();
                    for branch in &value.branches {
                        self.tracking.entry(branch.reference.clone()).or_insert_with(|| parse_tracking(&branch.tracking));
                    }
                    self.value = Some(value);
                    self.error = None;
                    changed = true;
                }
                Err(error) => self.error = Some(error),
            }
        }
        if self.receiver.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        changed
    }
    pub fn pending(&self) -> bool {
        self.receiver.is_some()
    }
    pub fn bytes(&self) -> usize {
        self.value.as_ref().map_or(0, |v| {
            v.branches
                .iter()
                .map(|b| 128 + 2 * (b.reference.len() + b.tracking.len()))
                .sum::<usize>()
                + v.submodules
                    .iter()
                    .map(|m| 128 + 2 * (m.path.len() + m.hash.len()))
                    .sum::<usize>()
                + v.worktrees
                    .iter()
                    .map(|w| 256 + 2 * w.path.as_os_str().len())
                    .sum::<usize>()
        })
    }
    pub fn tracking(&self, reference: &shovel_core::git::Reference) -> Tracking {
        match self.tracking.get(&reference.name) {
            Some(tracking) => tracking.clone(),
            None => Tracking { pending: reference.upstream.is_some(), ..Default::default() },
        }
    }
}

/// A branch's tracking as `git for-each-ref` reports it ("ahead 2, behind 1", "gone").
fn parse_tracking(reported: &str) -> Tracking {
    if reported == "gone" {
        return Tracking { note: text("SidebarGone"), ..Default::default() };
    }
    let mut tracking = Tracking::default();
    for part in reported.split(',') {
        let Some((key, value)) = part.trim().split_once(' ') else { continue };
        let Ok(count) = value.parse::<u64>() else { continue };
        match key {
            "ahead" => tracking.ahead = count,
            "behind" => tracking.behind = count,
            _ => {}
        }
    }
    tracking
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{history_view::tests::Fixture, workspace_interaction_tests::frame};
    use std::time::{Duration, Instant};
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn real_tracking_counts_gone_and_cached_failure_retention() {
        let f = Fixture::new();
        let tip = f.command(&["rev-parse", "HEAD"], &[]);
        let old = f.command(&["rev-parse", "HEAD~2"], &[]);
        f.command(&["remote", "add", "origin", "no-contact::fixture"], &[]);
        f.command(&["update-ref", "refs/remotes/origin/old", &old], &[]);
        f.command(&["update-ref", "refs/remotes/origin/current", &tip], &[]);
        f.command(&["branch", "behind", &old], &[]);
        f.command(&["branch", "gone"], &[]);
        f.command(&["branch", "equal"], &[]);
        for (name, upstream) in [
            ("main", "old"),
            ("behind", "current"),
            ("equal", "current"),
            ("gone", "missing"),
        ] {
            f.command(&["config", &format!("branch.{name}.remote"), "origin"], &[]);
            f.command(
                &[
                    "config",
                    &format!("branch.{name}.merge"),
                    &format!("refs/heads/{upstream}"),
                ],
                &[],
            );
        }
        let config = std::fs::read(f.root.join(".git/config")).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = f.app(&ctx);
        let end = Instant::now() + Duration::from_secs(60);
        while app.tabs[0].sidebar.pending() {
            app.receive(&ctx);
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        let out = frame(&ctx, &mut app, vec![]);
        let labels = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect::<Vec<_>>();
        out.drop_without_applying_deltas();
        for label in [
            "main, 2 ahead".to_owned(),
            "behind, 2 behind".to_owned(),
            "equal".to_owned(),
            format!("gone, {}", text("SidebarGone")),
        ] {
            assert!(labels.contains(&label), "Missing {label}: {labels:?}");
        }
        assert_eq!(std::fs::read(f.root.join(".git/config")).unwrap(), config);
        let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
        let cache = &mut app.tabs[0].sidebar;
        let mut missing = f.git.clone();
        missing.executable = f.root.join("missing-git.exe");
        cache.start(Arc::new(missing), &snapshot, &ctx, &Default::default());
        let end = Instant::now() + Duration::from_secs(60);
        while cache.pending() {
            cache.poll(&ctx, &snapshot.worktree);
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(cache.error.is_some());
        assert_eq!(cache.value.as_ref().unwrap().branches.len(), 4);
        let (sender, receiver) = mpsc::channel();
        cache.receiver = Some(receiver);
        cache.invalidate();
        assert!(
            sender
                .send(Read {
                    sidebar: Ok(Sidebar {
                        branches: vec![],
                        submodules: vec![],
                        worktrees: vec![]
                    }),
                    superproject: None,
                })
                .is_err()
        );
        cache.poll(&ctx, &snapshot.worktree);
        assert_eq!(cache.value.as_ref().unwrap().branches.len(), 4);
    }

    /// A History refresh whose refs turn out unchanged keeps the sidebar read in
    /// flight; one whose refs moved replaces it.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn a_refresh_restarts_the_sidebar_read_only_when_the_refs_changed() {
        let f = Fixture::new();
        let ctx = egui::Context::default();
        let mut app = f.app(&ctx);
        let git = Arc::new(f.git.clone());
        let settle = |app: &mut crate::Workspace| {
            let end = Instant::now() + Duration::from_secs(60);
            while app.tabs[0].loading || app.tabs[0].sidebar.pending() {
                app.receive(&ctx);
                assert!(Instant::now() < end, "reads did not finish");
                thread::sleep(Duration::from_millis(5));
            }
        };
        settle(&mut app);
        for (moved, restarted) in [(false, false), (true, true)] {
            // A sidebar read held in flight while History refreshes.
            let snapshot = app.tabs[0].history.as_ref().unwrap().snapshot.clone();
            let (started, release) = crate::history_cache::tests::hold_read(snapshot.worktree.clone());
            app.tabs[0].sidebar.start(git.clone(), &snapshot, &ctx, &app.read_workers);
            started.recv_timeout(Duration::from_secs(20)).unwrap();
            let held = app.tabs[0].sidebar.cancel.clone();
            // Only the refresh may see the new branch, not a watched change.
            app.tabs[0].view.watch = None;
            if moved {
                f.command(&["branch", "moved"], &[]);
            }
            let generation = app.tabs[0].view.generation;
            app.refresh_at(0, &ctx);
            let end = Instant::now() + Duration::from_secs(60);
            while app.tabs[0].loading || app.tabs[0].view.generation == generation {
                app.receive(&ctx);
                assert!(Instant::now() < end, "the refresh did not finish");
                thread::sleep(Duration::from_millis(5));
            }
            let tab = &app.tabs[0];
            assert_eq!(tab.history.as_ref().unwrap().snapshot.fingerprint != snapshot.fingerprint, moved);
            assert_eq!(held.is_cancelled(), restarted, "refs moved: {moved}");
            assert!(moved || tab.sidebar.pending(), "the held read is still in flight");
            drop(release);
            settle(&mut app);
            assert!(app.tabs[0].sidebar.error.is_none(), "{:?}", app.tabs[0].sidebar.error);
        }
        let branches = &app.tabs[0].sidebar.value.as_ref().unwrap().branches;
        assert!(branches.iter().any(|branch| branch.reference == "refs/heads/moved"));
    }

    /// A frame every 10 ms, each receiving results first as eframe does, while the
    /// History, sidebar and filter reads run. The filter is asked for again by every
    /// frame and the sidebar is asked for again for the same snapshot: identical
    /// requests keep the read in flight, so each read starts once and finishes.
    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn reads_finish_while_frames_paint_every_10_ms() {
        let f = Fixture::new();
        let ctx = egui::Context::default();
        let mut app = crate::workspace_interaction_tests::workspace();
        app.tabs.clear();
        app.settings.set("AutoFetchEnabled", serde_json::json!(false));
        app.settings.set("CheckUpdatesPeriodically", serde_json::json!(false));
        let git = Arc::new(f.git.clone());
        app.git = Some(git.clone());
        app.open(f.root.clone(), &ctx);
        app.open_history_filter();
        app.tabs[0].view.filter.message = "Commit 123".into();
        let first = app.tabs[0].view.generation;
        assert!(app.tabs[0].loading, "the History read is in flight");
        let (mut sidebar_seen, end) = (false, Instant::now() + Duration::from_secs(20));
        loop {
            app.receive(&ctx);
            frame(&ctx, &mut app, vec![]).drop_without_applying_deltas();
            let tab = &mut app.tabs[0];
            if tab.sidebar.pending() {
                sidebar_seen = true;
                let snapshot = tab.history.as_ref().unwrap().snapshot.clone();
                tab.sidebar.start(git.clone(), &snapshot, &ctx, &app.read_workers);
            }
            let filter = &tab.view.filter;
            if sidebar_seen && !tab.loading && !tab.sidebar.pending() && !filter.pending(&tab.path) && app.read_workers.idle() {
                break;
            }
            assert!(
                Instant::now() < end,
                "reads did not finish: loading {}, sidebar {}, filter {}",
                tab.loading,
                tab.sidebar.pending(),
                filter.pending(&tab.path)
            );
            thread::sleep(Duration::from_millis(10));
        }
        let tab = &app.tabs[0];
        assert!(tab.error.is_none() && tab.sidebar.error.is_none(), "{:?} {:?}", tab.error, tab.sidebar.error);
        assert!(tab.sidebar.value.is_some() && tab.view.filter.filtered());
        let rows = tab.rows.as_ref().unwrap();
        let subjects: Vec<_> = (0..rows.len()).map(|row| rows.index.subject(row).to_owned()).collect();
        assert_eq!(subjects, ["Commit 123"], "the filtered page");
        // One History read, then one filter read (and at most one refresh for a late
        // notice about the fixture's own files): frames restarted nothing.
        assert!(tab.view.generation.wrapping_sub(first) <= 2, "{} History reads", tab.view.generation.wrapping_sub(first) + 1);
    }
}
