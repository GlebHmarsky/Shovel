//! The screenshot scenes. Each builds a disposable repository with fixed names and
//! dates, opens it in the headless workspace and reaches its screen through the same
//! entry points a person uses: menus and buttons by their accessible labels.
//!
//! To add a scene, write a `fn(&mut Shot)` and list it in [`SCENES`].
use super::*;
use crate::screenshots::{Scene, Shot, WINDOW};
use shovel_core::process::{self, Lifetime};
use std::{cell::Cell, fs, path::Path};

pub(crate) const SCENES: &[Scene] = &[
    Scene { name: "history", size: WINDOW, build: history },
    Scene { name: "history-hover-card", size: WINDOW, build: history_hover_card },
    Scene { name: "details-plain", size: WINDOW, build: details_plain },
    Scene { name: "details-rebased", size: WINDOW, build: details_rebased },
    Scene { name: "details-merge", size: WINDOW, build: details_merge },
    Scene { name: "details-parent-card", size: WINDOW, build: details_parent_card },
    Scene { name: "history-filter", size: WINDOW, build: history_filter },
    Scene { name: "menu-submenu", size: WINDOW, build: menu_submenu },
    Scene { name: "menu-file", size: WINDOW, build: menu_file },
    Scene { name: "menu-view", size: WINDOW, build: menu_view },
    Scene { name: "menu-repository", size: WINDOW, build: menu_repository },
    Scene { name: "menu-window", size: WINDOW, build: menu_window },
    Scene { name: "menu-help", size: WINDOW, build: menu_help },
    Scene { name: "history-streaming", size: WINDOW, build: history_streaming },
    Scene { name: "history-checking", size: WINDOW, build: history_checking },
    Scene { name: "history-row-menu", size: WINDOW, build: history_row_menu },
    Scene { name: "history-branch-submenus", size: WINDOW, build: history_branch_submenus },
    Scene { name: "remote-branch-delete", size: WINDOW, build: remote_branch_delete },
    Scene { name: "local-changes-file-menu", size: WINDOW, build: local_changes_file_menu },
    Scene { name: "sidebar-stashes", size: WINDOW, build: sidebar_stashes },
    Scene { name: "sidebar-sections", size: WINDOW, build: sidebar_sections },
    Scene { name: "sidebar-stash-menu", size: WINDOW, build: sidebar_stash_menu },
    Scene { name: "sidebar-branch-menu", size: WINDOW, build: sidebar_branch_menu },
    Scene { name: "sidebar-tag-menu", size: WINDOW, build: sidebar_tag_menu },
    Scene { name: "sidebar-remote-menu", size: WINDOW, build: sidebar_remote_menu },
    Scene { name: "sidebar-worktrees-menu", size: WINDOW, build: sidebar_worktrees_menu },
    Scene { name: "history-sync-labels", size: WINDOW, build: history_sync_labels },
    Scene { name: "history-detached", size: WINDOW, build: history_detached },
    Scene { name: "sync-in-sync", size: WINDOW, build: sync_in_sync },
    Scene { name: "sync-ahead-behind", size: WINDOW, build: sync_ahead_behind },
    Scene { name: "sync-no-upstream", size: WINDOW, build: sync_no_upstream },
    Scene { name: "sync-buttons-menu", size: WINDOW, build: sync_buttons_menu },
    Scene { name: "sync-buttons-override", size: WINDOW, build: sync_buttons_override },
    Scene { name: "sync-buttons-context-menu", size: WINDOW, build: sync_buttons_context_menu },
    Scene { name: "sync-buttons-pull-menu", size: WINDOW, build: sync_buttons_pull_menu },
    Scene { name: "rebase-editor", size: WINDOW, build: rebase_editor },
    Scene { name: "fetch-menu", size: WINDOW, build: fetch_menu },
    Scene { name: "branch-menu", size: WINDOW, build: branch_menu },
    Scene { name: "fetch-dialog", size: WINDOW, build: fetch_dialog },
    Scene { name: "pull-dialog", size: WINDOW, build: pull_dialog },
    Scene { name: "force-push-review", size: WINDOW, build: force_push_review },
    Scene { name: "image-diff", size: WINDOW, build: image_diff },
    Scene { name: "ignore-target", size: WINDOW, build: ignore_target },
    Scene { name: "submodule-add", size: WINDOW, build: submodule_add },
    Scene { name: "submodule-remove", size: WINDOW, build: submodule_remove },
    Scene { name: "reflog", size: WINDOW, build: reflog },
    Scene { name: "settings", size: WINDOW, build: settings },
    Scene { name: "settings-history", size: WINDOW, build: settings_history },
    Scene { name: "settings-diff", size: WINDOW, build: settings_diff },
    Scene { name: "repository-settings", size: WINDOW, build: repository_settings },
    Scene { name: "repository-settings-network", size: WINDOW, build: repository_settings_network },
    Scene { name: "repository-settings-sign-in", size: WINDOW, build: repository_settings_sign_in },
    Scene { name: "repository-settings-identity", size: WINDOW, build: repository_settings_identity },
    Scene { name: "settings-local-changes", size: WINDOW, build: settings_local_changes },
    Scene { name: "settings-network", size: WINDOW, build: settings_network },
    Scene { name: "settings-identity", size: WINDOW, build: settings_identity },
    Scene { name: "settings-tools", size: WINDOW, build: settings_tools },
    Scene { name: "settings-updates", size: WINDOW, build: settings_updates },
    Scene { name: "activity", size: WINDOW, build: activity },
    Scene { name: "activity-user-empty", size: WINDOW, build: activity_user_empty },
    Scene { name: "activity-push-progress", size: WINDOW, build: activity_push_progress },
    Scene { name: "local-changes", size: WINDOW, build: local_changes },
    Scene { name: "local-changes-empty", size: WINDOW, build: local_changes_empty },
    Scene { name: "local-changes-stashing", size: WINDOW, build: local_changes_stashing },
    Scene { name: "history-committing", size: WINDOW, build: history_committing },
    Scene { name: "local-changes-hunk-hover", size: WINDOW, build: local_changes_hunk_hover },
    Scene { name: "local-changes-line-select", size: WINDOW, build: local_changes_line_select },
    Scene { name: "local-changes-line-pick", size: WINDOW, build: local_changes_line_pick },
    Scene { name: "commit-window", size: WINDOW, build: commit_window },
    Scene { name: "conflict", size: WINDOW, build: conflict },
    Scene { name: "stash-pop-conflict", size: WINDOW, build: stash_pop_conflict },
    Scene { name: "history-empty-repository", size: WINDOW, build: history_empty_repository },
    Scene { name: "local-changes-tree", size: WINDOW, build: local_changes_tree },
    Scene { name: "local-changes-multi-select", size: WINDOW, build: local_changes_multi_select },
    Scene { name: "file-history", size: WINDOW, build: file_history },
    Scene { name: "stashes-inspector", size: WINDOW, build: stashes_inspector },
    Scene { name: "local-changes-combined", size: WINDOW, build: local_changes_combined },
    Scene { name: "local-changes-filter", size: WINDOW, build: local_changes_filter },
    Scene { name: "local-changes-search-open", size: WINDOW, build: local_changes_search_open },
    Scene { name: "local-changes-view-menu", size: WINDOW, build: local_changes_view_menu },
    Scene { name: "local-changes-long-description", size: WIDE, build: local_changes_long_description },
    Scene { name: "local-changes-long-subject", size: WINDOW, build: local_changes_long_subject },
    Scene { name: "local-changes-description-one-character", size: WINDOW, build: local_changes_description_one_character },
    Scene { name: "local-changes-commit-disabled-chevron-hover", size: WINDOW, build: local_changes_commit_disabled_chevron_hover },
    Scene { name: "local-changes-message-empty", size: WIDE, build: local_changes_message_empty },
    Scene { name: "local-changes-message", size: WIDE, build: local_changes_message },
    Scene { name: "local-changes-message-focused", size: WIDE, build: local_changes_message_focused },
    Scene { name: "local-changes-recent-messages", size: WINDOW, build: local_changes_recent_messages },
    Scene { name: "local-changes-commit-menu", size: WINDOW, build: local_changes_commit_menu },
    Scene { name: "local-changes-stage-menu", size: WINDOW, build: local_changes_stage_menu },
    Scene { name: "local-changes-unstage-menu", size: WINDOW, build: local_changes_unstage_menu },
    Scene { name: "focus-commit-chevron", size: WINDOW, build: focus_commit_chevron },
    Scene { name: "local-changes-amend-pushed", size: WINDOW, build: local_changes_amend_pushed },
    Scene { name: "local-changes-suggestions", size: WINDOW, build: local_changes_suggestions },
    Scene { name: "local-changes-spelling", size: WINDOW, build: local_changes_spelling },
    Scene { name: "local-changes-minimum", size: MINIMUM, build: local_changes_minimum },
    Scene { name: "commit-window-minimum", size: MINIMUM, build: commit_window_minimum },
    Scene { name: "repository-tabs", size: WINDOW, build: repository_tabs },
    Scene { name: "repository-tab-marker-picker", size: WINDOW, build: repository_tab_marker_picker },
    Scene { name: "repository-tabs-hover", size: WINDOW, build: repository_tabs_hover },
    Scene { name: "repository-tabs-status", size: WINDOW, build: repository_tabs_status },
    Scene { name: "repository-tabs-working", size: WINDOW, build: repository_tabs_working },
    Scene { name: "repository-tabs-failed", size: WINDOW, build: repository_tabs_failed },
    Scene { name: "repository-tab-counts-menu", size: WINDOW, build: repository_tab_counts_menu },
    Scene { name: "header-idle", size: WINDOW, build: header_idle },
    Scene { name: "header-pull-progress", size: WINDOW, build: header_pull_progress },
    Scene { name: "header-sync-pushing", size: WINDOW, build: header_sync_pushing },
    Scene { name: "header-waiting", size: WINDOW, build: header_waiting },
    Scene { name: "header-housekeeping", size: WINDOW, build: header_housekeeping },
    Scene { name: "sync-running-busy", size: WINDOW, build: sync_running_busy },
    Scene { name: "header-narrow", size: egui::vec2(900., 620.), build: header_narrow },
    Scene { name: "lfs-bar", size: WINDOW, build: lfs_bar },
    Scene { name: "lfs-bar-update", size: WINDOW, build: lfs_bar_update },
    Scene { name: "lfs-bar-always", size: WINDOW, build: lfs_bar_always },
    Scene { name: "lfs-bar-narrow", size: egui::vec2(900., 620.), build: lfs_bar_update },
    Scene { name: "menu-lfs", size: WINDOW, build: menu_lfs },
    Scene { name: "sidebar-branch-creating", size: WINDOW, build: sidebar_branch_creating },
    Scene { name: "sidebar-stash-pushing", size: WINDOW, build: sidebar_stash_pushing },
    Scene { name: "focus-discard", size: WINDOW, build: focus_discard },
    Scene { name: "focus-discard-cancel", size: WINDOW, build: focus_discard_cancel },
    Scene { name: "focus-fetch-tabbed", size: WINDOW, build: focus_fetch_tabbed },
];

