//! Windows directory notifications are hints. Git and repository identity remain
//! authoritative when a view consumes them.
use eframe::egui;
use shovel_core::{case::path_key, identity};
use std::{
    cell::UnsafeCell,
    collections::BTreeSet,
    ffi::OsString,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_IO_INCOMPLETE, ERROR_NOTIFY_ENUM_DIR, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::{
        CreateFileW, FILE_ACTION_MODIFIED, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
    },
};

const DEBOUNCE: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Default)]
pub(super) struct Changes(u8);

impl Changes {
    const HISTORY: Self = Self(1);
    const WORKTREE: Self = Self(2);
    const BOTH: Self = Self(3);

    pub(super) fn history(self) -> bool {
        self.0 & Self::HISTORY.0 != 0
    }

    pub(super) fn worktree(self) -> bool {
        self.0 & Self::WORKTREE.0 != 0
    }
}

/// What the worktree notifications since the last poll named, so Local Changes can read
/// those paths again instead of the whole worktree (see `Git::refresh_paths`).
#[derive(Clone, Default, Debug)]
pub(crate) struct Touched {
    /// The Git directory's `index` file changed.
    pub index: bool,
    /// Worktree-relative paths with `/` separators, as the file system spells them.
    pub paths: BTreeSet<String>,
    /// Something only a full read can account for: Git metadata other than the index, an
    /// overflowed notification buffer, an unreadable name, or too many paths.
    pub unknown: bool,
}
impl Touched {
    /// More paths than this are read in full.
    const LIMIT: usize = 256;
    pub(crate) fn merge(&mut self, other: Self) {
        self.index |= other.index;
        self.unknown |= other.unknown;
        self.paths.extend(other.paths);
        if self.paths.len() > Self::LIMIT {
            self.unknown = true;
        }
        if self.unknown {
            self.paths.clear();
        }
    }
}
enum Detail {
    None,
    Index,
    Path(String),
    Unknown,
}

pub(super) struct Watch {
    stop: Arc<OwnedHandle>,
    pending: Arc<AtomicU8>,
    touched: Arc<Mutex<Touched>>,
    available: Arc<AtomicBool>,
    identity: Arc<OnceLock<String>>,
    due: Option<Instant>,
    /// Shovel's own stash running here at the last poll ([`Self::hold`]).
    stash: Option<Stash>,
}

/// Shovel's own stash running in a watched worktree, and the files it wrote so far.
struct Stash {
    request: u64,
    since: Instant,
    written: BTreeSet<String>,
    reported: usize,
}

/// What [`Watch::hold`] did with this poll's notifications.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Held {
    /// No stash of Shovel's runs here: notifications refresh views as usual.
    No,
    /// Dropped. The stash (scheduler request) has now written this many files, a number
    /// shown once it has run [`PROGRESS_DELAY`].
    Running { request: u64, written: Option<usize> },
    /// Dropped: the stash ended and its result reads everything again.
    Ended { request: u64 },
}

/// Progress text waits this long, so a quick stash shows none (style guide: no flash).
const PROGRESS_DELAY: Duration = Duration::from_millis(300);

/// The scheduler request of Shovel's own stash (create, apply, pop or drop) running now in
/// the worktree with this identity.
fn running_stash(records: &[shovel_core::scheduler::Record], fingerprint: &str) -> Option<u64> {
    records
        .iter()
        .find(|record| record.running && record.repository == fingerprint && record.key.starts_with("stash:"))
        .map(|record| record.id)
}

