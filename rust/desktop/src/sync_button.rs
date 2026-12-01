//! The Sync toolbar button: its state from cached snapshot and divergence data, the
//! "↓2 ↑1" counter, the split menu, Publish, and the Sync options dialog. The work
//! itself runs through `operation_submission` like Pull and Push.
use super::*;
use crate::workspace_style::{self, Palette};
use eframe::egui::{Color32, Stroke};
use shovel_core::divergence::State;

/// The NetworkActions entry that records a confirmed Sync dialog for a repository.
const SYNC_ACTION: u64 = 5;

/// The Pull and Push forms that Sync uses, read from and saved to the same preferences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SyncForms {
    pub(super) pull: Options,
    pub(super) push: Options,
}
impl SyncForms {
    pub(super) fn load(settings: &Settings, snapshot: &Snapshot) -> Self {
        Self {
            pull: Options::load(settings, snapshot, Kind::Pull),
            push: Options::load(settings, snapshot, Kind::Push),
        }
    }
    pub(super) fn plan(&self) -> shovel_core::sync::Plan {
        shovel_core::sync::Plan {
            // The remote Pull reads from; Git's own default when Pull uses the upstream.
            fetch: Action::Fetch {
                remote: self.pull.explicit.then(|| self.pull.remote.clone()),
                all: false,
            },
            pull: self.pull.action(),
            push: self.push.action(),
        }
    }
    pub(super) fn queue_key(&self, snapshot: &Snapshot) -> String {
        let bytes = serde_json::to_vec(&(&snapshot.branch, self.pull.action(), self.push.action()))
            .expect("sync actions contain only strings and flags");
        format!("network:Sync:{:x}", Sha256::digest(bytes))
    }
    /// The saved Pull and Push choices a request made before loading will use.
    pub(super) fn saved_key(settings: &Settings, path: &Path) -> String {
        let saved = serde_json::to_vec(&(
            Options::saved(settings, path, Kind::Pull),
            Options::saved(settings, path, Kind::Push),
        ))
        .expect("saved network preferences are JSON");
        format!("{:x}", Sha256::digest(saved))
    }
    pub(super) fn confirmed(settings: &Settings, path: &Path) -> bool {
        settings
            .get("NetworkActions")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry["Action"].as_u64() == Some(SYNC_ACTION)
                        && entry["Confirmed"].as_bool() == Some(true)
                        && entry["Path"]
                            .as_str()
                            .is_some_and(|p| crate::Workspace::same_path(Path::new(p), path))
                })
            })
    }
    pub(super) fn confirm(settings: &mut Settings, snapshot: &Snapshot) {
        let mut entries = settings
            .get("NetworkActions")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        entries.retain(|v| {
            !(v["Action"].as_u64() == Some(SYNC_ACTION)
                && v["Path"]
                    .as_str()
                    .is_some_and(|p| crate::Workspace::same_path(Path::new(p), &snapshot.worktree)))
        });
        entries.insert(
            0,
            serde_json::json!({
                "Path": snapshot.worktree.to_string_lossy(),
                "Action": SYNC_ACTION,
                "Confirmed": true,
            }),
        );
        entries.truncate(60);
        settings.set("NetworkActions", serde_json::Value::Array(entries));
    }
}

