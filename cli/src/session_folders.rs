//! The folders that a headless codex session of `coor agent run` may write, and the files of the loop that stay outside them; `sandbox_workspace_write.writable_roots` of the public Codex configuration reference, cargo home layout of the Cargo book.

use std::path::{Component, Path, PathBuf};

use crate::agent::layout::{plain, real_path, user_home, COOR_DIR, ENV_FILE};
use crate::cursor::create_private_dir;
use crate::error::CoorError;
use crate::settings::CONFIG_FILE;

/// The folder of the small state files that a session writes
/// (`digest-mine.json`, `watch-*.txt`), in the settings folder.
pub const STATE_DIR: &str = "state";
/// The folder of the pending sends (`outbox.rs`), in the settings folder.
const OUTBOX_DIR: &str = "outbox";
/// The cargo home of the sessions, in the cargo home of the user (#682). Cargo
/// keeps the downloads and their lock files in one folder, and the sandbox
/// takes folders only. All sessions of the user share it, with its locks.
const SESSION_CARGO: &str = "coor-sessions";
/// The names of the settings file of a cargo home. Cargo reads the first one.
const CARGO_CONFIGS: [&str; 2] = ["config", "config.toml"];
/// The most links on the way to one place (the limit of Linux).
const MAX_LINKS: usize = 40;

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

/// The cargo home of the sessions, as it is written. A relative CARGO_HOME
/// starts in the clone, as for the session.
fn cargo_place(clone: &Path, env: Env) -> Result<PathBuf, CoorError> {
    Ok(clone.join(cargo_home(env)?).join(SESSION_CARGO))
}

/// The CARGO_HOME of a codex session, as a real path.
pub fn session_cargo(clone: &Path, env: Env) -> Result<PathBuf, CoorError> {
    real_path(&cargo_place(clone, env)?)
}

/// The log line when the sessions do not read the cargo settings of the user.
/// Cargo reads `.cargo/config.toml` of each folder above the clone, so this is
/// only for a clone that is not below the folder of the cargo home.
pub fn cargo_note(clone: &Path, env: Env) -> Result<Option<String>, CoorError> {
    let user = real_path(&clone.join(cargo_home(env)?))?;
    let own = session_cargo(clone, env)?;
    let clone = real_path(clone)?;
    let file = |dir: &Path| {
        let mut files = CARGO_CONFIGS.iter().map(|name| dir.join(name));
        files.find(|file| file.is_file())
    };
    let is_user = |dir: &Path| real_path(&dir.join(".cargo")).is_ok_and(|real| real == user);
    let above = clone.ancestors().any(is_user);
    Ok(match file(&user) {
        Some(settings) if !above && file(&own).is_none() => Some(format!(
            "the session does not read {}: copy it to {} if a build needs it",
            settings.display(),
            own.display()
        )),
        _ => None,
    })
}