impl Watch {
    pub(super) fn start(path: PathBuf, ctx: &egui::Context) -> Option<(Self, mpsc::Receiver<()>)> {
        let stop = Arc::new(event().ok()?);
        let pending = Arc::new(AtomicU8::new(0));
        let touched = Arc::new(Mutex::new(Touched::default()));
        let worker_touched = touched.clone();
        let available = Arc::new(AtomicBool::new(false));
        let identity = Arc::new(OnceLock::new());
        let (started, ready) = mpsc::channel();
        let worker_stop = stop.clone();
        let worker_pending = pending.clone();
        let worker_available = available.clone();
        let worker_identity = identity.clone();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("repository notifications".into())
            .spawn(move || {
                let publish = |changes: Changes, detail: Touched| {
                    // Details first: a poll that sees the flag finds them.
                    let mut held = worker_touched.lock().unwrap_or_else(|e| e.into_inner());
                    held.merge(detail);
                    drop(held);
                    if changes.0 != 0 && worker_pending.fetch_or(changes.0, Ordering::AcqRel) == 0 {
                        ctx.request_repaint();
                    }
                };
                let opened = identity::read(&path).and_then(|identity| {
                    let roots = Roots::new(&identity);
                    roots
                        .open(&identity)
                        .map(|directories| (roots, directories, identity.fingerprint))
                });
                let Ok((roots, directories, fingerprint)) = opened else {
                    return;
                };
                let _ = worker_identity.set(fingerprint);
                worker_available.store(true, Ordering::Release);
                let _ = started.send(());
                if observe(&roots, directories, &worker_stop, &publish).is_err() {
                    worker_available.store(false, Ordering::Release);
                    publish(Changes::BOTH, Touched { unknown: true, ..Default::default() });
                }
            })
            .ok()?;
        Some((
            Self {
                stop,
                pending,
                touched,
                available,
                identity,
                due: None,
                stash: None,
            },
            ready,
        ))
    }

    pub(super) fn available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    pub(super) fn covers(&self, fingerprint: &str) -> bool {
        self.identity
            .get()
            .is_none_or(|identity| identity == fingerprint)
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) -> Changes {
        if self.pending.load(Ordering::Acquire) == 0 {
            return Changes::default();
        }
        let now = Instant::now();
        let due = *self.due.get_or_insert(now + DEBOUNCE);
        if now < due {
            ctx.request_repaint_after(due - now);
            return Changes::default();
        }
        self.due = None;
        Changes(self.pending.swap(0, Ordering::AcqRel))
    }

    /// While Shovel's own stash (`running`, its scheduler request) rewrites this worktree, and
    /// on the poll after it ended, drops every notification so far: the stash's result is
    /// read in full when it ends, and reads started meanwhile would compete with it. The
    /// worktree files the notifications named are counted as the stash's progress.
    pub(super) fn hold(&mut self, running: Option<u64>) -> Held {
        let held = match (running, self.stash.take()) {
            (None, None) => return Held::No,
            (None, Some(ended)) => Held::Ended { request: ended.request },
            (Some(request), stash) => {
                let mut stash = stash.filter(|stash| stash.request == request).unwrap_or(Stash {
                    request,
                    since: Instant::now(),
                    written: BTreeSet::new(),
                    reported: 0,
                });
                stash.written.extend(self.take_touched().paths);
                let count = stash.written.len();
                let written = (count != stash.reported && stash.since.elapsed() >= PROGRESS_DELAY)
                    .then(|| {
                        stash.reported = count;
                        count
                    });
                self.stash = Some(stash);
                Held::Running { request, written }
            }
        };
        self.pending.store(0, Ordering::Release);
        self.due = None;
        drop(self.take_touched());
        held
    }

