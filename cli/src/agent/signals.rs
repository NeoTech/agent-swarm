//! SIGTERM, SIGINT and SIGHUP for `coor agent run` (NeoTech/agent-swarm#330): a flag set by a handler of the C `signal()` function (POSIX.1-2017), and the process group of a session, led by a POSIX `sh` watchdog that ends the group when the loop ends in any way (end of file on a pipe, POSIX `read`), and signalled with the POSIX `kill` utility, so no new crate is needed.

use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

use crate::error::CoorError;

/// The number of the signal that asked for the end; 0 for none.
static STOP: AtomicI32 = AtomicI32::new(0);

/// The numbers are the same on Linux and macOS (POSIX table of signals).
const SIGHUP: std::os::raw::c_int = 1;
const SIGINT: std::os::raw::c_int = 2;
const SIGTERM: std::os::raw::c_int = 15;

extern "C" {
    fn signal(signum: std::os::raw::c_int, handler: extern "C" fn(std::os::raw::c_int)) -> usize;
}

/// The handler only stores a number: that is safe in a signal handler.
extern "C" fn on_signal(signum: std::os::raw::c_int) {
    STOP.store(signum, Ordering::SeqCst);
}

/// Catch SIGTERM, SIGINT and SIGHUP (a closed terminal). The loop reads
/// [`requested`].
pub fn install() {
    // SAFETY: `signal` is the C library function with this signature on each
    // Unix target; the handler only writes an atomic number.
    unsafe {
        signal(SIGTERM, on_signal);
        signal(SIGINT, on_signal);
        signal(SIGHUP, on_signal);
    }
}

/// True after a SIGTERM, SIGINT or SIGHUP.
pub fn requested() -> bool {
    STOP.load(Ordering::SeqCst) != 0
}

/// The name of the signal that asked for the end.
pub fn name() -> &'static str {
    match STOP.load(Ordering::SeqCst) {
        SIGHUP => "SIGHUP",
        SIGINT => "SIGINT",
        _ => "SIGTERM",
    }
}

/// The watchdog. It leads the process group of the session and ignores
/// TERM, so the group keeps a member until the KILL. When its stdin closes
/// (the loop ended: an exit, a crash, SIGKILL), it ends the whole group.
/// `kill 0` signals the own process group (POSIX `kill`).
const WATCHDOG: &str = "trap '' HUP INT TERM; read line; kill -s TERM 0; sleep 2; kill -s KILL 0";

fn kill_group(pgid: u32, signal: &str) {
    let _ = Command::new("kill")
        .args(["-s", signal, "--", &format!("-{pgid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The process group of one session. The group id is the pid of the
/// watchdog. The loop does not reap the watchdog before the last signal, so
/// no other process can get this id while the loop signals the group.
pub struct Group {
    watchdog: Child,
    /// The write end of the watchdog pipe. Only the loop holds it (the pipe
    /// is close-on-exec), so it closes when the loop ends.
    pipe: Option<ChildStdin>,
}

impl Group {
    /// Start the watchdog in a new process group.
    pub fn start() -> Result<Group, CoorError> {
        use std::os::unix::process::CommandExt;
        let mut watchdog = Command::new("/bin/sh")
            .args(["-c", WATCHDOG])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|err| CoorError::Io(format!("cannot start the session watchdog: {err}")))?;
        let pipe = watchdog.stdin.take();
        Ok(Group { watchdog, pipe })
    }

    /// The process group id for `Command::process_group`.
    pub fn id(&self) -> u32 {
        self.watchdog.id()
    }

    /// Start `command` as a member of the group.
    pub fn spawn(&self, command: &mut Command) -> std::io::Result<Child> {
        use std::os::unix::process::CommandExt;
        let pgid = i32::try_from(self.id()).map_err(std::io::Error::other)?;
        command.process_group(pgid).spawn()
    }

    /// End a session whose leader still runs: SIGTERM to the group, then
    /// SIGKILL after `grace`. Each process of the session ends.
    pub fn end(mut self, child: &mut Child, grace: Duration) {
        kill_group(self.id(), "TERM");
        let end = Instant::now() + grace;
        while Instant::now() < end {
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        self.finish();
    }

    /// End the rest of the group after its session ended: a process that
    /// the session left in the background gets SIGTERM, then SIGKILL.
    pub fn end_rest(mut self) {
        kill_group(self.id(), "TERM");
        std::thread::sleep(Duration::from_millis(300));
        self.finish();
    }

    /// SIGKILL to the group (the watchdog is still a member, so the id is
    /// still ours), then reap the watchdog.
    fn finish(&mut self) {
        if self.pipe.is_none() {
            return;
        }
        kill_group(self.id(), "KILL");
        // Close the pipe only after the KILL: else the watchdog could end
        // the group itself and leave the id free too early.
        drop(self.pipe.take());
        let _ = self.watchdog.kill();
        let _ = self.watchdog.wait();
    }
}

impl Drop for Group {
    /// A group that was not ended (an error path) ends here.
    fn drop(&mut self) {
        self.finish();
    }
}
