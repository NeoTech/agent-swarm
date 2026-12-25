//! The lock that keeps one `coor agent run` loop for each agent (NeoTech/agent-swarm#330); `std::fs::File::try_lock` of the Rust standard library.

use std::fs::File;

use crate::error::CoorError;

use super::layout::Layout;

const LOCK_FILE: &str = "loop.lock";

/// One loop for each agent: an advisory lock in the agent folder. The file
/// closes at an exec, so the new build of an update takes the lock again.
pub(super) fn take(layout: &Layout) -> Result<File, CoorError> {
    let path = layout.root.join(LOCK_FILE);
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| CoorError::Io(format!("cannot open {}: {err}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(CoorError::Config(format!(
            "a different coor agent run holds {}: one loop for each agent",
            path.display()
        ))),
        Err(std::fs::TryLockError::Error(err)) => Err(CoorError::Io(format!(
            "cannot lock {}: {err}",
            path.display()
        ))),
    }
}