    /// What the worktree changes [`Self::poll`] reported named; call it after a poll that
    /// reported some. Later notifications stay for the next poll.
    pub(super) fn take_touched(&self) -> Touched {
        std::mem::take(&mut *self.touched.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // The observer drains its kernel requests on its own thread.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
    }
}

impl super::Tab {
    pub(super) fn start_watching(&mut self, ctx: &egui::Context) -> Option<mpsc::Receiver<()>> {
        if self.view.watch.is_some() {
            return None;
        }
        let (watch, ready) = Watch::start(self.path.clone(), ctx)?;
        self.view.watch = Some(watch);
        Some(ready)
    }
}

impl super::Workspace {
    pub(super) fn poll_repository_changes(&mut self, ctx: &egui::Context) {
        let active = self.tabs.get(self.selected).map(|tab| tab.id);
        let records = self.scheduler.active_records();
        let board = self.operations.progress.clone();
        for tab in self.tabs.iter_mut().chain(self.retained_tabs.iter_mut()) {
            // Shovel's own stash rewrites the worktree, index and stash reflog while it runs.
            // Git reports no progress for it; the files it wrote show in the header and Activity.
            let stash = tab
                .observed_snapshot()
                .and_then(|snapshot| running_stash(&records, &snapshot.identity.fingerprint));
            match tab.view.watch.as_mut().map_or(Held::No, |watch| watch.hold(stash)) {
                Held::No => {}
                Held::Running { request, written } => {
                    if let Some(count) = written {
                        let key = crate::header_status::Key::Request(request);
                        let line = crate::strings::format("StashUpdatingFiles", &[&count.to_string()]);
                        board.observe(key, ctx, None)(true, format!("{line}\r").as_bytes());
                    }
                    continue;
                }
                Held::Ended { request } => {
                    board.forget(&crate::header_status::Key::Request(request));
                    continue;
                }
            }
            let changes = tab
                .view
                .watch
                .as_mut()
                .map_or_else(Changes::default, |watch| watch.poll(ctx));
            let mut fallback = false;
            if Some(tab.id) == active
                && !tab.loading
                && !tab.view.identity_blocked
                && tab
                    .view
                    .watch
                    .as_ref()
                    .is_none_or(|watch| !watch.available())
                && let Some(validated) = tab.view.validated
            {
                let delay = Duration::from_secs(30).saturating_sub(validated.elapsed());
                fallback = delay.is_zero();
                if !fallback {
                    ctx.request_repaint_after(delay);
                }
            }
            if changes.history() || fallback {
                self.tab_markers.refs_changed(tab.id);
                tab.discard_initial_history();
                tab.view.stale = true;
                tab.view.external_history_change = true;
                tab.refresh_again = true;
                tab.divergence.mark_stale();
                tab.remotes.invalidate();
                tab.sidebar.invalidate();
                for view in &mut self.stash_views {
                    if tab.matches_path(&view.path) {
                        view.changed();
                    }
                }
                for view in &mut self.reflog_views {
                    if tab.matches_path(&view.path) {
                        view.changed();
                    }
                }
            }
            // Watched Local Changes may rely on notifications for rows its own requests did
            // not read again; without a watch it reads in full after them. Only an editor whose
            // state differs is matched to the tab, so paths are not compared every frame.
            let watched = tab.view.watch.as_ref().is_some_and(Watch::available);
            for editor in &mut self.editors {
                if editor.watched() != watched && tab.owns_editor(editor) {
                    editor.set_watched(watched);
                }
            }
            if changes.worktree() || fallback {
                self.tab_markers.invalidate(tab.id);
                let touched = match &tab.view.watch {
                    Some(watch) if changes.worktree() && !fallback => watch.take_touched(),
                    _ => Touched { unknown: true, ..Default::default() },
                };
                for editor in &mut self.editors {
                    if tab.owns_editor(editor) {
                        editor.external_paths(touched.clone());
                    }
                }
            }
        }
    }
}

struct Roots {
    root: PathBuf,
    worktree: String,
    git: String,
    common: String,
    marker: String,
}

impl Roots {
    fn new(identity: &identity::Identity) -> Self {
        Self {
            root: identity.root.clone(),
            worktree: path_key(&identity.root),
            git: path_key(&identity.git),
            common: path_key(&identity.common),
            marker: path_key(&identity.root.join(".git")),
        }
    }

    fn open(&self, identity: &identity::Identity) -> io::Result<Vec<DirectoryWatch>> {
        let mut watches = vec![DirectoryWatch::open(&identity.root, true)?];
        if relative(&self.git, &self.worktree).is_none()
            && relative(&self.git, &self.common).is_none()
            && self.git != self.common
        {
            watches.push(DirectoryWatch::open(&identity.git, true)?);
        }
        if relative(&self.common, &self.worktree).is_none() && self.common != self.worktree {
            watches.push(DirectoryWatch::open(&identity.common, true)?);
        }
        // A directory handle alone does not see its own rename/removal.
        if let Some(parent) = identity.root.parent()
            && let Ok(watch) = DirectoryWatch::open(parent, false)
        {
            watches.push(watch);
        }
        Ok(watches)
    }

