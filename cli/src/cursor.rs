//! The monitor cursor: the last processed sequence number in ~/.coor/, with one advisory lock for each cursor; rule from docs/protocol.md ("Sequence numbers, replay and the cursor"), lock from the Rust standard library (`std::fs::File::try_lock`).

use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::channel::Channel;
use crate::error::CoorError;
use crate::message::MAX_SEQ;

/// The cursor of one channel. The file holds one decimal number.
#[derive(Debug)]
pub struct Cursor {
    path: PathBuf,
    seq: Option<u64>,
    /// The open lock file. The lock ends when this value drops, and the
    /// operating system releases it when the process ends, also after a crash.
    _lock: Lock,
}

/// The lock file with its lock. A drop releases the lock before it closes the
/// file. A close alone does not release it while a copy of the descriptor is
/// open: a process that another thread starts holds such a copy until its
/// exec (NeoTech/agent-swarm#171). The outbox and the Cloudflare store use
/// this type too (NeoTech/agent-swarm#193).
#[derive(Debug)]
pub(crate) struct Lock {
    pub(crate) file: File,
}

impl Drop for Lock {
    fn drop(&mut self) {
        // An unlock that fails changes nothing: the close below still ends
        // the lock when no copy of the descriptor is open.
        let _ = self.file.unlock();
    }
}

/// The file name of the cursor: `cursor-<owner>.<repo>` in lower case. An
/// owner name has no `.`, so two channels never share a file.
pub fn file_name(channel: &Channel) -> String {
    format!("cursor-{}", channel.key().replacen('/', ".", 1))
}

/// The file name of the cursor lock.
pub fn lock_file_name(channel: &Channel) -> String {
    format!("{}.lock", file_name(channel))
}

fn io_error(what: &str, path: &Path, err: &std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// Take the lock of the cursor. A second monitor with the same settings
/// folder and channel is refused: it would move the cursor past messages
/// that the first monitor did not print.
fn take_lock(home: &Path, channel: &Channel) -> Result<Lock, CoorError> {
    create_private_dir(home)?;
    let path = home.join(lock_file_name(channel));
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| io_error("open", &path, &err))?;
    match file.try_lock() {
        Ok(()) => Ok(Lock { file }),
        Err(TryLockError::WouldBlock) => Err(CoorError::Config(format!(
            "a different coor monitor uses the cursor of this channel in {}; stop it, or give this agent its own folder with --home",
            home.display()
        ))),
        // No lock means no protection. Refuse, do not continue without it.
        Err(TryLockError::Error(err)) => Err(io_error("lock", &path, &err)),
    }
}

impl Cursor {
    /// Lock and read the cursor of the channel. The lock comes first, so
    /// the number is the last one that a monitor before this one wrote. No
    /// file means no cursor yet. A file that is not a number is an error:
    /// the monitor must not guess where it was.
    pub fn open(home: &Path, channel: &Channel) -> Result<Cursor, CoorError> {
        let lock = take_lock(home, channel)?;
        let path = home.join(file_name(channel));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Cursor {
                    path,
                    seq: None,
                    _lock: lock,
                })
            }
            Err(err) => return Err(io_error("read", &path, &err)),
        };
        match text.trim().parse::<u64>() {
            Ok(seq) if seq <= MAX_SEQ => Ok(Cursor {
                path,
                seq: Some(seq),
                _lock: lock,
            }),
            _ => Err(CoorError::Config(format!(
                "{} does not hold a sequence number; delete it, or use --from <seq> to set the position",
                path.display()
            ))),
        }
    }

    /// The last sequence number that the monitor handled, if there is one.
    pub fn get(&self) -> Option<u64> {
        self.seq
    }

    /// The path of the cursor file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Move the cursor forward. A number that is not larger does nothing.
    pub fn advance(&mut self, seq: u64) -> Result<(), CoorError> {
        match self.seq {
            Some(current) if seq <= current => Ok(()),
            _ => self.set(seq),
        }
    }

    /// Write the cursor. The write goes to a temporary file that then
    /// replaces the cursor file, so a crash leaves the old or the new number.
    pub fn set(&mut self, seq: u64) -> Result<(), CoorError> {
        let mut tmp = self.path.clone().into_os_string();
        tmp.push(format!(".tmp{}", std::process::id()));
        let tmp = PathBuf::from(tmp);
        let written = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            writeln!(file, "{seq}")?;
            file.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        })();
        if let Err(err) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(io_error("write", &self.path, &err));
        }
        self.seq = Some(seq);
        Ok(())
    }
}

pub(crate) fn create_private_dir(dir: &Path) -> Result<(), CoorError> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .map_err(|err| io_error("make the folder", dir, &err))
}

