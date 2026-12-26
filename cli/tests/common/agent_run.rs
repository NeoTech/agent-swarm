//! The fixture of the `coor agent run` tests (NeoTech/agent-swarm#330): an agent made by `coor agent init`, and a fake program for each tool on PATH that records its call and answers as the tool does.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use coor::agent::env_file::AgentEnv;

use super::agent::Fixture;
use super::run;
use super::tied::Started;

/// One fake program for the four tools. FAKE_MODE: ok, fail, stopped (codex:
/// a RESULT: STOPPED line at once, #682), hang, background. It records the name of each variable, but the value only of
/// the variables that a test reads: the shell of the developer can hold a
/// token. A pid file appears complete or not at all: `pid` writes a temp
/// name and renames it (#341).
const FAKE: &str = r#"#!/bin/sh
pid() { echo "$1" > "$FAKE_DIR/.$2.tmp" && mv "$FAKE_DIR/.$2.tmp" "$FAKE_DIR/$2"; }
tool=$(basename "$0")
call="$FAKE_DIR/call.$tool.$$"
stdin=$(wc -c | tr -d " ")
{ echo "tool=$tool"; echo "cwd=$(pwd)"; echo "stdin=$stdin"
  for a in "$@"; do printf 'arg=%s\n' "$a"; done
  awk 'BEGIN { for (k in ENVIRON) { v = "<hidden>"
    if (k ~ /^(COOR_HOME|COOR_SESSION_HOME|CARGO_HOME|CODEX_HOME|CLAUDE_CONFIG_DIR|ANTHROPIC_BASE_URL)$/) v = ENVIRON[k]
    print "env=" k "=" v } }' | sort; } > "$call"
if [ -n "$FAKE_COOR" ]; then
  "$FAKE_COOR" token list > /dev/null 2> "$FAKE_DIR/guard.token.$$"; echo "guard.token=$?" >> "$call"
  "$FAKE_COOR" skill show > /dev/null 2>&1; echo "guard.skill=$?" >> "$call"
fi
out=""; resume=""
while [ $# -gt 0 ]; do
  case "$1" in -o) out="$2" ;; --conversation) resume=1 ;; esac
  shift
done
case "${FAKE_MODE:-ok}" in
  fail) echo "fake $tool: the login expired" >&2; exit 1 ;;
  stopped) echo "RESULT: STOPPED sandbox" > "$out"; exit 0 ;;
  hang) sleep 300 & pid $! grandchild; pid $$ child; wait; exit 0 ;;
  background) sleep 300 > /dev/null 2>&1 & pid $! grandchild ;;
esac
case "$tool" in
  codex) printf 'work\nRESULT: DONE fake codex\n' > "$out"; echo '{"type":"done"}' ;;
  agy) if [ -n "$resume" ]; then echo '{"conversation_id":"c-1","response":"RESULT: DONE fake agy"}'
       else echo '{"conversation_id":"c-1","response":"half done"}'; fi ;;
  *) echo "work"; echo "RESULT: DONE fake $tool" ;;
esac
"#;

/// The fake GitHub CLI (#623): it records each call, answers the login
/// `bot`, the comments of `gh.thread` (JSON lines; `gh.thread.9` for thread
/// 9), a post, and one head for each PR. The loop gets it in COOR_GH, so no test reaches a real `gh`. With
/// the file `gh.slow` each call after the login takes 5 seconds; with the file
/// `gh.down` each call fails.
const FAKE_GH: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_DIR/gh.calls"
[ -f "$FAKE_DIR/gh.down" ] && exit 1
case "$*" in
  "api user"*) echo bot; exit 0 ;;
esac
[ -f "$FAKE_DIR/gh.slow" ] && sleep 5
case "$*" in
  *POST*) printf '%s\n' "$*" >> "$FAKE_DIR/gh.posts"; echo url ;;
  *"/pulls/"*) echo 89abcdef0123456789abcdef0123456789abcdef ;;
  *"/issues/9/comments"*) cat "$FAKE_DIR/gh.thread.9" 2>/dev/null ;;
  *"/comments"*) cat "$FAKE_DIR/gh.thread" 2>/dev/null ;;
  *) exit 1 ;;