    fn classify(&self, absolute: &Path, action: u32) -> (Changes, Detail) {
        let path = path_key(absolute);
        if action == FILE_ACTION_MODIFIED
            && (path == self.worktree || path == self.git || path == self.common)
        {
            return (Changes::default(), Detail::None);
        }
        if path == self.worktree || path == self.marker || path == self.git || path == self.common {
            return (Changes::BOTH, Detail::Unknown);
        }
        if let Some(name) = relative(&path, &self.git).or_else(|| relative(&path, &self.common)) {
            let changes = metadata_change(name);
            let detail = match name {
                _ if !changes.worktree() => Detail::None,
                "INDEX" => Detail::Index,
                _ => Detail::Unknown,
            };
            return (changes, detail);
        }
        match relative(&path, &self.worktree) {
            Some(".GITMODULES") => (Changes::BOTH, Detail::Unknown),
            Some(_) => {
                let spelled = absolute
                    .strip_prefix(&self.root)
                    .ok()
                    .and_then(Path::to_str)
                    .filter(|name| !name.is_empty())
                    .map(|name| name.replace('\\', "/"));
                (Changes::WORKTREE, spelled.map_or(Detail::Unknown, Detail::Path))
            }
            None => (Changes::default(), Detail::None),
        }
    }
}

fn relative<'a>(path: &'a str, directory: &str) -> Option<&'a str> {
    path.strip_prefix(directory.trim_end_matches('\\'))?
        .strip_prefix('\\')
}

fn metadata_change(name: &str) -> Changes {
    if name.ends_with(".LOCK") {
        return Changes::default();
    }
    let top = name.split('\\').next().unwrap_or_default();
    match top {
        "HEAD" | "PACKED-REFS" | "REFTABLE" | "CONFIG" | "CONFIG.WORKTREE" | "GITDIR"
        | "COMMONDIR" | "MERGE_HEAD" | "MERGE_MSG" | "CHERRY_PICK_HEAD" | "REVERT_HEAD"
        | "BISECT_START" | "SEQUENCER" | "REBASE-MERGE" | "REBASE-APPLY" => Changes::BOTH,
        "REFS" if name == "REFS" || name == "REFS\\HEADS" || name.starts_with("REFS\\HEADS\\") => {
            Changes::BOTH
        }
        "REFS" | "SHALLOW" => Changes::HISTORY,
        "INDEX" => Changes::WORKTREE,
        "INFO" if name == "INFO\\GRAFTS" => Changes::HISTORY,
        "INFO"
            if matches!(
                name,
                "INFO\\ATTRIBUTES" | "INFO\\EXCLUDE" | "INFO\\SPARSE-CHECKOUT"
            ) =>
        {
            Changes::WORKTREE
        }
        "LOGS" if name.starts_with("LOGS\\REFS\\STASH") => Changes::HISTORY,
        _ => Changes::default(),
    }
}

