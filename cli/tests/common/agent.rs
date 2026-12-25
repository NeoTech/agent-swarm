//! The fixture of the `coor agent init` tests (NeoTech/agent-swarm#329): a HOME behind a symbolic link, the settings of the user, and local bare git repositories.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{run, unique, Broker};

pub struct Fixture {
    pub broker: Broker,
    pub tmp: PathBuf,
    /// HOME: a symbolic link to `real`.
    pub link: PathBuf,
    pub real: PathBuf,
    /// The settings of the user (coor join).
    pub source: PathBuf,
    pub git_base: String,
}

impl Fixture {
    pub fn new() -> Fixture {
        Fixture::in_folder(&std::env::temp_dir())
    }

    /// The fixture in a new folder of `parent`.
    pub fn in_folder(parent: &Path) -> Fixture {
        let broker = Broker::start();
        let tmp = parent.join(format!("coor-agent-{}", unique()));
        let real = tmp.join("real-home");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.join("link-home");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let bare = tmp.join("git/NeoTech/Camcraft.git");
        std::fs::create_dir_all(&bare).unwrap();
        let made = Command::new("git")
            .args(["init", "--quiet", "--bare"])
            .arg(&bare)
            .status()
            .unwrap();
        assert!(made.success());
        let source = broker.home("me");
        let git_base = format!("file://{}", tmp.join("git").display());
        Fixture {
            broker,
            tmp,
            link,
            real,
            source,
            git_base,
        }
    }

    pub fn init(&self, args: &[&str], stdin: Option<&[u8]>) -> run::Run {
        self.init_env(args, stdin, &[])
    }

    /// [`Fixture::init`] with more variables for the process.
    pub fn init_env(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        envs: &[(&str, &std::ffi::OsStr)],
    ) -> run::Run {
        let mut command = run::coor_command(&self.source, &["agent", "init"]);
        command
            .args(args)
            .env("HOME", &self.link)
            .env("HOSTNAME", "Test-Host")
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_SANDBOX")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("CLAUDECODE");
        for (key, value) in envs {
            command.env(key, value);
        }
        if stdin.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().unwrap();
        if let Some(text) = stdin {
            run::feed_stdin(&mut child, text);
        }
        run::finish(child)
    }

    pub fn first(&self) -> run::Run {
        let token = format!("{}\n", self.broker.token());
        let base = self.git_base.clone();
        self.init(
            &[
                "bot",
                "--tool",
                "codex",
                "--token-stdin",
                "--git-base",
                &base,
            ],
            Some(token.as_bytes()),
        )
    }

    /// The real path of the agent folder.
    pub fn root(&self) -> PathBuf {
        std::fs::canonicalize(&self.real)
            .unwrap()
            .join("agents/bot")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
        let _ = std::fs::remove_dir_all(&self.source);
    }
}

pub fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Each path under `root` (not the clone's .git) with its mode and content.
pub fn snapshot(root: &Path) -> Vec<(PathBuf, u32, Vec<u8>)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let bytes = if meta.is_file() {
                std::fs::read(&path).unwrap()
            } else {
                Vec::new()
            };
            found.push((path.clone(), meta.permissions().mode(), bytes));
            if meta.is_dir() && !path.ends_with(".git") {
                stack.push(path);
            }
        }
    }
    found.sort();
    found
}