/// What the Sync button shows, from cached data only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState {
    Running,
    InSync,
    Changes,
    Rejected,
    Conflict,
    Unknown,
}
impl SyncState {
    pub fn derive(
        divergence: &crate::divergence::Display,
        snapshot: Option<&Snapshot>,
        running: bool,
        rejected: bool,
    ) -> Self {
        if running {
            Self::Running
        } else if snapshot.is_some_and(|s| !s.operations.is_empty()) {
            Self::Conflict
        } else if rejected {
            Self::Rejected
        } else if snapshot.is_none() {
            Self::Unknown
        } else {
            match divergence.state {
                State::Available { ahead: 0, behind: 0 } => Self::InSync,
                State::Available { .. } => Self::Changes,
                _ => Self::Unknown,
            }
        }
    }
    /// Fixed status colors, independent of the accent: the file badge green, yellow,
    /// red and gray, which pass contrast on the Light and Dark toolbars. High contrast
    /// uses the system text color; the accessible description carries the state.
    pub fn color(self, palette: &Palette, dark: bool) -> Color32 {
        if palette.high_contrast {
            return palette.text;
        }
        match self {
            Self::Running => palette.text,
            Self::InSync => Palette::change_status('A', dark),
            Self::Changes | Self::Rejected => Palette::change_status('M', dark),
            Self::Conflict => Palette::change_status('D', dark),
            Self::Unknown => Palette::change_status('T', dark),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Running => "SyncStateRunning",
            Self::InSync => "SyncStateInSync",
            Self::Changes => "SyncStateChanges",
            Self::Rejected => "SyncStateRejected",
            Self::Conflict => "SyncStateConflict",
            Self::Unknown => "SyncStateUnknown",
        }
    }
}

/// The counter's parts, incoming first: a zero count is left out.
pub fn counter_parts(behind: u64, ahead: u64) -> Vec<(bool, String)> {
    [(true, behind), (false, ahead)]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(incoming, count)| (incoming, count.to_string()))
        .collect()
}

const ARROW_WIDTH: f32 = 6.;

/// A small straight arrow drawn as one flat outline (a font arrow can turn into a color emoji).
fn small_arrow(painter: &egui::Painter, center: egui::Pos2, down: bool, height: f32, color: Color32) {
    let sign = if down { 1. } else { -1. };
    let (half, head) = (height / 2., height * 0.45);
    let shaft = (height / 5.).max(1.2) / 2.;
    let wing = head * 0.75;
    let point = |x: f32, y: f32| center + egui::vec2(x, sign * y);
    let base = half - head;
    let outline = vec![
        point(-shaft, -half),
        point(shaft, -half),
        point(shaft, base),
        point(wing, base),
        point(0., half),
        point(-wing, base),
        point(-shaft, base),
    ];
    painter.add(workspace_style::flat_polygons(&[outline], color, painter.pixels_per_point()));
}

