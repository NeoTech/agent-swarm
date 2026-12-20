//! The raw mode of the terminal of the user during `coor wrap` (NeoTech/agent-swarm#446), with the crossterm terminal API.

use crate::error::CoorError;

/// The raw mode of the terminal of the user. A drop restores it, also
/// after an error.
pub(super) struct RawMode;

impl RawMode {
    pub(super) fn on() -> Result<RawMode, CoorError> {
        crossterm::terminal::enable_raw_mode().map_err(|err| {
            CoorError::Io(format!("cannot set the raw mode of the terminal: {err}"))
        })?;
        Ok(RawMode)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}
