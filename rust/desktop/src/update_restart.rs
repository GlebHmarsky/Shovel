//! Restart into a downloaded update: recheck the signed offer, the open
//! repositories and other Shovel processes, then hand the verified package to Velopack.
use crate::strings::{format, text};
use crate::update_check::{CheckError, Offer, open_package_read_only};
use shovel_core::{
    git::Git,
    identity::Identity,
    process::Cancellation,
    updates::{self, VerifiedRelease},
};
use std::{
    ffi::OsString,
    fs::File,
    path::{Path, PathBuf},
};
use velopack::UpdateManager;

pub(super) struct Repository {
    pub path: PathBuf,
    pub observed: Option<Identity>,
    pub identity_blocked: bool,
}

/// Reinspect each open worktree on the restart worker, including unvisited tabs.
/// Index conflicts from a stash or a patch may have no active Git sequence.
pub(super) fn check_repositories(
    git: Option<&Git>,
    repositories: &[Repository],
) -> Result<(), String> {
    let cancel = Cancellation::default();
    for repository in repositories {
        let blocked = || {
            format(
                "RustUpdateWorktreeBlocked",
                &[&repository.path.to_string_lossy()],
            )
        };
        if repository.identity_blocked {
            return Err(blocked());
        }
        let git = git.ok_or_else(blocked)?;
        if !git
            .worktree_allows_restart(&repository.path, repository.observed.as_ref(), &cancel)
            .map_err(|_| blocked())?
        {
            return Err(blocked());
        }
    }
    Ok(())
}

// Check all Windows sessions. Another installation may use the same executable name.
pub(super) fn other_instances() -> Result<(), String> {
    let current = std::env::current_exe().map_err(|_| text("RustUpdateInstances"))?;
    let directory = current
        .parent()
        .ok_or_else(|| text("RustUpdateInstances"))?;
    check_installation_processes(directory, "Shovel.exe", "ShovelRust.exe")
}

fn check_installation_processes(
    directory: &std::path::Path,
    executable_name: &str,
    legacy_name: &str,
) -> Result<(), String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    };
    let blocked = || text("RustUpdateInstances");
    // ToolHelp requires dwSize before its first call. OwnedHandle closes the snapshot on all exits.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(blocked());
        }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot.as_raw_handle(), &mut entry) == 0 {
            return Err(blocked());
        }
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|ch| *ch == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if entry.th32ProcessID != std::process::id()
                && (name.eq_ignore_ascii_case(legacy_name)
                    || name.eq_ignore_ascii_case(executable_name))
                && process_uses_installation(
                    entry.th32ProcessID,
                    directory,
                    executable_name,
                    legacy_name,
                )
                .map_err(|_| blocked())?
            {
                return Err(blocked());
            }
            if Process32NextW(snapshot.as_raw_handle(), &mut entry) == 0 {
                return if GetLastError() == ERROR_NO_MORE_FILES {
                    Ok(())
                } else {
                    Err(blocked())
                };
            }
        }
    }
}

fn process_uses_installation(
    pid: u32,
    directory: &std::path::Path,
    executable_name: &str,
    legacy_name: &str,
) -> std::io::Result<bool> {
    use std::os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
        },
    };
    let mut image = vec![0u16; 32768];
    let mut length = image.len() as u32;
    unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZATION_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            let error = GetLastError();
            return if error == ERROR_INVALID_PARAMETER {
                Ok(false)
            } else {
                Err(std::io::Error::from_raw_os_error(error as i32))
            };
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let image_error = (QueryFullProcessImageNameW(
            process.as_raw_handle(),
            0,
            image.as_mut_ptr(),
            &mut length,
        ) == 0)
            .then(std::io::Error::last_os_error);
        // The process handle signals on exit even when the real exit code is STILL_ACTIVE.
        match WaitForSingleObject(process.as_raw_handle(), 0) {
            WAIT_OBJECT_0 => return Ok(false),
            WAIT_TIMEOUT => {}
            _ => return Err(std::io::Error::last_os_error()),
        }
        if let Some(error) = image_error {
            return Err(error);
        }
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(&image[..length as usize]));
    // The snapshot's PID could have been reused. Match the image of the opened process.
    let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
        return Ok(false);
    };
    if name.eq_ignore_ascii_case(legacy_name) {
        return Ok(true);
    }
    if !name.eq_ignore_ascii_case(executable_name) {
        return Ok(false);
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("process image has no directory"))?;
    same_file::is_same_file(parent, directory)
}

#[derive(Debug)]
pub(super) enum ApplyError {
    Retry(String),
    DownloadAgain,
    OfferChanged(String),
}
impl From<String> for ApplyError {
    fn from(message: String) -> Self {
        Self::Retry(message)
    }
}
/// Hold the verified file against writes and replacement until Shovel exits.
/// Velopack waits for this process before applying the update.
pub(super) fn verify_for_restart(
    package: &Path,
    release: &VerifiedRelease,
) -> Result<File, ApplyError> {
    let input = open_package_read_only(package).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => ApplyError::DownloadAgain,
        _ => ApplyError::Retry(text("RustUpdateCacheUnavailable")),
    })?;
    release
        .verify_package(&input)
        .map_err(|error| match error {
            updates::UpdateError::PackageMismatch => ApplyError::DownloadAgain,
            _ => ApplyError::Retry(text("RustUpdateCacheUnavailable")),
        })?;
    Ok(input)
}
pub(super) fn confirm_published_offer(
    approved: &VerifiedRelease,
    published: Result<Option<Offer>, CheckError>,
) -> Result<(), ApplyError> {
    match published {
        Ok(Some(current)) if approved.same_package(&current.release) => Ok(()),
        Ok(_) => Err(ApplyError::OfferChanged(text("RustUpdateOfferChanged"))),
        Err(CheckError::Rejected(key)) => Err(ApplyError::OfferChanged(text(key))),
        Err(CheckError::Unavailable(error)) => Err(ApplyError::Retry(error)),
    }
}