/// Authors, so the names and generated avatars in the pictures stay the same.
const ADA: &str = "Ada Lovelace <ada@example.invalid>";
const GRACE: &str = "Grace Hopper <grace@example.invalid>";
const LINUS: &str = "Linus Park <linus@example.invalid>";

/// A disposable repository whose commits get fixed authors and dates.
pub(crate) struct Repo {
    pub(crate) temp: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) git: Arc<Git>,
    clock: Cell<i64>,
}
impl Repo {
    /// An empty `main` in `<temp>/<name>`, with its own Git configuration.
    pub(crate) fn new(name: &str) -> Self {
        let temp = tempfile::Builder::new().prefix("shovel-scene-").tempdir().unwrap();
        let config = temp.path().join("gitconfig");
        // The global excludes file is named here, so no picture shows the real home folder.
        let excludes = temp.path().join("global-ignore").display().to_string().replace('\\', "/");
        fs::write(
            &config,
            format!(
                "[user]\nname=Ada Lovelace\nemail=ada@example.invalid\n[commit]\ngpgsign=false\n\
                 [core]\nautocrlf=false\nexcludesFile={excludes}\n[init]\ndefaultBranch=main\n\
                 [protocol \"file\"]\nallow=always\n"
            ),
        )
        .unwrap();
        let mut git = crate::history_view::tests::discovered_git();
        git.environment.insert("GIT_CONFIG_GLOBAL".into(), Some(config.into_os_string()));
        git.environment.insert("GIT_CONFIG_NOSYSTEM".into(), Some("1".into()));
        let root = temp.path().join(name);
        fs::create_dir(&root).unwrap();
        let repo = Self { temp, root, git: Arc::new(git), clock: Cell::new(1_767_261_600) };
        repo.git(&["init", "--initial-branch=main"]);
        repo
    }
    /// Runs Git in `directory` at the next fixed time and returns its trimmed output.
    pub(crate) fn run(&self, directory: &Path, args: &[&str]) -> String {
        self.clock.set(self.clock.get() + 3_600 * 7);
        let when = format!("{} +0100", self.clock.get());
        let mut git = (*self.git).clone();
        for key in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
            git.environment.insert(key.into(), Some(when.clone().into()));
        }
        let request = git.request(directory, args.iter().copied(), Lifetime::AcceptedCommand, 1 << 22);
        let output = process::run(&request, &Cancellation::default(), None).unwrap();
        assert!(output.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim_end().to_owned()
    }
    pub(crate) fn git(&self, args: &[&str]) -> String {
        self.run(&self.root, args)
    }
    pub(crate) fn write(&self, path: &str, contents: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    /// Writes `files`, stages them and commits them as `author`.
    pub(crate) fn commit(&self, author: &str, message: &str, files: &[(&str, &[u8])]) {
        for (path, contents) in files {
            self.write(path, contents);
        }
        let mut args = vec!["add", "--"];
        args.extend(files.iter().map(|(path, _)| *path));
        self.git(&args);
        self.git(&["commit", "--allow-empty", "--author", author, "-m", message]);
    }
    /// Rewrites the index once its files are older than a second, so their stamps are
    /// not "racily clean" and Shovel's status reads do not refresh it, which its watch
    /// would report as a change to read again.
    pub(crate) fn settle_index(&self) {
        std::thread::sleep(std::time::Duration::from_millis(1100));
        self.git(&["update-index", "-q", "--refresh"]);
    }
    /// A small project: two merged branches, a tag and a feature still open.
    pub(crate) fn project() -> Self {
        let repo = Self::new("lighthouse");
        repo.commit(ADA, "Initial commit", &[("README.md", b"# Lighthouse\n"), ("src/main.rs", b"fn main() {}\n")]);
        repo.commit(ADA, "Add configuration loader", &[("src/config.rs", b"pub struct Config;\n")]);
        repo.git(&["switch", "--quiet", "-c", "feature/beacon"]);
        repo.commit(GRACE, "Draft the beacon protocol", &[("src/beacon.rs", b"pub fn pulse() {}\n")]);
        repo.commit(GRACE, "Beacon: retry with backoff", &[("src/beacon.rs", b"pub fn pulse() { retry() }\nfn retry() {}\n")]);
        repo.git(&["switch", "--quiet", "main"]);
        repo.commit(LINUS, "Fix typo in README", &[("README.md", b"# Lighthouse\n\nA tiny signal tower.\n")]);
        repo.git(&["merge", "--no-ff", "feature/beacon", "-m", "Merge branch 'feature/beacon'"]);
        repo.git(&["tag", "-a", "v1.0", "-m", "Lighthouse 1.0"]);
        repo.git(&["switch", "--quiet", "-c", "fix/timeout"]);
        repo.commit(LINUS, "Raise the network timeout", &[("src/config.rs", b"pub struct Config;\npub const TIMEOUT: u32 = 30;\n")]);
        repo.git(&["switch", "--quiet", "main"]);
        repo.commit(ADA, "Document the release steps", &[("RELEASING.md", b"1. Tag\n2. Publish\n")]);
        repo.git(&["merge", "--no-ff", "fix/timeout", "-m", "Merge branch 'fix/timeout'"]);
        repo.git(&["switch", "--quiet", "-c", "feature/dashboard"]);
        repo.commit(GRACE, "Sketch the status dashboard", &[("src/dashboard.rs", b"pub fn draw() {}\n")]);
        repo.git(&["switch", "--quiet", "main"]);
        repo.commit(ADA, "Bump version to 1.1", &[("VERSION", b"1.1.0\n")]);
        repo
    }
    /// [`Self::project`] pushed to a bare `origin` beside it, `main` tracking it.
    pub(crate) fn tracked() -> Self {
        let repo = Self::project();
        let remote = repo.temp.path().join("origin.git");
        repo.git(&["init", "--quiet", "--bare", remote.to_str().unwrap()]);
        repo.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
        repo.git(&["push", "--quiet", "--set-upstream", "origin", "main", "feature/dashboard"]);
        repo
    }
    /// [`Self::tracked`] after `origin` gained someone else's commit and `main` one of
    /// its own: ahead 1 and behind 1 once fetched.
    pub(crate) fn diverged() -> Self {
        let repo = Self::tracked();
        let other = repo.temp.path().join("other");
        let remote = repo.temp.path().join("origin.git");
        repo.git(&["clone", "--quiet", "--branch", "main", remote.to_str().unwrap(), other.to_str().unwrap()]);
        fs::write(other.join("CHANGELOG.md"), "## 1.1\n- Faster beacon\n").unwrap();
        repo.run(&other, &["add", "CHANGELOG.md"]);
        repo.run(&other, &["commit", "--author", GRACE, "-m", "Start the changelog"]);
        repo.run(&other, &["push", "--quiet", "origin", "main"]);
        repo.commit(ADA, "Tune the beacon interval", &[("src/beacon.rs", b"pub fn pulse() { retry() }\nfn retry() {}\nconst INTERVAL: u32 = 5;\n")]);
        repo.git(&["fetch", "--quiet", "origin"]);
        repo
    }
    /// [`Self::project`] with `vendor/beacon-kit` as a submodule, its source beside it.
    pub(crate) fn with_submodule() -> Self {
        let repo = Self::project();
        let child = repo.temp.path().join("beacon-kit");
        fs::create_dir(&child).unwrap();
        repo.run(&child, &["init", "--quiet", "--initial-branch=main"]);
        fs::write(child.join("kit.rs"), "pub fn kit() {}\n").unwrap();
        repo.run(&child, &["add", "kit.rs"]);
        repo.run(&child, &["commit", "--quiet", "-m", "Beacon kit"]);
        repo.git(&["submodule", "add", "--quiet", "--", child.to_str().unwrap(), "vendor/beacon-kit"]);
        repo.git(&["commit", "--quiet", "-m", "Add the beacon kit"]);
        repo
    }
}

/// A `width × height` PNG of `color` with a lighter square in the middle.
fn png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(width, height, |x, y| {
        let inner = x > width / 4 && x < width * 3 / 4 && y > height / 4 && y < height * 3 / 4;
        let [r, g, b] = color;
        image::Rgb(if inner { [r / 2 + 127, g / 2 + 127, b / 2 + 127] } else { color })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// Opens `repo` in the shot and keeps it alive.
fn open(shot: &mut Shot, repo: Repo) {
    repo.settle_index();
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.keep(repo);
}
/// The selected tab's loaded history, newest first.
fn entries(shot: &Shot) -> Vec<shovel_core::git::Entry> {
    let rows = &shot.app.tabs[shot.app.selected].rows.as_ref().unwrap().index;
    rows.entries(0..rows.len())
}
fn commit_named(shot: &Shot, subject: &str) -> shovel_core::git::Commit {
    entries(shot)
        .into_iter()
        .find(|e| e.commit.subject() == subject)
        .unwrap_or_else(|| panic!("no commit {subject:?}"))
        .commit
}
/// Selects the commit with `subject` in History, as clicking its row does.
fn select(shot: &mut Shot, subject: &str) {
    let hash = commit_named(shot, subject).hash;
    let tab = &mut shot.app.tabs[shot.app.selected];
    tab.selected = Some(hash);
    tab.comparison = None;
    tab.scroll_selected = true;
    shot.settle();
}
/// Opens `menu` and chooses `item`, both by their text.
fn menu(shot: &mut Shot, menu: &str, item: &str) {
    shot.click(&strings::text(menu));
    shot.click(&strings::text(item));
}

/// Three repository tabs, the middle one selected and the first with a green marker.
fn repository_tabs(shot: &mut Shot) {
    open(shot, Repo::tracked());
    for name in ["harbor", "compass"] {
        let repo = Repo::new(name);
        repo.commit(ADA, "Initial commit", &[("README.md", b"# Notes\n")]);
        open(shot, repo);
    }
    let first = shot.app.tabs[0].id;
    let ctx = shot.ctx.clone();
    shot.app.set_tab_marker(first, Some(tab_markers::Color::Green), &ctx);
    shot.click("harbor");
}

/// The same three tabs with the pointer over the last, inactive one.
fn repository_tabs_hover(shot: &mut Shot) {
    repository_tabs(shot);
    shot.hover = Some("compass".into());
}

/// The three tabs after an automatic fetch, all with local changes: the first marked green
/// with counts on (2 behind, 1 ahead); the middle one with neither, so no dot and no counts
/// although it is 4 behind; the last with counts on and no marker (3 behind, no dot) and its
/// tooltip open.
fn repository_tabs_status(shot: &mut Shot) {
    use shovel_core::divergence::State;
    repository_tabs(shot);
    shot.settle();
    let ctx = shot.ctx.clone();
    let fetched = chrono::Local::now().date_naive().and_hms_opt(9, 41, 7).unwrap();
    let fetched: std::time::SystemTime = fetched.and_local_timezone(chrono::Local).earliest().unwrap().into();
    for (index, ahead, behind, shown) in [(0, 1, 2, true), (1, 0, 4, false), (2, 0, 3, true)] {
        let id = shot.app.tabs[index].id;
        shot.app.set_tab_counts(id, shown, &ctx);
        let counts = crate::auto_fetch::Counts { branch: Some("main".into()), state: State::Available { ahead, behind } };
        shot.app.tab_markers.record_fetch(id, Some(counts), Some(fetched));
        shot.app.tab_markers.observe(id, tab_markers::Status::Changed);
    }
    shot.hover = Some("compass".into());
}

/// Work in tabs not shown: the first (green marker) spins for a Push still running, its
/// tooltip open with Git's progress; the last has a green badge for a Push that ended there.
/// The spinner is held still, as the header's is for pictures.
fn repository_tabs_working(shot: &mut Shot) {
    repository_tabs(shot);
    shot.settle();
    header_status::pin(Some((None, false)));
    let (first, last) = (shot.app.tabs[0].id, shot.app.tabs[2].id);
    let progress = header_status::parse_progress("Writing objects:  60% (9/15), 1.38 MiB | 1.37 MiB/s").unwrap().0;
    let text = strings::format("TabActivity", &[&strings::text("Push"), &progress]);
    let started = chrono::Utc::now() - chrono::Duration::seconds(3);
    shot.app.tab_markers.pinned_work.insert(first, crate::operations::TabWork { text, started });
    shot.app.tab_markers.finished(last, false, strings::format("TabActivity", &["Push origin/main", "Pushed 3 commits"]));
    show_tooltips(shot);
    shot.hover = Some("lighthouse".into());
}

/// A Push that failed in the last tab while another was shown: a red badge, its tooltip open.
fn repository_tabs_failed(shot: &mut Shot) {
    repository_tabs(shot);
    shot.settle();
    let last = shot.app.tabs[2].id;
    let failed = strings::format("ActivityFailed", &["the remote has newer commits"]);
    shot.app.tab_markers.finished(last, true, strings::format("TabActivity", &["Push origin/main", &failed]));
    show_tooltips(shot);
    shot.hover = Some("compass".into());
}

/// Tooltips show at once under the hovered point, as they do after a moment's rest.
fn show_tooltips(shot: &mut Shot) {
    shot.ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.;
        style.interaction.show_tooltips_only_when_still = false;
    });
}

/// The first tab's context menu with counts on: "Show pull/push counts" is checked.
fn repository_tab_counts_menu(shot: &mut Shot) {
    repository_tabs_status(shot);
    shot.hover = None;
    shot.right_click("lighthouse");
}

/// The first tab's context menu with its marker colors, green chosen.
fn repository_tab_marker_picker(shot: &mut Shot) {
    repository_tabs(shot);
    shot.right_click("lighthouse");
}

pub(crate) fn history(shot: &mut Shot) {
    open(shot, Repo::tracked());
    select(shot, "Merge branch 'feature/beacon'");
}

/// The newest commit's context menu: its branch, then the actions down to Reset.
pub(crate) fn history_row_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    let subject = entries(shot)[0].commit.subject().to_owned();
    select(shot, &subject);
    let row = shot
        .find(|node| node.label().or(node.description()).is_some_and(|text| text.starts_with(&subject)))
        .unwrap_or_else(|| panic!("no History row for {subject:?}"));
    shot.click_at(row.center(), egui::PointerButton::Secondary);
    shot.pointer_away();
}

