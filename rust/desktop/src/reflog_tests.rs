//! The Reflog window: the menu entry, named rows and safe reviews without Git, then
//! recovery of a commit lost by `reset --hard` in a disposable repository.
use super::*;
use crate::{
    dialog_keyboard_tests::{controls, focused, tap},
    workspace_interaction_tests::{RepositoryFixture, sidebar_click, workspace},
};
use shovel_core::scheduler::Outcome;
use std::time::{Duration, Instant};

struct Harness {
    ctx: egui::Context,
    view: View,
    operations: operations::Controller,
    scheduler: Scheduler,
}

impl Harness {
    fn new(view: View) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(true);
        Self {
            ctx,
            view,
            operations: Default::default(),
            scheduler: Default::default(),
        }
    }
    fn render(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = self.ctx.clone();
        self.operations.poll(&ctx);
        self.view.poll(&ctx, &self.scheduler);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 850.))),
                events,
                ..Default::default()
            },
            |_ui| self.view.show(&ctx, &mut self.operations, &self.scheduler, true),
        );
        output.textures_delta.clear();
        output
    }
    /// Accessible nodes (role, label or value, bounds, disabled) of a settled frame,
    /// read after the frame is released.
    fn nodes(&mut self) -> Vec<(egui::Role, String, Option<egui::Rect>, bool)> {
        self.render(vec![]).drop_without_applying_deltas();
        let mut output = self.render(vec![]);
        let tree = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        tree.nodes
            .iter()
            .filter_map(|(_, node)| {
                let text = node.label().or(node.value())?.to_owned();
                let rect = node.bounds().map(|b| {
                    egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
                });
                Some((node.role(), text, rect, node.is_disabled()))
            })
            .collect()
    }
    fn labels(&mut self) -> Vec<String> {
        self.nodes().into_iter().map(|(_, text, _, _)| text).collect()
    }
    /// The last control whose accessible text `matches`, and whether it is disabled.
    fn control(&mut self, matches: impl Fn(&str) -> bool) -> Option<(egui::Pos2, bool)> {
        self.nodes()
            .into_iter()
            .filter(|(role, text, rect, _)| {
                rect.is_some() && matches(text) && !matches!(role, egui::Role::Label | egui::Role::Window)
            })
            .last()
            .map(|(_, _, rect, disabled)| (rect.unwrap().center(), disabled))
    }
    fn click_at(&mut self, point: egui::Pos2) {
        self.render(vec![egui::Event::PointerMoved(point)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            let event = egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.render(vec![event]).drop_without_applying_deltas();
        }
    }
    fn click(&mut self, label: &str) {
        let (point, disabled) = self.control(|text| text == label).unwrap_or_else(|| panic!("missing {label}"));
        assert!(!disabled, "disabled {label}");
        self.click_at(point);
    }
    fn disabled(&mut self, label: &str) -> bool {
        self.control(|text| text == label).unwrap_or_else(|| panic!("missing {label}")).1
    }
    /// Renders until the window shows a fresh page.
    fn ready(&mut self) {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            self.render(vec![]).drop_without_applying_deltas();
            if !self.view.reading && !self.view.refresh_needed && self.view.page.is_some() {
                assert!(!self.view.failed, "reflog read: {}", self.view.status);
                return;
            }
            assert!(Instant::now() < until, "reflog read: {}", self.view.status);
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    /// Waits for accepted work to finish and returns its outcomes.
    fn settled(&mut self) -> Vec<Option<Outcome>> {
        let until = Instant::now() + Duration::from_secs(60);
        while self.scheduler.has_accepted_work() {
            self.operations.poll(&self.ctx);
            self.view.poll(&self.ctx, &self.scheduler);
            assert!(Instant::now() < until, "hang guard");
            std::thread::sleep(Duration::from_millis(20));
        }
        self.operations.poll(&self.ctx);
        self.view.poll(&self.ctx, &self.scheduler);
        self.scheduler.records().iter().map(|record| record.outcome).collect()
    }
    fn actions(&self) -> Vec<String> {
        self.view.page.as_ref().unwrap().entries.iter().map(|e| e.action().to_owned()).collect()
    }
}

fn snapshot() -> Snapshot {
    let hash = "a".repeat(40);
    serde_json::from_value(serde_json::json!({
        "identity": {"root": "C:/repo", "git": "C:/repo/.git", "common": "C:/repo/.git", "fingerprint": "f"},
        "worktree": "C:/repo", "git_directory": "C:/repo/.git", "common_directory": "C:/repo/.git",
        "branch": "main", "head": hash, "upstream": null, "remotes": [],
        "operations": [], "shallow": false, "fingerprint": "f",
        "references": [{"name": "refs/heads/main", "hash": hash, "upstream": null}],
    }))
    .unwrap()
}

fn entry(index: usize, hash: char, message: &str, subject: &str, reachable: bool) -> Entry {
    let date = chrono::DateTime::parse_from_rfc3339("2026-01-02T03:04:05+00:00").unwrap();
    Entry {
        index,
        date: date.to_utc(),
        message: message.into(),
        commit: Commit {
            hash: hash.to_string().repeat(40),
            parents: vec![],
            author: "Ann".into(),
            email: "ann@example.invalid".into(),
            authored: date,
            committer: "Ann".into(),
            committer_email: "ann@example.invalid".into(),
            committed: date,
            message: format!("{subject}\n"),
        },
        reachable,
    }
}

#[test]
fn menu_opens_the_window_whose_rows_are_named_and_whose_reviews_start_on_their_answer() {
    let git = Arc::new(crate::history_view::tests::discovered_git());
    // Repository > Reflog… opens one window for the selected repository.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    app.git = Some(git.clone());
    let selected = app.selected;
    app.tabs[selected].history = Some(shovel_core::git::History { snapshot: snapshot(), stashes: vec![] });
    sidebar_click(&ctx, &mut app, &text("RepositoryMenu"), egui::PointerButton::Primary);
    sidebar_click(&ctx, &mut app, &text("RepositoryReflog"), egui::PointerButton::Primary);
    assert_eq!(app.reflog_views.len(), 1);
    assert!(app.reflog_views[0].open && app.reflog_views[0].path == snapshot().worktree);

    // A page shown without Git: the reset entry, then a lost commit.
    let mut view = View::new(snapshot(), git);
    view.page = Some(Page {
        reference: "HEAD".into(),
        offset: 0,
        entries: vec![
            entry(0, 'b', "reset: moving to HEAD~1", "Kept work", true),
            entry(1, 'c', "commit: Lost work", "Lost work", false),
        ],
        more: true,
    });
    view.selected = Some(0);
    view.refresh_needed = false;
    let mut h = Harness::new(view);
    let when = crate::dates::local(&h.ctx, &h.view.page.as_ref().unwrap().entries[0].date);
    let kept = strings::format("ReflogRowAccessible", &[&when, "reset", "bbbbbbbb", "Kept work"]);
    let lost = strings::format(
        "ReflogRowLostAccessible",
        &[&strings::format("ReflogRowAccessible", &[&when, "commit", "cccccccc", "Lost work"])],
    );
    let labels = h.labels();
    for expected in [&kept, &lost] {
        assert!(labels.contains(expected), "missing {expected}: {labels:?}");
    }
    let output = h.render(vec![]);
    let (all, _) = controls(output);
    assert!(all.iter().any(|c| c.role == egui::Role::ComboBox), "the reference picker is named");
    assert!(h.disabled(&text("ReflogNewer")) && !h.disabled(&text("ReflogOlder")));

    // Create branch here: starts on its name field and refuses an existing branch.
    h.click(&lost);
    assert_eq!(h.view.selected, Some(1));
    h.click(&text("ReflogCreateBranch"));
    let mut render = |events| h.render(events);
    assert_eq!(focused(&mut render).unwrap().name, text("RepositoryBranchName"));
    render(vec![egui::Event::Text("MAIN".into())]).drop_without_applying_deltas();
    drop(render);
    assert!(h.labels().contains(&strings::format("ReflogBranchExists", &["MAIN"])));
    assert!(h.disabled(&text("ReflogCreateBranchSubmit")), "an existing name is refused");
    // Enter in the name field creates only what Create would: a refused name stays.
    let mut render = |events| h.render(events);
    tap(&mut render, egui::Key::Enter, egui::Modifiers::NONE);
    drop(render);
    assert!(h.view.create.is_some() && !h.scheduler.has_accepted_work(), "Enter never creates a refused name");
    let mut render = |events| h.render(events);
    tap(&mut render, egui::Key::Escape, egui::Modifiers::NONE);
    drop(render);
    assert!(h.view.create.is_none() && h.view.open, "Escape closes the form, not the window");

    // Check out (detached) cannot read this repository-less page, so its review starts
    // on Cancel; Escape cancels.
    h.click(&text("ReflogCheckout"));
    assert!(h.view.confirming());
    // The review opens once its read is in or after `REVIEW_OPEN_DELAY`, so wait for it.
    let until = Instant::now() + Duration::from_secs(60);
    while !h.labels().contains(&text("ActionCancel")) {
        assert!(Instant::now() < until, "the checkout review never opened");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut render = |events| h.render(events);
    assert_eq!(focused(&mut render).unwrap().name, text("ActionCancel"));
    tap(&mut render, egui::Key::Escape, egui::Modifiers::NONE);
    drop(render);
    assert!(!h.view.confirming() && !h.scheduler.has_accepted_work());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn a_commit_lost_by_reset_is_recovered_by_a_new_branch_and_checked_out_detached() {
    let fixture = RepositoryFixture::from("reflog-lost-commit", |f, _| {
        f.command(&["commit", "--allow-empty", "-m", "kept work"]);
        f.command(&["commit", "--allow-empty", "-m", "lost work"]);
        f.command(&["reset", "--hard", "HEAD~1"]);
    });
    let git = fixture.git.clone();
    let output = |args: &[&str]| String::from_utf8(fixture.command(args)).unwrap().trim().to_owned();
    let snapshot = git.inspect(&fixture.root, &Cancellation::default()).unwrap();
    let mut h = Harness::new(View::new(snapshot.clone(), git.clone()));
    h.ready();
    assert_eq!(h.actions(), ["reset", "commit", "commit", "commit (initial)"]);
    let entries = &h.view.page.as_ref().unwrap().entries;
    let lost = entries.iter().find(|e| !e.reachable).expect("the reset commit is lost").clone();
    assert_eq!(lost.commit.subject(), "lost work");
    assert_eq!(entries.iter().filter(|e| !e.reachable).count(), 1);
    let main = output(&["rev-parse", "main"]);

    let (row, _) = h.control(|text| text.contains("lost work")).expect("the lost row");
    h.click_at(row);
    assert_eq!(h.view.entry().unwrap().commit.hash, lost.commit.hash);

    // Git refuses an existing name too, so a branch is never moved.
    h.operations.submit_repository_action(
        "ReflogCreateBranchTitle",
        Action::BranchAt { name: "main".into(), target: lost.commit.hash.clone() },
        &snapshot,
        git.clone(),
        &h.scheduler,
        &h.ctx,
    );
    assert_eq!(h.settled(), [Some(Outcome::Failed)]);
    assert_eq!(output(&["rev-parse", "main"]), main);

    h.click(&text("ReflogCreateBranch"));
    h.view.create.as_mut().unwrap().name = "rescued".into();
    h.click(&text("ReflogCreateBranchSubmit"));
    assert!(h.view.create.is_none() && h.scheduler.has_accepted_work());
    assert_eq!(h.settled().last(), Some(&Some(Outcome::Succeeded)));
    assert_eq!(output(&["rev-parse", "rescued"]), lost.commit.hash);
    h.ready();
    let recovered = h.view.page.as_ref().unwrap().entries.iter().find(|e| e.commit.hash == lost.commit.hash);
    assert!(recovered.unwrap().reachable, "the new branch reaches the commit");

    // The detached checkout review is the History one, starting on its action.
    assert_eq!(h.view.entry().unwrap().commit.hash, lost.commit.hash, "the selection survives the refresh");
    h.click(&text("ReflogCheckout"));
    let confirm = text("HistoryMenuCheckoutCommit");
    let until = Instant::now() + Duration::from_secs(60);
    while h.control(|text| text == confirm).is_none_or(|(_, disabled)| disabled) {
        assert!(Instant::now() < until, "checkout review scan");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut render = |events| h.render(events);
    assert_eq!(focused(&mut render).unwrap().name, confirm);
    tap(&mut render, egui::Key::Escape, egui::Modifiers::NONE);
    drop(render);
    assert!(!h.view.confirming() && !h.scheduler.has_accepted_work());
    h.click(&text("ReflogCheckout"));
    while h.control(|text| text == confirm).is_none_or(|(_, disabled)| disabled) {
        assert!(Instant::now() < until, "checkout review scan");
        std::thread::sleep(Duration::from_millis(20));
    }
    h.click(&confirm);
    assert_eq!(h.settled().last(), Some(&Some(Outcome::Succeeded)));
    assert_eq!(output(&["rev-parse", "HEAD"]), lost.commit.hash);
    assert_eq!(output(&["rev-parse", "--abbrev-ref", "HEAD"]), "HEAD", "HEAD is detached");
    h.ready();
    assert_eq!(h.actions()[0], "checkout");

    // The picker shows one branch's reflog.
    let (picker, _) = h.control(|text| text == "HEAD").expect("the reference picker");
    h.click_at(picker);
    h.click("rescued");
    h.ready();
    assert_eq!(h.view.page.as_ref().unwrap().reference, "refs/heads/rescued");
    assert_eq!(h.actions(), ["branch"]);
}