fn event() -> io::Result<OwnedHandle> {
    let handle = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

struct Request {
    overlapped: UnsafeCell<OVERLAPPED>,
    // DWORD alignment is required by ReadDirectoryChangesW.
    buffer: UnsafeCell<[u32; 8192]>,
}

struct DirectoryWatch {
    path: PathBuf,
    recursive: bool,
    directory: OwnedHandle,
    ready: OwnedHandle,
    request: Box<Request>,
    pending: bool,
}

impl DirectoryWatch {
    fn open(path: &Path, recursive: bool) -> io::Result<Self> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let directory = unsafe { OwnedHandle::from_raw_handle(handle) };
        let mut watch = Self {
            path: path.to_owned(),
            recursive,
            directory,
            ready: event()?,
            request: Box::new(Request {
                overlapped: UnsafeCell::new(OVERLAPPED::default()),
                buffer: UnsafeCell::new([0; 8192]),
            }),
            pending: false,
        };
        watch.arm()?;
        Ok(watch)
    }

    fn arm(&mut self) -> io::Result<()> {
        debug_assert!(!self.pending);
        let request = &self.request;
        // The heap allocation stays put and these cells are inaccessible until
        // the kernel completes the request, including after cancellation.
        let result = unsafe {
            request.overlapped.get().write(OVERLAPPED {
                hEvent: self.ready.as_raw_handle(),
                ..Default::default()
            });
            ReadDirectoryChangesW(
                self.directory.as_raw_handle(),
                request.buffer.get().cast(),
                size_of::<[u32; 8192]>() as u32,
                i32::from(self.recursive),
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | if self.recursive {
                        FILE_NOTIFY_CHANGE_LAST_WRITE
                            | FILE_NOTIFY_CHANGE_SIZE
                            | FILE_NOTIFY_CHANGE_ATTRIBUTES
                    } else {
                        0
                    },
                ptr::null_mut(),
                request.overlapped.get(),
                None,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        self.pending = true;
        Ok(())
    }

    fn receive(&mut self, roots: &Roots) -> io::Result<(Changes, Touched)> {
        let mut written = 0;
        let result = unsafe {
            GetOverlappedResult(
                self.directory.as_raw_handle(),
                self.request.overlapped.get(),
                &mut written,
                0,
            )
        };
        if result == 0 {
            let error = io::Error::last_os_error();
            self.pending = error.raw_os_error() == Some(ERROR_IO_INCOMPLETE as i32);
            return if error.raw_os_error() == Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                Ok((Changes::BOTH, Touched { unknown: true, ..Default::default() }))
            } else {
                Err(error)
            };
        }
        self.pending = false;
        let bytes = written as usize;
        if bytes == 0 || bytes > size_of::<[u32; 8192]>() {
            return Ok((Changes::BOTH, Touched { unknown: true, ..Default::default() }));
        }
        // The request has completed. Only the reported extent is initialized by Windows.
        let buffer =
            unsafe { std::slice::from_raw_parts(self.request.buffer.get().cast::<u8>(), bytes) };
        let mut touched = Touched::default();
        let changes = classify_buffer(buffer, |name, action| {
            let (changes, detail) = roots.classify(&self.path.join(name), action);
            match detail {
                Detail::None => {}
                Detail::Index => touched.index = true,
                Detail::Path(path) => {
                    touched.merge(Touched { paths: BTreeSet::from([path]), ..Default::default() });
                }
                Detail::Unknown => touched.unknown = true,
            }
            changes
        });
        // A malformed buffer names nothing reliable.
        touched.unknown |= changes.is_none();
        Ok((changes.unwrap_or(Changes::BOTH), touched))
    }
}

impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        if self.pending {
            // A completion may have raced cancellation. Wait for either outcome
            // before releasing the buffer, OVERLAPPED and event it refers to.
            unsafe {
                let handle = self.directory.as_raw_handle();
                let request = self.request.overlapped.get();
                CancelIoEx(handle, request);
                GetOverlappedResult(handle, request, &mut 0, 1);
            }
        }
    }
}

/// The changes of each record, or `None` when the buffer is malformed.
fn classify_buffer(mut bytes: &[u8], mut classify: impl FnMut(&Path, u32) -> Changes) -> Option<Changes> {
    let mut changes = Changes::default();
    loop {
        let header = bytes.get(..12)?;
        let next = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
        let action = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let length = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
        let name = bytes[12..]
            .get(..length)
            .filter(|_| length != 0 && length.is_multiple_of(2))?;
        let (units, _) = name.as_chunks::<2>();
        let units: Vec<u16> = units.iter().copied().map(u16::from_le_bytes).collect();
        changes.0 |= classify(Path::new(&OsString::from_wide(&units)), action).0;
        if next == 0 {
            return Some(changes);
        }
        if next < 12 + length || next >= bytes.len() {
            return None;
        }
        bytes = &bytes[next..];
    }
}

