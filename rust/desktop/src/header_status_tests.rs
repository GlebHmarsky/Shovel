use super::*;
use crate::workspace_interaction_tests::workspace;
use shovel_core::scheduler::{Lane, Outcome};
use eframe::App;
use std::{sync::mpsc, time::Instant};

fn busy(title: &str) -> Option<Busy> {
    Some(Busy { title: title.into(), ..Default::default() })
}

fn animated() -> impl FnMut() -> bool {
    || false
}

fn near(value: Option<f32>, expected: f32) -> bool {
    value.is_some_and(|value| (value - expected).abs() < 1e-5)
}

#[test]
fn roll_eases_in_holds_busy_briefly_and_settles_back_without_repaints() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    let idle = roll.update(0., owner, None, false, &mut animated());
    assert_eq!((idle.position, idle.busy, idle.repaint), (0., None, None));

    // A one-frame operation still rolls fully in, ease-in-out.
    let start = roll.update(1., owner, busy("Pull"), false, &mut animated());
    assert_eq!((start.position, start.repaint), (0., Some(0.)));
    let early = roll.update(1. + ROLL_SECONDS / 4., owner, None, false, &mut animated());
    let middle = roll.update(1. + ROLL_SECONDS / 2., owner, None, false, &mut animated());
    assert!(early.position > 0. && early.position < 0.25, "{early:?}");
    assert!((middle.position - 0.5).abs() < 1e-6 && middle.busy == busy("Pull"));
    assert_eq!(middle.repaint, Some(0.));

    // Fully in, it stays for the minimum time and asks to be woken when that ends.
    let shown = 1. + ROLL_SECONDS;
    let held = roll.update(shown + 0.1, owner, None, false, &mut animated());
    assert_eq!(held.position, 1.);
    assert!((held.repaint.unwrap() - (MIN_BUSY_SECONDS - 0.1)).abs() < 1e-9, "{held:?}");
    let leaving = roll.update(shown + MIN_BUSY_SECONDS, owner, None, false, &mut animated());
    assert_eq!((leaving.position, leaving.repaint), (1., Some(0.)));
    let back = roll.update(shown + MIN_BUSY_SECONDS + ROLL_SECONDS, owner, None, false, &mut animated());
    assert_eq!((back.position, back.busy, back.repaint), (0., None, None));
    let settled = roll.update(shown + 60., owner, None, false, &mut animated());
    assert_eq!(settled.repaint, None);

    // Switching repositories shows the other tab's state at once.
    let other = roll.update(100., Some(Path::new("Alpha")), busy("Push"), false, &mut animated());
    assert_eq!((other.position, other.repaint), (1., None));
}

#[test]
fn operations_lead_with_their_button_name_and_sync_steps_swap_in_place() {
    let activity = |label, target: Option<&str>, running, queued| Activity {
        request: 1,
        label,
        target: target.map(str::to_owned),
        status: if running { "Writing commit" } else { "Waiting" }.into(),
        running,
        queued,
        reported: Reported::default(),
    };
    let line = |activity| Busy::user(activity).context_line();
    let pull = Busy::user(activity("Pull", Some("origin/master"), true, 2));
    assert_eq!((pull.title.as_str(), pull.bar), ("Pull", Bar::Shown));
    assert_eq!(pull.context_line(), format!("origin/master, {}", strings::format("HeaderQueued", &["2"])));
    let waiting = Busy::user(activity("Push", None, false, 0));
    assert_eq!((waiting.title.clone(), waiting.context_line(), waiting.bar), (text("Push"), text("HeaderWaiting"), Bar::Hidden));
    assert_eq!(line(activity("Fetch", Some("upstream"), true, 0)), "upstream");
    assert_eq!(Busy::user(activity("ActionTitleSwitchBranch", Some("feature"), true, 0)).title, "Switch branch");
    assert_eq!(line(activity("Commit", None, true, 0)), "Writing commit");
    assert_eq!(Busy::user(activity("ActionTitleClone", None, true, 0)).title, text("HeaderClone"));
    // An automatic fetch is a Fetch in the background, never "Automatic fetch".
    let automatic = Busy::automatic(9, Reported { remote: Some("origin".into()), ..Default::default() });
    assert_eq!((automatic.title.clone(), automatic.context_line(), automatic.bar), (text("Fetch"), format!("{}, origin", text("HeaderBackground")), Bar::Delayed));

    // Sync names its step and Git's progress line; the next step swaps the text without a roll.
    let sync = |step, line: Option<&str>| {
        let mut sync = activity("Sync", Some("origin/master"), true, 0);
        sync.reported = Reported { step: Some(step), line: line.map(str::to_owned), fraction: Some(0.3), remote: None };
        Busy::user(sync)
    };
    let fetching = sync(Step::Fetch, None);
    assert_eq!(fetching.context_line(), format!("{}, origin/master", text("HeaderSyncFetching")));
    let pushing = sync(Step::Push, Some("Writing objects: 40% (2/5)"));
    assert_eq!(pushing.context_line(), format!("{}, Writing objects: 40% (2/5)", text("HeaderSyncPushing")));
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    roll.update(0., owner, Some(fetching), false, &mut animated());
    let swapped = roll.update(0.5, owner, Some(pushing.clone()), false, &mut animated());
    assert_eq!((swapped.position, swapped.busy, swapped.bar), (1., Some(pushing), Some(Fill::Fraction(0.3))));
    // Work arriving while the header rolls back reverses the roll from where it is.
    roll.update(10., owner, None, false, &mut animated());
    let reversing = roll.update(10. + ROLL_SECONDS / 2., owner, busy("Pull"), false, &mut animated());
    assert!((reversing.position - 0.5).abs() < 1e-6 && reversing.busy == busy("Pull"));
}

