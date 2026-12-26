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

/// The path without the `\\?\` start that `canonicalize` gives on Windows:
/// git, cmd and the tools do not read that form (#676). On Unix the path stays.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    if !cfg!(windows) {
        return path;
    }
    let short = path.to_str().and_then(short_form);
    short.map_or(path, PathBuf::from)
}

/// The usual form of a `\\?\C:\...` or `\\?\UNC\server\...` path.
fn short_form(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    let bytes = rest.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == br":\";
    drive.then(|| rest.to_string())
}

/// The text of a path for agent.env, wrap.env and a command line. On Windows
/// it has `/` in place of `\`, because agent.env holds no backslash and
/// Windows reads the two.
pub(crate) fn path_text(path: &Path) -> Result<String, CoorError> {
    let text = path
        .to_str()
        .ok_or_else(|| CoorError::Config(format!("{} is not a UTF-8 path", path.display())))?;
    Ok(if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_string()
    })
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
                let mut real = plain(real);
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
        plain(std::fs::canonicalize(dir).unwrap())
    }

    #[test]
    fn a_verbatim_path_of_windows_gets_its_usual_form() {
        for (path, short) in [
            (r"\\?\C:\Users\a b", Some(r"C:\Users\a b")),
            (r"\\?\UNC\host\share\x", Some(r"\\host\share\x")),
            (r"\\?\Volume{1}\x", None),
            (r"C:\Users", None),
            ("/home/a", None),
        ] {
            assert_eq!(short_form(path).as_deref(), short, "{path}");
        }
        let text = path_text(&Path::new("a").join("b")).unwrap();
        assert_eq!(text, "a/b");
    }

    #[test]
    fn a_path_that_does_not_exist_keeps_its_end_and_refuses_dot_dot() {
        let dir = temp("tail");
        assert_eq!(real_path(&dir.join("a/b")).unwrap(), dir.join("a/b"));
        // Windows removes `a\..` before the file system sees it, so the
        // answer there is `<dir>\b`, the same place.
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