fn spinner(ui: &egui::Ui, center: egui::Pos2, radius: f32, color: Color32) {
    let reduced = crate::header_status::reduced_motion();
    let start = if reduced { 0. } else { ui.input(|input| input.time) as f32 * 5. };
    let points = (0..=24)
        .map(|i| {
            let angle = start + i as f32 / 24. * std::f32::consts::TAU * 0.75;
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(2., color)));
    if !reduced {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
}

/// The Sync (or Publish) button: a state-colored icon, the caption and the counter box.
pub fn sync_button(
    ui: &mut egui::Ui,
    key: &str,
    state: SyncState,
    behind: u64,
    ahead: u64,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let label = text(key);
    ui.add_enabled(enabled, |ui: &mut egui::Ui| {
        let p = Palette::current(ui);
        let dark = ui.visuals().dark_mode;
        let galley = ui.painter().layout_no_wrap(
            label.clone(),
            egui::FontId::proportional(crate::workspace_style::type_scale::SMALL),
            ui.visuals().text_color(),
        );
        let parts: Vec<_> = counter_parts(behind, ahead)
            .into_iter()
            .map(|(incoming, value)| {
                let galley = ui.painter().layout_no_wrap(
                    value,
                    egui::FontId::proportional(crate::workspace_style::type_scale::SMALL),
                    ui.visuals().text_color(),
                );
                (incoming, galley)
            })
            .collect();
        let counter_width = (!parts.is_empty()).then(|| {
            parts
                .iter()
                .map(|(_, g)| ARROW_WIDTH + 1. + g.size().x)
                .sum::<f32>()
                + 4. * (parts.len() - 1) as f32
                + 8.
        });
        let icon_room = 22.;
        let width = (galley.size().x + 2. * crate::workspace_style::spacing::BUTTON_PADDING.x)
            .max(43.)
            .max(counter_width.map_or(0., |w| icon_room + w + 2.));
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, workspace_style::TOOLBAR_HEIGHT), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        let description = strings::format("SyncButtonDescription", &[&text(state.name()), tooltip]);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_description(description));
        let visuals = ui.style().interact(&response);
        let caption = if ui.is_enabled() { visuals.fg_stroke.color } else { p.disabled };
        if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, f32::from(crate::workspace_style::radius::SMALL), visuals.bg_fill);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, f32::from(crate::workspace_style::radius::SMALL), Stroke::new(1., p.focus), egui::StrokeKind::Inside);
        }
        // High contrast draws the icon like the caption: highlight text on a hovered button.
        let color = if !ui.is_enabled() {
            p.disabled
        } else if p.high_contrast {
            caption
        } else {
            state.color(&p, dark)
        };
        // The counter box keeps the resting button color, so its text stays the resting text.
        let counter = if ui.is_enabled() { p.text } else { p.disabled };
        let icon_x = if counter_width.is_some() { rect.left() + icon_room / 2. + 2. } else { rect.center().x };
        let icon = egui::pos2(icon_x, rect.top() + 11.);
        if state == SyncState::Running {
            spinner(ui, icon, 7., color);
        } else {
            workspace_style::paint_sync_icon(ui.painter(), icon, color);
        }
        if let Some(counter_width) = counter_width {
            let box_rect = egui::Rect::from_min_size(
                egui::pos2(rect.right() - counter_width - 1., rect.top() + 2.),
                egui::vec2(counter_width, 15.),
            );
            ui.painter().rect_filled(box_rect, 7., p.raised);
            ui.painter()
                .rect_stroke(box_rect, 7., Stroke::new(1., p.border), egui::StrokeKind::Inside);
            let mut x = box_rect.left() + 4.;
            for (incoming, galley) in parts {
                small_arrow(
                    ui.painter(),
                    egui::pos2(x + ARROW_WIDTH / 2., box_rect.center().y),
                    incoming,
                    9.,
                    counter,
                );
                x += ARROW_WIDTH + 1.;
                let size = galley.size();
                ui.painter().galley_with_override_text_color(
                    egui::pos2(x, box_rect.center().y - size.y / 2.),
                    galley,
                    counter,
                );
                x += size.x + 4.;
            }
            let spoken = strings::format("SyncCounter", &[&behind.to_string(), &ahead.to_string()]);
            ui.interact(box_rect, response.id.with("count"), egui::Sense::hover())
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &spoken));
        }
        ui.painter().galley_with_override_text_color(
            egui::pos2(
                rect.center().x - galley.size().x / 2.,
                rect.bottom() - galley.size().y - 1.,
            ),
            galley,
            caption,
        );
        response.on_hover_text(tooltip)
    })
}

/// The three choices of toolbar buttons for `path`, the current one selected: `Some(true)`
/// for Sync, `Some(false)` for Pull and Push, `None` for the Settings default.
fn repository_buttons(ui: &mut egui::Ui, settings: &Settings, path: &Path) -> Option<Option<bool>> {
    let current = settings.repository_sync_button(path);
    let mut chosen = None;
    for (key, value) in [
        ("NetworkButtonsUseSync", Some(true)),
        ("NetworkButtonsUseSeparate", Some(false)),
        ("NetworkButtonsUseDefault", None),
    ] {
        if crate::context_menu::choice(ui, text(key), current == value).clicked() {
            chosen = Some(value);
        }
    }
    chosen
}

/// A right click on a toolbar network button: the buttons for this repository.
pub(super) fn buttons_context_menu(
    response: &egui::Response,
    settings: &Settings,
    path: &Path,
) -> Option<Option<bool>> {
    crate::context_menu::show(response, |ui| {
        crate::context_menu::header(ui, text("NetworkButtonsRepository"));
        repository_buttons(ui, settings, path)
    })
    .flatten()
}

#[derive(Clone)]
enum MenuChoice {
    Pull,
    Push,
    Options,
    ForcePush(PushTarget),
}

impl Controller {
    /// A user Sync, Pull or Push for this repository is waiting or running.
    fn sync_running(&self, path: &Path) -> bool {
        self.runs.iter().any(|run| {
            !run.done
                && !run.background
                && matches!(run.label, "Sync" | "Pull" | "Push" | "ForcePushRun")
                && crate::Workspace::same_path(&run.path, path)
        })
    }

