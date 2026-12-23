//! The start of the pseudo-terminal of `coor wrap` (NeoTech/agent-swarm#446, #546): its size, its two ends and the call after the program started; uses the portable-pty crate (pty(7)).

use std::io::{Read, Write};

use portable_pty::{MasterPty, PtySize};

use crate::error::CoorError;

pub(super) type OnSpawn<'a> = Box<dyn FnOnce() + 'a>;
pub(super) type Ends = (Box<dyn Read + Send>, Box<dyn Write + Send>);

pub(super) const DEFAULT_SIZE: (u16, u16) = (80, 24);

pub(super) fn pty_error(what: &str, err: impl std::fmt::Display) -> CoorError {
    CoorError::Io(format!("cannot {what}: {err}"))
}

pub(super) fn pty_size((cols, rows): (u16, u16)) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The two ends of the terminal of a program that started. `on_spawn` is
/// called last: a failure here is a failed start too (#546).
pub(super) fn attach(master: &dyn MasterPty, on_spawn: Option<OnSpawn>) -> Result<Ends, CoorError> {
    let reader = master
        .try_clone_reader()
        .map_err(|err| pty_error("read the pseudo-terminal", err))?;
    let writer = master
        .take_writer()
        .map_err(|err| pty_error("write the pseudo-terminal", err))?;
    if let Some(started) = on_spawn {
        started();
    }
    Ok((reader, writer))
}

#[cfg(all(test, unix))]
#[path = "pty_attach_tests.rs"]
mod attach_tests;