esac
"#;

pub struct Agent {
    pub f: Fixture,
    pub bin: PathBuf,
    pub fake: PathBuf,
}

impl Agent {
    /// An agent of `tool` with short sleeps and no preflight, and `extra` in agent.env.
    pub fn new(tool: &str, extra: &[(&str, &str)]) -> Agent {
        // A codex session writes the temporary folder, so the loop refuses a
        // codex agent in it.
        let f = match tool {
            "codex" => Fixture::in_folder(Path::new(env!("CARGO_TARGET_TMPDIR"))),
            _ => Fixture::new(),
        };
        let first = f.first();
        assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
        let real = std::fs::canonicalize(&f.real).unwrap();
        for dir in [".codex", ".claude", ".grok", ".gemini"] {
            std::fs::create_dir_all(real.join(dir)).unwrap();
        }
        std::fs::write(real.join(".codex/auth.json"), "{}").unwrap();
        let config = match tool {
            "codex" => ".codex",
            "claude" => ".claude",
            "grok" => ".grok",
            _ => ".gemini",
        };
        let config = real.join(config).display().to_string();
        let mut set = vec![
            ("TOOL", tool),
            ("TOOL_CONFIG_DIR", config.as_str()),
            ("PREFLIGHT", "off"),
            ("SLEEP_S", "1"),
            ("IDLE_SLEEP_S", "1"),
        ];
        set.extend_from_slice(extra);
        let agent = Agent {
            bin: f.tmp.join("bin"),
            fake: f.tmp.join("fake"),
            f,
        };
        agent.set_env(&set);
        std::fs::create_dir_all(&agent.bin).unwrap();
        std::fs::create_dir_all(&agent.fake).unwrap();
        for (name, text) in [
            ("claude", FAKE),
            ("codex", FAKE),
            ("grok", FAKE),
            ("agy", FAKE),
            ("fake-gh", FAKE_GH),
        ] {
            let path = agent.bin.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        agent
    }

    /// An agent of `tool` with the preflight on and no host limits: the load,
    /// the disk and the memory of the computer do not change the result (#654).
    pub fn with_preflight(tool: &str) -> Agent {
        let agent = Agent::new(tool, &[("PREFLIGHT", "on")]);
        agent.add_config(
            "\n[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n",
        );
        agent
    }

    /// Add `text` at the end of the `config.toml` of the agent.
    pub fn add_config(&self, text: &str) {
        let config = self.root().join("coor/config.toml");
        let mut all = std::fs::read_to_string(&config).unwrap();
        all.push_str(text);
        std::fs::write(&config, all).unwrap();
    }

    pub fn root(&self) -> PathBuf {
        self.f.root()
    }

    pub fn set_env(&self, set: &[(&str, &str)]) {
        let path = self.root().join("agent.env");
        let mut env = AgentEnv::read(&path).unwrap().unwrap();
        for (key, value) in set {
            env.set(key, value);
        }
        std::fs::write(&path, env.render().unwrap()).unwrap();
    }

    /// `coor agent run bot <args>` with the fake tools first on PATH. The
    /// COOR_HOME of the shell is the user folder: the loop must ignore it.
    pub fn command(&self, args: &[&str], mode: &str) -> Command {
        let mut command = run::coor_command(&self.f.source, &["agent", "run", "bot"]);
        command
            .args(args)
            .env("HOME", &self.f.link)
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("FAKE_DIR", &self.fake)
            .env("FAKE_MODE", mode)
            .env("XAI_API_KEY", "fake-key-not-for-grok")
            .env("COOR_CHANNEL", "Other/Channel")
            .env("COOR_GH", self.bin.join("fake-gh"))
            .env_remove("CLAUDECODE")
            .env_remove("CODEX_SANDBOX")
            .env_remove("CODEX_THREAD_ID");
        command
    }

    pub fn run(&self, args: &[&str], mode: &str) -> run::Run {
        run::finish(self.command(args, mode).spawn().unwrap())
    }

    /// A started loop. It ends with the value: a failed test leaves no loop.
    pub fn spawn(&self, args: &[&str], mode: &str) -> Started {
        self.command(args, mode).spawn().unwrap().into()
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.root().join("loop.log")).unwrap_or_default()
    }

