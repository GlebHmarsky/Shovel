//! Whole-file saves that a reader sees as the old or the new file, never part of one.

use std::{io::Write, path::Path};

/// Writes `bytes` to a synced temporary file in `directory` (the volume of `destination`), then
/// runs `check`. It may refuse with an error, or says whether `destination` exists: an existing
/// file is swapped by `ReplaceFileW`, keeping the old one at `backup` when given; a new one is
/// created without overwriting a file that appeared meanwhile. A failed write or check leaves
/// `destination` untouched; the temporary file is removed on every failure.
pub(crate) fn save<E: From<std::io::Error>>(
    directory: &Path,
    destination: &Path,
    bytes: &[u8],
    backup: Option<&Path>,
    check: impl FnOnce() -> Result<bool, E>,
) -> Result<(), E> {
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    if check()? {
        // Close the temporary file handle before ReplaceFileW; its open
        // sharing flags need not grant Windows rename/delete permission.
        let temporary = temporary.into_temp_path();
        replace(&temporary, destination, backup)?;
    } else {
        temporary
            .persist_noclobber(destination)
            .map_err(|e| E::from(e.error))?;
    }
    Ok(())
}

#[cfg(windows)]
fn replace(source: &Path, destination: &Path, backup: Option<&Path>) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<u16>>()
    };
    let source = wide(source);
    let backup = backup.map(wide);
    let destination = wide(destination);
    // SAFETY: each immutable UTF-16 input is NUL-terminated and lives through
    // the call; no optional exclusion or reserved data pointers are supplied.
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::ReplaceFileW(
            destination.as_ptr(),
            source.as_ptr(),
            backup.as_ref().map_or(std::ptr::null(), |b| b.as_ptr()),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace(source: &Path, destination: &Path, backup: Option<&Path>) -> std::io::Result<()> {
    if let Some(backup) = backup {
        std::fs::copy(destination, backup)?;
    }
    std::fs::rename(source, destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io};

    fn names(directory: &Path) -> Vec<String> {
        let mut names = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn replaces_or_creates_and_a_failed_save_keeps_the_old_file() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let file = root.join("a.json");
        let backup = root.join("a.json.bak");

        save::<io::Error>(root, &file, b"new", None, || Ok(false)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");

        save::<io::Error>(root, &file, b"second", None, || Ok(true)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"second");
        assert_eq!(names(root), ["a.json"]);

        save::<io::Error>(root, &file, b"third", Some(&backup), || Ok(true)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"third");
        assert_eq!(fs::read(&backup).unwrap(), b"second");

        // A refused check and a create that would overwrite both leave the file and no temporary.
        let refused = save(root, &file, b"lost", None, || Err(io::Error::other("changed")));
        assert_eq!(refused.unwrap_err().to_string(), "changed");
        let clobber = save::<io::Error>(root, &file, b"lost", None, || Ok(false));
        assert_eq!(clobber.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        // Replacing a file that is not there fails instead of creating it.
        let missing = root.join("missing.json");
        assert!(save::<io::Error>(root, &missing, b"lost", None, || Ok(true)).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"third");
        assert_eq!(names(root), ["a.json", "a.json.bak"]);
    }
}
