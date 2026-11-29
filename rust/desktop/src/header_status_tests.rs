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

#[test]
fn roll_eases_in_holds_busy_briefly_and_settles_back_without_repaints() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    let idle = roll.update(0., owner, None, &mut animated());
    assert_eq!((idle.position, idle.busy, idle.repaint), (0., None, None));

    // A one-frame operation still rolls fully in, ease-in-out.
    let start = roll.update(1., owner, busy("Pulling…"), &mut animated());
    assert_eq!((start.position, start.repaint), (0., Some(0.)));
    let early = roll.update(1. + ROLL_SECONDS / 4., owner, None, &mut animated());
    let middle = roll.update(1. + ROLL_SECONDS / 2., owner, None, &mut animated());
    assert!(early.position > 0. && early.position < 0.25, "{early:?}");
    assert!((middle.position - 0.5).abs() < 1e-6 && middle.busy == busy("Pulling…"));
    assert_eq!(middle.repaint, Some(0.));

    // Fully in, it stays for the minimum time and asks to be woken when that ends.
    let shown = 1. + ROLL_SECONDS;
    let held = roll.update(shown + 0.1, owner, None, &mut animated());
    assert_eq!(held.position, 1.);
    assert!((held.repaint.unwrap() - (MIN_BUSY_SECONDS - 0.1)).abs() < 1e-9, "{held:?}");
    let leaving = roll.update(shown + MIN_BUSY_SECONDS, owner, None, &mut animated());
    assert_eq!((leaving.position, leaving.repaint), (1., Some(0.)));
    let back = roll.update(shown + MIN_BUSY_SECONDS + ROLL_SECONDS, owner, None, &mut animated());
    assert_eq!((back.position, back.busy, back.repaint), (0., None, None));
    let settled = roll.update(shown + 60., owner, None, &mut animated());
    assert_eq!(settled.repaint, None);

    // Switching repositories shows the other tab's state at once.
    let other = roll.update(100., Some(Path::new("Alpha")), busy("Pushing…"), &mut animated());
    assert_eq!((other.position, other.repaint), (1., None));
}

#[test]
fn back_to_back_operations_swap_text_in_place_and_count_the_queue() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    roll.update(0., owner, None, &mut animated());
    roll.update(0., owner, busy("Fetching…"), &mut animated());
    roll.update(ROLL_SECONDS, owner, busy("Fetching…"), &mut animated());
    // The next operation starts a frame after the first ends: no roll, only new text.
    let gap = roll.update(ROLL_SECONDS + 0.05, owner, None, &mut animated());
    assert_eq!(gap.position, 1.);
    let next = roll.update(ROLL_SECONDS + 0.1, owner, busy("Pushing…"), &mut animated());
    assert_eq!((next.position, next.busy, next.repaint), (1., busy("Pushing…"), None));
    // Work arriving while the header rolls back reverses the roll from where it is.
    let out = ROLL_SECONDS + MIN_BUSY_SECONDS;
    roll.update(out, owner, None, &mut animated());
    let reversing = roll.update(out + ROLL_SECONDS / 2., owner, busy("Pulling…"), &mut animated());
    assert!((reversing.position - 0.5).abs() < 1e-6 && reversing.busy == busy("Pulling…"));

    let several = Busy::choose(
        Some(Activity { label: "Pull", status: "Fetching".into(), running: true, queued: 2 }),
        false,
    )
    .unwrap();
    assert_eq!(several.title, text("HeaderPulling"));
    assert_eq!(several.detail_line().unwrap(), format!("Fetching · {}", strings::format("HeaderQueued", &["2"])));
    let waiting = Busy::choose(Some(Activity { label: "Push", status: "Waiting".into(), running: false, queued: 0 }), false)
        .unwrap();
    assert_eq!((waiting.detail_line(), waiting.title), (None, strings::format("ActionQueued", &[&text("Push")])));
}

