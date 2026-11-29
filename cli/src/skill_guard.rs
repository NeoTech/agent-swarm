//! Link guard of `coor skill install` (NeoTech/agent-swarm#5, decision 5.3): refuses a symbolic link in the folder path that leaves the folder; uses std::fs::symlink_metadata and canonicalize only.

use std::path::{Component, Path, PathBuf};

use crate::error::CoorError;

fn refuse(text: String) -> CoorError {
    CoorError::Usage(text)
}

fn io_error(what: &str, path: &Path, err: std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// Check each component of `folder` that exists. `base` is the current
/// folder, and a relative `folder` starts there.
///
/// - A `folder` below `base`: a link is refused when it points out of `base`.
/// - An absolute `folder` that is not below `base`: a link is refused when it
///   points out of the folder that holds the link. Thus a system link such as
///   `/tmp` passes, and a link to a different tree does not.
/// - A link that cannot be resolved is refused.
/// - A `..` after a folder name is refused, because it can hide a link from
///   this check.
///
/// The check runs before any folder is made. A link that a different process
/// makes after the check is not seen: the guard is for a link that is already
/// in the repository.
pub fn check_folder_links(base: &Path, folder: &Path) -> Result<(), CoorError> {
    let base_real = std::fs::canonicalize(base).map_err(|e| io_error("resolve", base, e))?;
    let below = if folder.is_absolute() {
        folder
            .strip_prefix(base)
            .or_else(|_| folder.strip_prefix(&base_real))
            .ok()
    } else {
        Some(folder)
    };
    let (mut cursor, parts, bound) = match below {
        Some(rest) => (base.to_path_buf(), rest, Some(base_real)),
        None => (PathBuf::new(), folder, None),
    };
    let mut named = false;
    for part in parts.components() {
        match part {
            Component::Normal(_) => named = true,
            Component::ParentDir if named => {
                return Err(refuse(format!(
                    "{} has '..' after a folder name; give the path without it",
                    folder.display()
                )))
            }
            _ => {}
        }
    }
    for part in parts.components() {
        let holder = cursor.clone();
        cursor.push(part);
        // A drive prefix (`C:`, `\\?\C:`, `\\server\share`) and the root are
        // not links. On Windows `\\?\C:` without the root names the volume
        // device, and its metadata read fails with an error that is not
        // "not found", so these parts are not read.
        if matches!(part, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let meta = match std::fs::symlink_metadata(&cursor) {
            Ok(meta) => meta,
            // The rest of the path does not exist yet, so it has no link.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(io_error("read", &cursor, err)),
        };
        // On Windows `is_symlink` is true for each name-surrogate reparse
        // point: a symbolic link and a junction (mount point) both.
        if !meta.file_type().is_symlink() {
            continue;
        }
        let inside = match (std::fs::canonicalize(&cursor), &bound) {
            (Ok(real), Some(limit)) => real.starts_with(limit),
            (Ok(real), None) => {
                std::fs::canonicalize(&holder).is_ok_and(|limit| real.starts_with(limit))
            }
            (Err(_), _) => false,
        };
        if !inside {
            let limit = if bound.is_some() {
                base
            } else {
                holder.as_path()
            };
            return Err(refuse(format!(
                "{} is a symbolic link that leaves {}; coor does not write through it",
                cursor.display(),
                limit.display()
            )));
        }
    }
    Ok(())
}
