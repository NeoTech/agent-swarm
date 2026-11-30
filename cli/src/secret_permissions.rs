//! Credential file protection from NeoTech/agent-swarm#49, using POSIX modes and Win32 DACLs.

use std::fs::{File, Metadata};
#[cfg(unix)]
use std::io;
use std::path::Path;

use crate::error::CoorError;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{open_new_private, repair};

#[cfg(unix)]
pub(crate) fn open_new_private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(unix)]
pub(crate) fn check(path: &Path, _file: &File, meta: &Metadata) -> Result<(), CoorError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(CoorError::Config(format!(
            "{} has file mode {mode:04o}; other users can read the secret. Run: chmod 600 {}",
            path.display(),
            path.display()
        )));
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn check(path: &Path, file: &File, _meta: &Metadata) -> Result<(), CoorError> {
    match windows::check(file) {
        Ok(true) => Ok(()),
        result => {
            let reason = match result {
                Err(err) => format!("cannot verify the Windows ACL: {err}"),
                Ok(_) => "the Windows ACL can give another user access".into(),
            };
            Err(CoorError::Config(format!(
                "{}: {reason}. Run coor doctor --fix-permissions for the settings folder. See the Windows steps in the admin guide.",
                path.display()
            )))
        }
    }
}
