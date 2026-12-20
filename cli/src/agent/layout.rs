//! The agent folder layout of NeoTech/agent-swarm#328 (`~/agents/<name>/`), shared by `coor agent init`, `run` and `service`; real paths from std::fs::canonicalize.

use std::path::{Component, Path, PathBuf};

use crate::channel::Channel;
use crate::error::CoorError;

/// The COOR_HOME of the agent (mode 700).
pub const COOR_DIR: &str = "coor";
/// New inbox messages for the next session (#330).
pub const INBOX_DIR: &str = "inbox.d";
/// The result file of each session (#330).
pub const RUNS_DIR: &str = "runs";
/// The settings of the agent loop.
pub const ENV_FILE: &str = "agent.env";
/// A file that pauses the loop (#330).
pub const STOP_FILE: &str = "STOP";
/// A second file that pauses the loop, for a tool that is not the operator,
/// for example a budget pacer (#537). Its first line says why.
pub const PAUSE_FILE: &str = "PAUSE";
/// The folder with the agent folders, under the home folder.
pub const AGENTS_DIR: &str = "agents";

/// The longest first line of the PAUSE file that the loop shows.
const MAX_PAUSE_LINE: usize = 200;
/// The most bytes of the PAUSE file that the loop reads.
const MAX_PAUSE_READ: u64 = 4096;
/// The text in place of a first line that holds a token.
const HIDDEN_LINE: &str = "(the first line holds a token: not shown)";

/// The names in the agent folder. A clone must not take one of them.
const RESERVED: [&str; 6] = [
    COOR_DIR, INBOX_DIR, RUNS_DIR, ENV_FILE, STOP_FILE, PAUSE_FILE,
];

/// The paths of one agent. Each path is a real path: no symbolic link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub name: String,
    pub root: PathBuf,
}

impl Layout {
    /// The layout of agent `name` in the folder `agents` (a real path).
    pub fn new(agents: &Path, name: &str) -> Result<Layout, CoorError> {
        check_name(name)?;
        Ok(Layout {
            name: name.to_string(),
            root: real_path(&agents.join(name))?,
        })
    }

    pub fn coor_home(&self) -> PathBuf {
        self.root.join(COOR_DIR)
    }

    pub fn inbox(&self) -> PathBuf {
        self.root.join(INBOX_DIR)
    }

    pub fn runs(&self) -> PathBuf {
        self.root.join(RUNS_DIR)
    }

    pub fn env_file(&self) -> PathBuf {
        self.root.join(ENV_FILE)
    }

    pub fn stop_file(&self) -> PathBuf {
        self.root.join(STOP_FILE)
    }

    pub fn pause_file(&self) -> PathBuf {
        self.root.join(PAUSE_FILE)
    }

    /// The pause reason of the files: the STOP file first, then the PAUSE
    /// file with its first line. `None` when neither exists.
    pub fn file_pause(&self) -> Option<String> {
        let stop = self.stop_file();
        if stop.exists() {
            return Some(format!("the STOP file {}", stop.display()));
        }
        let pause = self.pause_file();
        if !pause.exists() {
            return None;
        }
        let line = first_line(&String::from_utf8_lossy(&read_head(&pause)));
        // The line comes before the path: the status cuts a long text at its end.
        Some(if line.is_empty() {
            format!("the PAUSE file {}", pause.display())
        } else {
            format!("the PAUSE file: {line} ({})", pause.display())
        })
    }

    /// The clone of `owner/repo`: `<root>/<repo>`.
    pub fn clone_dir(&self, repo: &Channel) -> Result<PathBuf, CoorError> {
        let name = repo_name(repo);
        if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name)) {
            return Err(CoorError::Usage(format!(
                "the repository name {name} is a name of the agent folder; it cannot be the clone folder"
            )));
        }
        Ok(self.root.join(name))
    }
}

/// The first bytes of a regular file. Anything else (a FIFO, a folder, a
/// file that cannot be read) gives no bytes and still pauses: a FIFO must
/// not block the loop, and a large file is not read to its end.
fn read_head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    if !std::fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
        return Vec::new();
    }
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        // A failed read keeps the bytes read before it.
        let _ = file.take(MAX_PAUSE_READ).read_to_end(&mut head);
    }
    head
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

/// The part after the `/` of `owner/repo`.
pub fn repo_name(repo: &Channel) -> &str {
    repo.as_str()
        .split_once('/')
        .map_or(repo.as_str(), |(_, name)| name)
}

/// An agent name is an agent id of at most 44 characters (the `coor login
/// --agent` rule). It is also a safe folder name: no `/`, no `..` at the start.
pub fn check_name(name: &str) -> Result<(), CoorError> {
    if name.len() > 44 || name == "broker" || !crate::message::is_agent_id(name) {
        return Err(CoorError::Usage(
            "use an agent name of at most 44 characters: a-z, 0-9, '.', '_' and '-', first a letter or a digit".into(),
        ));
    }
    Ok(())
}

