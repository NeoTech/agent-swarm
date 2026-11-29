//! Read and write of a file that holds a secret (file mode 0600); rule from AGENTS.md ("No secret in the log") and NeoTech/agent-swarm#19 (item 2), POSIX file mode bits.

use std::io::{Read, Write};
use std::path::Path;

use crate::error::CoorError;

/// The longest permitted secret file.
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// The note that a system without file mode bits gets.
pub const NO_MODE_CHECK_NOTE: &str =
    "note: the file permission check is not done on Windows; keep the settings folder private";

#[cfg(unix)]
fn check_mode(
    path: &Path,
    meta: &std::fs::Metadata,
    _diag: &mut dyn Write,
) -> Result<(), CoorError> {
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

#[cfg(not(unix))]
fn check_mode(
    _path: &Path,
    _meta: &std::fs::Metadata,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    // There are no file mode bits here. The check is not done, and the
    // person is told so.
    let _ = writeln!(diag, "{NO_MODE_CHECK_NOTE}");
    Ok(())
}

/// Read a secret file. `Ok(None)` means: there is no such file. The file is
/// refused if other users can read it. No error text holds file content.
pub fn read_private(path: &Path, diag: &mut dyn Write) -> Result<Option<String>, CoorError> {
    let cannot = |kind: std::io::ErrorKind| {
        CoorError::Config(format!("cannot read {}: {kind}", path.display()))
    };
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(cannot(err.kind())),
    };
    let meta = file.metadata().map_err(|err| cannot(err.kind()))?;
    if !meta.is_file() {
        return Err(CoorError::Config(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    check_mode(path, &meta, diag)?;
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|err| cannot(err.kind()))?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(CoorError::Config(format!(
            "{} is too large (the limit is {MAX_FILE_BYTES} bytes)",
            path.display()
        )));
    }
    Ok(Some(text))
}

#[cfg(unix)]
fn open_new_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_new_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(unix)]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Write a new secret file with file mode 0600. The file has the mode from
/// its first byte: it is made under a different name and then renamed. An
/// existing file is not replaced.
pub fn write_new_private(path: &Path, text: &str) -> Result<(), CoorError> {
    let failed = |what: &str, kind: std::io::ErrorKind| {
        CoorError::Io(format!("cannot {what} {}: {kind}", path.display()))
    };
    if let Some(dir) = path.parent() {
        make_private_dir(dir).map_err(|err| failed("make the folder of", err.kind()))?;
    }
    if path.exists() {
        return Err(CoorError::Io(format!(
            "{} exists; it is not replaced",
            path.display()
        )));
    }
    let mut partial = path.as_os_str().to_owned();
    partial.push(format!(".new-{}", std::process::id()));
    let partial = std::path::PathBuf::from(partial);
    let written = open_new_private(&partial)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, path));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&partial);
        return Err(failed("write", err.kind()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("coor-secret-file-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_new_file_is_private_and_is_not_replaced() {
        let dir = temp_dir("write");
        let path = dir.join("inner").join("secret");
        write_new_private(&path, "one\n").unwrap();
        let mut diag = Vec::new();
        assert_eq!(
            read_private(&path, &mut diag).unwrap().as_deref(),
            Some("one\n")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(dir.join("inner"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        assert!(write_new_private(&path, "two\n").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\n");
        assert_eq!(
            std::fs::read_dir(dir.join("inner")).unwrap().count(),
            1,
            "no partial file stays"
        );
    }

    #[test]
    fn a_missing_file_is_none_and_a_folder_is_refused() {
        let dir = temp_dir("missing");
        std::fs::create_dir_all(&dir).unwrap();
        let mut diag = Vec::new();
        assert_eq!(read_private(&dir.join("none"), &mut diag).unwrap(), None);
        assert!(read_private(&dir, &mut diag).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_others_can_read_is_refused_with_no_content() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret");
        std::fs::write(&path, "FAKE-content-0001").unwrap();
        for mode in [0o644, 0o640, 0o604, 0o660, 0o601] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            let err = read_private(&path, &mut Vec::new()).unwrap_err();
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("chmod 600"), "{err}");
            assert!(!err.to_string().contains("FAKE-content-0001"));
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(read_private(&path, &mut Vec::new()).unwrap().is_some());
    }
}