fn observe(
    roots: &Roots,
    mut watches: Vec<DirectoryWatch>,
    stop: &OwnedHandle,
    publish: &impl Fn(Changes, Touched),
) -> io::Result<()> {
    let handles: Vec<_> = std::iter::once(stop.as_raw_handle())
        .chain(watches.iter().map(|watch| watch.ready.as_raw_handle()))
        .collect();
    loop {
        let ready =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        if ready == WAIT_OBJECT_0 {
            return Ok(());
        }
        let index = ready.checked_sub(WAIT_OBJECT_0 + 1).unwrap_or(u32::MAX);
        let watch = watches
            .get_mut(index as usize)
            .ok_or_else(io::Error::last_os_error)?;
        let (changes, touched) = watch.receive(roots)?;
        watch.arm()?;
        publish(changes, touched);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_view::tests::{Fixture, wait};

    fn until(
        app: &mut crate::Workspace,
        ctx: &egui::Context,
        accept: impl Fn(&crate::Workspace) -> bool,
    ) {
        let start = Instant::now();
        loop {
            app.receive(ctx);
            if accept(app) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "notification did not refresh its owner"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn external_files_and_refs_refresh_their_views_without_reloading_inactive_tabs() {
        let original = Fixture::new();
        let other = Fixture::new();
        let ctx = egui::Context::default();
        let mut app = original.app(&ctx);
        let id = app.tabs[0].id;
        app.set_tab_marker(id, Some(crate::tab_markers::Color::Blue), &ctx);
        until(&mut app, &ctx, |app| {
            app.tab_markers.status(&app.tabs[0]) == crate::tab_markers::Status::Clean
        });
        assert!(app.tabs[0].view.watch.as_ref().unwrap().available());
        let generation = app.tabs[0].view.generation;
        let started = Instant::now();
        for index in 0..8 {
            std::fs::write(
                original.root.join(format!("external-{index}.txt")),
                "working changes",
            )
            .unwrap();
        }
        until(&mut app, &ctx, |app| {
            app.tab_markers.status(&app.tabs[0]) == crate::tab_markers::Status::Changed
        });
        println!(
            "external worktree burst to dirty marker: {:?}",
            started.elapsed()
        );
        assert_eq!(app.tabs[0].view.generation, generation);
        assert!(!app.tabs[0].loading);

        let tip = app.tabs[0].rows.as_ref().unwrap().hash(1).unwrap();
        original.command(&["update-ref", "refs/heads/main", &tip], &[]);
        let started = Instant::now();
        until(&mut app, &ctx, |app| {
            !app.tabs[0].loading
                && app.tabs[0].history.as_ref().unwrap().snapshot.head.as_ref() == Some(&tip)
        });
        println!(
            "external branch update to fresh selected history: {:?}",
            started.elapsed()
        );

        app.open(other.root.clone(), &ctx);
        wait(&mut app, &ctx);
        let visible_generation = app.tabs[1].view.generation;
        let prior_entry = app.tabs[0].rows.as_ref().unwrap().hash(0).unwrap();
        let next_tip = app.tabs[0].rows.as_ref().unwrap().hash(1).unwrap();
        original.command(&["update-ref", "refs/heads/main", &next_tip], &[]);
        until(&mut app, &ctx, |app| app.tabs[0].view.stale);
        assert!(!app.tabs[0].loading);
        assert_eq!(app.tabs[1].view.generation, visible_generation);

        let started = Instant::now();
        app.select_tab(0, &ctx);
        assert_eq!(app.tabs[0].rows.as_ref().unwrap().first_hash().unwrap(), prior_entry);
        println!(
            "return to dirty tab with cached history: {:?}",
            started.elapsed()
        );
        until(&mut app, &ctx, |app| {
            !app.tabs[0].loading
                && app.tabs[0].history.as_ref().unwrap().snapshot.head.as_ref() == Some(&next_tip)
        });
        println!(
            "return to dirty tab with fresh history: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn notifications_during_shovels_own_stash_are_dropped_until_its_result_reads_again() {
        let record = |key: &str, running: bool| shovel_core::scheduler::Record {
            id: 1,
            repository: "fingerprint".into(),
            common: "common".into(),
            key: key.into(),
            lane: shovel_core::scheduler::Lane::Exclusive,
            running,
            outcome: None,
        };
        assert_eq!(running_stash(&[record("stash:Create", true)], "fingerprint"), Some(1));
        assert_eq!(running_stash(&[record("stash:Create", false)], "fingerprint"), None);
        assert_eq!(running_stash(&[record("stash:Create", true)], "another"), None);
        assert_eq!(running_stash(&[record("checkout:main", true)], "fingerprint"), None);

        let mut watch = Watch {
            stop: Arc::new(event().unwrap()),
            pending: Arc::new(AtomicU8::new(0)),
            touched: Default::default(),
            available: Arc::new(AtomicBool::new(true)),
            identity: Default::default(),
            due: None,
            stash: None,
        };
        let notify = |watch: &Watch, path: &str| {
            watch.touched.lock().unwrap().paths.insert(path.into());
            watch.pending.store(Changes::BOTH.0, Ordering::Release);
        };
        let ctx = egui::Context::default();
        notify(&watch, "a.bin");
        assert_eq!(watch.hold(None), Held::No, "without a stash notifications pass");
        // The stash rewrites files: nothing reaches the views while it runs, and the files
        // it wrote are counted once it has run long enough to show a number without a flash.
        assert_eq!(watch.hold(Some(7)), Held::Running { request: 7, written: None });
        assert_eq!(watch.pending.load(Ordering::Acquire), 0);
        assert!(watch.take_touched().paths.is_empty());
        watch.stash.as_mut().unwrap().since -= PROGRESS_DELAY;
        notify(&watch, "b.bin");
        assert_eq!(watch.hold(Some(7)), Held::Running { request: 7, written: Some(2) });
        notify(&watch, "b.bin");
        assert_eq!(watch.hold(Some(7)), Held::Running { request: 7, written: None }, "unchanged");
        // Its last writes, published as it ended, go too: its result reads everything.
        notify(&watch, "c.bin");
        assert_eq!(watch.hold(None), Held::Ended { request: 7 });
        assert_eq!(watch.pending.load(Ordering::Acquire), 0);
        // Later changes are someone else's and refresh as usual, after the debounce.
        notify(&watch, "d.bin");
        assert_eq!(watch.hold(None), Held::No);
        watch.due = Some(Instant::now());
        assert!(watch.poll(&ctx).worktree());
        assert_eq!(watch.take_touched().paths.len(), 1);
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn shared_git_metadata_refreshes_a_linked_worktree() {
        let fixture = Fixture::new();
        let ctx = egui::Context::default();
        let linked = fixture._temp.path().join("linked");
        fixture.command(
            &["worktree", "add", "--detach", linked.to_str().unwrap()],
            &[],
        );
        let mut app = fixture.app(&ctx);
        app.open(linked, &ctx);
        wait(&mut app, &ctx);
        assert!(app.tabs[1].view.watch.as_ref().unwrap().available());
        fixture.command(&["tag", "external-tag"], &[]);
        until(&mut app, &ctx, |app| {
            !app.tabs[1].loading
                && app.tabs[1]
                    .history
                    .as_ref()
                    .unwrap()
                    .snapshot
                    .references
                    .iter()
                    .any(|reference| reference.name == "refs/tags/external-tag")
        });
        assert!(app.tabs[0].view.stale);
        assert!(!app.tabs[0].loading);
    }

    #[test]
    #[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
    fn external_edits_refresh_local_changes_and_closed_tabs_observe_repository_identity() {
        let fixture = Fixture::new();
        let ctx = egui::Context::default();
        let mut app = fixture.app(&ctx);
        let id = app.tabs[0].id;
        app.settings
            .set("CommitInWorkspace", serde_json::json!(true));
        app.draft_store = Some(shovel_core::drafts::Store {
            directory: fixture._temp.path().join("drafts"),
        });
        let started = Instant::now();
        app.open_commit();
        crate::history_view::tests::paint(&mut app, &ctx, vec![]);
        println!(
            "inline Commit open to first layout: {:?}",
            started.elapsed()
        );
        until(&mut app, &ctx, |app| {
            app.editors[0].current_context().is_some()
        });
        println!(
            "inline Commit open to first fresh status: {:?}",
            started.elapsed()
        );
        let generation = app.tabs[0].view.generation;
        let started = Instant::now();
        std::fs::write(fixture.root.join("outside-shovel.txt"), "external edit").unwrap();
        until(&mut app, &ctx, |app| {
            app.editors[0].current_context().is_some_and(|context| {
                context
                    .change(shovel_core::working::Group::Untracked, "outside-shovel.txt")
                    .is_some()
            })
        });
        println!(
            "external edit to fresh inline Local Changes: {:?}",
            started.elapsed()
        );
        assert_eq!(app.tabs[0].view.generation, generation);
        app.close_tab(id, &ctx);
        std::fs::rename(fixture.root.join(".git"), fixture.root.join("old-metadata")).unwrap();
        until(&mut app, &ctx, |app| app.retained_tabs[0].view.stale);
        assert!(!app.retained_tabs[0].loading);
        app.open(fixture.root.clone(), &ctx);
        until(&mut app, &ctx, |app| app.tabs[0].view.identity_blocked);
        assert!(app.tabs[0].rows.is_none());
    }
}
