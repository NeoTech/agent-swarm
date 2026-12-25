//! The count of the pending sends for `coor doctor` (NeoTech/agent-swarm#652); the file names and the retry window of docs/decisions/20-recovery.md, Rust std::fs.

use super::{io_error, now_ms, prefix, Outbox, Pending, OUTBOX_DIR};
use crate::install::secret_file::read_private;
use crate::{credentials::Token, error::CoorError, settings::Settings};

/// The pending sends of one settings folder.
#[derive(Default)]
struct Counts {
    /// The next flush sends them.
    waiting: usize,
    /// Of this queue, but too old, too new or not readable: no flush sends them.
    held: usize,
    /// Kept as `.refused`, in each queue.
    refused: usize,
    /// Of a different queue: an old token, a different channel or broker.
    other: usize,
}

/// Count the files. It takes no lock, changes nothing and calls no broker.
fn count(settings: &Settings, token: &Token) -> Result<Counts, CoorError> {
    let mut counts = Counts::default();
    let own = format!("{}-", prefix(settings, token)?);
    let now = now_ms()?;
    let files = match std::fs::read_dir(settings.home.join(OUTBOX_DIR)) {
        Ok(files) => files,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(counts),
        Err(err) => return Err(io_error(err)),
    };
    for file in files {
        let path = file.map_err(io_error)?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with(".refused") {
            counts.refused += 1;
        } else if !name.ends_with(".json") {
            continue;
        } else if !name.starts_with(&own) {
            counts.other += 1;
        } else {
            let text = match read_private(&path, &mut std::io::sink()) {
                // A flush sent it after the folder was read.
                Ok(None) => continue,
                Ok(Some(text)) => text,
                Err(_) => String::new(),
            };
            let sendable = serde_json::from_str::<Pending>(&text)
                .is_ok_and(|entry| Outbox::check_age(&entry, now).is_ok());
            if sendable {
                counts.waiting += 1;
            } else {
                counts.held += 1;
            }
        }
    }
    Ok(counts)
}

/// One line for `coor doctor`, or `None` when the outbox is empty. It holds no message text.
pub(crate) fn doctor_note(settings: &Settings, token: &Token) -> Result<Option<String>, CoorError> {
    let counts = count(settings, token)?;
    let are = |n: usize| if n == 1 { "is" } else { "are" };
    let was = |n: usize| if n == 1 { "was" } else { "were" };
    let wait = |n: usize| if n == 1 { "waits" } else { "wait" };
    let mut parts = Vec::new();
    if counts.waiting > 0 {
        let n = counts.waiting;
        parts.push(format!("{n} {} for a retry (coor send --flush)", wait(n)));
    }
    if counts.held > 0 {
        let n = counts.held;
        parts.push(format!("{n} {} outside the retry window", are(n)));
    }
    if counts.refused > 0 {
        let n = counts.refused;
        parts.push(format!("{n} {} refused", was(n)));
    }
    if counts.other > 0 {
        let n = counts.other;
        parts.push(format!(
            "{n} {} of a different token, channel or broker",
            are(n)
        ));
    }
    Ok((!parts.is_empty()).then(|| {
        format!(
            "pending sends in the outbox: {}. A flush sends only the ones that wait; check the others by hand (docs/runbook.md, 'Private export and restore')",
            parts.join(", ")
        )
    }))
}