#[test]
fn git_progress_moves_one_bar_forward_through_its_phases_and_ignores_other_output() {
    let counting = parse_progress("remote: Counting objects:  50% (5/10)").unwrap();
    assert_eq!(counting.0, "Counting objects: 50% (5/10)");
    assert!(near(counting.1, 0.075));
    assert!(near(parse_progress("Receiving objects: 100% (20/20), 1.20 MiB | 3.00 MiB/s, done.").unwrap().1, 0.85));
    assert!(near(parse_progress("Writing objects:  50% (2/4)").unwrap().1, 0.575));
    assert!(near(parse_progress("Downloading LFS objects:  25% (1/4), 1.2 KB | 0 B/s").unwrap().1, 0.25));
    // A count without a total is text only; remote messages and errors are not progress.
    assert_eq!(parse_progress("remote: Enumerating objects: 5, done."), Some(("Enumerating objects: 5, done.".into(), None)));
    for other in ["remote: Hello: 5 things", "fatal: unable to access 'https://host/'", "To C:/remote.git", ""] {
        assert_eq!(parse_progress(other), None, "{other}");
    }

    let board = Board::default();
    let key = Key::Run(1);
    let output = board.observe(key.clone(), &egui::Context::default(), None);
    output(true, b"Receiving objects:  10% (2/");
    assert_eq!(board.get(&key), None, "a partial line waits for its end");
    output(true, b"20)\rReceiving objects:  50% (10/20)\r");
    output(false, b"Receiving objects: 99% (stdout is not progress)\n");
    let reported = board.get(&key).unwrap();
    assert_eq!(reported.line.as_deref(), Some("Receiving objects: 50% (10/20)"));
    assert!(near(reported.fraction, 0.525));
    // A phase that counts from 0 % again never moves the bar back; a new step starts afresh.
    output(true, b"remote: Counting objects:   0% (0/3)\r");
    assert!(near(board.get(&key).unwrap().fraction, 0.525));
    board.stage(&key, Stage::Syncing(Step::Push));
    assert_eq!(board.get(&key).unwrap(), Reported { step: Some(Step::Push), ..Default::default() });
    board.forget(&key);
    assert_eq!(board.get(&key), None);
}

#[test]
fn pull_shows_its_bar_at_once_fetch_after_a_second_and_housekeeping_only_spins() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    roll.update(0., owner, None, false, &mut animated());
    // Housekeeping never rolls: after a short delay it only turns the name's spinner on.
    let quick = roll.update(1., owner, None, true, &mut animated());
    assert_eq!((quick.position, quick.housekeeping, quick.repaint), (0., false, Some(HOUSEKEEPING_DELAY)));
    let spinning = roll.update(1. + HOUSEKEEPING_DELAY, owner, None, true, &mut animated());
    assert_eq!((spinning.position, spinning.busy, spinning.housekeeping, spinning.repaint), (0., None, true, None));

    let fetch = Busy { id: 1, title: "Fetch".into(), bar: Bar::Delayed, ..Default::default() };
    let start = roll.update(2., owner, Some(fetch.clone()), false, &mut animated());
    assert_eq!(start.bar, None);
    let later = roll.update(2. + FETCH_BAR_DELAY, owner, Some(fetch), false, &mut animated());
    assert_eq!((later.bar, later.repaint), (Some(Fill::Sliding(Some(0.))), Some(0.)));
    let pull = Busy { id: 2, title: "Pull".into(), bar: Bar::Shown, fraction: Some(0.4), ..Default::default() };
    let next = roll.update(2. + FETCH_BAR_DELAY + 0.1, owner, Some(pull), false, &mut animated());
    assert_eq!((next.position, next.bar), (1., Some(Fill::Fraction(0.4))));
}