#[test]
fn reduced_animations_switch_instantly_but_keep_the_minimum_busy_time() {
    let mut roll = Roll::default();
    let owner = Some(Path::new("Bravo"));
    let mut reduced = || true;
    roll.update(0., owner, None, &mut reduced);
    let start = roll.update(1., owner, busy("Pulling…"), &mut reduced);
    assert_eq!((start.position, start.repaint), (1., None));
    let held = roll.update(1.2, owner, None, &mut reduced);
    assert_eq!(held.position, 1.);
    assert!(held.repaint.is_some_and(|after| after > 0.));
    let back = roll.update(1. + MIN_BUSY_SECONDS, owner, None, &mut reduced);
    assert_eq!((back.position, back.busy, back.repaint), (0., None, None));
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
    }
}

#[test]
fn user_work_wins_over_quieter_automatic_fetch() {
    let mut app = workspace();
    let path = app.tabs[app.selected].path.clone();
    let name = path.to_string_lossy().into_owned();
    let (fetch, fetch_done) =
        hold(&app.scheduler, &name, format!("automatic-fetch:{}", path.display()), Lane::Fetch);
    let quiet = current(&app.operations, &app.scheduler, &path).unwrap();
    assert!(quiet.background && quiet.title == text("HeaderAutoFetching"));
    assert!(current(&app.operations, &app.scheduler, Path::new("Charlie-elsewhere")).is_none());

    let (commit, commit_done) = hold(&app.scheduler, &name, "fixture commit".into(), Lane::WorkingCopy);
    app.operations.record_owned(path.clone(), owned(commit, false));
    let user = current(&app.operations, &app.scheduler, &path).unwrap();
    assert!(!user.background && user.title == text("HeaderCommitting"), "{user:?}");
    assert_eq!(user.detail.as_deref(), Some("Writing commit"));
    drop((fetch_done, commit_done));
    finished(&app.scheduler, fetch);
    finished(&app.scheduler, commit);
    assert!(current(&app.operations, &app.scheduler, &path).is_none());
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

struct Painted {
    visible: Vec<String>,
    header: egui::Rect,
    repaint: Duration,
}

fn paint(ctx: &egui::Context, app: &mut crate::Workspace, time: f64) -> Painted {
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
    Painted { visible, header, repaint }
}

#[test]
fn failed_commit_rolls_the_fixed_header_back_and_opens_the_failure_window() {
    REDUCED_MOTION.with(|reduced| reduced.set(Some(false)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = workspace();
    let path = app.tabs[app.selected].path.clone();
    let name = path.to_string_lossy().into_owned();
    let title = text("HeaderCommitting");
    paint(&ctx, &mut app, 0.);
    let idle = paint(&ctx, &mut app, 0.05);
    assert!(!idle.visible.contains(&title));

    let (commit, release) = hold(&app.scheduler, &name, "fixture commit".into(), Lane::WorkingCopy);
    app.operations.record_owned(path.clone(), owned(commit, false));
    paint(&ctx, &mut app, 0.1);
    let middle = paint(&ctx, &mut app, 0.1 + ROLL_SECONDS / 2.);
    assert_eq!(middle.repaint, Duration::ZERO);
    let shown = paint(&ctx, &mut app, 0.2 + ROLL_SECONDS);
    assert!(shown.visible.contains(&title) && shown.visible.iter().any(|t| t == "Writing commit"));
    assert_eq!((idle.header, middle.header), (shown.header, shown.header), "the header keeps its size");

    drop(release);
    finished(&app.scheduler, commit);
    app.operations.record_owned(path.clone(), owned(commit, true));
    let leaving = 0.2 + ROLL_SECONDS + MIN_BUSY_SECONDS;
    paint(&ctx, &mut app, leaving);
    let back = paint(&ctx, &mut app, leaving + ROLL_SECONDS + 0.1);
    assert!(!back.visible.contains(&title));
    assert!(back.visible.contains(&text("OperationAttentionTitle")), "{:?}", back.visible);
    assert_eq!(app.operations.failure_path(), Some(path.as_path()));
    assert_eq!(back.header, shown.header);
    let settled = paint(&ctx, &mut app, leaving + ROLL_SECONDS + 5.);
    assert!(settled.repaint >= Duration::from_secs(1), "settled header repaints after {:?}", settled.repaint);
}