/// The folder with the agent folders: `--agents-dir`, else `<home>/agents`.
/// The home folder comes from HOME (USERPROFILE on Windows).
pub fn agents_dir(
    flag: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, CoorError> {
    if let Some(dir) = flag.filter(|d| !d.is_empty()) {
        return real_path(Path::new(dir));
    }
    real_path(&user_home(env)?.join(AGENTS_DIR))
}

/// The home folder of the user, as a real path.
pub fn user_home(env: &dyn Fn(&str) -> Option<String>) -> Result<PathBuf, CoorError> {
    let home = env("HOME")
        .filter(|d| !d.is_empty())
        .or_else(|| env("USERPROFILE").filter(|d| !d.is_empty()))
        .ok_or_else(|| {
            CoorError::Config("cannot find the home folder; set HOME or use --agents-dir".into())
        })?;
    real_path(Path::new(&home))
}

/// The real path of `path`, also when its end does not exist yet: the
/// longest part that exists is resolved, and the rest is added. Each
/// symbolic link in the existing part is resolved. A relative path starts
/// at the current folder. `..` after the existing part is refused.
pub fn real_path(path: &Path) -> Result<PathBuf, CoorError> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|err| CoorError::Io(format!("cannot read the current folder: {err}")))?
            .join(path)
    };
    let mut rest = Vec::new();
    let mut base = absolute.as_path();
    loop {
        match std::fs::canonicalize(base) {
            Ok(real) => {
                let mut real = real;
                for part in rest.iter().rev() {
                    real.push(part);
                }
                return Ok(real);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let Some(parent) = base.parent() else {
                    break;
                };
                match base.components().next_back() {
                    Some(Component::Normal(part)) => rest.push(part.to_os_string()),
                    Some(Component::CurDir) => {}
                    _ => {
                        return Err(CoorError::Config(format!(
                            "{}: use a path with no '..' in the part that does not exist",
                            path.display()
                        )))
                    }
                }
                base = parent;
            }
            Err(err) => {
                return Err(CoorError::Io(format!(
                    "cannot resolve {}: {err}",
                    base.display()
                )))
            }
        }
    }
    Err(CoorError::Io(format!("cannot resolve {}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coor-layout-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn a_path_that_does_not_exist_keeps_its_end_and_refuses_dot_dot() {
        let dir = temp("tail");
        assert_eq!(real_path(&dir.join("a/b")).unwrap(), dir.join("a/b"));
        // Windows removes `a\..` before the file system sees it, so the
        // answer there is `<dir>\b`. coor agent refuses Windows.
        #[cfg(unix)]
        assert!(real_path(&dir.join("a/../b")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_resolves_to_the_real_folder() {
        let dir = temp("link");
        std::fs::create_dir(dir.join("real")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        let link = dir.join("link").display().to_string();
        let env = |key: &str| (key == "HOME").then(|| link.clone());
        let agents = agents_dir(None, &env).unwrap();
        assert_eq!(agents, dir.join("real/agents"));
        let layout = Layout::new(&agents, "bot").unwrap();
        assert_eq!(layout.coor_home(), dir.join("real/agents/bot/coor"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_stop_file_comes_first_and_the_pause_file_shows_its_first_line() {
        let dir = temp("pause");
        let layout = Layout {
            name: "bot".into(),
            root: dir.clone(),
        };
        assert_eq!(layout.file_pause(), None);
        std::fs::write(layout.pause_file(), "").unwrap();
        assert_eq!(
            layout.file_pause().unwrap(),
            format!("the PAUSE file {}", layout.pause_file().display())
        );
        let long = "x".repeat(300);
        std::fs::write(
            layout.pause_file(),
            format!("  pacer: hour budget\tused \n{long}\n"),
        )
        .unwrap();
        assert_eq!(
            layout.file_pause().unwrap(),
            format!(
                "the PAUSE file: pacer: hour budget used ({})",
                layout.pause_file().display()
            )
        );
        std::fs::write(layout.pause_file(), &long).unwrap();
        let why = layout.file_pause().unwrap();
        assert!(
            why.starts_with(&format!("the PAUSE file: {} (", "x".repeat(200))),
            "{why}"
        );
        assert!(!why.contains(&"x".repeat(201)), "{why}");
        // A token across the cut at 200 characters is not shown, not even a part.
        let token = format!("coor1.{}.{}", "a".repeat(16), "b".repeat(43));
        std::fs::write(
            layout.pause_file(),
            format!("{} {token}\n", "x".repeat(180)),
        )
        .unwrap();
        let why = layout.file_pause().unwrap();
        assert!(
            why.starts_with(&format!("the PAUSE file: {HIDDEN_LINE} (")),
            "{why}"
        );
        assert!(!why.contains("coor1") && !why.contains("xxx"), "{why}");
        std::fs::write(layout.stop_file(), "by hand\n").unwrap();
        assert_eq!(
            layout.file_pause().unwrap(),
            format!("the STOP file {}", layout.stop_file().display())
        );
        std::fs::remove_file(layout.pause_file()).unwrap();
        assert!(layout.file_pause().unwrap().starts_with("the STOP file"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_or_a_folder_named_pause_pauses_and_is_not_read() {
        let dir = temp("fifo");
        let layout = Layout {
            name: "bot".into(),
            root: dir.clone(),
        };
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
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_and_clone_folders_are_checked() {
        let layout = Layout {
            name: "bot".into(),
            root: PathBuf::from("/x/bot"),
        };
        let repo = |name: &str| Channel::parse(name).unwrap();
        assert_eq!(
            layout.clone_dir(&repo("o/app")).unwrap(),
            PathBuf::from("/x/bot/app")
        );
        assert!(layout.clone_dir(&repo("o/coor")).is_err());
        assert!(layout.clone_dir(&repo("o/Runs")).is_err());
        assert!(layout.clone_dir(&repo("o/pause")).is_err());
        let long = "a".repeat(45);
        for bad in ["", "Bot", "a/b", "..", "broker", long.as_str()] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_name("bot-1.codex").is_ok());
    }
}