#[test]
fn a_quick_fetch_that_ended_never_starts_its_delayed_bar_while_the_header_holds_it() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    roll.update(0., owner, None, false, &mut animated());
    let fetch = Busy { id: 1, title: "Fetch".into(), bar: Bar::Delayed, ..Default::default() };
    roll.update(1., owner, Some(fetch), false, &mut animated());
    // The fetch ended after 0.3 s; the header still holds it past the bar's delay.
    for now in [1.3, 1. + FETCH_BAR_DELAY, 1. + FETCH_BAR_DELAY + 0.5] {
        let held = roll.update(now, owner, None, false, &mut animated());
        assert!(held.busy.is_some(), "held at {now}");
        assert_eq!(held.bar, None, "no bar at {now}");
    }
}

#[test]
fn reduced_animations_switch_instantly_hold_the_bar_still_and_keep_the_minimum_busy_time() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    let mut reduced = || true;
    roll.update(0., owner, None, false, &mut reduced);
    let push = Busy { title: "Push".into(), bar: Bar::Shown, ..Default::default() };
    let start = roll.update(1., owner, Some(push), false, &mut reduced);
    assert_eq!((start.position, start.bar, start.repaint), (1., Some(Fill::Sliding(None)), None));
    let held = roll.update(1.2, owner, None, false, &mut reduced);
    assert_eq!(held.position, 1.);
    assert!(held.repaint.is_some_and(|after| after > 0.));
    let back = roll.update(1. + MIN_BUSY_SECONDS, owner, None, false, &mut reduced);
    assert_eq!((back.position, back.busy, back.repaint), (0., None, None));
}

type Painted = Vec<(String, egui::Rect, egui::Rect, bool)>;

fn texts(out: &egui::FullOutput) -> Painted {
    out.shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect(), clipped.clip_rect, t.galley.elided)),
            _ => None,
        })
        .collect()
}

fn painted<'a>(texts: &'a Painted, prefix: &str) -> &'a (String, egui::Rect, egui::Rect, bool) {
    texts.iter().find(|(text, ..)| text.starts_with(prefix)).unwrap_or_else(|| panic!("{prefix:?} in {texts:?}"))
}

#[test]
fn only_the_name_line_rolls_and_long_context_truncates_inside_the_frame() {
    REDUCED_MOTION.with(|reduced| reduced.set(Some(false)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let context = format!("origin/{}", "very-long-branch-name-".repeat(8));
    let pull = Busy { id: 1, title: "Pull".into(), context: vec![context.clone()], bar: Bar::Shown, fraction: Some(0.5), ..Default::default() };
    let frame = |time: f64, busy: Option<Busy>| {
        ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
            let idle = Idle { name: "lighthouse", root: "C:/lighthouse", branch: "main", detached: None, last: None };
            let header = Header { owner: Some(Path::new("lighthouse")), busy: busy.clone(), housekeeping: false, hover: None, idle: Some(idle) };
            show(ui, 220., 8., header, &Palette::for_mode(true));
        })
    };
    frame(0., None).drop_without_applying_deltas();
    frame(0.1, Some(pull.clone())).drop_without_applying_deltas();
    let out = frame(0.1 + ROLL_SECONDS / 2., Some(pull.clone()));
    let middle = texts(&out);
    out.drop_without_applying_deltas();
    // Halfway, the name leaves and the operation arrives on the name line, both clipped to
    // it; the branch line stays whole below.
    let (_, name, line, _) = painted(&middle, "lighthouse");
    let (_, title, title_clip, _) = painted(&middle, "Pull");
    let (_, branch, branch_clip, _) = painted(&middle, "main");
    assert!(name.center().y < line.center().y - 4. && title.center().y > line.center().y + 4., "{name:?} {title:?} in {line:?}");
    assert_eq!(line, title_clip);
    assert!(branch_clip.contains_rect(*branch) && branch.top() >= line.bottom(), "{branch:?} below {line:?}");

    let out = frame(0.2 + ROLL_SECONDS, Some(pull));
    let settled = texts(&out);
    let bars: Vec<egui::Rect> = out
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(r) if (r.rect.height() - BAR_HEIGHT).abs() < 0.01 => Some(r.rect),
            _ => None,
        })
        .collect();
    let update = out.platform_output.accesskit_update.clone();
    out.drop_without_applying_deltas();
    let (_, shown, clip, elided) = painted(&settled, "origin/");
    assert!(*elided && shown.right() <= clip.right() + 0.5, "{shown:?} in {clip:?}");
    let nodes = update.map(|update| update.nodes).unwrap_or_default();
    assert!(nodes.iter().any(|(_, node)| node.value() == Some(context.as_str())), "the whole context reaches screen readers");
    assert!(nodes.iter().any(|(_, node)| node.role() == egui::accesskit::Role::ProgressIndicator));
    // The bar spans the frame inside its corners: a track and Git's half.
    let width = 220. + 2. * 8. - 2. * BAR_INSET;
    assert!(matches!(bars.as_slice(), [track, done] if (track.width() - width).abs() < 0.01 && (done.width() - width / 2.).abs() < 0.01), "{bars:?}");
}

