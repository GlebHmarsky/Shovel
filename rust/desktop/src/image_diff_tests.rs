use super::*;
use crate::diff_view::View;
use shovel_core::diff::{Kind, Summary};
use std::{
    os::windows::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(width, height, image::Rgba([200, 40, 40, 128]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// A working file side with the stamp a Local Changes diff would record.
fn working(root: &Path, name: &str, bytes: &[u8]) -> (Side, Summary) {
    std::fs::write(root.join(name), bytes).unwrap();
    let metadata = std::fs::metadata(root.join(name)).unwrap();
    let side = Side::Worktree { path: name.into(), stamp: Some((metadata.len(), metadata.last_write_time())) };
    (side, Summary { bytes: Some(metadata.len()), binary: true, ..Default::default() })
}

/// One frame of `view` showing `diff`; returns the image sides' spoken labels.
fn labels(ctx: &egui::Context, view: &mut View, diff: &FileDiff) -> Vec<String> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 600.));
    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| view.show(ui, diff));
    let tree = output.platform_output.accesskit_update.take();
    output.drop_without_applying_deltas();
    tree.unwrap()
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == egui::Role::Image)
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .collect()
}

/// A modified image shows Old and New with their sizes; a side that is not a valid image says
/// so. The first frame returns at once with both sides loading: reads and decoding run on
/// read workers, never in the frame. Showing another file drops the textures.
#[test]
fn image_sides_load_off_the_frame_with_sizes_and_a_decode_failure() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (old, old_summary) = working(root, "old.png", &png(3, 2));
    let (new, new_summary) = working(root, "new.png", &png(5, 4));
    let (broken, broken_summary) = working(root, "broken.png", b"\x89PNG\r\n\x1a\n\0not really");
    let mut diff = FileDiff::text(String::new()).unwrap();
    diff.kind = Kind::Binary;
    diff.old = old_summary;
    diff.new = new_summary;
    diff.image = Some(Sources { root: root.to_path_buf(), old: old.clone(), new });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut view = View::default();
    view.images.bind(&Arc::new(crate::history_view::tests::discovered_git()), &Workers::default());

    let loading = format!("{}: {}", text("DiffOldSide"), text("ImageLoading"));
    let first = labels(&ctx, &mut view, &diff);
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first.iter().all(|label| label.contains(&text("ImageLoading"))), "{first:?} {loading}");

    let until = |view: &mut View, diff: &FileDiff, done: &dyn Fn(&[String]) -> bool| {
        let start = Instant::now();
        loop {
            let labels = labels(&ctx, view, diff);
            if done(&labels) {
                return labels;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{labels:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let loaded = |labels: &[String]| labels.iter().all(|label| !label.contains(&text("ImageLoading")));
    let shown = until(&mut view, &diff, &loaded);
    let size = |width: &str, height: &str, bytes: u64| {
        strings::format("ImageCaption", &[width, height, &binary_size(bytes)])
    };
    let side = |key: &str, rest: &str| strings::format("ImageSideAccessible", &[&text(key), rest]);
    assert_eq!(
        shown,
        [side("DiffOldSide", &size("3", "2", png(3, 2).len() as u64)), side("DiffNewSide", &size("5", "4", png(5, 4).len() as u64))]
    );

    // The old side keeps its texture; the broken new side reports the failure.
    diff.new = broken_summary;
    diff.image = Some(Sources { root: root.to_path_buf(), old, new: broken });
    let shown = until(&mut view, &diff, &loaded);
    assert_eq!(shown[0], side("DiffOldSide", &size("3", "2", png(3, 2).len() as u64)));
    assert_eq!(shown[1], side("DiffNewSide", &text("ImageUnavailable")));

    let text_diff = FileDiff::text("@@ -1 +1 @@\n-a\n+b\n".into()).unwrap();
    labels(&ctx, &mut view, &text_diff);
    assert!(view.images.sides.is_empty() && view.images.shown.is_none());
}