/// The History row menu on the commit carrying `main` and `origin/main`, with the
/// `origin/main` submenu open beside the `main (current)` one.
pub(crate) fn history_branch_submenus(shot: &mut Shot) {
    history_row_menu(shot);
    shot.click("origin/main");
}

/// Delete remote branch… from `origin/feature/dashboard`'s History submenu: the review
/// naming the branch, its server and commit, with the red Delete and Cancel focused.
fn remote_branch_delete(shot: &mut Shot) {
    open(shot, Repo::tracked());
    let subject = "Sketch the status dashboard";
    select(shot, subject);
    let row = shot
        .find(|node| node.label().or(node.description()).is_some_and(|text| text.starts_with(subject)))
        .unwrap_or_else(|| panic!("no History row for {subject:?}"));
    shot.click_at(row.center(), egui::PointerButton::Secondary);
    shot.click("origin/feature/dashboard");
    shot.click(&strings::text("RemoteBranchDeleteMenu"));
    shot.until("the remote branch review", |app| app.remotes.is_open());
    shot.pointer_away();
}

/// The Local Changes file menu on an unstaged file, with its shortcut hints.
pub(crate) fn local_changes_file_menu(shot: &mut Shot) {
    let repo = changes(shot);
    shot.right_click("Unstaged · Modified · src/config.rs");
    shot.pointer_away();
    shot.keep(repo);
}

/// The file menu → Discard… on an unstaged file: the review starts on its red Discard, whose
/// border shows the focus.
fn focus_discard(shot: &mut Shot) {
    let repo = changes(shot);
    shot.right_click("Unstaged · Modified · src/config.rs");
    shot.click(&strings::text("FileDiscardMenu"));
    shot.until("the discard review", |app| commit::screenshot_hooks::file_confirmation_open(&app.editors[0]));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// [`focus_discard`] after Tab: Cancel has the focus, Discard rests.
fn focus_discard_cancel(shot: &mut Shot) {
    focus_discard(shot);
    shot.key(egui::Key::Tab, egui::Modifiers::NONE);
}

/// The Fetch form after Tab from its focused Fetch: Cancel has the focus, Fetch rests.
fn focus_fetch_tabbed(shot: &mut Shot) {
    fetch_dialog(shot);
    shot.key(egui::Key::Tab, egui::Modifiers::NONE);
}

/// The commit hover card over a row with a description, the row below it selected.
fn history_hover_card(shot: &mut Shot) {
    let repo = Repo::tracked();
    let message = "Tune the beacon interval\n\nFive seconds keeps the beam visible from the harbor\nwithout draining the battery.\n\nMeasured on the night run.";
    repo.commit(ADA, message, &[("src/beacon.rs", b"pub fn pulse() { retry() }\nfn retry() {}\nconst INTERVAL: u32 = 5;\n")]);
    open(shot, repo);
    select(shot, "Bump version to 1.1");
    shot.ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.;
        style.interaction.show_tooltips_only_when_still = false;
    });
    shot.hover = Some("Tune the beacon interval.".into());
}