/// Wait for a scheduler job to start; the deadline only guards against a hang.
fn running(scheduler: &Scheduler, id: u64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !scheduler.active_records().iter().any(|r| r.id == id && r.running) {
        assert!(Instant::now() < deadline, "job {id} never started");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finished(scheduler: &Scheduler, id: u64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while scheduler.active_records().iter().any(|r| r.id == id) {
        assert!(Instant::now() < deadline, "job {id} never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A held scheduler job; dropping the sender lets it finish.
fn hold(scheduler: &Scheduler, path: &str, key: String, lane: Lane) -> (u64, mpsc::Sender<()>) {
    let (release, wait) = mpsc::channel::<()>();
    let (id, accepted) = scheduler.submit(path.into(), path.into(), key, lane, move || {
        let _ = wait.recv();
        Outcome::Failed
    }, |_| {});
    assert!(accepted);
    running(scheduler, id);
    (id, release)
}

fn owned(request: u64, done: bool) -> crate::commit::OwnedActivity {
    crate::commit::OwnedActivity {
        request,
        label: "Commit",
        status: if done { "Commit failed".into() } else { "Writing commit".into() },
        output: if done { "fixture hook rejected the commit".into() } else { String::new() },
        done,
        failed: done,
        reopen_commit: None,
        inline: false,
    }
}

#[test]
fn user_work_wins_over_automatic_fetch() {
    let mut app = workspace();
    let path = app.tabs[app.selected].path.clone();
    let name = path.to_string_lossy().into_owned();
    let (fetch, fetch_done) =
        hold(&app.scheduler, &name, format!("automatic-fetch:{}", path.display()), Lane::Fetch);
    app.auto_fetch.progress.set_remote(&Key::Automatic(path.clone()), "origin".into());
    let header = |app: &crate::Workspace, path: &Path| current(&app.operations, &app.auto_fetch.progress, &app.scheduler, Some(path));
    let background = header(&app, &path).unwrap();
    assert_eq!((background.title.clone(), background.context_line()), (text("Fetch"), format!("{}, origin", text("HeaderBackground"))));
    assert!(header(&app, Path::new("Charlie-elsewhere")).is_none());

    let (commit, commit_done) = hold(&app.scheduler, &name, "fixture commit".into(), Lane::WorkingCopy);
    app.operations.record_owned(path.clone(), owned(commit, false));
    let user = header(&app, &path).unwrap();
    assert_eq!((user.title.clone(), user.context_line()), (text("Commit"), "Writing commit".into()));
    drop((fetch_done, commit_done));
    finished(&app.scheduler, fetch);
    finished(&app.scheduler, commit);
    assert!(header(&app, &path).is_none());
}

fn frame_at(ctx: &egui::Context, app: &mut crate::Workspace, time: f64) -> egui::FullOutput {
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 620.))),
            time: Some(time),
            ..Default::default()
        },
        |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
    )
}

struct Frame {
    visible: Vec<String>,
    header: egui::Rect,
    repaint: Duration,
}

