//! The first message position of an agent folder (NeoTech/agent-swarm#436): the newest message of the channel, or the position of an old coor folder (`--from-cursor`); cursor rule of docs/protocol.md (section 5).

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::credentials;
use crate::cursor::{self, Cursor};
use crate::error::CoorError;
use crate::http::Client;
use crate::settings::Settings;

use super::init::Report;
use super::layout;

/// The position of an old coor folder.
pub(super) struct Carried {
    dir: PathBuf,
    seq: u64,
    /// The lock of the old cursor. No old monitor can move the position while
    /// init copies it. `None` with `--check`, which writes no lock file.
    _lock: Option<Cursor>,
}

/// Read the position of the channel in the old coor folder `dir`. A bad
/// folder is refused here, before init writes anything.
pub(super) fn carried(dir: &str, settings: &Settings, check: bool) -> Result<Carried, CoorError> {
    let dir = layout::real_path(Path::new(dir))?;
    let bad = |why: &str| CoorError::Config(format!("--from-cursor {}: {why}", dir.display()));
    if dir == settings.home {
        return Err(bad("it is the coor folder of this agent"));
    }
    let missing = || {
        bad(&format!(
            "it has no message position of this channel (no file {})",
            cursor::file_name(&settings.channel)
        ))
    };
    // Read first: the lock would make its file in a folder that is not a coor folder.
    let seq = cursor::stored(&dir, &settings.channel)?.ok_or_else(missing)?;
    if check {
        return Ok(Carried {
            dir,
            seq,
            _lock: None,
        });
    }
    let lock = Cursor::open(&dir, &settings.channel).map_err(|err| match err {
        CoorError::Config(_) => bad("a coor monitor still uses this folder; stop it first"),
        other => other,
    })?;
    // The old monitor could move the position before the lock.
    let seq = lock.get().ok_or_else(missing)?;
    Ok(Carried {
        dir,
        seq,
        _lock: Some(lock),
    })
}

/// Set the position of a folder that has none. A folder with a position
/// keeps it: a second init must not repeat or skip messages.
pub(super) fn ensure(
    settings: &Settings,
    carried: Option<&Carried>,
    report: &mut Report,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let path = settings.home.join(cursor::file_name(&settings.channel));
    if let Some(now) = cursor::stored(&settings.home, &settings.channel)? {
        if let Some(old) = carried.filter(|old| old.seq != now) {
            // A failed diagnostic must not stop init.
            let _ = writeln!(
                diag,
                "coor agent init: --from-cursor is not used: the agent has the message position {now}, and {} has {}; to use it, stop the agent, delete {} and run init again",
                old.dir.display(),
                old.seq,
                path.display()
            );
        }
        return Ok(());
    }
    if report.check {
        report.change(format!("set the message position in {}", path.display()))?;
        return Ok(());
    }
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let page = Client::new(&settings.endpoint, &settings.channel, &token).replay(0, 1)?;
    let head = page.last_seq;
    let (seq, what) = match carried {
        Some(old) if old.seq > head => {
            return Err(CoorError::Config(format!(
                "--from-cursor {}: its message position {} is after the newest message {head} of this channel: the folder is of a different broker; run init again without --from-cursor",
                old.dir.display(),
                old.seq
            )))
        }
        Some(old) => (
            old.seq,
            format!(
                "set the message position to {}, from {}",
                old.seq,
                old.dir.display()
            ),
        ),
        None if page.inbox_after.is_some() => (
            head,
            format!("set the message position to {head}, the newest message; unread direct messages up to it stay in coor inbox"),
        ),
        None => (
            head,
            format!("set the message position to {head}, the newest message"),
        ),
    };
    if report.change(what)? {
        Cursor::open(&settings.home, &settings.channel)?.advance(seq)?;
    }
    Ok(())
}