    pub(super) fn push_rejected(&self, path: &Path) -> bool {
        self.push_rejected
            .iter()
            .any(|rejected| crate::Workspace::same_path(rejected, path))
    }

    pub(super) fn record_push_rejected(&mut self, path: PathBuf, rejected: bool) {
        self.push_rejected
            .retain(|other| !crate::Workspace::same_path(other, &path));
        if rejected {
            self.push_rejected.push(path);
            if self.push_rejected.len() > 20 {
                self.push_rejected.remove(0);
            }
        }
    }

    pub fn sync_state(&self, path: Option<&Path>, snapshot: Option<&Snapshot>) -> SyncState {
        SyncState::derive(
            &self.divergence,
            snapshot,
            path.is_some_and(|p| self.sync_running(p)),
            path.is_some_and(|p| self.push_rejected(p)),
        )
    }

    /// The Sync button and its menu; returns a choice of buttons for this repository.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        settings: &Settings,
        path: Option<&PathBuf>,
        snapshot: Option<&Snapshot>,
        git: Option<&Arc<Git>>,
        scheduler: &Scheduler,
        available: bool,
    ) -> Option<Option<bool>> {
        let mut buttons = None;
        ui.push_id("sync", |ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let state = self.sync_state(path.map(PathBuf::as_path), snapshot);
            let publish = snapshot
                .filter(|s| s.branch.is_some() && s.head.is_some() && s.upstream.is_none());
            let (behind, ahead) = match self.divergence.state {
                State::Available { ahead, behind } => (behind, ahead),
                _ => (0, 0),
            };
            let tooltip = match publish {
                Some(s) if s.remotes.is_empty() => text("SyncTipNoRemote"),
                Some(s) => {
                    let options = Self::publish_options(settings, s);
                    strings::format("SyncTipPublish", &[&options.source, &options.remote])
                }
                // What the button does; its color and spoken state say where things stand.
                None => text("SyncTip"),
            };
            let enabled = available && publish.is_none_or(|s| !s.remotes.is_empty());
            let button = sync_button(
                ui,
                if publish.is_some() { "Publish" } else { "Sync" },
                state,
                behind,
                ahead,
                enabled,
                &tooltip,
            );
            if let Some(path) = path {
                buttons = buttons_context_menu(&button, settings, path);
            }
            let button = if path.is_none() || git.is_none() {
                button.on_disabled_hover_text(text("ActionInspectionNeeded"))
            } else {
                button.on_disabled_hover_text(&tooltip)
            };
            let mut choice = None;
            // Cached: only a branch whose upstream has diverged from it can be forced.
            let force = super::force_push::diverged_target(snapshot, &self.divergence.state);
            ui.add_enabled_ui(available, |ui| {
                workspace_style::options_menu(ui, text("SyncMenu"), |ui| {
                    for (key, item) in [
                        ("SyncPullOnly", MenuChoice::Pull),
                        ("SyncPushOnly", MenuChoice::Push),
                        ("SyncOptions", MenuChoice::Options),
                    ] {
                        if ui.button(text(key)).clicked() {
                            choice = Some(item);
                            ui.close();
                        }
                    }
                    ui.separator();
                    let forced = ui
                        .add_enabled(force.is_some(), egui::Button::new(text("ForcePushOffer")))
                        .on_disabled_hover_text(text("ForcePushMenuDisabled"));
                    if forced.clicked()
                        && let Some(target) = force.clone()
                    {
                        choice = Some(MenuChoice::ForcePush(target));
                        ui.close();
                    }
                    if let Some(path) = path {
                        ui.separator();
                        crate::context_menu::submenu(ui, text("NetworkButtonsRepository"), true, |ui| {
                            if let Some(chosen) = repository_buttons(ui, settings, path) {
                                buttons = Some(chosen);
                            }
                        });
                    }
                });
            });
            let (Some(path), Some(git)) = (path, git) else {
                return;
            };
            let ctx = ui.ctx().clone();
            if button.clicked() {
                match publish {
                    Some(snapshot) => self.publish(settings, snapshot, git, scheduler, &ctx),
                    None => self.sync_clicked(path, snapshot, settings, git, scheduler, &ctx),
                }
            }
            match choice {
                Some(MenuChoice::Pull) => {
                    self.network_clicked(Kind::Pull, false, path, snapshot, settings, git, scheduler, &ctx);
                }
                Some(MenuChoice::Push) => {
                    self.network_clicked(Kind::Push, false, path, snapshot, settings, git, scheduler, &ctx);
                }
                Some(MenuChoice::Options) => {
                    self.open_sync_options(path, snapshot, settings, scheduler, &ctx);
                }
                Some(MenuChoice::ForcePush(target)) => {
                    if let Some(snapshot) = snapshot {
                        self.review_force_push(snapshot, target, git.clone(), scheduler, &ctx);
                    }
                }
                None => {}
            }
        });
        buttons
    }

    fn sync_clicked(
        &mut self,
        path: &Path,
        snapshot: Option<&Snapshot>,
        settings: &Settings,
        git: &Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        match snapshot {
            Some(snapshot) if SyncForms::confirmed(settings, &snapshot.worktree) => {
                self.submit_sync(SyncForms::load(settings, snapshot), snapshot, git.clone(), scheduler, ctx);
            }
            Some(snapshot) => {
                self.sync_options = Some((SyncForms::load(settings, snapshot), snapshot.clone()));
            }
            None => self.defer(RequestKind::SyncToolbar, path, settings, scheduler, ctx),
        }
    }

    pub fn open_sync_options(
        &mut self,
        path: &Path,
        snapshot: Option<&Snapshot>,
        settings: &Settings,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        if self.active_modal_open() {
            return;
        }
        match snapshot {
            Some(snapshot) => {
                self.sync_options = Some((SyncForms::load(settings, snapshot), snapshot.clone()));
            }
            None => self.defer(RequestKind::SyncOptions, path, settings, scheduler, ctx),
        }
    }

    /// Push options naming the remote and the current branch, with Set upstream on.
    pub(super) fn publish_options(settings: &Settings, snapshot: &Snapshot) -> Options {
        let mut options = Options::load(settings, snapshot, Kind::Push);
        options.publish = true;
        options.set_upstream = true;
        if !options.explicit {
            let branch = snapshot.branch.clone().unwrap_or_default();
            options.source.clone_from(&branch);
            options.branch = branch;
            options.explicit = true;
        }
        options
    }

    /// Publish runs the first-use Push dialog once per repository, then pushes directly.
    fn publish(
        &mut self,
        settings: &Settings,
        snapshot: &Snapshot,
        git: &Arc<Git>,
        scheduler: &Scheduler,
        ctx: &egui::Context,
    ) {
        let options = Self::publish_options(settings, snapshot);
        if Options::confirmed(settings, &snapshot.worktree, Kind::Push) {
            self.submit(options, snapshot, git.clone(), scheduler, ctx);
        } else {
            self.options = Some((options, snapshot.clone()));
        }
    }

    /// The Sync options dialog: Pull options left, Push options right, one Sync button.
    pub(super) fn sync_options_dialog(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        git: Option<&Arc<Git>>,
        scheduler: &Scheduler,
    ) -> bool {
        if self.sync_options.is_none()
            && self.options.is_none()
            && self.ready_options.front().is_some_and(|ready| ready.sync.is_some())
        {
            let ready = self.ready_options.pop_front().unwrap();
            self.sync_options = Some((ready.sync.unwrap(), ready.snapshot));
            self.options_hold = Some(ready.lease);
        }
        let Some((mut forms, snapshot)) = self.sync_options.take() else {
            return false;
        };
        let before = forms.clone();
        let already_confirmed = SyncForms::confirmed(settings, &snapshot.worktree);
        let mut submitted = false;
        let mut close = false;
        let (_, dismissed) = workspace_style::show_dialog(
            ctx,
            egui::Id::unique("sync-options"),
            &text("SyncOptionsTitle"),
            780.,
            true,
            true,
            |ui| {
                let palette = Palette::current(ui);
                workspace_style::dialog_body(ui, |ui| {
                    let path = snapshot.worktree.to_string_lossy();
                    let repository = PathText::new(ctx, &path);
                    ui.add(egui::Label::new(RichText::new(repository.visual()).strong()).truncate())
                        .on_hover_text(repository.spoken());
                    if !already_confirmed {
                        ui.label(RichText::new(text("SyncConfirmOptions")).color(palette.muted));
                    }
                    ui.separator();
                    ui.columns(2, |columns| {
                        let (left, right) = columns.split_at_mut(1);
                        sync_form(&mut left[0], &mut forms.pull, &snapshot, &palette);
                        sync_form(&mut right[0], &mut forms.push, &snapshot, &palette);
                    });
                });
                let (primary, cancel) = workspace_style::dialog_footer(ui, |ui| {
                    let size = egui::vec2(85., 29.);
                    let label = RichText::new(text("Sync")).strong();
                    let primary = if git.is_some() {
                        let (fill, foreground) = palette.accent_control(ui.visuals().dark_mode);
                        egui::Button::new(label.color(foreground)).fill(fill)
                    } else {
                        egui::Button::new(label)
                    };
                    let primary = ui.add_enabled(git.is_some(), primary.min_size(size));
                    let cancel = ui.add(egui::Button::new(text("CancelOperation")).min_size(size));
                    (primary, cancel)
                });
                workspace_style::dialog_initial_focus(ui, "sync-options", &[&primary, &cancel]);
                if primary.has_focus() {
                    ui.painter().rect_stroke(
                        primary.rect.expand(2.),
                        f32::from(crate::workspace_style::radius::SMALL),
                        Stroke::new(1.5, palette.focus),
                        egui::StrokeKind::Outside,
                    );
                }
                if primary.clicked()
                    && let Some(git) = git
                {
                    let command = self.submit_sync(forms.clone(), &snapshot, git.clone(), scheduler, ctx);
                    if let Some(lease) = &self.options_hold {
                        lease.continue_with(scheduler, command);
                    }
                    submitted = true;
                    close = true;
                } else if cancel.clicked() {
                    close = true;
                }
            },
        );
        let mut changed = false;
        if forms.pull != before.pull {
            forms.pull.save(settings, &snapshot, false);
            changed = true;
        }
        if forms.push != before.push {
            forms.push.save(settings, &snapshot, false);
            changed = true;
        }
        if submitted && !already_confirmed {
            SyncForms::confirm(settings, &snapshot);
            changed = true;
        }
        if !dismissed && !close {
            self.sync_options = Some((forms, snapshot));
        } else {
            self.options_hold.take();
        }
        changed
    }
}