/// The Commit tab of a plain commit: the author alone, its SHA and one parent, the
/// subject and its description, then the changed files.
fn details_plain(shot: &mut Shot) {
    let repo = Repo::tracked();
    let message = "Tune the beacon interval

Five seconds keeps the beam visible from the harbor
without draining the battery.

Measured on the night run.";
    repo.commit(ADA, message, &[
        ("src/beacon.rs", b"pub fn pulse() { retry() }
fn retry() {}
const INTERVAL: u32 = 5;
"),
        ("docs/beacon/interval.md", b"# Interval

Five seconds.
"),
    ]);
    open(shot, repo);
    select(shot, "Tune the beacon interval");
}

/// A commit Grace wrote and Ada rebased onto `main` later: Author and Committer side by
/// side, each with its own picture, email and date.
fn details_rebased(shot: &mut Shot) {
    let repo = Repo::project();
    repo.git(&["switch", "--quiet", "feature/dashboard"]);
    let message = "Show the beacon state on the dashboard

Green while pulsing, amber while retrying.";
    repo.commit(GRACE, message, &[("src/dashboard.rs", b"pub fn draw() { state() }
fn state() {}
")]);
    repo.git(&["rebase", "--quiet", "main"]);
    repo.git(&["switch", "--quiet", "main"]);
    open(shot, repo);
    select(shot, "Show the beacon state on the dashboard");
}

/// A merge: two parent links.
fn details_merge(shot: &mut Shot) {
    open(shot, Repo::tracked());
    select(shot, "Merge branch 'fix/timeout'");
}

/// The merge's second parent link hovered: its card with the short hash, subject, author
/// and date.
fn details_parent_card(shot: &mut Shot) {
    details_merge(shot);
    let merge = commit_named(shot, "Merge branch 'fix/timeout'");
    shot.ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let parent = crate::commit_summary::short(&merge.parents[1]).to_owned();
    shot.hover = Some(strings::format("CommitParentLink", &[&parent]));
}

/// History while its stream is still listing: the rows read so far, then
/// placeholders for the rows Git counted but has not listed yet, scrolled so
/// both show. The stream is held at its first rows, as a slow Git would.
fn history_streaming(shot: &mut Shot) {
    open(shot, Repo::tracked());
    let tab = &mut shot.app.tabs[shot.app.selected];
    let rows = tab.rows.as_ref().expect("the listed history");
    let read = rows.len().saturating_sub(3);
    let mut streaming = crate::history_rows::Rows::new(rows.index.first_screen(read), rows.stream, Cancellation::default());
    streaming.expected = Some(24_000);
    tab.rows = Some(streaming);
    tab.view.restore_offset = Some(egui::vec2(0., (read as f32 - 4.) * crate::history_row::HEIGHT));
    shot.settle();
}

/// The first rows of an opened repository, not yet checked against its refs:
/// the note floats over the list's corner and the details pane has its usual tabs.
fn history_checking(shot: &mut Shot) {
    history(shot);
    shot.app.tabs[shot.app.selected].view.initial_history = true;
    shot.settle();
}

/// Tags and Worktrees opened and two of three stashes picked: the rows touch, so the
/// selection reads as one block; the current branch and worktree are bold.
fn sidebar_stashes(shot: &mut Shot) {
    let repo = Repo::project();
    for (n, message) in ["Try a brighter beam", "Half-done retry tweak", "Notes for the dashboard"].into_iter().enumerate() {
        repo.write("README.md", format!("# Lighthouse\n\nDraft {n}\n"));
        repo.git(&["stash", "push", "--quiet", "-m", message]);
    }
    open(shot, repo);
    for section in ["Tags", "Worktrees"] {
        shot.click(&format!("{}  1", strings::text(section)));
    }
    shot.click("stash@{0}  On main: Notes for the dashboard");
    shot.settle();
    let tab = &mut shot.app.tabs[shot.app.selected];
    let references = tab.history.as_ref().unwrap().snapshot.references.clone();
    let second = references.iter().find(|r| r.name == "stash@{1}").unwrap();
    tab.view.stash_selection.select(second, &references, egui::Modifiers::SHIFT);
    shot.pointer_away();
}

/// A stash row's menu in the sidebar: Apply and Pop, then the red Drop with its icon.
pub(crate) fn sidebar_stash_menu(shot: &mut Shot) {
    let repo = Repo::project();
    repo.write("README.md", "# Lighthouse\n\nDraft\n");
    repo.git(&["stash", "push", "--quiet", "-m", "Try a brighter beam"]);
    open(shot, repo);
    shot.right_click("stash@{0}  On main: Try a brighter beam");
    shot.pointer_away();
}

/// A branch row's menu in the sidebar: Switch, the upstream, then the red Delete.
fn sidebar_branch_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    shot.right_click("fix/timeout");
    shot.pointer_away();
}

/// The tag row's menu with Push to open on its remote, above the red Delete.
fn sidebar_tag_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    shot.click(&format!("{}  1", strings::text("Tags")));
    shot.right_click("v1.0");
    shot.click(&strings::text("TagPushTo"));
}

/// A remote's header menu: Fetch with the toolbar's icon, then Add and Manage remotes.
fn sidebar_remote_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    let title = format!("{}  ", strings::text("Remotes"));
    let header = shot.find(|node| node.label().is_some_and(|label| label.starts_with(&title))).expect("the Remotes header");
    shot.click_at(header.center(), egui::PointerButton::Primary);
    shot.right_click("origin");
    shot.pointer_away();
}

/// The Worktrees section header's menu: New worktree and Prune.
fn sidebar_worktrees_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    shot.right_click(&format!("{}  1", strings::text("Worktrees")));
    shot.pointer_away();
}

/// Every sidebar section open, each with a row: a remote, a submodule, a second
/// worktree and a stash beside the branches and the tag.
fn sidebar_sections(shot: &mut Shot) {
    let repo = Repo::with_submodule();
    let remote = repo.temp.path().join("origin.git");
    repo.git(&["init", "--quiet", "--bare", remote.to_str().unwrap()]);
    repo.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    repo.git(&["push", "--quiet", "--set-upstream", "origin", "main", "feature/dashboard"]);
    let beacon = repo.temp.path().join("lighthouse-beacon");
    repo.git(&["worktree", "add", "--quiet", beacon.to_str().unwrap(), "feature/beacon"]);
    repo.write("README.md", "# Lighthouse\n\nDraft\n");
    repo.git(&["stash", "push", "--quiet", "-m", "Try a brighter beam"]);
    open(shot, repo);
    for section in ["Remotes", "Tags", "Submodules", "Worktrees"] {
        let title = format!("{}  ", strings::text(section));
        let header = shot
            .find(|node| node.label().is_some_and(|label| label.starts_with(&title)))
            .unwrap_or_else(|| panic!("no {section} header"));
        shot.click_at(header.center(), egui::PointerButton::Primary);
    }
    shot.settle();
    shot.pointer_away();
}

/// History labels: `main` in sync with `origin/main` (one label with a cloud),
/// `feature/dashboard` one commit ahead of its upstream, `fix/timeout` with none.
fn history_sync_labels(shot: &mut Shot) {
    let repo = Repo::tracked();
    repo.git(&["switch", "--quiet", "feature/dashboard"]);
    repo.commit(GRACE, "Dashboard: show beacon health", &[("src/dashboard.rs", b"pub fn draw() { health() }\nfn health() {}\n")]);
    repo.git(&["switch", "--quiet", "main"]);
    open(shot, repo);
    select(shot, "Merge branch 'fix/timeout'");
}

/// A detached HEAD: the header names the commit, and its History row has a ringed dot and the
/// pointed Detached label, with another row selected.
fn history_detached(shot: &mut Shot) {
    let repo = Repo::tracked();
    let head = repo.git(&["rev-parse", "main~2"]);
    repo.git(&["switch", "--quiet", "--detach", head.trim()]);
    open(shot, repo);
    select(shot, "Merge branch 'fix/timeout'");
}

/// View → Appearance: a menu with its submenu open.
fn menu_submenu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    menu(shot, "ViewMenu", "WorkspaceAppearance");
}

/// File, with Recent repositories open: the icon column, in the submenu too.
fn menu_file(shot: &mut Shot) {
    open(shot, Repo::tracked());
    menu(shot, "FileMenu", "RecentRepositories");
}
/// A top menu open on a repository, for its icon column.
fn top_menu(shot: &mut Shot, title: &str) {
    open(shot, Repo::tracked());
    shot.click(&strings::text(title));
}
fn menu_view(shot: &mut Shot) {
    top_menu(shot, "ViewMenu");
}
fn menu_repository(shot: &mut Shot) {
    top_menu(shot, "RepositoryMenu");
}
fn menu_window(shot: &mut Shot) {
    top_menu(shot, "WindowMenu");
}
fn menu_help(shot: &mut Shot) {
    top_menu(shot, "HelpMenu");
}

/// Repository → Filter, with a message typed.
fn history_filter(shot: &mut Shot) {
    open(shot, Repo::tracked());
    menu(shot, "RepositoryMenu", "RepositoryFilter");
    shot.type_text("beacon");
}

fn sync_in_sync(shot: &mut Shot) {
    open(shot, Repo::tracked());
}

fn sync_ahead_behind(shot: &mut Shot) {
    open(shot, Repo::diverged());
}

fn sync_no_upstream(shot: &mut Shot) {
    open(shot, Repo::project());
}

/// Sync menu → Buttons for this repository, following the Settings default.
fn sync_buttons_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    menu(shot, "SyncMenu", "NetworkButtonsRepository");
}

/// This repository chose Pull and Push from a right click on Sync.
fn sync_buttons_override(shot: &mut Shot) {
    open(shot, Repo::tracked());
    shot.right_click("Sync");
    shot.click(&strings::text("NetworkButtonsUseSeparate"));
    shot.pointer_away();
}

/// Then a right click on Pull: its choice selected.
fn sync_buttons_context_menu(shot: &mut Shot) {
    sync_buttons_override(shot);
    shot.right_click("Pull");
}

/// Then Pull's chevron → Buttons for this repository: the way back to Sync.
fn sync_buttons_pull_menu(shot: &mut Shot) {
    sync_buttons_override(shot);
    shot.click(&strings::format("NetworkMenu", &[&strings::text("Pull")]));
    shot.click(&strings::text("NetworkButtonsRepository"));
}

/// The interactive rebase of the four commits on `feature/dashboard`, as History's
/// "Rebase interactively from here" opens it.
pub(crate) fn rebase_editor(shot: &mut Shot) {
    let repo = Repo::project();
    repo.git(&["switch", "--quiet", "feature/dashboard"]);
    repo.commit(GRACE, "Dashboard: show beacon health", &[("src/dashboard.rs", b"pub fn draw() { health() }\nfn health() {}\n")]);
    repo.commit(LINUS, "fixup! Sketch the status dashboard", &[("src/dashboard.rs", b"pub fn draw() { health(); }\nfn health() {}\n")]);
    repo.commit(GRACE, "Dashboard: colour the warnings", &[("src/dashboard.rs", b"pub fn draw() { health(); warn(); }\nfn health() {}\nfn warn() {}\n")]);
    open(shot, repo);
    let snapshot = shot.app.tabs[shot.app.selected].history.as_ref().unwrap().snapshot.clone();
    let first = commit_named(shot, "Sketch the status dashboard").hash;
    let commits = rebase_editor::range(&snapshot, &entries(shot), &first, false).unwrap();
    shot.app.open_rebase_editor(snapshot, commits);
}

/// The Fetch chevron's dropdown: Fetch all open repositories and Fetch options….
fn fetch_menu(shot: &mut Shot) {
    open(shot, Repo::tracked());
    shot.click(&strings::format("NetworkMenu", &[&strings::text("Fetch")]));
    shot.pointer_away();
}

/// The Branch chevron's dropdown: New branch…, the branches, the upstream and Delete.
fn branch_menu(shot: &mut Shot) {
    open(shot, Repo::project());
    shot.click(&strings::text("BranchMenu"));
    shot.pointer_away();
}

