//! The state file and the lock of `coor update-order` (NeoTech/agent-swarm#274, #284): the last answered seq of one agent; rules in docs/protocol.md, section 4 ("The update order").

use std::path::{Path, PathBuf};

use crate::channel::Channel;
use crate::error::CoorError;

use super::log;

/// The file with the seq of the last answered order of one agent:
/// `update-order-<owner>.<repo>-<agent>`. Agents that share a home keep apart.
pub fn state_path(home: &Path, channel: &Channel, agent: &str) -> PathBuf {
    home.join(format!(
        "update-order-{}-{agent}",
        channel.key().replacen('/', ".", 1)
    ))
}

pub(super) fn read_handled(path: &Path) -> Result<u64, CoorError> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .trim()
            .parse()
            .map_err(|_| CoorError::Config(format!("{} does not hold a seq", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(err) => Err(CoorError::Io(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// A file next to `path` with `suffix` added to the full file name. Not
/// `with_extension`: the state file name has a dot (`<owner>.<repo>`), and
/// `with_extension` would cut the repo and the agent id from the name.
fn side_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The temporary file of `write_handled`: `<state file name>.tmp`.
pub(super) fn temp_path(state: &Path) -> PathBuf {
    side_path(state, ".tmp")
}

/// The held lock of one agent. The drop unlocks before the file closes (#284):
/// a child process that a different thread starts shares the open file until
/// its exec (close-on-exec), and the lock belongs to the open file, so a close
/// alone does not free it while that child exists. The unlock frees it.
#[derive(Debug)]
pub(super) struct UpdateLock(std::fs::File);

impl Drop for UpdateLock {
    fn drop(&mut self) {
        if let Err(err) = self.0.unlock() {
            log(&format!("cannot unlock the update-order lock: {err}"));
        }
    }
}

/// Take the advisory lock `<state file name>.lock` of one agent. A second
/// run at the same time is refused, so two runs cannot both install. The
/// operating system frees the lock when the process stops.
pub(super) fn take_lock(state: &Path) -> Result<UpdateLock, CoorError> {
    let path = side_path(state, ".lock");
    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| CoorError::Io(format!("cannot open {}: {err}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(UpdateLock(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(CoorError::Config(format!(
            "a different coor update-order run of this agent holds {}; try again when it stops",
            path.display()
        ))),
        // No lock means no protection. Refuse, do not continue without it.
        Err(std::fs::TryLockError::Error(err)) => Err(CoorError::Io(format!(
            "cannot lock {}: {err}",
            path.display()
        ))),
    }
}

/// Write the seq to a new file, then rename it over the old one, so a crash leaves no partial file.
/// The temporary file has the agent id in its name, so agents that share a home do not share it.
pub(super) fn write_handled(path: &Path, seq: u64) -> Result<(), CoorError> {
    let fail =
        |err: std::io::Error| CoorError::Io(format!("cannot write {}: {err}", path.display()));
    let temp = temp_path(path);
    std::fs::write(&temp, format!("{seq}\n")).map_err(fail)?;
    std::fs::rename(&temp, path).map_err(fail)
}