/// The sccache folder. A relative SCCACHE_DIR starts in the clone.
fn sccache_folder(clone: &Path, env: Env) -> Result<PathBuf, CoorError> {
    Ok(match variable(env, "SCCACHE_DIR") {
        Some(dir) => clone.join(dir),
        None if cfg!(target_os = "macos") => user_home(env)?.join("Library/Caches/Mozilla.sccache"),
        None if cfg!(windows) => user_home(env)?.join("AppData/Local/Mozilla/sccache"),
        None => user_home(env)?.join(".cache/sccache"),
    })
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

/// The `.git` of the clone, and the outbox and the state files of coor.
fn own_folders(clone: &Path, root: &Path) -> Result<Vec<PathBuf>, CoorError> {
    let home = root.join(COOR_DIR);
    Ok(vec![
        own_folder(clone, ".git")?,
        own_folder(&home, OUTBOX_DIR)?,
        own_folder(&home, STATE_DIR)?,
    ])
}

/// Refuse an entry that exists and is not a folder. Codex looks for protected
/// names below each entry, so with a file no command of the session starts
/// (#682).
fn folders_only(places: Vec<PathBuf>) -> Result<Vec<PathBuf>, CoorError> {
    if let Some(file) = places.iter().find(|p| p.exists() && !p.is_dir()) {
        return Err(CoorError::Config(format!(
            "{} is not a folder: the sandbox of codex takes only folders, and with a file no command of a session starts",
            file.display()
        )));
    }
    Ok(places)
}

/// The folders that a codex session writes besides the clone and the temporary
/// folders, as real paths. The agent folder is not one of them.
pub fn writable(clone: &Path, root: &Path, env: Env) -> Result<Vec<PathBuf>, CoorError> {
    let mut folders = vec![
        session_cargo(clone, env)?,
        real_path(&sccache_folder(clone, env)?)?,
    ];
    folders.extend(own_folders(clone, root)?);
    folders_only(folders)
}

/// The temporary folders that a codex session writes: `/tmp`, and TMPDIR (TEMP
/// on Windows) of its environment. A relative TMPDIR starts in the clone.
pub fn temporary(clone: &Path, tmpdir: Option<&str>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if cfg!(unix) {
        folders.push(PathBuf::from("/tmp"));
    }
    folders.extend(tmpdir.filter(|d| !d.is_empty()).map(|d| clone.join(d)));
    folders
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
        let dir = cargo.join(SESSION_CARGO);
        std::fs::create_dir_all(&dir).map_err(|err| failed("make", &dir, err))?;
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
    /// The temporary folders of the session ([`temporary`]).
    pub temporary: Vec<PathBuf>,
}

/// The parts of a path, the last one first.
fn parts(path: &Path) -> Vec<PathBuf> {
    path.components()
        .rev()
        .map(|part| PathBuf::from(part.as_os_str()))
        .collect()
}

/// Each place on the way to `path`, with the real path of its parent, and the
/// real path of the end. A link gives its own place and then the way to its
/// target. A part that does not exist counts as it is written.
fn way(path: &Path) -> (Vec<PathBuf>, PathBuf) {
    let mut todo = parts(path);
    let (mut steps, mut at, mut links) = (Vec::new(), PathBuf::new(), 0);
    while let Some(part) = todo.pop() {
        match part.components().next() {
            Some(Component::ParentDir) => {
                at.pop();
            }
            Some(Component::Normal(name)) => {
                at.push(name);
                match std::fs::read_link(&at) {
                    Ok(target) if links < MAX_LINKS => {
                        links += 1;
                        steps.push(at.clone());
                        at.pop();
                        todo.extend(parts(&target));
                    }
                    _ => {
                        // The name as the file system writes it.
                        at = std::fs::canonicalize(&at).map_or(at, plain);
                        steps.push(at.clone());
                    }
                }
            }
            Some(Component::CurDir) | None => {}
            Some(_) => at.push(part),
        }
    }
    (steps, at)
}

/// Refuse a place that is in one of `folders`, or that a link or a folder in
/// one of them leads to.
fn refuse_inside(what: &str, place: &Path, folders: &[PathBuf]) -> Result<(), CoorError> {
    let (steps, end) = way(place);
    let inside = folders
        .iter()
        .find(|dir| end.starts_with(dir) || steps.iter().any(|s| s != *dir && s.starts_with(dir)));
    match inside {
        None => Ok(()),
        Some(dir) => Err(CoorError::Config(format!(
            "{what} {} is in {}, a folder that a codex session writes: use a place outside it",
            place.display(),
            dir.display()
        ))),
    }
}

/// Check that each file, folder and program of `outside`, and the settings of
/// the agent, are outside the folders that the session writes. The clone, the
/// cargo home and the sccache folder must be outside the other folders of the
/// session. The error names the first one that is not outside. An entry of
/// [`writable`] that is not a folder is refused here too, before a session.
pub fn check(clone: &Path, root: &Path, outside: &Outside, env: Env) -> Result<(), CoorError> {
    writable(clone, root, env)?;
    let own = own_folders(clone, root)?;
    let temporary: Vec<PathBuf> = outside.temporary.iter().map(|dir| way(dir).1).collect();
    let real_clone = [real_path(clone)?];
    let cargo = cargo_place(clone, env)?;
    let sccache = sccache_folder(clone, env)?;
    let (real_cargo, real_sccache) = ([real_path(&cargo)?], [real_path(&sccache)?]);

    let others = [&own[..], &temporary, &real_cargo, &real_sccache].concat();
    refuse_inside("the clone", clone, &others)?;
    let others = [&own[..], &temporary, &real_clone, &real_sccache].concat();
    refuse_inside("the cargo folder", &cargo, &others)?;
    let others = [&own[..], &temporary, &real_clone, &real_cargo].concat();
    refuse_inside("the sccache folder", &sccache, &others)?;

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
    let all = [&others[..], &real_sccache].concat();
    for (what, place) in places {
        refuse_inside(what, &place, &all)?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "session_folders_tests.rs"]
mod tests;