/// Fetch dropdown → Fetch options…: the Fetch form.
pub(crate) fn fetch_dialog(shot: &mut Shot) {
    open(shot, Repo::tracked());
    shot.click(&strings::format("NetworkMenu", &[&strings::text("Fetch")]));
    shot.click(&strings::text("FetchOptions"));
    shot.until("the Fetch form", |app| app.operations.modal_open());
    shot.pointer_away();
}

/// Repository → Pull…: the Pull form.
pub(crate) fn pull_dialog(shot: &mut Shot) {
    open(shot, Repo::tracked());
    menu(shot, "RepositoryMenu", "RepositoryPull");
    shot.until("the Pull form", |app| app.operations.modal_open());
    shot.pointer_away();
}

/// Sync menu → Force push… on a diverged branch: the review after its fetch.
fn force_push_review(shot: &mut Shot) {
    open(shot, Repo::diverged());
    shot.app.operations.set_authentication_helper(askpass());
    shot.click(&strings::text("SyncMenu"));
    shot.click(&strings::text("ForcePushOffer"));
    shot.until("the force push review", |app| app.operations.modal_open());
}
/// ShovelAskPass.exe beside the test binary's `deps` folder, where cargo builds it.
fn askpass() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.parent().unwrap().parent().unwrap().join("ShovelAskPass.exe")
}

/// History on a commit that changed a PNG, with that file open in the details.
fn image_diff(shot: &mut Shot) {
    let repo = Repo::project();
    repo.commit(ADA, "Add the logo", &[("assets/logo.png", &png(96, 64, [40, 90, 200]))]);
    repo.commit(GRACE, "Recolour the logo", &[("assets/logo.png", &png(128, 64, [220, 120, 30]))]);
    // A taller details pane, as dragging its divider up gives, so both images show.
    shot.app.settings.set("RustDetailsRatio", serde_json::json!(0.6));
    open(shot, repo);
    select(shot, "Recolour the logo");
    let commit = commit_named(shot, "Recolour the logo");
    let ctx = shot.ctx.clone();
    let tab = shot.app.selected;
    let pane = shot.app.tabs[tab].comparison.as_mut().expect("the details pane");
    pane.select_file(&commit, "assets/logo.png", &ctx);
}

/// A working tree with staged, unstaged, deleted and untracked files, opened in Local
/// Changes inside the workspace.
fn changes(shot: &mut Shot) -> Repo {
    changes_opened(shot, true)
}

/// [`changes`] in the workspace (`inline`) or in the separate Commit window.
fn changes_opened(shot: &mut Shot, inline: bool) -> Repo {
    changes_from(shot, Repo::project(), inline)
}

/// [`changes`] in `repo`.
fn changes_from(shot: &mut Shot, repo: Repo, inline: bool) -> Repo {
    repo.write("README.md", "# Lighthouse\n\nA tiny signal tower for small harbours.\n");
    repo.git(&["add", "README.md"]);
    repo.git(&["rm", "--quiet", "RELEASING.md"]);
    repo.write("src/config.rs", "pub struct Config;\npub const TIMEOUT: u32 = 45;\n");
    repo.write("src/beacon.rs", "pub fn pulse() { retry() }\nfn retry() { /* backoff */ }\n");
    repo.write("notes/todo.txt", "- lamp test\n");
    repo.write("build.log", "compiled in 3.2 s\n");
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(inline));
    repo.settle_index();
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.app.open_commit();
    shot.until("the Local Changes read", |app| app.editors.first().is_some_and(|e| e.context.is_some()));
    shot.settle();
    repo
}

pub(crate) fn local_changes(shot: &mut Shot) {
    let repo = changes(shot);
    shot.keep(repo);
}

/// A stash push running: the staged and unstaged rows it takes stay, dimmed and marked
/// "Being stashed"; the untracked ones it leaves are drawn as usual.
fn local_changes_stashing(shot: &mut Shot) {
    let repo = changes(shot);
    shot.app.editors[0].pin_stash_hold();
    shot.settle();
    shot.keep(repo);
}

/// A commit accepted and still running: its temporary row above HEAD, with "now",
/// "Committing…" for the hash and a hollow dot on HEAD's lane.
fn history_committing(shot: &mut Shot) {
    let repo = Repo::tracked();
    let head = repo.git(&["rev-parse", "HEAD"]);
    crate::commit::pending::begin(crate::commit::pending::Pending::new(
        repo.root.clone(),
        1,
        head,
        "Polish the beacon timing".into(),
        ("Ada Lovelace".into(), "ada@example.invalid".into()),
    ));
    open(shot, repo);
}

/// The same changes in the separate Commit window.
pub(crate) fn commit_window(shot: &mut Shot) {
    let repo = changes_opened(shot, false);
    shot.keep(repo);
}

/// A merge stopped on a conflict in `src/config.rs`, its file selected in Local Changes:
/// the conflict summary with both sides' cards.
pub(crate) fn conflict(shot: &mut Shot) {
    let repo = Repo::project();
    repo.git(&["switch", "--quiet", "-c", "feature/timeouts"]);
    repo.commit(GRACE, "Lower the timeout", &[("src/config.rs", b"pub struct Config;\npub const TIMEOUT: u32 = 10;\n")]);
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit(ADA, "Raise the timeout", &[("src/config.rs", b"pub struct Config;\npub const TIMEOUT: u32 = 90;\n")]);
    let mut git = (*repo.git).clone();
    git.environment.insert("GIT_AUTHOR_DATE".into(), Some("1767900000 +0100".into()));
    git.environment.insert("GIT_COMMITTER_DATE".into(), Some("1767900000 +0100".into()));
    let merge = git.request(&repo.root, ["merge", "--no-edit", "feature/timeouts"], Lifetime::AcceptedCommand, 1 << 16);
    assert!(!process::run(&merge, &Cancellation::default(), None).unwrap().success(), "the merge conflicts");
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(true));
    // Not `settle_index`: Git refuses to refresh an index with unmerged entries.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.app.open_commit();
    shot.until("the Local Changes read", |app| app.editors.first().is_some_and(|e| e.context.is_some()));
    shot.click("Conflicted · Unmerged · src/config.rs");
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// History after a stash came back with conflicts: no sequence is paused, yet the band above
/// History, the sidebar's Local Changes row and Commit mark the unresolved file.
pub(crate) fn stash_pop_conflict(shot: &mut Shot) {
    let repo = Repo::project();
    std::fs::write(repo.root.join("src/config.rs"), b"pub struct Config;\npub const TIMEOUT: u32 = 10;\n").unwrap();
    repo.git(&["stash", "push", "--quiet", "-m", "Lower the timeout"]);
    repo.commit(ADA, "Raise the timeout", &[("src/config.rs", b"pub struct Config;\npub const TIMEOUT: u32 = 90;\n")]);
    let pop = repo.git.request(&repo.root, ["stash", "pop"], Lifetime::AcceptedCommand, 1 << 16);
    assert!(!process::run(&pop, &Cancellation::default(), None).unwrap().success(), "the pop conflicts");
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(true));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.until("the conflict read", |app| app.tab_markers.verified_conflicts(&app.tabs[0]) == Some(true));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// Local Changes with nothing changed: both file lists and the diff pane show only their background.
fn local_changes_empty(shot: &mut Shot) {
    let repo = Repo::project();
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(true));
    repo.settle_index();
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.app.open_commit();
    shot.until("the Local Changes read", |app| app.editors.first().is_some_and(|e| e.context.is_some()));
    shot.settle();
    shot.keep(repo);
}

/// Local Changes with `src/beacon.rs` changed in several blocks and its diff open.
fn hunk_diff(shot: &mut Shot) -> Repo {
    let repo = Repo::project();
    let before = "pub fn pulse() {
    retry()
}

fn retry() {
    let delay = 1;
    send(delay);
}

fn send(delay: u32) {
    println!(\"pulse after {delay} s\");
}
";
    repo.commit(ADA, "Send one pulse", &[("src/beacon.rs", before.as_bytes())]);
    repo.write(
        "src/beacon.rs",
        "//! The harbour beacon.
pub fn pulse() {
    retry()
}

fn retry() {
    let mut delay = 1;
    while delay < 32 {
        send(delay);
        delay *= 2;
    }
}

fn send(delay: u32) {
    println!(\"pulse after {delay} s\");
}
",
    );
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(true));
    repo.settle_index();
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.app.open_commit();
    shot.until("the Local Changes read", |app| app.editors.first().is_some_and(|e| e.context.is_some()));
    shot.click("Unstaged · Modified · src/beacon.rs");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.find(|node| node.label().is_some_and(|label| label.starts_with("Line 8 added:"))).is_none() {
        assert!(std::time::Instant::now() < deadline, "the beacon diff did not show");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shot.settle();
    repo
}

/// The pointer on a block of changes: the solid block offers Stage and Discard.
fn local_changes_hunk_hover(shot: &mut Shot) {
    let repo = hunk_diff(shot);
    shot.hover = Some("Line 8 added:".into());
    shot.keep(repo);
}

/// A click on the numbers of one removed line inside a block: just that line is selected
/// and offers Stage line and Discard line.
fn local_changes_line_select(shot: &mut Shot) {
    let repo = hunk_diff(shot);
    let row = shot.find(|node| node.label().is_some_and(|label| label.starts_with("Line 7 removed:"))).expect("the diff line");
    let at = egui::pos2(row.left() + 3., row.center().y);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    shot.paint(vec![egui::Event::PointerMoved(at)]);
    shot.paint(vec![press(true)]);
    shot.paint(vec![press(false)]);
    shot.keep(repo);
}

/// Text picked from inside one changed line to inside another: the characters are
/// highlighted, every touched line is selected whole and the lines' buttons show.
fn local_changes_line_pick(shot: &mut Shot) {
    let repo = hunk_diff(shot);
    let row = |shot: &mut Shot, prefix: &str| shot.find(|node| node.label().is_some_and(|label| label.starts_with(prefix))).expect("the diff line");
    let advance = shot.ctx.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(12.), '0'));
    // Two-digit old and new numbers and the marker come before the text.
    let at = |rect: egui::Rect, column: usize| egui::pos2(rect.left() + 4. + (8 + column) as f32 * advance + 1., rect.center().y);
    let (first, last) = (row(shot, "Line 7 added:"), row(shot, "Line 9 added:"));
    let (from, to) = (at(first, 8), at(last, 12));
    let press = |pressed, pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    shot.paint(vec![egui::Event::PointerMoved(from)]);
    shot.paint(vec![press(true, from)]);
    for step in 1..=6 {
        shot.paint(vec![egui::Event::PointerMoved(from + (to - from) * step as f32 / 6.)]);
    }
    shot.paint(vec![press(false, to)]);
    shot.keep(repo);
}

