//! The stdout text of one monitor message, with the `--jq` filter of #393 (the output rules of `gh --jq`); the line form is from NeoTech/agent-swarm#3.

use serde_json::Value;

use super::Session;
use crate::error::CoorError;
use crate::message::Envelope;

impl Session<'_> {
    /// Print one message that this reader wants. With `--jq` the results of the expression
    /// replace the line. An expression that fails on a message ends the monitor before the
    /// cursor moves, so no message is lost; the same error comes again after a restart.
    /// `Ok(false)` means: the expression gave no result, so nothing printed (`--once` goes on).
    pub(super) fn print(&mut self, value: &Value, envelope: Envelope) -> Result<bool, CoorError> {
        let text = match &self.jq {
            Some(jq) => jq.render(value).map_err(|err| at_seq(err, value))?,
            None if value["kind"] == "ack" => {
                format!("ack {} by {}\n", value["reply_to"], envelope.from)
            }
            None => format!("{}\n", envelope.line),
        };
        self.out
            .write_all(text.as_bytes())
            .and_then(|()| self.out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        Ok(!text.is_empty())
    }

    /// Flush the output before a cursor move that no print comes before. The start gate of
    /// `coor wrap` waits here (#546): after a failed start this is an error, and the cursor stays.
    pub(super) fn flush_out(&mut self) -> Result<(), CoorError> {
        self.out
            .flush()
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
    }
}

/// Name the seq of the message that the expression failed on, so the user can pass `--from <seq>`
/// on purpose: the sender of a message, not the user, makes it fail.
fn at_seq(err: CoorError, value: &Value) -> CoorError {
    match err {
        CoorError::Io(why) => CoorError::Io(format!(
            "{why} (on the message {}; the position stays before it)",
            value["seq"]
        )),
        other => other,
    }
}
