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
            Some(jq) => jq.render(value)?,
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
}
