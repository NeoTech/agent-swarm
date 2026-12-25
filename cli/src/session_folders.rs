//! The folders that a headless codex session of `coor agent run` may write, and the files of the loop that stay outside them; `sandbox_workspace_write.writable_roots` of the public Codex configuration reference, cargo home layout of the Cargo book.

use std::path::{Path, PathBuf};

use crate::agent::layout::{real_path, user_home, COOR_DIR, ENV_FILE};
use crate::cursor::create_private_dir;
use crate::error::CoorError;
use crate::settings::CONFIG_FILE;

/// The folder of the small state files that a session writes
/// (`digest-mine.json`, `watch-*.txt`), in the settings folder.
pub const STATE_DIR: &str = "state";
/// The folder of the pending sends (`outbox.rs`), in the settings folder.
const OUTBOX_DIR: &str = "outbox";
/// The parts of the cargo home that a build writes.
const CARGO_PARTS: [&str; 2] = ["registry", "git"];

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The path of a small state file: in `state/` when the settings folder has
/// it (`coor agent run` makes it), else in the settings folder itself.
pub fn state_file(home: &Path, name: &str) -> PathBuf {
    let state = home.join(STATE_DIR);
    if state.is_dir() {
        state.join(name)
    } else {
        home.join(name)
    }
}

fn variable(env: Env, key: &str) -> Option<PathBuf> {
    env(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn cargo_home(env: Env) -> Result<PathBuf, CoorError> {
    match variable(env, "CARGO_HOME") {
        Some(dir) => Ok(dir),
        None => Ok(user_home(env)?.join(".cargo")),
    }
}

/// `<parent>/<name>` with the real path of the parent. A link is refused:
/// the session would write at the place that it names.
fn own_folder(parent: &Path, name: &str) -> Result<PathBuf, CoorError> {
    let folder = real_path(parent)?.join(name);
    if std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_symlink()) {
        return Err(CoorError::Config(format!(
            "{} is a link: a session writes only a real folder; replace the link with a folder",
            folder.display()
        )));
    }
    Ok(folder)
}

/// The folders besides the clone that a codex session writes, as real paths:
/// the downloads of cargo, the sccache folder, the `.git` of the clone, and
/// the outbox and the state files of coor. The agent folder is not one of them.
pub fn writable(clone: &Path, root: &Path, env: Env) -> Result<Vec<PathBuf>, CoorError> {
    let cargo = cargo_home(env)?;
    let mut folders = Vec::new();
    for part in CARGO_PARTS {
        folders.push(real_path(&cargo.join(part))?);
    }
    let sccache = match variable(env, "SCCACHE_DIR") {
        Some(dir) => dir,
        None if cfg!(target_os = "macos") => user_home(env)?.join("Library/Caches/Mozilla.sccache"),
        None => user_home(env)?.join(".cache/sccache"),
    };
    folders.push(real_path(&sccache)?);
    folders.push(own_folder(clone, ".git")?);
    let home = root.join(COOR_DIR);
    folders.push(own_folder(&home, OUTBOX_DIR)?);
    folders.push(own_folder(&home, STATE_DIR)?);
    Ok(folders)
}

/// True for a file that belongs in `state/`.
fn is_state(name: &str) -> bool {
    name == crate::digest_mine_state::STATE_FILE
        || (name.starts_with("watch-") && name.ends_with(".txt"))
}

/// Make the folders that a session writes and that must exist before it
/// starts. State files of an older coor move from the settings folder to
/// `state/`; a file that is already there stays.
pub fn prepare(root: &Path, env: Env) -> Result<(), CoorError> {
    let home = root.join(COOR_DIR);
    for name in [OUTBOX_DIR, STATE_DIR] {
        create_private_dir(&own_folder(&home, name)?)?;
    }
    let failed = |what: &str, path: &Path, err: std::io::Error| {
        CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
    };
    for entry in std::fs::read_dir(&home).map_err(|err| failed("read", &home, err))? {
        let entry = entry.map_err(|err| failed("read", &home, err))?;
        let name = entry.file_name();
        let to = home.join(STATE_DIR).join(&name);
        if name.to_str().is_some_and(is_state) && std::fs::symlink_metadata(&to).is_err() {
            std::fs::rename(entry.path(), &to).map_err(|err| failed("move", &entry.path(), err))?;
        }
    }
    let cargo = cargo_home(env)?;
    if cargo.is_dir() {
        for part in CARGO_PARTS {
            let dir = cargo.join(part);
            std::fs::create_dir_all(&dir).map_err(|err| failed("make", &dir, err))?;
        }
    }
    Ok(())
}

/// What the loop and the tool read or run outside the session.
pub struct Outside {
    /// The login folder of the tool.
    pub login: PathBuf,
    /// TOOL_ENV_FILE.
    pub tool_env: Option<PathBuf>,
    /// The PATH values that find the tool and the programs of the loop.
    pub paths: Vec<String>,
    /// The coor program of the loop.
    pub program: Option<PathBuf>,
}

/// Check that each file, folder and program of `outside`, and the settings of
/// the agent, are outside the folders that the session writes. The error
/// names the first one that is not.
pub fn check(clone: &Path, root: &Path, outside: &Outside, env: Env) -> Result<(), CoorError> {
    let mut folders = writable(clone, root, env)?;
    folders.push(real_path(clone)?);
    let mut places = vec![
        ("the settings file", root.join(ENV_FILE)),
        ("the coor settings", root.join(COOR_DIR).join(CONFIG_FILE)),
        ("the login folder", outside.login.clone()),
    ];
    places.extend(outside.tool_env.clone().map(|p| ("TOOL_ENV_FILE", p)));
    places.extend(outside.program.clone().map(|p| ("the coor program", p)));
    for path in &outside.paths {
        // The session runs in the clone, so a relative folder starts there.
        places.extend(std::env::split_paths(path).map(|dir| ("the PATH folder", clone.join(dir))));
    }
    for (what, place) in places {
        // The place itself, and the place that a link names. A place that
        // cannot be resolved counts as it is written.
        let resolved = |path: &Path| real_path(path).unwrap_or_else(|_| path.to_path_buf());
        let named = match (place.parent(), place.file_name()) {
            (Some(parent), Some(name)) => resolved(parent).join(name),
            _ => place.clone(),
        };
        let real = resolved(&place);
        let inside = folders
            .iter()
            .find(|dir| named.starts_with(dir) || real.starts_with(dir));
        if let Some(dir) = inside {
            return Err(CoorError::Config(format!(
                "{what} {} is in {}, a folder that a codex session writes: use a place outside it",
                place.display(),
                dir.display()
            )));
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "session_folders_tests.rs"]
mod tests;