pub(super) fn handoff_update(
    manager: &UpdateManager,
    offer: &Offer,
    restart_args: impl IntoIterator<Item = OsString>,
) -> Result<(), ApplyError> {
    manager
        .wait_exit_then_apply_updates(&offer.asset, false, true, restart_args)
        .map_err(|error| match error {
            // Velopack emits this variant when its selected package path is absent.
            // Failure to start Update.exe is an IO error instead.
            velopack::Error::FileNotFound(_) => ApplyError::DownloadAgain,
            _ => ApplyError::Retry(text("RustUpdateHelperFailed")),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_check::tests::published_offer;
    #[test]
    fn restart_guard_allows_another_install_and_rechecks_after_a_competing_process_exits() {
        use std::{
            os::windows::process::CommandExt,
            process::{Child, Command, Stdio},
        };
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        struct Fixture(Child);
        impl Drop for Fixture {
            fn drop(&mut self) {
                drop(self.0.stdin.take());
                let _ = self.0.wait();
            }
        }
        let temporary = tempfile::tempdir().unwrap();
        let installation = temporary.path().join("Rust Beta");
        let other = temporary.path().join("another install");
        let executable = format!("shovel-restart-{}.exe", std::process::id());
        let legacy = format!("shovel-legacy-{}.exe", std::process::id());
        let source =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/findstr.exe");
        let start = |directory: &std::path::Path, name: &str| {
            std::fs::create_dir_all(directory).unwrap();
            let image = directory.join(name);
            std::fs::copy(&source, &image).unwrap();
            let mut child = Command::new(image)
                .arg("fixture")
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            assert!(child.try_wait().unwrap().is_none());
            Fixture(child)
        };
        std::fs::create_dir_all(&installation).unwrap();
        let check = || check_installation_processes(&installation, &executable, &legacy);
        let _unrelated = start(&other, &executable);
        check().unwrap();
        let mut competing = start(&installation, &executable);
        assert_eq!(check().unwrap_err(), text("RustUpdateInstances"));
        drop(competing.0.stdin.take());
        competing.0.wait().unwrap();
        assert!(
            !process_uses_installation(competing.0.id(), &installation, &executable, &legacy)
                .unwrap()
        );
        drop(competing);
        check().unwrap();
        let old_rust = start(&other, &legacy);
        assert_eq!(check().unwrap_err(), text("RustUpdateInstances"));
        drop(old_rust);
        check().unwrap();
    }

    #[test]
    fn process_image_matches_its_physical_directory_and_distinguishes_other_installs() {
        let exe = std::env::current_exe().unwrap();
        let installation = exe.parent().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        let canonical = installation.canonicalize().unwrap();
        let alias = PathBuf::from(installation.to_string_lossy().to_uppercase());
        let matches = |directory| {
            process_uses_installation(std::process::id(), directory, name, "legacy.exe")
        };
        for directory in [installation, canonical.as_path(), alias.as_path()] {
            assert!(matches(directory).unwrap());
        }
        let other = tempfile::tempdir().unwrap();
        assert!(!matches(other.path()).unwrap());
        assert!(matches(&other.path().join("missing")).is_err());
        assert!(
            !process_uses_installation(std::process::id(), installation, "shovel.exe", "legacy.exe")
                .unwrap()
        );
    }

    #[test]
    fn process_with_exit_code_259_no_longer_blocks_restart() {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        const CHILD: &str = "SHOVEL_TEST_RESTART_EXIT_259";
        if std::env::var_os(CHILD).is_some() {
            std::process::exit(259);
        }
        let image = std::env::current_exe().unwrap();
        let mut child = Command::new(&image)
            .args([
                "--exact",
                "update_restart::tests::process_with_exit_code_259_no_longer_blocks_restart",
            ])
            .env(CHILD, "1")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(259));
        let name = image.file_name().unwrap().to_str().unwrap();
        assert!(
            !process_uses_installation(child.id(), image.parent().unwrap(), name, "legacy.exe")
                .unwrap()
        );
    }

    #[test]
    fn package_open_for_writing_blocks_restart_without_marking_it_damaged() {
        let directory = tempfile::tempdir().unwrap();
        let offer = published_offer(
            include_bytes!("../../core/tests/fixtures/beta-0.50.14.json"),
            include_bytes!("../../core/tests/fixtures/beta-0.50.14.json.sig"),
        );
        let path = directory.path().join(offer.release.file_name());
        let writer = File::create(&path).unwrap();
        assert!(matches!(
            verify_for_restart(&path, &offer.release),
            Err(ApplyError::Retry(message)) if message == text("RustUpdateCacheUnavailable")
        ));
        drop(writer);
        assert!(matches!(
            verify_for_restart(&path, &offer.release),
            Err(ApplyError::DownloadAgain)
        ));
    }
}
