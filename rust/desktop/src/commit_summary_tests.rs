use super::*;
use crate::history_view::tests::{Fixture, click_label, paint, painted};

fn commit(author: &str, email: &str, at: &str) -> Commit {
    Commit {
        hash: "c".repeat(40),
        parents: vec!["a".repeat(40), "b".repeat(40)],
        author: author.into(),
        email: email.into(),
        authored: at.parse().unwrap(),
        committer: author.into(),
        committer_email: email.into(),
        committed: at.parse().unwrap(),
        message: "Merge branch 'feature'\n\nThe body".into(),
    }
}

/// The text one frame of [`header`] paints.
fn header_texts(commit: &Commit) -> Vec<String> {
    let output = egui::Context::default().run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 300.))),
            ..Default::default()
        },
        |ui| {
            header(ui, commit, &[], Path::new("repo"));
        },
    );
    let texts = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    texts
}

/// The committer gets its own block when its name, email or date differs from the
/// author's (a rebase or amend changes only the date); when all three match, only the
/// author shows.
#[test]
fn committer_block_shows_when_name_email_or_date_differs() {
    let same = commit("Ada", "ada@example.invalid", "2026-11-05T12:00:00+02:00");
    assert!(!shows_committer(&same));
    let mut name = same.clone();
    name.committer = "Grace".into();
    let mut email = same.clone();
    email.committer_email = "ada@work.invalid".into();
    let mut rebased = same.clone();
    rebased.committed = "2026-11-06T08:00:00+02:00".parse().unwrap();
    // The same moment written in another time zone is still another date.
    let mut zone = same.clone();
    zone.committed = "2026-11-05T11:00:00+01:00".parse().unwrap();
    for changed in [&name, &email, &rebased, &zone] {
        assert!(shows_committer(changed));
    }

    let committer = text("Committer").to_uppercase();
    let alone = header_texts(&same);
    assert!(alone.contains(&text("HistoryAuthor").to_uppercase()), "{alone:?}");
    assert!(!alone.contains(&committer), "{alone:?}");
    assert_eq!(alone.iter().filter(|text| *text == "Ada").count(), 1);
    let both = header_texts(&rebased);
    assert!(both.contains(&committer), "{both:?}");
    // Each block has its own date.
    assert_eq!(both.iter().filter(|text| *text == "Ada").count(), 2);
    let ctx = egui::Context::default();
    for date in [dates::original(&ctx, &rebased.authored), dates::original(&ctx, &rebased.committed)] {
        assert!(both.contains(&date), "{date} in {both:?}");
    }
    // Parents show as short hashes, and the full SHA is shown once.
    for short in ["aaaaaaa", "bbbbbbb", &"c".repeat(40)] {
        assert!(both.iter().any(|text| text == short), "{short} in {both:?}");
    }
}

/// Clicking a parent link in the Commit tab selects that parent in History. The link reads
/// as a link to screen readers, named by the parent's short hash, and hovering it shows
/// the parent's subject.
#[test]
fn clicking_a_parent_link_selects_the_parent_in_history() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut app = fixture.app(&ctx);
    let head = fixture.command(&["rev-parse", "HEAD"], &[]);
    let parent = fixture.command(&["rev-parse", "HEAD~1"], &[]);
    app.tabs[0].selected = Some(head.clone());
    paint(&mut app, &ctx, vec![]);
    let label = strings::format("CommitParentLink", &[short(&parent)]);
    let output = crate::workspace_interaction_tests::frame(&ctx, &mut app, vec![]);
    let link = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label.as_str()))
        .map(|(_, node)| (node.role(), node.bounds().unwrap()));
    output.drop_without_applying_deltas();
    let (role, bounds) = link.unwrap_or_else(|| panic!("no {label:?}"));
    assert_eq!(role, egui::accesskit::Role::Link);

    let center = egui::pos2(((bounds.x0 + bounds.x1) / 2.) as f32, ((bounds.y0 + bounds.y1) / 2.) as f32);
    paint(&mut app, &ctx, vec![egui::Event::PointerMoved(center)]);
    let texts = painted(&mut app, &ctx);
    assert!(texts.iter().any(|(text, _)| text == "Commit 609"), "the card names the parent");

    click_label(&mut app, &ctx, &label);
    assert_eq!(app.tabs[0].selected.as_deref(), Some(parent.as_str()));
}