/// One half of the Sync dialog: the same fields and flags as the Pull or Push form.
fn sync_form(ui: &mut egui::Ui, options: &mut Options, snapshot: &Snapshot, palette: &Palette) {
    let kind = options.kind;
    ui.push_id(kind.key(), |ui| {
        ui.label(RichText::new(text(kind.key())).strong());
        let label_width = 80.;
        let gap = 10.;
        egui::Grid::new("sync-destinations")
            .num_columns(2)
            .min_col_width(label_width)
            .spacing([gap, 7.])
            .show(ui, |ui| {
                options.show_destinations(ui, snapshot, (ui.available_width() - label_width - gap).max(20.));
            });
        ui.add_space(4.);
        ui.horizontal_top(|ui| {
            ui.add_space(label_width + gap - ui.spacing().item_spacing.x);
            ui.vertical(|ui| options.show_flags(ui));
        });
        ui.label(
            RichText::new(text(if options.explicit {
                "ActionCachedTargets"
            } else {
                "RustNetworkConfigured"
            }))
            .small()
            .color(palette.muted),
        );
        if options.explicit && ui.button(text("RustNetworkUseConfigured")).clicked() {
            options.explicit = false;
        }
    });
}

#[cfg(test)]
#[path = "sync_button_tests.rs"]
mod tests;
