//! The replay side of `coor monitor`: fill a gap in the stream, and page the catch-up of a cursor that the stream refuses as too far behind; behaviour from docs/protocol.md (section 5) and NeoTech/agent-swarm#318.

use crate::error::CoorError;
use crate::message;

use super::Session;

/// The number of messages in one replay request for a gap in the stream.
const REPLAY_PAGE: u32 = 100;
/// The number of messages in one catch-up request: the largest page the
/// broker serves (`limit` 1 to 500, docs/protocol.md section 5).
const CATCH_UP_PAGE: u32 = 500;
/// The start of the diagnostic line of a backlog jump (`skip_backlog`).
pub const SKIPPED: &str = "skipped the messages";

/// The result of one catch-up.
pub(super) enum CatchUp {
    /// The cursor moved: subscribe again from the new cursor.
    Moved,
    /// The message limit (`--once`) is reached.
    Done,
    /// The replay gave no message after the cursor.
    Stuck,
}

/// True for the refusal of a subscribe whose backlog is larger than the
/// broker streams (`too_large`, docs/protocol.md section 5).
pub(super) fn is_backlog_refusal(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status: 413, code, .. } if code == "too_large")
}

impl Session<'_> {
    /// The first run for this channel (no cursor): start at the newest
    /// message. The broker supplies an earlier position for an unread direct
    /// message, and the monitor prints from there. `Ok(true)` means: the
    /// message limit is reached.
    pub(super) fn first_position(&mut self) -> Result<bool, CoorError> {
        let page = self.client.replay(0, 1)?;
        if self.skip_backlog {
            // `coor agent run` (#436): an agent that moved to a new folder
            // can have old direct messages that it never acknowledged. They
            // are not new orders for a session.
            self.cursor.set(page.last_seq)?;
            if let Some(after) = page.inbox_after {
                self.note(&format!(
                    "no cursor: it starts at the newest message {}; the unread direct messages from {} on stay in coor inbox",
                    page.last_seq,
                    after + 1
                ));
            }
            return Ok(false);
        }
        self.cursor.set(page.inbox_after.unwrap_or(page.last_seq))?;
        Ok(page.inbox_after.is_some() && self.fill_gap(page.last_seq + 1)?)
    }

    /// Read the messages after the cursor with replay pages up to the newest
    /// message, after the broker refused the subscribe as too far behind.
    /// Each message is delivered once and in order, as on the stream.
    pub(super) fn catch_up(&mut self) -> Result<CatchUp, CoorError> {
        let start = self.position();
        let head = self.client.replay(start, 1)?.last_seq;
        if head <= start {
            return Ok(CatchUp::Stuck);
        }
        if self.skip_backlog && head - start > u64::from(CATCH_UP_PAGE) {
            // `coor agent run` (#330): old stop words have ended (4 h) and the
            // session reads its direct messages with `coor inbox`. Read only
            // the last page and name the range that is not read.
            let keep_from = head - u64::from(CATCH_UP_PAGE);
            self.cursor.set(keep_from)?;
            self.note(&format!(
                "{SKIPPED} {} to {keep_from} unread (the cursor {start} was too far behind; direct messages stay in coor inbox); it reads {} to {head}",
                start + 1,
                keep_from + 1
            ));
        } else {
            self.note(&format!(
                "the cursor {start} is too far behind for the stream; this monitor reads the messages {} to {head} with replay pages",
                start + 1
            ));
        }
        if self.fill_pages(head + 1, CATCH_UP_PAGE)? {
            return Ok(CatchUp::Done);
        }
        Ok(if self.position() > start {
            CatchUp::Moved
        } else {
            CatchUp::Stuck
        })
    }

    /// Get the messages between the cursor and `target` with replay calls.
    /// `Ok(true)` means: the message limit is reached.
    pub(super) fn fill_gap(&mut self, target: u64) -> Result<bool, CoorError> {
        self.fill_pages(target, REPLAY_PAGE)
    }

    fn fill_pages(&mut self, target: u64, page_size: u32) -> Result<bool, CoorError> {
        while self.position() + 1 < target {
            let before = self.position();
            let page = self.client.replay(before, page_size)?;
            if let Some((from, to)) = page.gap {
                self.note(&format!(
                    "the broker deleted the messages {from} to {to} before this monitor read them"
                ));
            }
            for value in &page.messages {
                match message::seq_of(value) {
                    Some(seq) if seq > self.position() => {
                        if self.deliver(seq, value)? {
                            return Ok(true);
                        }
                    }
                    Some(_) => {}
                    None => self.note("dropped a replay message with a bad 'seq'"),
                }
            }
            if self.position() == before {
                self.note(&format!(
                    "the messages {} to {} are not in the broker log",
                    before + 1,
                    target - 1
                ));
                break;
            }
        }
        Ok(false)
    }
}
