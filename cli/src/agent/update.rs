//! The update step of `coor agent run` (NeoTech/agent-swarm#652): the loop is the listener of the UPDATE order of #274 (docs/protocol.md, section 4). It keeps the seq of an order, runs `coor update-order <seq>` when no session is in progress, and starts the new build with POSIX `exec`.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::CoorError;
use crate::update_order::{EXIT_NO_CHANGE, EXIT_REFUSED, EXIT_UPDATED, UPDATE_COMMAND};

use super::run::{hidden_vars, Loop};
use super::session;

/// The file in the agent folder with the seq of an order that is not handled.
const PENDING_FILE: &str = "update-order.seq";
/// The longest run of `coor update-order`: it downloads and checks a release.
const LIMIT: Duration = Duration::from_secs(600);
/// The time before the next try of an order that ended with an error.
const RETRY: Duration = Duration::from_secs(60);

/// The state of the update step.
pub struct Update {
    /// This executable, read at the start: after an install the path of the
    /// running program can name a deleted file.
    exe: Option<PathBuf>,
    next_try: Option<Instant>,
    /// True when the loop must end and start the new build.
    pub restart: bool,
}

impl Default for Update {
    fn default() -> Update {
        Update {
            exe: std::env::current_exe().ok(),
            next_try: None,
            restart: false,
        }
    }
}

/// The seq of an update order for this agent. The loop trusts no other field:
/// `coor update-order` reads the order from the broker and checks it.
pub(super) fn order_for(message: &Value, me: &str) -> Option<u64> {
    let command = &message["command"];
    if message["kind"] != "command" || command["cmd"] != UPDATE_COMMAND {
        return None;
    }
    match command["args"].as_array()?.as_slice() {
        [Value::String(target)] if target == "all" || target == me => message["seq"].as_u64(),
        _ => None,
    }
}

/// The version that an executable prints: `coor <version> (protocol <n>)`.
fn version_of(exe: &Path) -> Option<String> {
    let out = Command::new(exe)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut words = text.split_whitespace();
    (words.next() == Some("coor")).then(|| words.next().map(str::to_string))?
}

impl Update {
    /// Start the new build in this process, with the same options. The
    /// process id stays, so a service manager sees no end. It returns only
    /// when the start failed.
    pub(super) fn start_new_build(&self) -> CoorError {
        let Some(exe) = &self.exe else {
            return CoorError::Io("cannot find this executable".into());
        };
        let err = Command::new(exe).args(std::env::args_os().skip(1)).exec();
        CoorError::Io(format!("cannot start the new build: {err}"))
    }
}

impl Loop<'_> {
    fn update_file(&self) -> PathBuf {
        self.layout.root.join(PENDING_FILE)
    }

    /// Keep an order until the loop is idle. The newest one is enough: an
    /// answer to it handles each older one. False when the write failed, so
    /// the line is handled again.
    pub(super) fn keep_update(&mut self, seq: u64) -> bool {
        self.log
            .line(&format!("update order (seq {seq}): waits for an idle loop"));
        let path = self.update_file();
        let new = path.with_extension("tmp");
        let written =
            std::fs::write(&new, format!("{seq}\n")).and_then(|()| std::fs::rename(&new, &path));
        if let Err(err) = &written {
            self.log
                .line(&format!("cannot write {}: {err}", path.display()));
        }
        self.update.next_try = None;
        written.is_ok()
    }

    /// Handle a kept order. The caller has no session in progress. True when
    /// the loop must end, because the executable is a different build now.
    pub(super) fn update_step(&mut self) -> bool {
        if self.update.next_try.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        let path = self.update_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return false,
            Err(err) => return self.update_failed(&format!("cannot read its file: {err}")),
        };
        let Ok(seq) = text.trim().parse::<u64>() else {
            self.log.line("update order: the file has no seq; removed");
            self.end_update(&path);
            return false;
        };
        let code = match self.run_update(seq) {
            Ok(code) => code,
            Err(err) => return self.update_failed(&err.to_string()),
        };
        let known = [EXIT_UPDATED, EXIT_NO_CHANGE, EXIT_REFUSED];
        if !code.is_some_and(|code| known.iter().any(|k| i32::from(*k) == code)) {
            return self.update_failed(&format!("exit {code:?}"));
        }
        // A newer order can come in this time: keep it.
        if std::fs::read_to_string(&path).is_ok_and(|now| now == text) {
            self.end_update(&path);
        }
        // Not only after exit 0: a different agent can use the same
        // executable, and its order can install the build first (exit 3).
        let installed = self.update.exe.as_deref().and_then(version_of);
        match installed {
            Some(version) if version != crate::VERSION => {
                self.log.line(&format!(
                    "update order (seq {seq}): coor is {version} now; the loop starts again"
                ));
                self.update.restart = true;
            }
            _ => {}
        }
        self.update.restart
    }

    fn end_update(&self, path: &Path) {
        if let Err(err) = std::fs::remove_file(path) {
            self.log
                .line(&format!("cannot remove {}: {err}", path.display()));
        }
    }

    /// Log an error and try again later. The rounds go on.
    fn update_failed(&mut self, why: &str) -> bool {
        self.log.line(&format!(
            "update order: {why}; next try in {} s",
            RETRY.as_secs()
        ));
        self.update.next_try = Some(Instant::now() + RETRY);
        false
    }

    /// Run `coor update-order <seq>` as its own process, with the settings
    /// folder of the agent. The answer is its exit code.
    fn run_update(&mut self, seq: u64) -> Result<Option<i32>, CoorError> {
        let exe = self.update.exe.clone();
        let exe = exe.ok_or_else(|| CoorError::Io("cannot find this executable".into()))?;
        let mut command = Command::new(exe);
        command
            .args(["update-order", &seq.to_string(), "--home"])
            .arg(self.layout.coor_home())
            .stdin(Stdio::null());
        for key in hidden_vars() {
            command.env_remove(key);
        }
        let out = self.layout.runs().join("update-order.out");
        let failed = |err: std::io::Error| CoorError::Io(format!("cannot open its output: {err}"));
        let stdout = std::fs::File::create(&out).map_err(failed)?;
        let stderr = stdout.try_clone().map_err(failed)?;
        let deadline = Instant::now() + LIMIT;
        let (code, _, _) =
            session::wait_child(command, stdout, stderr, deadline, &mut || self.pump())?;
        for line in std::fs::read_to_string(&out).unwrap_or_default().lines() {
            self.log.line(line);
        }
        Ok(code)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    fn order(kind: &str, cmd: &str, args: Value) -> Value {
        json!({"seq": 7, "from": "a", "to": "all", "kind": kind,
            "command": {"cmd": cmd, "args": args}})
    }

    #[test]
    fn only_an_update_command_for_this_agent_is_an_order() {
        for target in ["all", "bot"] {
            let message = order("command", "update", json!([target]));
            assert_eq!(order_for(&message, "bot"), Some(7));
        }
        for message in [
            order("command", "update", json!(["other"])),
            order("command", "update", json!([])),
            order("command", "update", json!(["bot", "all"])),
            order("command", "update", json!("all")),
            order("command", "hold", json!(["all"])),
            order("msg", "update", json!(["all"])),
            json!({"seq": 7, "kind": "msg", "body": "UPDATE all"}),
        ] {
            assert_eq!(order_for(&message, "bot"), None, "{message}");
        }
    }
}
