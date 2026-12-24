//! The disk cache of `coor digest` (NeoTech/agent-swarm#634): GitHub answers in the cache folder of the user (XDG Base Directory Specification; `~/Library/Caches` on macOS; `%LOCALAPPDATA%` on Windows), each file with a SHA-256 of its text, written through a temporary file and a rename.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::cursor::create_private_dir;
use crate::digest_help_render::to_stderr;
use crate::secret_permissions::open_new_private;

/// Environment variable for the cache folder.
pub const ENV_CACHE: &str = "COOR_CACHE_DIR";
/// The first word of each file; a different layout gets a different word.
const MAGIC: &str = "coor-digest-cache-1";
/// A larger text is not kept.
const MAX_FILE: u64 = 32 * 1024 * 1024;
/// A file that is older than this is removed.
const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 3600);
/// The files together are at most this large; the oldest go first.
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
/// A temporary file that is older than this has no writer any more.
const TEMP_AGE: Duration = Duration::from_secs(3600);
/// The time between two cleanups.
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
const PRUNED: &str = "pruned";
const TEMP: &str = "tmp-";

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The first 32 hex characters of the SHA-256 of a text: a file name that
/// shows nothing of the text and is valid on each system.
pub fn name_of(text: &str) -> String {
    let mut hex = sha256(text);
    hex.truncate(32);
    hex
}

fn sha256(text: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, text.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The cache folder of the user, when the environment names one.
fn root(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |key: &str| {
        env(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(dir) = var(ENV_CACHE) {
        return Some(dir);
    }
    if cfg!(windows) {
        return Some(var("LOCALAPPDATA")?.join("coor").join("cache"));
    }
    if cfg!(target_os = "macos") {
        return Some(var("HOME")?.join("Library/Caches/coor"));
    }
    let base = var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))?;
    Some(base.join("coor"))
}

/// Make a folder that only the user can open. A folder of a different user
/// cannot get the mode, so it is an error and not used.
fn private_dir(dir: &Path) -> Result<(), String> {
    create_private_dir(dir).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let failed = |err: std::io::Error| err.to_string();
        let mode = std::fs::metadata(dir).map_err(failed)?.permissions().mode();
        if mode & 0o777 != 0o700 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(failed)?;
        }
    }
    Ok(())
}

/// The cached answers of one repository. Without a folder each read misses
/// and each write does nothing: the digest then reads GitHub.
#[derive(Debug, Default)]
pub struct Store {
    /// The folder of all repositories, and the one of this repository.
    dirs: Option<(PathBuf, PathBuf)>,
    wrote: AtomicBool,
    failed: AtomicBool,
}

impl Store {
    /// The cache for this scope (the GitHub host, the program and the
    /// repository). It stores only a hash of the scope.
    pub fn open(env: &dyn Fn(&str) -> Option<String>, scope: &str) -> Store {
        let Some(top) = root(env).map(|root| root.join("digest")) else {
            return Store::default();
        };
        let dir = top.join(name_of(scope));
        if let Err(err) = private_dir(&top).and_then(|()| private_dir(&dir)) {
            to_stderr(&format!("no cache, each read goes to GitHub: {err}"));
            return Store::default();
        }
        Store {
            dirs: Some((top, dir)),
            ..Store::default()
        }
    }

    /// The text of a file. A file that is not there or is broken gives
    /// `None`: the caller reads GitHub again and writes a new one.
    pub fn get(&self, name: &str) -> Option<String> {
        let (_, dir) = self.dirs.as_ref()?;
        let file = std::fs::File::open(dir.join(name)).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 200).read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let (head, body) = text.split_once('\n')?;
        let sum = head.strip_prefix(MAGIC)?.strip_prefix(' ')?;
        (sum == sha256(body)).then(|| body.to_string())
    }

    /// Write a file. A failed write is no error of the digest: one line on
    /// stderr says that the cache does not work.
    pub fn put(&self, name: &str, text: &str) {
        let Some((_, dir)) = &self.dirs else {
            return;
        };
        if text.len() as u64 > MAX_FILE {
            return;
        }
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let temp = dir.join(format!("{TEMP}{}-{nanos}-{unique}", std::process::id()));
        let written = (|| -> std::io::Result<()> {
            let mut file = open_new_private(&temp)?;
            file.write_all(format!("{MAGIC} {}\n", sha256(text)).as_bytes())?;
            file.write_all(text.as_bytes())?;
            // Close it before the rename: Windows does not rename an open file.
            drop(file);
            std::fs::rename(&temp, dir.join(name))
        })();
        match written {
            Ok(()) => self.wrote.store(true, Ordering::Relaxed),
            Err(err) => {
                let _ = std::fs::remove_file(&temp);
                if !self.failed.swap(true, Ordering::Relaxed) {
                    to_stderr(&format!("cannot write the cache: {err}"));
                }
            }
        }
    }

    /// Remove old files, then the oldest until the size limit holds, for
    /// all repositories. At most one time in an hour, after a write.
    pub fn prune(&self) {
        let Some((top, _)) = &self.dirs else {
            return;
        };
        let marker = top.join(PRUNED);
        let recent = age(&marker).is_some_and(|age| age < PRUNE_EVERY);
        if recent || !self.wrote.load(Ordering::Relaxed) {
            return;
        }
        // `age` reads the time of the file, so a new file replaces it.
        let _ = std::fs::remove_file(&marker);
        if open_new_private(&marker).is_err() {
            return;
        }
        prune_to(top, MAX_TOTAL);
    }
}

/// The time since the last write of a file. A time in the future is 0.
fn age(path: &Path) -> Option<Duration> {
    let time = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(time).unwrap_or_default())
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
}

/// A file that a different agent removed at the same time is no error.
fn prune_to(top: &Path, max_total: u64) {
    let mut files: Vec<(Duration, u64, PathBuf)> = Vec::new();
    for path in entries(top).flat_map(|dir| entries(&dir)) {
        let (Some(age), Ok(meta)) = (age(&path), std::fs::symlink_metadata(&path)) else {
            continue;
        };
        let temp = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(TEMP));
        if age > MAX_AGE || (temp && age > TEMP_AGE) {
            let _ = std::fs::remove_file(&path);
        } else if meta.is_file() {
            files.push((age, meta.len(), path));
        }
    }
    files.sort();
    let mut total = 0;
    for (_, size, path) in files {
        total += size;
        if total > max_total {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
#[path = "digest_cache_tests.rs"]
mod tests;
