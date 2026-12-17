//! The private open of the `coor wrap` log (NeoTech/agent-swarm#452): folder mode 0700, file mode 0600, O_NOFOLLOW and an owner check, from POSIX.1-2017 open(), mkdir() and fstat().

use std::fs::File;
use std::path::Path;

use crate::error::CoorError;

/// Open the log for append. Make its folder when it is missing.
///
/// On Unix the folder gets mode 0700 and the file mode 0600, also when they
/// exist with a wider mode. A symbolic link, a file that is not a regular
/// file, or a folder or file of another user is refused.
pub fn open(path: &Path) -> Result<File, CoorError> {
    open_private(path)
        .map_err(|err| CoorError::Io(format!("cannot open the log {}: {err}", path.display())))
}

/// The same open for each private file of `coor wrap`, with the plain I/O
/// error: the hand-off files of the channel delivery use it too (#480).
pub fn open_private(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        imp::folder(dir)?;
    }
    imp::file(path, false)
}

/// The same private open of a file, but the folder must exist: a missing
/// folder is an error (`NotFound`), never a new folder. The `coor channel`
/// server uses it: only `coor wrap` makes the hand-off folder (#480).
/// `lock` opens the file for read and write (no append), as a lock file
/// needs on Windows; the text of the file stays.
pub fn open_private_file(path: &Path, lock: bool) -> std::io::Result<File> {
    imp::file(path, lock)
}

fn refused(what: &Path, why: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        format!("{} {why}; refused", what.display()),
    )
}

#[cfg(unix)]
mod imp {
    use std::fs::{File, Metadata, OpenOptions, Permissions};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    use super::refused;

    /// The effective user id of this process.
    pub(super) fn me() -> u32 {
        // SAFETY: geteuid() has no argument and cannot fail (POSIX.1-2017).
        unsafe { libc::geteuid() }
    }

    /// Refuse a folder or file that another user owns.
    pub(super) fn check(path: &Path, meta: &Metadata, me: u32) -> io::Result<()> {
        if meta.uid() != me {
            return Err(refused(path, "is owned by another user"));
        }
        Ok(())
    }

    pub(super) fn folder(dir: &Path) -> io::Result<()> {
        match std::fs::symlink_metadata(dir) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                // Each folder that this call makes gets mode 0700.
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)?;
            }
            Err(err) => return Err(err),
            Ok(_) => {}
        }
        let meta = std::fs::symlink_metadata(dir)?;
        if meta.file_type().is_symlink() {
            return Err(refused(dir, "is a symbolic link"));
        }
        if !meta.is_dir() {
            return Err(refused(dir, "is not a folder"));
        }
        check(dir, &meta, me())?;
        if meta.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    pub(super) fn file(path: &Path, lock: bool) -> io::Result<File> {
        // O_NOFOLLOW: a symbolic link at the path is an error (ELOOP).
        // O_NONBLOCK: a FIFO with no reader is an error (ENXIO), not a hang.
        // It has no effect on a regular file.
        let mut options = OpenOptions::new();
        if lock {
            options.read(true).write(true);
        } else {
            options.append(true);
        }
        let file = options
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|err| match err.raw_os_error() {
                Some(libc::ELOOP) => refused(path, "is a symbolic link"),
                Some(libc::ENXIO) => refused(path, "is not a regular file"),
                _ => err,
            })?;
        // fstat of the open file: no race with a change of the path.
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(refused(path, "is not a regular file"));
        }
        check(path, &meta, me())?;
        if meta.permissions().mode() & 0o077 != 0 {
            file.set_permissions(Permissions::from_mode(0o600))?;
        }
        Ok(file)
    }
}

#[cfg(not(unix))]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::path::Path;

    use super::refused;

    /// No mode bits: the user profile folder gives the protection (as for
    /// the credentials file, docs/decisions/3-cli-monitor-send.md, 3.3).
    pub(super) fn folder(dir: &Path) -> io::Result<()> {
        if std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(refused(dir, "is a symbolic link"));
        }
        std::fs::create_dir_all(dir)
    }

    pub(super) fn file(path: &Path, lock: bool) -> io::Result<File> {
        if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(refused(path, "is a symbolic link"));
        }
        let mut options = OpenOptions::new();
        if lock {
            // LockFileEx needs read or write access, not append only.
            options.read(true).write(true);
        } else {
            options.append(true);
        }
        let file = options.create(true).open(path)?;
        if !file.metadata()?.is_file() {
            return Err(refused(path, "is not a regular file"));
        }
        Ok(file)
    }
}

#[cfg(test)]
#[path = "log_file_tests.rs"]
mod tests;
