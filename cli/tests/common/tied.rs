//! A child of a test ends when the test ends (NeoTech/agent-swarm#664): a guard that kills it on drop, and on Linux the parent-death signal of prctl(2), which also covers a test process that is killed.

use std::ops::{Deref, DerefMut};
use std::process::{Child, Command, Output};

/// Tie each process that `command` starts to the thread that starts it. When
/// that thread ends (the test ended, it panicked, or the test process was
/// killed), the system kills the child. The signal is SIGKILL: a loop of
/// `coor agent run` only stores a SIGTERM, and a blocked read does not see it.
/// The watchdog of the loop then ends its session.
#[cfg(target_os = "linux")]
pub fn tie(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    let test = std::process::id();
    // SAFETY: the closure runs between fork and exec. It makes only system
    // calls, and it allocates nothing.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // The test process ended before the call: no signal comes.
            if libc::getppid() as u32 != test {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
}

/// The other systems have no such signal: there only [`Started`] ends a child.
#[cfg(not(target_os = "linux"))]
pub fn tie(_command: &mut Command) {}

/// A started process that ends with this value, also when a test panics.
pub struct Started(Option<Child>);

impl From<Child> for Started {
    fn from(child: Child) -> Started {
        Started(Some(child))
    }
}

impl Started {
    pub fn wait_with_output(mut self) -> std::io::Result<Output> {
        self.0.take().unwrap().wait_with_output()
    }
}

impl Deref for Started {
    type Target = Child;
    fn deref(&self) -> &Child {
        self.0.as_ref().unwrap()
    }
}

impl DerefMut for Started {
    fn deref_mut(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            // An error says that the process ended before.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