/// A diagnostic for a settings folder that other users can open. `None`
/// when the mode is private, and on a system with no mode bits.
pub fn folder_warning(home: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(home).ok()?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Some(format!(
                "the folder {} has the mode {mode:04o}; other users can read or change it; run: chmod 700 {}",
                home.display(),
                home.display()
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    None
}

/// A recovery hint for an HTTP 413 `too_large` refusal: a stale cursor
/// file can ask for more than the broker sends (NeoTech/agent-swarm#243).
/// `None` for each other error. Each line of the hint is one note, so that
/// the 300-character limit of a note does not cut it.
pub fn too_large_hint(err: &CoorError, cursor: &Path) -> Option<String> {
    match err {
        CoorError::Refused { status: 413, .. } => Some(format!(
            "HTTP 413 too_large: this monitor stopped; the cursor file {} can be stale\n\
             if you move the cursor file aside (for example to <file>.old) and start coor monitor again, the messages after the old cursor are skipped; \
             read them first with coor inbox or coor monitor --once --from <seq>, or read the state on GitHub",
            cursor.display()
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coor-cursor-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn channel() -> Channel {
        Channel::parse("NeoTech/Camcraft").unwrap()
    }

    #[test]
    fn file_names_do_not_collide() {
        assert_eq!(file_name(&channel()), "cursor-neotech.camcraft");
        let a = Channel::parse("a-b/c").unwrap();
        let b = Channel::parse("a/b-c").unwrap();
        assert_ne!(file_name(&a), file_name(&b));
        let dotted = Channel::parse("a/b.c").unwrap();
        assert_eq!(file_name(&dotted), "cursor-a.b.c");
    }

    #[test]
    fn write_then_read_after_a_restart() {
        let home = temp_home("restart");
        let mut cursor = Cursor::open(&home, &channel()).unwrap();
        assert_eq!(cursor.get(), None);
        cursor.advance(7).unwrap();
        cursor.advance(3).unwrap();
        assert_eq!(cursor.get(), Some(7), "the cursor never goes back");
        drop(cursor);
        let again = Cursor::open(&home, &channel()).unwrap();
        assert_eq!(again.get(), Some(7));
        assert_eq!(std::fs::read_to_string(again.path()).unwrap(), "7\n");
        let mut again = again;
        again.set(2).unwrap();
        drop(again);
        assert_eq!(Cursor::open(&home, &channel()).unwrap().get(), Some(2));
        let leftovers: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn a_second_cursor_of_the_same_channel_is_refused_until_the_first_one_ends() {
        let home = temp_home("lock");
        let mut first = Cursor::open(&home, &channel()).unwrap();
        first.advance(11).unwrap();
        let err = Cursor::open(&home, &channel()).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(
            err.to_string().contains("a different coor monitor"),
            "{err}"
        );
        // A different channel has its own cursor and its own lock.
        let other = Channel::parse("other/repo").unwrap();
        assert!(Cursor::open(&home, &other).is_ok());
        drop(first);
        let again = Cursor::open(&home, &channel()).unwrap();
        assert_eq!(
            again.get(),
            Some(11),
            "the next monitor continues after the first one"
        );
    }

    // A process that another thread starts gets a copy of each open descriptor
    // until its exec closes them (O_CLOEXEC). The copy shares the lock with the
    // cursor. A clone of the descriptor makes the same copy without a race.
    #[cfg(unix)]
    #[test]
    fn a_copy_of_the_lock_descriptor_does_not_keep_the_lock_after_the_cursor_ends() {
        let home = temp_home("copy");
        let cursor = Cursor::open(&home, &channel()).unwrap();
        let copy = cursor._lock.file.try_clone().unwrap();
        drop(cursor);
        let again = Cursor::open(&home, &channel());
        drop(copy);
        assert!(again.is_ok(), "{:?}", again.err());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_other_users_can_open_gives_a_warning() {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("mode");
        drop(Cursor::open(&home, &channel()).unwrap());
        assert_eq!(
            folder_warning(&home),
            None,
            "coor makes the folder with 0700"
        );
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o755)).unwrap();
        let text = folder_warning(&home).unwrap();
        assert!(
            text.contains("0755") && text.contains("chmod 700"),
            "{text}"
        );
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let home = temp_home("damaged");
        std::fs::create_dir_all(&home).unwrap();
        for bad in ["", "abc", "-1", "1.5", "99999999999999999999999"] {
            std::fs::write(home.join(file_name(&channel())), bad).unwrap();
            let err = Cursor::open(&home, &channel()).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }
}
