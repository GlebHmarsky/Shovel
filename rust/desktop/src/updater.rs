//! Update controller: runs checks, downloads and restart preparation on workers,
//! applies their results and draws the Updates dialog.
//! Velopack receives only a frozen verified offer.
use crate::strings::{format, text};
use crate::update_check::{
    CachedPackage, CheckError, Discovered, Offer, check, discover, recheck_offer,
};
use crate::update_download::{download_package, installed_locator, manager};
use crate::update_offer::release_notes;
// The toolbar draws the offer card through the updater.
pub(super) use crate::update_offer::{UPDATE_CARD_WIDTH, offer_card};
use crate::update_restart::{
    ApplyError, confirm_published_offer, handoff_update, verify_for_restart,
};
use eframe::egui;
use shovel_core::{process::Cancellation, updates::Channel};
use std::{
    fs::File,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc,
    time::{Duration, Instant},
};
const CHECK_INTERVAL: Duration = Duration::from_secs(3600);
fn background_result<T, E: From<String>>(run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    catch_unwind(AssertUnwindSafe(run))
        .unwrap_or_else(|_| Err(text("RustUpdateWorkerFailed").into()))
}
enum Event {
    Applied(Result<File, ApplyError>),
    Checked(u64, Result<Option<Discovered>, CheckError>),
    Downloaded(u64, Result<Offer, String>),
    Progress(u64, i16),
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Downloading(u8),
    Applying,
}
pub struct Controller {
    pub open: bool,
    pub restart_requested: bool,
    apply_when_ready: bool,
    pub ready: bool,
    applying_package: Option<File>,
    generation: u64,
    tools_confirmed: bool,
    channel: Channel,
    offer: Option<Offer>,
    status: String,
    phase: Phase,
    cancel: Cancellation,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    last: Option<Instant>,
    workers: crate::read_workers::Workers,
}
impl Default for Controller {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            open: false,
            restart_requested: false,
            apply_when_ready: false,
            ready: false,
            applying_package: None,
            generation: 0,
            tools_confirmed: false,
            channel: Channel::Beta,
            offer: None,
            status: String::new(),
            phase: Phase::Idle,
            cancel: Default::default(),
            workers: Default::default(),
            tx,
            rx,
            last: if cfg!(test) {
                Some(Instant::now())
            } else {
                None
            },
        }
    }
}
impl Controller {
    fn busy(&self) -> bool {
        self.phase != Phase::Idle
    }
    pub fn exit_ready(&self) -> bool {
        self.applying_package.is_some()
    }
    pub fn stop_and_drained(&self) -> bool {
        self.cancel();
        self.workers.cancel_and_drained()
    }
    /// Repaints `ctx` once the check, download or restart preparation has ended.
    pub fn wake_when_drained(&self, ctx: &egui::Context) {
        self.workers.wake_when_drained(ctx);
    }
    pub fn resume(&self) {
        self.workers.resume();
    }
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
    pub fn profile_save_failed(&mut self) {
        self.restart_requested = false;
        self.apply_when_ready = false;
        self.open = true;
        self.status = text("RustUpdateSaveBlocked");
    }
    pub fn tool_opened(&mut self) {
        self.tools_confirmed = false;
    }
    pub fn needs_tool_confirmation(&self, tools_opened: bool) -> bool {
        tools_opened && !self.tools_confirmed
    }
    /// An offer as a verified check would leave it, for screenshot scenes.
    #[cfg(test)]
    pub(crate) fn set_offer(&mut self, offer: crate::update_check::Offer) {
        self.offer = Some(offer);
    }
    pub fn available_version(&self, channel: Channel) -> Option<&semver::Version> {
        self.offer
            .as_ref()
            .filter(|offer| offer.release.channel() == channel)
            .map(|offer| offer.release.version())
    }
    pub fn tick(&mut self, ctx: &egui::Context, channel: Channel, periodic: bool) {
        self.tick_at(ctx, channel, periodic, Instant::now(), discover);
    }
    fn tick_at(
        &mut self,
        ctx: &egui::Context,
        channel: Channel,
        periodic: bool,
        now: Instant,
        run: impl FnOnce(Channel, Cancellation) -> Result<Option<Discovered>, CheckError>
        + Send
        + 'static,
    ) {
        if self.channel != channel {
            self.cancel();
            self.generation += 1;
            self.phase = Phase::Idle;
            self.restart_requested = false;
            self.apply_when_ready = false;
            self.channel = channel;
            self.offer = None;
            self.tools_confirmed = false;
            self.ready = false;
            self.last = None;
            self.status = text("RustUpdateChecking");
        }
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Applied(result) => {
                    self.phase = Phase::Idle;
                    match result {
                        Ok(package) => self.applying_package = Some(package),
                        Err(error) => {
                            self.status = match error {
                                ApplyError::Retry(message) => message,
                                ApplyError::OfferChanged(message) => {
                                    self.offer = None;
                                    self.ready = false;
                                    self.tools_confirmed = false;
                                    message
                                }
                                ApplyError::DownloadAgain => {
                                    self.ready = false;
                                    self.tools_confirmed = false;
                                    text("RustUpdateDownloadAgain")
                                }
                            };
                            self.restart_requested = false;
                            self.open = true;
                        }
                    }
                }
                Event::Progress(id, p)
                    if id == self.generation && matches!(self.phase, Phase::Downloading(_)) =>
                {
                    let percent = p.clamp(0, 100) as u8;
                    self.phase = Phase::Downloading(percent);
                    self.status = format("RustUpdateProgress", &[&percent.to_string()])
                }
                Event::Checked(id, result) if id == self.generation => {
                    self.phase = Phase::Idle;
                    match result {
                        Ok(Some(Discovered { offer, cached }))
                            if offer.release.channel() == self.channel =>
                        {
                            let same_release = self.offer.as_ref().is_some_and(|current| {
                                current.release.same_package(&offer.release)
                            });
                            self.ready = match cached {
                                CachedPackage::Verified => true,
                                CachedPackage::MissingOrDamaged => false,
                                CachedPackage::Unavailable => self.ready && same_release,
                            };
                            self.tools_confirmed &= same_release && self.ready;
                            self.status = if self.ready {
                                text("UpdateReadyShort")
                            } else {
                                format("UpdateOffered", &[&offer.release.version().to_string()])
                            };
                            self.offer = Some(offer);
                        }
                        Ok(None) => {
                            self.offer = None;
                            self.ready = false;
                            self.status = text("RustUpdateCurrent");
                        }
                        Err(CheckError::Unavailable(error)) => self.status = error,
                        Err(CheckError::Rejected(key)) => {
                            self.offer = None;
                            self.ready = false;
                            self.status = text(key);
                        }
                        Ok(Some(_)) => {}
                    }
                }
                Event::Downloaded(id, result) if id == self.generation => {
                    self.phase = Phase::Idle;
                    match result {
                        Ok(offer) if offer.release.channel() == self.channel => {
                            self.offer = Some(offer);
                            self.ready = true;
                            self.status = text("UpdateReadyShort");
                        }
                        Err(error) => {
                            self.apply_when_ready = false;
                            self.status = error;
                        }
                        _ => self.apply_when_ready = false,
                    }
                }
                _ => {}
            }
        }
        if self.busy()
            || self.apply_when_ready
            || self.restart_requested
            || self.exit_ready()
            || self.workers.stopping()
        {
            return;
        }
        match self.last {
            None => self.begin_check(ctx, now, run),
            Some(last) if periodic => {
                let remaining = CHECK_INTERVAL.saturating_sub(now.saturating_duration_since(last));
                if remaining.is_zero() {
                    self.begin_check(ctx, now, run);
                } else {
                    ctx.request_repaint_after(remaining);
                }
            }
            Some(_) => {}
        }
    }
    pub fn open_window(&mut self, ctx: &egui::Context) {
        self.open_at(ctx, Instant::now(), discover);
    }

    fn open_at(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
        run: impl FnOnce(Channel, Cancellation) -> Result<Option<Discovered>, CheckError>
        + Send
        + 'static,
    ) {
        self.open = true;
        self.begin_check(ctx, now, run);
    }
    fn begin_check(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
        run: impl FnOnce(Channel, Cancellation) -> Result<Option<Discovered>, CheckError>
        + Send
        + 'static,
    ) {
        if self.busy()
            || self.apply_when_ready
            || self.restart_requested
            || self.exit_ready()
            || self.workers.stopping()
            || !self.workers.idle()
        {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.phase = Phase::Checking;
        self.last = Some(now);
        self.status = text("RustUpdateChecking");
        self.cancel = Cancellation::default();
        let tx = self.tx.clone();
        let worker_ctx = ctx.clone();
        let channel = self.channel;
        let cancel = self.cancel.clone();
        let lease = self.workers.start(cancel.clone());
        let worker = std::thread::Builder::new().spawn(move || {
            let result = background_result(|| run(channel, cancel.clone()));
            let result = if cancel.is_cancelled() {
                Err(text("ActionResultCancelled").into())
            } else {
                result
            };
            drop(lease);
            let _ = tx.send(Event::Checked(generation, result));
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let _ = self.tx.send(Event::Checked(
                generation,
                Err(text("RustUpdateWorkerFailed").into()),
            ));
            ctx.request_repaint();
        }
    }
    pub fn can_update(&self) -> bool {
        self.offer.is_some()
            && !self.busy()
            && !self.apply_when_ready
            && !self.restart_requested
            && !self.exit_ready()
            && !self.workers.stopping()
    }

    pub fn start_update(&mut self, ctx: &egui::Context) {
        if !self.can_update() {
            return;
        }
        let Some(offer) = self.offer.clone() else {
            return;
        };
        self.open = true;
        self.tools_confirmed = true;
        self.apply_when_ready = true;
        if self.ready {
            self.status = text("UpdateReadyShort");
        } else {
            self.download(ctx, offer);
        }
        ctx.request_repaint();
    }

    fn download(&mut self, ctx: &egui::Context, offer: Offer) {
        self.generation += 1;
        let generation = self.generation;
        self.phase = Phase::Downloading(0);
        self.status = format("RustUpdateProgress", &["0"]);
        self.cancel = Cancellation::default();
        let cancel = self.cancel.clone();
        let tx = self.tx.clone();
        let worker_ctx = ctx.clone();
        let lease = self.workers.start(cancel.clone());
        let worker = std::thread::Builder::new().spawn(move || {
            let pt = tx.clone();
            let pc = worker_ctx.clone();
            let result = background_result(|| {
                download_package(offer, &cancel, move |p| {
                    let _ = pt.send(Event::Progress(generation, p));
                    pc.request_repaint();
                })
            });
            drop(lease);
            let result = if cancel.is_cancelled() {
                Err(text("ActionResultCancelled"))
            } else {
                result
            };
            let _ = tx.send(Event::Downloaded(generation, result));
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let _ = self.tx.send(Event::Downloaded(
                generation,
                Err(text("RustUpdateWorkerFailed")),
            ));
            ctx.request_repaint();
        }
    }

    fn cancel_update(&mut self) {
        self.apply_when_ready = false;
        if self.busy() {
            self.cancel();
        } else {
            self.status = text("ActionResultCancelled");
        }
    }

    fn request_approved_restart(&mut self, blocked: bool, tools_opened: bool) {
        if !self.apply_when_ready || !self.ready || self.busy() || self.workers.stopping() {
            return;
        }
        if self.needs_tool_confirmation(tools_opened) {
            self.apply_when_ready = false;
            self.status = text("RustUpdateToolsChanged");
            self.open = true;
        } else if !blocked {
            self.apply_when_ready = false;
            self.restart_requested = true;
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, blocked: bool, tools_opened: bool) {
        self.request_approved_restart(blocked, tools_opened);
        if !self.open {
            return;
        }
        let mut dismiss = false;
        let enabled = !self.restart_requested && !self.workers.stopping();
        let (_, closed) = crate::workspace_style::show_dialog(
            ctx,
            egui::Id::unique("updater-dialog"),
            &text("RustUpdatesTitle"),
            510.,
            enabled,
            enabled,
            |ui| {
                let cancelling = crate::workspace_style::dialog_body(ui, |ui| {
                    ui.label(format!(
                        "Shovel {} · {}",
                        env!("CARGO_PKG_VERSION"),
                        self.channel.label()
                    ));
                    let cancelling = self.cancel.is_cancelled()
                        && matches!(self.phase, Phase::Checking | Phase::Downloading(_));
                    let status = if cancelling {
                        text("RustUpdateCancelling")
                    } else if self.apply_when_ready && self.ready && blocked {
                        text("RustUpdateWaiting")
                    } else {
                        self.status.clone()
                    };
                    match self.phase {
                        Phase::Downloading(percent) => {
                            ui.add(egui::ProgressBar::new(f32::from(percent) / 100.).text(status));
                        }
                        Phase::Checking | Phase::Applying | Phase::Idle => {
                            ui.label(status);
                        }
                    }
                    if let Some(offer) = &self.offer {
                        release_notes(ui, offer.release.notes());
                    }
                    cancelling
                });
                crate::workspace_style::dialog_footer(ui, |ui| {
                    if self.offer.is_some()
                        && ui
                            .add_enabled(
                                self.can_update(),
                                egui::Button::new(text("RustUpdateRestart")),
                            )
                            .clicked()
                    {
                        self.start_update(ctx);
                    }
                    if (self.apply_when_ready
                        || matches!(self.phase, Phase::Checking | Phase::Downloading(_)))
                        && ui
                            .add_enabled(!cancelling, egui::Button::new(text("Cancel")))
                            .clicked()
                    {
                        self.cancel_update();
                    }
                    if ui
                        .add_enabled(
                            !self.busy() && !self.apply_when_ready,
                            egui::Button::new(text("UpdateRetry")),
                        )
                        .clicked()
                    {
                        self.begin_check(ctx, Instant::now(), discover);
                    }
                    let close = ui.button(text(if self.apply_when_ready {
                        "RustUpdateHide"
                    } else if self.offer.is_some() {
                        "RustUpdateLater"
                    } else {
                        "UpdateClose"
                    }));
                    // Closing is the Enter default; restarting never is.
                    crate::workspace_style::dialog_initial_focus(ui, (), &[&close]);
                    dismiss = close.clicked();
                });
            },
        );
        self.open = !closed && !dismiss;
        self.request_approved_restart(blocked, tools_opened);
    }
    pub fn apply(
        &mut self,
        ctx: &egui::Context,
        git: Option<std::sync::Arc<shovel_core::git::Git>>,
        repositories: Vec<crate::update_restart::Repository>,
    ) {
        let offer = self.offer.clone();
        let ready = self.ready;
        let channel = self.channel;
        self.start_apply(
            ctx,
            move || {
                let offer = offer
                    .filter(|o| ready && o.release.channel() == channel)
                    .ok_or_else(|| text("RustUpdateInvalid"))?;
                let cancel = Cancellation::default();
                confirm_published_offer(&offer.release, check(channel, &cancel))?;
                crate::update_restart::check_repositories(git.as_deref(), &repositories)?;
                crate::update_restart::other_instances()?;
                let target = installed_locator()?
                    .get_packages_dir()
                    .join(offer.release.file_name());
                let package = verify_for_restart(&target, &offer.release)?;
                recheck_offer(&offer, &cancel)?;
                Ok((package, manager(&offer, cancel)?, offer))
            },
            |(package, manager, offer)| {
                handoff_update(&manager, &offer, std::env::args_os().skip(1))?;
                Ok(package)
            },
        );
    }

    fn start_apply<T>(
        &mut self,
        ctx: &egui::Context,
        prepare: impl FnOnce() -> Result<T, ApplyError> + Send + 'static,
        handoff: impl FnOnce(T) -> Result<File, ApplyError> + Send + 'static,
    ) {
        self.phase = Phase::Applying;
        self.status = text("UpdateInstalling");
        let tx = self.tx.clone();
        let worker_ctx = ctx.clone();
        let worker = std::thread::Builder::new().spawn(move || {
            // Retry is safe during preparation. After handoff the helper may already be waiting.
            let result = background_result(prepare).and_then(handoff);
            let _ = tx.send(Event::Applied(result));
            worker_ctx.request_repaint();
        });
        if worker.is_err() {
            let _ = self.tx.send(Event::Applied(Err(ApplyError::Retry(text(
                "RustUpdateWorkerFailed",
            )))));
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "updater_restart_tests.rs"]
mod restart_tests;
