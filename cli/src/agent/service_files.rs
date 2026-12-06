//! The unit files of `coor agent service` (NeoTech/agent-swarm#331): read, write through a rename (rename(2)), and the mark of an install that did not end.

use std::path::{Path, PathBuf};

use crate::error::CoorError;

pub(super) fn io<'a>(
    what: &'a str,
    path: &'a Path,
) -> impl FnOnce(std::io::Error) -> CoorError + 'a {
    move |err| CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// The text of a file, None when it does not exist.
pub(super) fn read_text(path: &Path) -> Result<Option<String>, CoorError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io("read", path)(err)),
    }
}

/// Write `text` to `path` through a new file and a rename (mode 644).
pub(super) fn write_text(path: &Path, text: &str) -> Result<(), CoorError> {
    let dir = path
        .parent()
        .ok_or_else(|| CoorError::Io(format!("{} has no folder", path.display())))?;
    std::fs::create_dir_all(dir).map_err(io("make", dir))?;
    let tmp = dir.join(format!(
        ".{}.coor-new",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("unit")
    ));
    std::fs::write(&tmp, text).map_err(io("write", &tmp))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))
            .map_err(io("set the mode of", &tmp))?;
    }
    std::fs::rename(&tmp, path).map_err(io("write", path))
}

/// The first line number where two texts differ.
pub(super) fn first_difference(a: &str, b: &str) -> usize {
    let (mut left, mut right) = (a.lines(), b.lines());
    let mut line = 1;
    loop {
        match (left.next(), right.next()) {
            (None, None) => return line,
            (x, y) if x == y => line += 1,
            _ => return line,
        }
    }
}

/// The mark next to the unit `file`. It stays from the write of a new text
/// until the manager runs it. The managers do not load a file of this name.
pub(super) fn pending_mark(file: &Path) -> PathBuf {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("unit");
    file.with_file_name(format!(".{name}.coor-pending"))
}

/// Delete `path`. False when it does not exist.
pub(super) fn delete_if_there(path: &Path) -> Result<bool, CoorError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(io("delete", path)(err)),
    }
}
