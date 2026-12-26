//! The pause files of `coor agent run` (NeoTech/agent-swarm#330 STOP, #537 PAUSE): the pause reason with the first line of PAUSE, read safely (a bounded read of a regular file, no part of a token).

use std::path::Path;

use super::layout::Layout;

/// The longest first line of the PAUSE file that the loop shows.
const MAX_PAUSE_LINE: usize = 200;
/// The most bytes of the PAUSE file that the loop reads.
const MAX_PAUSE_READ: u64 = 4096;
/// The text in place of a first line that holds a token.
const HIDDEN_LINE: &str = "(the first line holds a token: not shown)";
/// The text in place of a first line longer than MAX_PAUSE_READ bytes.
const LONG_LINE: &str = "(the first line is longer than 4096 bytes: not shown)";

impl Layout {
    /// The pause reason of the files: the STOP file first, then the PAUSE
    /// file with its first line. `None` when neither exists.
    pub fn file_pause(&self) -> Option<String> {
        let stop = self.stop_file();
        if stop.exists() {
            return Some(format!("the STOP file {}", stop.display()));
        }
        let pause = self.pause_file();
        // Any entry named PAUSE pauses, also a symbolic link to nothing.
        if std::fs::symlink_metadata(&pause).is_err() {
            return None;
        }
        let line = pause_line(&read_head(&pause));
        // The line comes before the path: the status cuts a long text at its end.
        Some(if line.is_empty() {
            format!("the PAUSE file {}", pause.display())
        } else {
            format!("the PAUSE file: {line} ({})", pause.display())
        })
    }
}

/// The first bytes of a regular file. Anything else (a symbolic link, a
/// FIFO, a folder, a file that cannot be read) gives no bytes and still
/// pauses: a link could show the text of a different file, a FIFO must not
/// block the loop, and a large file is not read to its end.
fn read_head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // O_NOFOLLOW refuses a link; O_NONBLOCK keeps the open of a FIFO that
    // replaced the file from blocking. The check of the open file follows.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    // The flag opens a link itself, and the check of the open file then finds
    // that it is a link. A file system of Windows holds no FIFO.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let Ok(file) = options.open(path) else {
        return Vec::new();
    };
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Vec::new();
    }
    // One byte more than the limit tells a first line that does not end in it.
    read_whole(file.take(MAX_PAUSE_READ + 1))
}

/// All bytes of the reader, or none after a failed read: the bytes before
/// the failure can hold a part of a token that the token check cannot see.
fn read_whole(mut reader: impl std::io::Read) -> Vec<u8> {
    let mut head = Vec::new();
    match reader.read_to_end(&mut head) {
        Ok(_) => head,
        Err(_) => Vec::new(),
    }
}

/// The shown first line of the PAUSE file bytes. A first line that does not
/// end in MAX_PAUSE_READ bytes is not shown: its unread part could hold the
/// rest of a token, so the token check cannot see the whole line.
fn pause_line(head: &[u8]) -> String {
    let limit = usize::try_from(MAX_PAUSE_READ).unwrap_or(usize::MAX);
    if head.len() > limit && !head[..limit].contains(&b'\n') {
        return LONG_LINE.to_string();
    }
    first_line(&String::from_utf8_lossy(&head[..head.len().min(limit)]))
}

