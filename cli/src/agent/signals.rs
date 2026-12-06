//! SIGTERM and SIGINT for `coor agent run` (NeoTech/agent-swarm#330): a flag set by a handler of the C `signal()` function (POSIX.1-2017), and the kill of the process group of a session with the POSIX `kill` utility, so no new crate is needed.

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static STOP: AtomicBool = AtomicBool::new(false);

/// The numbers are the same on Linux and macOS (POSIX table of signals).
const SIGINT: std::os::raw::c_int = 2;
const SIGTERM: std::os::raw::c_int = 15;

extern "C" {
    fn signal(signum: std::os::raw::c_int, handler: extern "C" fn(std::os::raw::c_int)) -> usize;
}

/// The handler only stores a flag: that is safe in a signal handler.
extern "C" fn on_signal(_: std::os::raw::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// Catch SIGTERM and SIGINT. The loop reads [`requested`].
pub fn install() {
    // SAFETY: `signal` is the C library function with this signature on each
    // Unix target; the handler only writes an atomic flag.
    unsafe {
        signal(SIGTERM, on_signal);
        signal(SIGINT, on_signal);
    }
}

/// True after a SIGTERM or SIGINT.
pub fn requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

fn kill_group(pid: u32, signal: &str) {
    let _ = Command::new("kill")
        .args(["-s", signal, "--", &format!("-{pid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// End a session that runs in its own process group: SIGTERM to the group,
/// then SIGKILL after `grace`. Each process of the session ends.
pub fn end_group(child: &mut Child, grace: Duration) {
    let pid = child.id();
    kill_group(pid, "TERM");
    let end = Instant::now() + grace;
    while Instant::now() < end {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Also after the leader ended: a child of it can still run in the group.
    kill_group(pid, "KILL");
    let _ = child.kill();
    let _ = child.wait();
}

/// End the rest of a process group whose leader has ended: SIGTERM, then
/// SIGKILL after a short time. An empty group gets no signal (`kill` fails
/// without effect).
pub fn end_rest(pid: u32) {
    kill_group(pid, "TERM");
    std::thread::sleep(Duration::from_millis(300));
    kill_group(pid, "KILL");
}
