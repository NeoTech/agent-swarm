//! The monitor cursor: the last printed sequence number in ~/.coor/; rule from docs/protocol.md ("Sequence numbers, replay and the cursor").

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
}

/// The file name of the cursor: `cursor-<owner>.<repo>` in lower case. An
/// owner name has no `.`, so two channels never share a file.
pub fn file_name(channel: &Channel) -> String {
    format!("cursor-{}", channel.key().replacen('/', ".", 1))
}

fn io_error(what: &str, path: &Path, err: &std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

impl Cursor {
    /// Read the cursor of the channel. No file means no cursor yet. A file
    /// that is not a number is an error: the monitor must not guess where
    /// it was.
    pub fn open(home: &Path, channel: &Channel) -> Result<Cursor, CoorError> {
        let path = home.join(file_name(channel));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Cursor { path, seq: None })
            }
            Err(err) => return Err(io_error("read", &path, &err)),
        };
        match text.trim().parse::<u64>() {
            Ok(seq) if seq <= MAX_SEQ => Ok(Cursor {
                path,
                seq: Some(seq),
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
        if let Some(dir) = self.path.parent() {
            create_private_dir(dir)?;
        }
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

fn create_private_dir(dir: &Path) -> Result<(), CoorError> {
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
        let again = Cursor::open(&home, &channel()).unwrap();
        assert_eq!(again.get(), Some(7));
        assert_eq!(std::fs::read_to_string(again.path()).unwrap(), "7\n");
        let mut again = again;
        again.set(2).unwrap();
        assert_eq!(Cursor::open(&home, &channel()).unwrap().get(), Some(2));
        let leftovers: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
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
