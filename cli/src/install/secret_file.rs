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
    use std::sync::atomic::{AtomicBool, Ordering};
    // There are no file mode bits here. The check is not done, and the
    // person is told so, one time for each run.
    static NOTED: AtomicBool = AtomicBool::new(false);
    if !NOTED.swap(true, Ordering::SeqCst) {
        let _ = writeln!(diag, "{NO_MODE_CHECK_NOTE}");
    }
    Ok(())
}

/// How to make a secret file private on this system, for a message.
#[cfg(unix)]
pub fn private_hint(path: &Path) -> String {
    format!("run: chmod 600 {}", path.display())
}

/// How to make a secret file private on this system, for a message. There
/// is no `chmod` here.
#[cfg(not(unix))]
pub fn private_hint(_path: &Path) -> String {
    "keep it private in your user profile folder".to_string()
}

/// The words for the protection of a secret file that coor wrote.
#[cfg(unix)]
pub const PRIVATE_WORDS: &str = "file mode 0600";
/// The words for the protection of a secret file that coor wrote. There are
/// no file mode bits here.
#[cfg(not(unix))]
pub const PRIVATE_WORDS: &str = "no file mode on Windows; keep the settings folder private";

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
pub(super) fn open_new_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
pub(super) fn open_new_private(path: &Path) -> std::io::Result<std::fs::File> {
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
/// its first byte: it is made under a different name. An existing file is
/// not replaced, also not a file that a different process makes at the same
/// time: a hard link is made only if the name is free (`link(2)`,
/// `CreateHardLinkW`), and a rename would replace the file.
pub fn write_new_private(path: &Path, text: &str) -> Result<(), CoorError> {
    let failed = |what: &str, kind: std::io::ErrorKind| {
        CoorError::Io(format!("cannot {what} {}: {kind}", path.display()))
    };
    let exists = || CoorError::Io(format!("{} exists; it is not replaced", path.display()));
    if let Some(dir) = path.parent() {
        make_private_dir(dir).map_err(|err| failed("make the folder of", err.kind()))?;
    }
    // The partial name is new for each call, so two writers (two processes
    // or two threads) never have the same partial file.
    let mut random = [0u8; 8];
    getrandom::fill(&mut random)
        .map_err(|err| CoorError::Io(format!("no random source for a file name: {err}")))?;
    let random: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let mut partial = path.as_os_str().to_owned();
    partial.push(format!(".new-{}-{random}", std::process::id()));
    let partial = std::path::PathBuf::from(partial);
    let write_to = |target: &Path| {
        open_new_private(target).and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
    };
    if let Err(err) = write_to(&partial) {
        let _ = std::fs::remove_file(&partial);
        return Err(failed("write", err.kind()));
    }
    let linked = std::fs::hard_link(&partial, path);
    let _ = std::fs::remove_file(&partial);
    match linked {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(exists()),
        // A file system with no hard links: make the file under its own
        // name. `create_new` also refuses a name that is not free.
        Err(_) => write_to(path).map_err(|err| match err.kind() {
            std::io::ErrorKind::AlreadyExists => exists(),
            kind => failed("write", kind),
        }),
    }
}

/// Replace a secret file with a fully written private file in the same folder.
pub(super) fn replace_private(path: &Path, text: &str) -> Result<(), CoorError> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(CoorError::Config(
            "updated Cloudflare credentials file is too large".into(),
        ));
    }
    let mut random = [0u8; 8];
    getrandom::fill(&mut random)
        .map_err(|_| CoorError::Io("cannot generate a temporary file name".into()))?;
    let temp = path.with_extension(format!("tmp-{:016x}", u64::from_ne_bytes(random)));
    let failed = |err: std::io::Error| {
        CoorError::Io(format!(
            "cannot replace the Cloudflare credentials file: {}",
            err.kind()
        ))
    };
    let mut file = open_new_private(&temp).map_err(failed)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(failed)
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
        let err = write_new_private(&path, "two\n").unwrap_err();
        assert!(err.to_string().contains("it is not replaced"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\n");
        assert_eq!(
            std::fs::read_dir(dir.join("inner")).unwrap().count(),
            1,
            "no partial file stays"
        );
    }

    /// Many writers of one name at the same time: one writer wins, each
    /// other writer gets "exists", and the file has the text of the winner.
    #[test]
    fn writers_at_the_same_time_do_not_replace_each_other() {
        let dir = temp_dir("race");
        let path = dir.join("secret");
        for round in 0..20 {
            let _ = std::fs::remove_file(&path);
            let start = std::sync::Arc::new(std::sync::Barrier::new(4));
            let writers: Vec<_> = (0..4)
                .map(|writer| {
                    let (path, start) = (path.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        write_new_private(&path, &format!("writer-{writer}\n")).map(|()| writer)
                    })
                })
                .collect();
            let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
            let winners: Vec<_> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
            assert_eq!(winners.len(), 1, "round {round}: one writer makes the file");
            for lost in results.iter().filter_map(|r| r.as_ref().err()) {
                assert!(lost.to_string().contains("it is not replaced"), "{lost}");
            }
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("writer-{}\n", winners[0])
            );
            assert_eq!(
                std::fs::read_dir(&dir).unwrap().count(),
                1,
                "no partial file stays"
            );
        }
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