fn paint(ctx: &egui::Context, app: &mut crate::Workspace, time: f64) -> Frame {
    let out = frame_at(ctx, app, time);
    let visible = out
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(t) if clipped.clip_rect.intersect(t.visual_bounding_rect()).is_positive() => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .collect();
    let title = text("ActivityTitle");
    let header = out
        .platform_output
        .accesskit_update
        .as_ref()
        .and_then(|update| update.nodes.iter().find(|(_, n)| n.label() == Some(title.as_str())))
        .and_then(|(_, node)| node.bounds())
        .map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)))
        .unwrap_or(egui::Rect::NOTHING);
    let repaint = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
    out.drop_without_applying_deltas();
    Frame { visible, header, repaint }
}

#[test]
fn failed_commit_rolls_the_fixed_header_back_and_opens_the_failure_window() {
    REDUCED_MOTION.with(|reduced| reduced.set(Some(false)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let path = app.tabs[app.selected].path.clone();
    let name = path.to_string_lossy().into_owned();
    let status = "Writing commit".to_owned();
    paint(&ctx, &mut app, 0.);
    let idle = paint(&ctx, &mut app, 0.05);
    assert!(!idle.visible.contains(&status));

    let (commit, release) = hold(&app.scheduler, &name, "fixture commit".into(), Lane::WorkingCopy);
    app.operations.record_owned(path.clone(), owned(commit, false));
    paint(&ctx, &mut app, 0.1);
    let middle = paint(&ctx, &mut app, 0.1 + ROLL_SECONDS / 2.);
    assert_eq!(middle.repaint, Duration::ZERO);
    let shown = paint(&ctx, &mut app, 0.2 + ROLL_SECONDS);
    assert!(shown.visible.contains(&status), "{:?}", shown.visible);
    assert_eq!((idle.header, middle.header), (shown.header, shown.header), "the header keeps its size");

    drop(release);
    finished(&app.scheduler, commit);
    app.operations.record_owned(path.clone(), owned(commit, true));
    let leaving = 0.2 + ROLL_SECONDS + MIN_BUSY_SECONDS;
    paint(&ctx, &mut app, leaving);
    let back = paint(&ctx, &mut app, leaving + ROLL_SECONDS + 0.1);
    assert!(!back.visible.contains(&status));
    assert!(back.visible.contains(&text("OperationAttentionTitle")), "{:?}", back.visible);
    assert_eq!(app.operations.failure_path(), Some(path.as_path()));
    assert_eq!(back.header, shown.header);
    let settled = paint(&ctx, &mut app, leaving + ROLL_SECONDS + 5.);
    assert!(settled.repaint >= Duration::from_secs(1), "settled header repaints after {:?}", settled.repaint);
}

#[test]
fn header_block_is_wider_centered_and_clear_of_the_toolbar_at_every_width() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let title = text("ActivityTitle");
    // The header block and every other toolbar control on its row, after a frame that measured them.
    let row = |app: &mut crate::Workspace, width: f32| {
        let mut found = vec![];
        for _ in 0..2 {
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 620.))), ..Default::default() },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            );
            let update = out.platform_output.accesskit_update.take().unwrap();
            out.drop_without_applying_deltas();
            found = update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::Role::Button)
                .filter_map(|(_, node)| {
                    let b = node.bounds()?;
                    Some((node.label()?.to_owned(), egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))))
                })
                .collect();
        }
        let header = found.iter().find(|(label, _)| *label == title).map(|(_, rect)| *rect).expect("header block");
        let menu = text("ActivityMenu");
        for (label, rect) in &found {
            let beside = rect.y_range().intersects(header.y_range()) && *label != title && *label != menu;
            assert!(!beside || !rect.intersects(header.shrink(0.5)), "{label} at {rect:?} overlaps the header at {header:?} ({width} px)");
        }
        header
    };
    let wide = row(&mut app, 1400.);
    assert!((wide.width() - crate::toolbar::CONTEXT_MAX_WIDTH).abs() < 1., "{wide:?}");
    assert!((wide.center().x - 700.).abs() < 1., "centered: {wide:?}");
    let narrow = row(&mut app, 900.);
    // The update card's slot stays reserved, so an offer never moves the block
    // (updater_tests::update_offer_keeps_the_repository_header_in_place).
    // The Workspaces button (0.94.1) takes about 40 px of it at the minimum window.
    assert!(narrow.width() >= 200., "the minimum window keeps a usable width: {narrow:?}");
}
