//! The update step of `coor agent run` (NeoTech/agent-swarm#652): the loop is the listener of the UPDATE order of #274 (docs/protocol.md, section 4). It keeps the seq of an order, runs `coor update-order <seq>` when no session is in progress, and starts a new build of its executable with POSIX `exec` (on Windows through its parent process, #676), also when a different agent installed it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::CoorError;
use crate::update_order::{
    EXIT_NO_CHANGE, EXIT_REFUSED, EXIT_TRY_AGAIN, EXIT_UPDATED, UPDATE_COMMAND,
};

use super::run::{hidden_vars, Loop};
use super::{session, signals};

/// The file in the agent folder with the seq of an order that is not handled.
const PENDING_FILE: &str = "update-order.seq";
/// The longest run of `coor update-order`: it downloads and checks a release.
const LIMIT: Duration = Duration::from_secs(600);
/// The time before the next try of an order or of a version check that failed.
const RETRY: Duration = Duration::from_secs(60);

/// The device, inode, size and time of an executable file: an install changes it.
#[cfg(unix)]
type FileId = (u64, u64, u64, i64, i64);
/// The size, the time of the last write and the time of creation.
#[cfg(windows)]
type FileId = (u64, u64, u64);

/// The state of the update step.
pub struct Update {
    /// This executable, read at the start: after an install the path of the
    /// running program can name a deleted file.
    pub(super) exe: Option<PathBuf>,
    /// The file at `exe` that has the version of this process. `None` before
    /// the first check, so an install during the start is found too.
    checked: Option<FileId>,
    next_try: Option<Instant>,
    next_check: Option<Instant>,
    /// True when the loop must end and start the new build.
    pub restart: bool,
}

impl Default for Update {
    fn default() -> Update {
        Update {
            exe: std::env::current_exe().ok(),
            checked: None,
            next_try: None,
            next_check: None,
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

#[cfg(unix)]
fn file_id(exe: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(exe).ok()?;
    Some((m.dev(), m.ino(), m.size(), m.mtime(), m.mtime_nsec()))
}

#[cfg(windows)]
fn file_id(exe: &Path) -> Option<FileId> {
    use std::os::windows::fs::MetadataExt;
    let m = std::fs::metadata(exe).ok()?;
    Some((m.file_size(), m.last_write_time(), m.creation_time()))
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
    #[cfg(unix)]
    pub(super) fn start_new_build(&self) -> Result<u8, CoorError> {
        use std::os::unix::process::CommandExt;
        let Some(exe) = &self.exe else {
            return Err(CoorError::Io("cannot find this executable".into()));
        };
        let err = Command::new(exe).args(std::env::args_os().skip(1)).exec();
        Err(CoorError::Io(format!("cannot start the new build: {err}")))
    }

    /// Windows has no `exec`: the exit code asks the parent process
    /// (`parent_windows.rs`) for a start of the new build.
    #[cfg(windows)]
    pub(super) fn start_new_build(&self) -> Result<u8, CoorError> {
        Ok(super::parent::EXIT_NEW_BUILD)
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

    /// Handle a kept order, then look at the executable. The caller has no
    /// session in progress. True when the loop must end, because the
    /// executable is a different build now.
    pub(super) fn update_step(&mut self) -> bool {
        if !self.update.next_try.is_some_and(|at| Instant::now() < at) {
            self.handle_order();
        }
        // Also with no order: agents of one host can use one executable, and
        // the order of a different agent can install the build.
        self.find_new_build();
        self.update.restart
    }

    /// Wait with no session in progress: handle the monitor events and an
    /// update. A signal ends the wait. True as for [`Self::update_step`].
    pub(super) fn idle(&mut self, time: Duration) -> bool {
        let end = Instant::now() + time;
        while Instant::now() < end && !signals::requested() {
            self.pump();
            if self.update_step() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn handle_order(&mut self) {
        let path = self.update_file();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => return self.update_failed(&format!("cannot read its file: {err}")),
        };
        let text = String::from_utf8_lossy(&bytes);
        let Ok(seq) = text.trim().parse::<u64>() else {
            self.log.line("update order: the file has no seq; removed");
            return self.end_update(&path);
        };
        let code = match self.run_update(seq) {
            Ok(code) => code,
            Err(err) => return self.update_failed(&err.to_string()),
        };
        if signals::requested() {
            // The stop ended the command: the next start of the loop runs it.
            return;
        }
        let is = |known: u8| code == Some(i32::from(known));
        // No exit code: the time limit or a signal ended the command.
        if code.is_none() || is(EXIT_TRY_AGAIN) {
            return self.update_failed(&format!("exit {code:?}"));
        }
        if !(is(EXIT_UPDATED) || is(EXIT_NO_CHANGE) || is(EXIT_REFUSED)) {
            self.log.line(&format!(
                "update order (seq {seq}): exit {code:?}; a new try cannot repair this, so the order ends"
            ));
        }
        self.update.next_check = None;
        // A newer order can come in this time: keep it.
        if std::fs::read(&path).is_ok_and(|now| now == bytes) {
            self.end_update(&path);
        }
    }

    /// Ask the executable for its version when its file changed, and set
    /// `restart` when it is not the version of this process.
    fn find_new_build(&mut self) {
        if self.update.next_check.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let Some(exe) = self.update.exe.clone() else {
            return;
        };
        // No file: an install by hand can be in progress. The next pass looks again.
        let Some(id) = file_id(&exe) else {
            return;
        };
        if self.update.checked == Some(id) {
            return;
        }
        match version_of(&exe) {
            Some(version) if version != crate::VERSION => {
                self.log.line(&format!(
                    "update: coor is {version} now; the loop starts again"
                ));
                self.update.restart = true;
            }
            Some(_) => self.update.checked = Some(id),
            None => {
                self.log.line(&format!(
                    "update: {} gives no coor version; next check in {} s",
                    exe.display(),
                    RETRY.as_secs()
                ));
                self.update.next_check = Some(Instant::now() + RETRY);
            }
        }
    }

    /// Remove the order file. When that fails, the order must not run again
    /// in each pass of the loop.
    fn end_update(&mut self, path: &Path) {
        if let Err(err) = std::fs::remove_file(path) {
            self.update_failed(&format!("cannot remove {}: {err}", path.display()));
        }
    }

    /// Log an error and try again later. The rounds go on.
    fn update_failed(&mut self, why: &str) {
        self.log.line(&format!(
            "update order: {why}; next try in {} s",
            RETRY.as_secs()
        ));
        self.update.next_try = Some(Instant::now() + RETRY);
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