/// A repository with no commits yet: History and the details pane show only their background.
fn history_empty_repository(shot: &mut Shot) {
    open(shot, Repo::new("harbor"));
}

/// Local Changes with the given file view and a deeper folder layout.
fn changes_in(shot: &mut Shot, view: &str, extra: impl FnOnce(&Repo)) -> Repo {
    shot.app.settings.set(shovel_core::settings::COMMIT_FILE_VIEW, serde_json::json!(view));
    let repo = Repo::project();
    repo.write("Content/MLW/Characters/Apparel/Female/coat.json", "{}
");
    repo.write("Content/MLW/Characters/Apparel/Female/boots.json", "{}
");
    repo.write("Content/MLW/Characters/Apparel/Male/hat.json", "{}
");
    repo.write("src/beacon.rs", "pub fn pulse() { retry() }
fn retry() { /* backoff */ }
");
    repo.write("src/net/socket.rs", "pub struct Socket;
");
    repo.write("README.md", "# Lighthouse

A tiny signal tower for small harbours.
");
    repo.git(&["add", "README.md", "src/net/socket.rs"]);
    extra(&repo);
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(true));
    repo.settle_index();
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.app.open_commit();
    shot.until("the Local Changes read", |app| app.editors.first().is_some_and(|e| e.context.is_some()));
    shot.settle();
    repo
}

fn local_changes_tree(shot: &mut Shot) {
    let repo = changes_in(shot, "Tree", |_| ());
    shot.keep(repo);
}

/// The tree with a folder and both its files selected, plus one file apart.
fn local_changes_multi_select(shot: &mut Shot) {
    use shovel_core::working::Group;
    let repo = changes_in(shot, "Tree", |_| ());
    commit::screenshot_hooks::select(
        &mut shot.app.editors[0],
        &[
            (Group::Untracked, "Content/MLW/Characters/Apparel/Female/boots.json"),
            (Group::Untracked, "Content/MLW/Characters/Apparel/Female/coat.json"),
            (Group::Unstaged, "src/beacon.rs"),
        ],
    );
    shot.settle();
    shot.keep(repo);
}

/// File History of a changed file, its newest revision selected.
fn file_history(shot: &mut Shot) {
    let repo = changes(shot);
    assert!(commit::screenshot_hooks::open_file_history(
        &mut shot.app.editors[0],
        shovel_core::working::Group::Unstaged,
        "src/config.rs",
    ));
    shot.until("the file history", |app| {
        app.editors[0].inspector.as_ref().is_some_and(|view| view.end.is_some() && !view.busy)
    });
    shot.settle();
    shot.keep(repo);
}

/// The Stashes inspector with the middle of three stashes selected.
fn stashes_inspector(shot: &mut Shot) {
    let repo = Repo::project();
    for (n, message) in ["Try a brighter beam", "Half-done retry tweak", "Notes for the dashboard"].into_iter().enumerate() {
        repo.write("README.md", format!("# Lighthouse\n\nDraft {n}\n"));
        repo.git(&["stash", "push", "--quiet", "-m", message]);
    }
    let middle = repo.git(&["rev-parse", "stash@{1}"]);
    open(shot, repo);
    shot.app.open_stashes(Some(middle));
    shot.until("the stash list", |app| app.stash_views.iter().all(|view| view.settled()));
    shot.pointer_away();
}

/// Combined list with one partially staged file.
fn local_changes_combined(shot: &mut Shot) {
    let repo = changes_in(shot, "Combined", |repo| {
        repo.write("src/net/socket.rs", "pub struct Socket;
pub fn open() {}
");
    });
    shot.keep(repo);
}

fn local_changes_filter(shot: &mut Shot) {
    let repo = changes_in(shot, "Tree", |_| ());
    commit::screenshot_hooks::set_filter(&mut shot.app.editors[0], "female");
    shot.settle();
    shot.keep(repo);
}

/// Ctrl+F opened the compact bar's empty filter field, focused.
fn local_changes_search_open(shot: &mut Shot) {
    let repo = changes_in(shot, "Tree", |_| ());
    shot.key(egui::Key::F, egui::Modifiers::CTRL);
    shot.settle();
    shot.keep(repo);
}

/// The small view mode button's dropdown: each mode with its icon, Tree checked.
fn local_changes_view_menu(shot: &mut Shot) {
    let repo = changes_in(shot, "Tree", |_| ());
    shot.click("File view: Tree");
    shot.settle();
    shot.keep(repo);
}

/// A description past the box's largest height (8 rows by default): it stops there and
/// scrolls. A wide left column shows the 72-column guide, which the second line runs past.
fn local_changes_long_description(shot: &mut Shot) {
    let repo = changes(shot);
    let mut lines: Vec<_> = (1..=40).map(|n| format!("Line {n}: the beacon pulses twice, waits, then retries with backoff.")).collect();
    lines[1].push_str(" Fog makes it slower.");
    widen_column(shot);
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse with backoff", &lines.join("\n"));
    shot.settle();
    shot.keep(repo);
}

/// A window wide enough that at 150 % too the left column fits the 72-column guide.
const WIDE: egui::Vec2 = egui::vec2(1920., 1080.);

/// Drags Local Changes' column splitter right by 260 points, making the left column wide
/// enough for the description's 72-column guide.
fn widen_column(shot: &mut Shot) {
    let edge = shot
        .find(|node| node.role() == egui::accesskit::Role::Splitter && node.label() == Some("Resize panel"))
        .expect("the column splitter")
        .center();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let to = edge + egui::vec2(260., 0.);
    shot.paint(vec![egui::Event::PointerMoved(edge)]);
    shot.paint(vec![button(edge, true)]);
    for step in 1..=4 {
        shot.paint(vec![egui::Event::PointerMoved(edge + (to - edge) * step as f32 / 4.)]);
    }
    shot.paint(vec![button(to, false)]);
    shot.pointer_away();
}

/// An empty message box in a wide left column: the description is one row tall, with the
/// 72-column guide.
fn local_changes_message_empty(shot: &mut Shot) {
    let repo = changes(shot);
    widen_column(shot);
    shot.settle();
    shot.keep(repo);
}

/// The smallest main window (and Commit window) Windows allows Shovel.
const MINIMUM: egui::Vec2 = egui::vec2(900., 620.);

/// A subject and a three-line description: the box is three description rows tall.
fn local_changes_message(shot: &mut Shot) {
    let repo = changes(shot);
    widen_column(shot);
    let body = "The beacon pulses twice, then waits.
A failed pulse retries with backoff.
Fixes the fog test.";
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse with backoff", body);
    shot.settle();
    shot.keep(repo);
}

/// An empty box after one letter typed in the description: the letter sits where the
/// placeholder did.
fn local_changes_description_one_character(shot: &mut Shot) {
    let repo = changes(shot);
    let description = shot
        .find(|node| node.role() == egui::accesskit::Role::MultilineTextInput)
        .expect("the description field");
    shot.click_at(description.left_top() + egui::vec2(20., 10.), egui::PointerButton::Primary);
    shot.type_text("W");
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// Nothing to commit: the whole Commit split button is greyed, and the pointer over its
/// chevron, which still opens its menu, lights that end only.
fn local_changes_commit_disabled_chevron_hover(shot: &mut Shot) {
    local_changes_empty(shot);
    shot.hover = Some(crate::strings::text("CommitMoreActions"));
}

/// The same message with the caret in its subject: the box keeps its grey border.
fn local_changes_message_focused(shot: &mut Shot) {
    local_changes_message(shot);
    let subject = shot
        .find(|node| node.value() == Some("Retry the beacon pulse with backoff"))
        .expect("the commit subject field");
    shot.click_at(subject.center(), egui::PointerButton::Primary);
    shot.pointer_away();
}

/// The subject's recent-messages list: Ada's own commits (the configured `user.email`) on
/// every branch, newest first, and "Show from all repositories" below them. The typed
/// message the user cleared is not kept.
fn local_changes_recent_messages(shot: &mut Shot) {
    let repo = changes(shot);
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse", "");
    click_subject(shot);
    shot.key(egui::Key::A, egui::Modifiers { ctrl: true, command: true, ..Default::default() });
    shot.key(egui::Key::Delete, egui::Modifiers::NONE);
    shot.settle();
    shot.click(&crate::strings::text("CommitRecentMessages"));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// The Commit button's chevron menu: Commit, and Commit and Push.
fn local_changes_commit_menu(shot: &mut Shot) {
    // Tracking `origin`, so Commit and Push and Commit and Sync are available.
    let repo = changes_from(shot, Repo::tracked(), true);
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse", "");
    shot.settle();
    shot.click(&crate::strings::text("CommitMoreActions"));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// The Stage split button's chevron menu open: Stage All.
fn local_changes_stage_menu(shot: &mut Shot) {
    let repo = changes(shot);
    shot.click(&crate::strings::text("CommitStageMenu"));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// The Unstage split button's chevron menu open: Unstage All.
fn local_changes_unstage_menu(shot: &mut Shot) {
    let repo = changes(shot);
    shot.click(&crate::strings::text("CommitUnstageMenu"));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// Keyboard focus on the Commit split button's chevron: its own end's border strengthens.
fn focus_commit_chevron(shot: &mut Shot) {
    let repo = changes(shot);
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse", "");
    shot.settle();
    // A second click closes the menu it opened; the chevron keeps the focus it took.
    shot.click(&crate::strings::text("CommitMoreActions"));
    shot.settle();
    shot.click(&crate::strings::text("CommitMoreActions"));
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// Amend ticked on a pushed last commit: its message in the box, "Amend Last Commit" with
/// the pushed warning left of it, and Staged showing the whole amended commit: a file only in
/// the last commit (`src/beacon.rs`), a newly staged one (`README.md`) and `VERSION`, in both,
/// selected with its diff against the last commit's parent.
fn local_changes_amend_pushed(shot: &mut Shot) {
    let repo = Repo::tracked();
    repo.commit(
        ADA,
        "Polish the beacon timing\n\nPulses twice, then waits.",
        &[("src/beacon.rs", b"pub fn pulse() { retry() }\nfn retry() { wait(2) }\n"), ("VERSION", b"1.2.0\n")],
    );
    repo.git(&["push", "--quiet"]);
    repo.write("VERSION", "1.2.1\n");
    repo.write("README.md", "# Lighthouse\n\nA tiny signal tower for small harbours.\n");
    repo.git(&["add", "VERSION", "README.md"]);
    repo.write("src/config.rs", "pub struct Config;\npub const TIMEOUT: u32 = 45;\n");
    shot.app.settings.set("CommitInWorkspace", serde_json::json!(true));
    repo.settle_index();
    shot.open(&repo.root.clone(), &repo.git.clone());
    shot.app.open_commit();
    shot.until("the Local Changes read", |app| app.editors.first().is_some_and(|e| e.context.is_some()));
    shot.settle();
    shot.click(&crate::strings::text("CommitAmend"));
    shot.until("Amend's view", |app| commit::screenshot_hooks::amend_pushed(&app.editors[0]));
    shot.settle();
    shot.click("Staged · Modified · VERSION");
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// Suggestions under the caret while typing part of a changed file's name in the subject.
fn local_changes_suggestions(shot: &mut Shot) {
    let repo = changes(shot);
    click_subject(shot);
    shot.type_text("Retry the pulse in beac");
    shot.settle();
    shot.pointer_away();
    shot.keep(repo);
}

/// Misspelled words underlined in the subject and description (not the changed file's
/// name or the code in backticks), and a word's right-click menu: its suggestions, then
/// Add to dictionary. A word list stands in for Windows' spell checker.
fn local_changes_spelling(shot: &mut Shot) {
    let repo = changes(shot);
    let words = ["retry", "the", "pulse", "in", "a", "failed", "retries", "with", "backoff", "after", "waits", "twice", "then"];
    commit::Editor::spell_with_list(&shot.ctx, &words, &[("puls", &["pulse", "puls", "plus", "pulls", "pules"]), ("bakoff", &["backoff"])]);
    commit::screenshot_hooks::set_message(
        &mut shot.app.editors[0],
        "Retry the beacon puls in `pulse()`",
        "A failed puls retries with bakoff.
The beacon waits twice, then retries.",
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let found = loop {
        shot.paint(vec![]);
        if let Some(found) = commit::Editor::misspelled(&shot.ctx).filter(|found| !found.is_empty()) {
            break found;
        }
        assert!(std::time::Instant::now() < deadline, "spell check did not finish");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    shot.click_at(found[0].1.center(), egui::PointerButton::Secondary);
    shot.settle();
    shot.keep(repo);
}

/// Clicks into the commit subject field.
fn click_subject(shot: &mut Shot) {
    let filter = crate::strings::text("CommitFilterName");
    let subject = shot
        .find(|node| node.role() == egui::accesskit::Role::TextInput && node.label() != Some(filter.as_str()))
        .expect("the subject field");
    shot.click_at(subject.left_center() + egui::vec2(20., 0.), egui::PointerButton::Primary);
}
/// Local Changes in the smallest main window, with a short message.
fn local_changes_minimum(shot: &mut Shot) {
    let repo = changes(shot);
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse", "With backoff.");
    shot.settle();
    shot.keep(repo);
}

/// The separate Commit window at its smallest size.
fn commit_window_minimum(shot: &mut Shot) {
    shot.app.settings.set("CommitLayout", serde_json::json!({ "Width": MINIMUM.x, "Height": MINIMUM.y }));
    let repo = changes_opened(shot, false);
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], "Retry the beacon pulse", "With backoff.");
    shot.settle();
    shot.keep(repo);
}

/// A subject past 72 characters: it is kept whole, and the counter inside the field turns red.
fn local_changes_long_subject(shot: &mut Shot) {
    let repo = changes(shot);
    let subject = "Retry the beacon pulse with exponential backoff when the harbour fog is thick";
    commit::screenshot_hooks::set_message(&mut shot.app.editors[0], subject, "");
    shot.settle();
    shot.keep(repo);
}

/// The file menu's Ignore… on an untracked file: the dialog and its rule files.
fn ignore_target(shot: &mut Shot) {
    let repo = changes(shot);
    let ctx = shot.ctx.clone();
    let editor = &mut shot.app.editors[0];
    assert!(commit::screenshot_hooks::begin_ignore(editor, "build.log", &ctx), "build.log is untracked");
    shot.until("the ignore targets", |app| commit::screenshot_hooks::ignore_ready(&app.editors[0]));
    shot.keep(repo);
}

/// Submodules header → Add submodule…, filled in.
fn submodule_add(shot: &mut Shot) {
    let repo = Repo::with_submodule();
    let source = repo.temp.path().join("beacon-kit").display().to_string();
    open(shot, repo);
    shot.right_click(&format!("{}  1", strings::text("Submodules")));
    shot.click(&strings::text("SubmoduleAddMenu"));
    shot.type_text(&source);
    shot.key(egui::Key::Tab, egui::Modifiers::NONE);
    shot.type_text("vendor/lamp-kit");
}

/// The submodule's menu → Remove…: the review of what it removes.
fn submodule_remove(shot: &mut Shot) {
    open(shot, Repo::with_submodule());
    shot.click(&format!("{}  1", strings::text("Submodules")));
    shot.right_click("vendor/beacon-kit");
    shot.click(&strings::text("SubmoduleRemoveMenu"));
}

/// Repository → Reflog… after a reset that lost a commit.
fn reflog(shot: &mut Shot) {
    let repo = Repo::project();
    repo.commit(ADA, "Experiment with a brighter lamp", &[("src/lamp.rs", b"pub const LUMENS: u32 = 900;\n")]);
    repo.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    open(shot, repo);
    menu(shot, "RepositoryMenu", "RepositoryReflog");
    shot.until("the reflog page", |app| app.reflog_views.first().is_some_and(|view| view.settled()));
}

pub(crate) fn settings(shot: &mut Shot) {
    menu(shot, "FileMenu", "SettingsMenu");
}

fn settings_history(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageHistory"));
}

fn settings_diff(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageDiff"));
}

/// Repository → Repository settings… on a repository with a green tab marker, an HTTPS
/// remote beside its local one, and its own fetch interval.
fn repository_settings(shot: &mut Shot) {
    let repo = Repo::tracked();
    repo.git(&["remote", "add", "upstream", "https://github.com/example/lighthouse.git"]);
    let root = repo.root.clone();
    open(shot, repo);
    shot.until("the remotes", |app| app.tabs.first().is_some_and(|tab| tab.remotes.value.is_some()));
    shot.app.settings.set("RepositoryTabMarkers", serde_json::json!({ shovel_core::case::path_key(&root): "green" }));
    shot.app.settings.set_repository_override(&root, "AutoFetchIntervalSeconds", Some(serde_json::json!(60)));
    menu(shot, "RepositoryMenu", "RepoSettingsMenu");
    shot.until("the repository's settings", |app| app.repository_settings.as_ref().is_some_and(crate::repository_settings::Dialog::loaded));
}

fn repository_settings_network(shot: &mut Shot) {
    repository_settings(shot);
    shot.click(&strings::text("SettingsPageNetwork"));
}

fn repository_settings_sign_in(shot: &mut Shot) {
    repository_settings(shot);
    shot.click(&strings::text("RepoSettingsPageSignIn"));
}

fn repository_settings_identity(shot: &mut Shot) {
    repository_settings(shot);
    shot.click(&strings::text("SettingsPageIdentity"));
}

fn settings_local_changes(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageLocalChanges"));
}

fn settings_network(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageNetwork"));
}

fn settings_identity(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageIdentity"));
}

fn settings_tools(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageTools"));
}

fn settings_updates(shot: &mut Shot) {
    settings(shot);
    shot.click(&strings::text("SettingsPageUpdates"));
}

/// Automatic fetches of the open repository in Activity: one done, one that failed.
fn background_runs(shot: &mut Shot, root: &Path) {
    for (succeeded, status, output) in [
        (true, "RustAutoFetchDone", ""),
        (false, "RustAutoFetchFailed", "fatal: unable to access 'https://git.example.invalid/beacon.git/': Could not resolve host: git.example.invalid"),
    ] {
        // The result line its worker writes.
        let result = if succeeded { crate::activity_record::fetched(0, 0, 0) } else { crate::activity_record::failed_line(output) };
        shot.app.operations.record_background(crate::auto_fetch::Finished {
            path: root.to_path_buf(),
            succeeded,
            status,
            output: output.into(),
            remote: Some("origin".into()),
            result: Some(result),
            ..Default::default()
        });
    }
}

/// Entries get fixed times today, a minute and a half apart, so the pictures stay the same.
fn pin_times(shot: &mut Shot) {
    let first = chrono::Local::now().date_naive().and_hms_opt(9, 41, 7).unwrap();
    let first = first.and_local_timezone(chrono::Local).earliest().unwrap().to_utc();
    shot.app.operations.pin_times(first, 83);
}

/// The open tab's repository as its history last read it.
fn snapshot(shot: &Shot) -> shovel_core::git::Snapshot {
    shot.app.tabs[shot.app.selected].history.as_ref().expect("history").snapshot.clone()
}

/// Activity from the header's corner menu, on All, after real Git work: two automatic fetches,
/// a commit, a Fetch that brought someone else's commits, the Pull that took them, a Push and a
/// Fetch from a remote that is gone. The Push is selected: its summary, exact command and output.
pub(crate) fn activity(shot: &mut Shot) {
    let repo = Repo::tracked();
    let remote = repo.temp.path().join("origin.git");
    let other = repo.temp.path().join("other");
    repo.git(&["clone", "--quiet", "--branch", "main", remote.to_str().unwrap(), other.to_str().unwrap()]);
    for (file, subject) in [("gauge.rs", "Draw the beam gauge"), ("alarm.rs", "Add the fog alarm panel"), ("lights.rs", "Colour the status lights")] {
        fs::write(other.join("src").join(file), format!("// {subject}\npub fn show() {{}}\n")).unwrap();
        repo.run(&other, &["add", "--", "src"]);
        repo.run(&other, &["commit", "--quiet", "--author", GRACE, "-m", subject]);
    }
    repo.run(&other, &["push", "--quiet", "origin", "main"]);
    repo.commit(ADA, "Tune the beacon interval", &[("src/beacon.rs", b"pub fn pulse() { retry() }\nfn retry() {}\nconst INTERVAL: u32 = 5;\n")]);
    let gone = repo.temp.path().join("backup.git");
    repo.git(&["remote", "add", "backup", gone.to_str().unwrap()]);
    let root = repo.root.clone();
    open(shot, repo);
    shot.app.operations.set_authentication_helper(askpass());
    background_runs(shot, &root);
    shot.app.operations.record_local(
        root,
        "[main 3f2a9c1] Tune the beacon interval".into(),
        "[main 3f2a9c1] Tune the beacon interval\n 1 file changed, 1 insertion(+)\n".into(),
        None,
    );
    let (ctx, git) = (shot.ctx.clone(), shot.app.git.clone().unwrap());
    use crate::operations::Kind;
    for kind in [Kind::Fetch, Kind::Pull, Kind::Push] {
        let current = snapshot(shot);
        shot.app.operations.submit_default(kind, &current, git.clone(), &shot.app.scheduler, &ctx);
        shot.settle();
    }
    let current = snapshot(shot);
    shot.app.operations.fetch_remote("backup", &current, git, &shot.app.scheduler, &ctx);
    shot.settle();
    shot.click(&strings::text("OperationAttentionDismiss"));
    pin_times(shot);
    shot.click(&strings::text("ActivityMenu"));
    shot.click("Push 'origin/main'");
    shot.pointer_away();
}

/// Activity on User with only automatic fetches: the empty tab keeps the window's size.
fn activity_user_empty(shot: &mut Shot) {
    let repo = Repo::tracked();
    let root = repo.root.clone();
    open(shot, repo);
    background_runs(shot, &root);
    pin_times(shot);
    shot.click(&strings::text("ActivityMenu"));
    shot.click(&strings::text("ActivityUser"));
    shot.pointer_away();
}

/// A Push still running: its row shows Git's current progress line, its details the output
/// so far with each progress line rewritten in place. Git's output is fed to the board its
/// worker writes; a real push would end before the picture.
fn activity_push_progress(shot: &mut Shot) {
    let repo = Repo::tracked();
    let root = repo.root.clone();
    open(shot, repo);
    background_runs(shot, &root);
    let sequence = shot.app.operations.screenshot_running(root, "Push", "origin/main");
    pin_times(shot);
    let key = header_status::Key::Run(sequence);
    let output = shot.app.operations.progress.observe(key.clone(), &shot.ctx, None);
    output(
        true,
        b"Enumerating objects: 23, done.\nCounting objects:  52% (12/23)\rCounting objects: 100% (23/23), done.\n\
          Delta compression using up to 8 threads\nCompressing objects: 100% (14/14), done.\n\
          Writing objects:  20% (3/15)\rWriting objects:  40% (6/15), 1.02 MiB | 1.01 MiB/s\r\
          Writing objects:  60% (9/15), 1.38 MiB | 1.37 MiB/s\r",
    );
    let busy = header_status::Busy::user(header_status::Activity {
        request: sequence,
        label: "Push",
        target: Some("origin/main".into()),
        status: String::new(),
        running: true,
        queued: 0,
        reported: shot.app.operations.progress.get(&key).unwrap_or_default(),
    });
    header_status::pin(Some((Some(busy), false)));
    shot.click(&strings::text("ActivityMenu"));
    shot.pointer_away();
}

/// The toolbar's LFS bar from a check with these sizes; no real check runs in the scenes.
fn lfs_scene(shot: &mut Shot, on_disk_gib: u64, reclaimable_gib: u64) {
    shot.app.lfs.grace = std::time::Duration::from_secs(3600);
    let repo = Repo::tracked();
    let root = repo.root.clone();
    open(shot, repo);
    let record = shovel_core::settings::LfsCheckRecord {
        checked: chrono::Utc::now().timestamp(),
        on_disk: on_disk_gib << 30,
        reclaimable: reclaimable_gib << 30,
        objects: 1840,
    };
    shot.app.settings.set_repository_lfs_check(&root, record);
    shot.settle();
}
/// 130 GB on disk with 100 GB needed: past 30 %, so it warns.
fn lfs_bar(shot: &mut Shot) {
    lfs_scene(shot, 130, 30);
}
/// The bar with the update card: the update first, then LFS, then the header block.
fn lfs_bar_update(shot: &mut Shot) {
    shot.app.updater.set_offer(crate::update_check::tests::published_offer(
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
        include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
    ));
    lfs_scene(shot, 130, 30);
}
/// Repository → Git LFS, with Prune LFS objects.
fn menu_lfs(shot: &mut Shot) {
    lfs_scene(shot, 130, 30);
    menu(shot, "RepositoryMenu", "RepositoryGitLfs");
}
/// "Always show LFS status" below the 30 % rule: the stats without the warning icon.
fn lfs_bar_always(shot: &mut Shot) {
    shot.app.settings.set(shovel_core::settings::LFS_ALWAYS_SHOW, serde_json::json!(true));
    lfs_scene(shot, 12, 1);
}

/// The header block at rest: project name over the branch with its icon.
fn header_idle(shot: &mut Shot) {
    open(shot, Repo::tracked());
}

/// A running operation pinned in the header, from Git's own progress line. A real Git
/// operation would keep the scene busy for as long as it ran.
fn header_operation(shot: &mut Shot, label: &'static str, step: Option<shovel_core::sync::Step>, progress: &str) {
    open(shot, Repo::tracked());
    let (line, fraction) = header_status::parse_progress(progress).expect("a Git progress line");
    let busy = header_status::Busy::user(header_status::Activity {
        request: 1,
        label,
        target: Some("origin/main".into()),
        status: String::new(),
        running: true,
        queued: 0,
        reported: header_status::Reported { step, line: Some(line), fraction, remote: None },
    });
    header_status::pin(Some((Some(busy), false)));
    shot.settle();
}

/// A long stash running while a Pull clicked after it waits: the second line names the wait
/// in the branch's place.
fn header_waiting(shot: &mut Shot) {
    open(shot, Repo::tracked());
    let mut busy = header_status::Busy::user(header_status::Activity {
        request: 1,
        label: "ActionTitleStashCreate",
        target: None,
        status: strings::text("ActionStageStashing"),
        running: true,
        queued: 1,
        reported: header_status::Reported::default(),
    });
    busy.waiting = Some(strings::format("HeaderWaitingFor", &["Pull", &strings::text("ActionTitleStashCreate")]));
    header_status::pin(Some((Some(busy), false)));
    shot.settle();
}

fn header_pull_progress(shot: &mut Shot) {
    header_operation(shot, "Pull", None, "Receiving objects:  45% (9/20), 1.20 MiB | 600.00 KiB/s");
}

fn header_sync_pushing(shot: &mut Shot) {
    header_operation(shot, "Sync", Some(shovel_core::sync::Step::Push), "Writing objects:  60% (3/5)");
}

/// A Sync running: its toolbar button greyed with a spinner and its menu disabled, the header
/// rolled to the Sync with its gray bar at Git's percentage.
fn sync_running_busy(shot: &mut Shot) {
    header_sync_pushing(shot);
    let root = shot.app.tabs[shot.app.selected].path.clone();
    shot.app.operations.screenshot_running(root, "Sync", "origin/main");
    shot.settle();
}

/// The smallest window: the header block between the network actions and Branch.
fn header_narrow(shot: &mut Shot) {
    open(shot, Repo::tracked());
}

/// A history or status read: only the small spinner beside the project name.
fn header_housekeeping(shot: &mut Shot) {
    open(shot, Repo::tracked());
    header_status::pin(Some((None, true)));
    // Frames advance egui's clock by 1/60 s; the spinner waits out its short delay.
    for _ in 0..30 {
        shot.paint(vec![]);
    }
}

/// A branch being created: muted in Branches with "Creating…" on hover, and its label already
/// on the start commit in History, while Git has not run yet.
fn sidebar_branch_creating(shot: &mut Shot) {
    open(shot, Repo::project());
    let tab = &shot.app.tabs[shot.app.selected];
    let snapshot = &tab.history.as_ref().unwrap().snapshot;
    let (worktree, head) = (snapshot.worktree.clone(), snapshot.head.clone().unwrap());
    let change = crate::operations::ref_optimistic::Change::Create { name: "refs/heads/feature/lantern".into(), hash: head };
    shot.app.operations.refs.begin(900, &worktree, change);
    shot.ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.;
        style.interaction.show_tooltips_only_when_still = false;
    });
    shot.hover = Some("feature/lantern".into());
}

/// A stash being pushed: a muted "Stashing…" entry at the top of the sidebar's Stashes.
fn sidebar_stash_pushing(shot: &mut Shot) {
    let repo = Repo::project();
    repo.write("README.md", "# Lighthouse

Draft
");
    repo.git(&["stash", "push", "--quiet", "-m", "Try a brighter beam"]);
    open(shot, repo);
    let worktree = shot.app.tabs[shot.app.selected].history.as_ref().unwrap().snapshot.worktree.clone();
    shot.app.operations.refs.begin(901, &worktree, crate::operations::ref_optimistic::Change::StashPush);
    shot.pointer_away();
}