    /// Wait up to `seconds` for a text in the loop log.
    pub fn wait_log(&self, text: &str, seconds: u64) {
        let end = Instant::now() + Duration::from_secs(seconds);
        while !self.log().contains(text) {
            assert!(
                Instant::now() < end,
                "no '{text}' in the log:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Wait up to 10 s until a hanging session wrote both pid files and
    /// both processes run; answer the tool pid and the pid of the process
    /// that the tool started. The fake tool writes `grandchild` before
    /// `child`, so the first file alone does not say that the session is
    /// ready (#341).
    pub fn session_pids(&self) -> (String, String) {
        let (child, grandchild) = (self.fake.join("child"), self.fake.join("grandchild"));
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let (tool, sleeper) = (pid_in(&child), pid_in(&grandchild));
            if let (Some(tool), Some(sleeper)) = (&tool, &sleeper) {
                if alive(tool) && alive(sleeper) {
                    return (tool.clone(), sleeper.clone());
                }
            }
            assert!(
                Instant::now() < end,
                "the session did not start: child {tool:?}, grandchild {sleeper:?}\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The recorded calls of the fake tools, in no order.
    pub fn calls(&self) -> Vec<String> {
        let mut calls: Vec<String> = std::fs::read_dir(&self.fake)
            .unwrap()
            .filter_map(|e| {
                let path = e.unwrap().path();
                let name = path.file_name()?.to_str()?.to_string();
                name.starts_with("call.")
                    .then(|| std::fs::read_to_string(&path).unwrap())
            })
            .collect();
        calls.sort();
        calls
    }

    pub fn sessions(&self) -> Vec<String> {
        std::fs::read_to_string(self.root().join("runs/sessions.tsv"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// No file that the loop or a session wrote, and no output, holds the token.
    pub fn assert_no_token(&self, outputs: &[&str]) {
        let token = self.f.broker.token();
        for text in outputs {
            assert!(!text.contains(token), "the token is in the output");
        }
        let root = self.root();
        let mut files = vec![
            root.join("loop.log"),
            root.join("holds.json"),
            root.join("STOP"),
        ];
        for dir in [root.join("runs"), root.join("inbox.d"), self.fake.clone()] {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                files.extend(entries.map(|e| e.unwrap().path()));
            }
        }
        for file in files {
            if let Ok(text) = std::fs::read_to_string(&file) {
                assert!(!text.contains(token), "the token is in {}", file.display());
            }
        }
    }
}

/// Send SIGTERM to a process.
pub fn term(child: &Child) {
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Send SIGTERM to a process of a session. When the tool process ends, the
/// loop ends the rest of the session, so the process can be gone before the
/// signal is sent. That is no failure. A signal that a live process did not
/// get is one (#595).
pub fn term_session_pid(pid: &str) {
    let sent = Command::new("kill")
        .args(["-TERM", pid.trim()])
        .output()
        .unwrap();
    assert!(
        sent.status.success() || !alive(pid),
        "process {pid} runs and did not get the signal: {}",
        String::from_utf8_lossy(&sent.stderr)
    );
}

/// Send a signal (`KILL`, `HUP`) to a process.
pub fn signal(child: &Child, name: &str) {
    let status = Command::new("kill")
        .args(["-s", name, &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// True while a process with this id runs.
pub fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// The pid in a pid file of the fake tool, or None while the file is
/// missing or does not hold one complete line of digits.
fn pid_in(path: &Path) -> Option<String> {
    let text = read(path);
    let pid = text.strip_suffix('\n')?;
    (!pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit())).then(|| pid.to_string())
}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}