/// The first line of a text, trimmed, with a space for each control
/// character, and cut to MAX_PAUSE_LINE characters. A line with a token is
/// not shown: the check reads the whole line, before the cut, so that a cut
/// cannot hide a token.
fn first_line(text: &str) -> String {
    let line: String = text
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if crate::message::contains_token(&line) {
        return HIDDEN_LINE.to_string();
    }
    line.trim().chars().take(MAX_PAUSE_LINE).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Layout {
        let dir = std::env::temp_dir().join(format!("coor-pause-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Layout {
            name: "bot".into(),
            root: std::fs::canonicalize(dir).unwrap(),
        }
    }

    fn written(layout: &Layout, text: &str) -> String {
        std::fs::write(layout.pause_file(), text).unwrap();
        layout.file_pause().unwrap()
    }

    #[test]
    fn the_stop_file_comes_first_and_the_pause_file_shows_its_first_line() {
        let layout = temp("pause");
        let path = layout.pause_file().display().to_string();
        assert_eq!(layout.file_pause(), None);
        assert_eq!(written(&layout, ""), format!("the PAUSE file {path}"));
        let long = "x".repeat(300);
        assert_eq!(
            written(&layout, &format!("  pacer: hour budget\tused \n{long}\n")),
            format!("the PAUSE file: pacer: hour budget used ({path})")
        );
        let why = written(&layout, &long);
        assert!(
            why.starts_with(&format!("the PAUSE file: {} (", "x".repeat(200))),
            "{why}"
        );
        assert!(!why.contains(&"x".repeat(201)), "{why}");
        // A token across the cut at 200 characters is not shown, not even a part.
        let token = format!("coor1.{}.{}", "a".repeat(16), "b".repeat(43));
        let why = written(&layout, &format!("{} {token}\n", "x".repeat(180)));
        assert_eq!(why, format!("the PAUSE file: {HIDDEN_LINE} ({path})"));
        // A token across the read limit: the first line is not complete in
        // the read bytes, so no part of it is shown (round 2 of the review).
        let why = written(&layout, &format!("{}{token}\n", " ".repeat(4031)));
        assert_eq!(why, format!("the PAUSE file: {LONG_LINE} ({path})"));
        // A file of exactly the limit with no newline is whole: it is shown.
        let why = written(&layout, &"y".repeat(4096));
        assert!(why.starts_with("the PAUSE file: yyy"), "{why}");
        std::fs::write(layout.stop_file(), "by hand\n").unwrap();
        let stop = format!("the STOP file {}", layout.stop_file().display());
        assert_eq!(layout.file_pause().unwrap(), stop);
        std::fs::remove_file(layout.pause_file()).unwrap();
        assert_eq!(layout.file_pause().unwrap(), stop);
        std::fs::remove_dir_all(&layout.root).unwrap();
    }

    #[test]
    fn a_failed_read_gives_no_bytes() {
        use std::io::Read;
        struct Fails;
        impl Read for Fails {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("injected"))
            }
        }
        assert!(read_whole(b"coor1.part".chain(Fails)).is_empty());
        assert_eq!(read_whole(&b"whole"[..]), b"whole");
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_or_a_folder_named_pause_pauses_and_is_not_read() {
        let layout = temp("fifo");
        // A read of a FIFO with no writer would block the loop.
        let made = std::process::Command::new("mkfifo")
            .arg(layout.pause_file())
            .status()
            .unwrap();
        assert!(made.success());
        let plain = format!("the PAUSE file {}", layout.pause_file().display());
        assert_eq!(layout.file_pause().unwrap(), plain);
        std::fs::remove_file(layout.pause_file()).unwrap();
        std::fs::create_dir(layout.pause_file()).unwrap();
        assert_eq!(layout.file_pause().unwrap(), plain);
        std::fs::remove_dir_all(&layout.root).unwrap();
    }

    #[test]
    fn a_symbolic_link_named_pause_pauses_and_its_target_is_not_read() {
        let layout = temp("link");
        let target = layout.root.join("private");
        std::fs::write(&target, "private marker\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, layout.pause_file()).unwrap();
        // Windows permits a link only to an administrator or in developer mode.
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(&target, layout.pause_file()).is_err() {
            return;
        }
        let plain = format!("the PAUSE file {}", layout.pause_file().display());
        assert_eq!(layout.file_pause().unwrap(), plain);
        // A link to nothing also pauses.
        std::fs::remove_file(&target).unwrap();
        assert_eq!(layout.file_pause().unwrap(), plain);
        std::fs::remove_dir_all(&layout.root).unwrap();
    }
}
