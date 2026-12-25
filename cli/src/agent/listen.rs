//! The monitor of `coor agent run` (NeoTech/agent-swarm#330) in a thread of the same process: its lines come to the loop over a channel; the loop applies the stop words and writes the inbox file of the next session.

use std::io::Write;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::credentials::Token;
use crate::monitor::{self, MonitorOptions};
use crate::settings::Settings;

use super::holds::{self, Effect};
use super::record::now;
use super::run::Loop;

/// The file of new direct messages in `inbox.d/`.
pub const NEW_INBOX: &str = "new.jsonl";

/// What the monitor thread sends to the loop.
pub enum Event {
    /// One message line (JSON).
    Line(String),
    /// One diagnostic line of the monitor.
    Note(String),
    /// The monitor ended with this reason. It does not start again.
    Ended(String),
}

/// A writer that sends each full line to the loop.
struct Sink {
    buf: Vec<u8>,
    tx: SyncSender<Event>,
    note: bool,
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        while let Some(end) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let text = String::from_utf8_lossy(&line[..end]).into_owned();
            let event = if self.note {
                Event::Note(text)
            } else {
                Event::Line(text)
            };
            self.tx.send(event).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the agent loop ended")
            })?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Start the one monitor of the agent. It ends with the process.
pub fn start(settings: Settings, token: Token) -> Receiver<Event> {
    // A rendezvous channel: a send returns only when the loop took the
    // line, and the monitor moves its cursor only after the send. So a line
    // that the loop did not take is read again after a restart.
    let (tx, rx) = mpsc::sync_channel(0);
    std::thread::spawn(move || {
        let options = MonitorOptions {
            skip_backlog: true,
            no_status: true,
            // Issue #463: the loop gets the lines only in its inbox, so presence says agent-run.
            client_kind: crate::client_kind::ClientKind::AgentRun,
            ..MonitorOptions::default()
        };
        let mut out = Sink {
            buf: Vec::new(),
            tx: tx.clone(),
            note: false,
        };
        let mut diag = Sink {
            buf: Vec::new(),
            tx: tx.clone(),
            note: true,
        };
        let why = match monitor::run(&settings, &token, &options, &mut out, &mut diag) {
            Ok(()) => "the monitor ended".to_string(),
            Err(err) => token.scrub(&err.to_string()),
        };
        let _ = tx.send(Event::Ended(why));
    });
    rx
}

/// True when a lease key names issue or pull request `n` (`issue:7`, `pr:7`).
pub fn key_names(key: &str, n: u64) -> bool {
    let number = n.to_string();
    key.strip_suffix(&number)
        .is_some_and(|head| head.is_empty() || head.ends_with([':', '/', '#']))
}

/// The receiving side of the monitor events: [`Drain::drain`] takes each
/// event and writes the heartbeat after each one.
pub(super) trait Drain {
    fn events(&self) -> &Receiver<Event>;
    fn handle(&mut self, event: Event);
    /// Write the [`super::record::ALIVE`] line when the interval is over.
    fn beat(&self);
    /// End the holds that are too old.
    fn end_old_holds(&mut self);

    /// Handle each waiting event. The heartbeat comes after each event too,
    /// so a stream of events with no pause and no log line still gets a
    /// record in each interval (#328: `coor agent soak` must not see a
    /// running loop as stopped).
    ///
    /// At most [`DRAIN_MAX`] events in one call: a stream with no pause must
    /// not keep the caller (a wait, a preflight, a session) from its own
    /// checks. The next call takes the events that wait.
    fn drain(&mut self) {
        // A short wait for each line: the monitor sends the next one only
        // after the loop took this one (a rendezvous channel).
        for _ in 0..DRAIN_MAX {
            let Ok(event) = self.events().recv_timeout(Duration::from_millis(5)) else {
                break;
            };
            self.handle(event);
            self.beat();
        }
        self.beat();
    }

    /// Handle events until `quiet` passes with none, or for `max` in total,
    /// then end old holds. No event is taken after `max`: one event can need
    /// a slow call to the broker. An event that is not taken stays in the
    /// monitor for the next drain.
    fn settle_for(&mut self, quiet: Duration, max: Duration) {
        let end = Instant::now() + max;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let Ok(event) = self.events().recv_timeout(quiet.min(left)) else {
                break;
            };
            self.handle(event);
            self.beat();
        }
        self.beat();
        self.end_old_holds();
    }
}

/// The most events that one [`Drain::drain`] takes.
pub(super) const DRAIN_MAX: usize = 256;

/// The quiet time that ends [`Loop::settle`].
const SETTLE: Duration = Duration::from_millis(250);
/// The longest [`Loop::settle`]: a stream with no pause must not stop a session.
const SETTLE_MAX: Duration = Duration::from_secs(5);

impl Drain for Loop<'_> {
    fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Line(text) => {
                if self.handled_as_kept(&text) {
                    return;
                }
                // A kept line is not handled: this newer line waits behind
                // it, and the monitor keeps sending (review 8 of PR #580).
                if self.kept.stuck {
                    self.keep_later(text);
                } else if !self.on_line(&text) {
                    self.keep_failed(&text);
                }
            }
            Event::Note(text) => {
                let text = text.strip_prefix("coor monitor: ").unwrap_or(&text);
                self.log.line(&format!("monitor: {text}"));
            }
            Event::Ended(why) => {
                self.log.line(&format!("monitor ended: {why}"));
                self.monitor_ended = Some(why);
            }
        }
    }

    fn beat(&self) {
        // A record in each interval, also in a long wait or session, so
        // that `coor agent soak` sees a loop that stopped with no end line.
        self.log.beat_at(now(), super::soak::BEAT_S);
    }

    fn end_old_holds(&mut self) {
        let expired = self.holds.expire(now());
        if !expired.is_empty() {
            self.log
                .line(&format!("ended after 4 h: {}", expired.join(", ")));
            self.save_holds();
        }
    }
}

impl Loop<'_> {
    /// Handle each event that the monitor sent, and end old holds.
    /// While a kept line is not handled, the events are still taken: a newer
    /// line waits behind it in [`Kept::later`] (review 8 of PR #580).
    pub fn pump(&mut self) {
        self.take_pending();
        self.drain();
        self.end_old_holds();
    }

    /// [`Loop::pump`] for the last pause check before a session (#561): the
    /// monitor keeps its cursor on the disk between two lines, so a hold can
    /// come some time after the line before it. This waits up to [`SETTLE`]
    /// for each next line, and [`SETTLE_MAX`] in total. One event that already
    /// waits when the limit ends is taken too (#576).
    pub fn settle(&mut self) {
        self.settle_bounded(SETTLE, SETTLE_MAX);
    }

    /// [`Loop::settle`] with a chosen quiet time and limit. Tests use a limit
    /// of zero so the waiting line is the one case of #576.
    fn settle_bounded(&mut self, quiet: Duration, max: Duration) {
        if !self.take_pending() {
            // A kept line is not handled: the session does not start, and
            // the newer lines wait behind it in [`Kept::later`].
            self.drain();
            self.end_old_holds();
            return;
        }
        self.settle_for(quiet, max);
        self.take_one_at_the_limit();
    }

    /// True when this round must start no session (#576). A hold still goes
    /// through [`Loop::paused`], so the status leaves `session` and the loop waits.
    /// An ended monitor ends the loop: the status leaves `session` here.
    /// The reason goes to the local log only: it can name a local path
    /// (review 5 of PR #580), and the status goes to the broker.
    pub(super) fn session_start_stopped(&mut self) -> bool {
        if let Some(why) = self.monitor_ended.clone() {
            self.log
                .line(&format!("no session: the monitor ended ({why})"));
            let text = "no session: the monitor ended (see the agent log)";
            self.set_status(serde_json::json!({"state": "stopped", "text": text}));
            return true;
        }
        // A stop that came after the last check of the loop (#652): the loop ends next.
        super::signals::requested() || self.paused()
    }

    fn save_holds(&self) -> bool {
        let written = self.holds.write(&self.holds_file());
        if let Err(err) = &written {
            self.log.line(&format!("cannot keep the holds: {err}"));
        }
        written.is_ok()
    }

    /// Handle one message line. False when a write of the holds file or the
    /// inbox file failed (#576: the line then stays in the pending file and is
    /// handled again, so the inbox write comes only after a good holds write).
    fn on_line(&mut self, text: &str) -> bool {
        // `ack <seq> by <agent>`: the monitor form of an acknowledgement.
        if text.starts_with("ack ") {
            return true;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            self.log.line("monitor: a line that is not JSON is ignored");
            return true;
        };
        // The loop acts on an update order (#652); it is not for a session.
        if let Some(seq) = super::update::order_for(&value, &self.me) {
            return self.keep_update(seq);
        }
        let Some(msg) = holds::parse(&value, &self.me, now()) else {
            return true;
        };
        let mut table = std::mem::take(&mut self.holds);
        let effect = table.apply(&self.me, &msg, &|n| self.holds_lease(n), now());
        self.holds = table;
        let from = format!("seq {} from {}", msg.seq, msg.from);
        match effect {
            Effect::Stop(label) => {
                self.log
                    .line(&format!("{label} ({from}): no new round until it ends"));
                self.save_holds()
            }
            Effect::Scoped(label) => {
                self.log.line(&format!(
                    "{label} ({from}): no stop; the next session reads it"
                ));
                self.save_holds() && self.add_inbox(text)
            }
            Effect::Ended(labels) => {
                self.log
                    .line(&format!("{} ends {}", msg.word, labels.join(", ")));
                self.save_holds()
            }
            Effect::Inbox => {
                self.log.line(&format!("inbox: {from}"));
                self.add_inbox(text)
            }
            Effect::NotApplied(why) => {
                self.log.line(&why);
                self.add_inbox(text)
            }
            Effect::Ignore(why) => {
                if !why.is_empty() {
                    self.log.line(&why);
                }
                true
            }
        }
    }

    /// True when this agent holds a lease on issue or pull request `n`.
    fn holds_lease(&self, n: u64) -> bool {
        self.my_leases().iter().any(|key| key_names(key, n))
    }

    fn add_inbox(&self, line: &str) -> bool {
        let path = self.layout.inbox().join(NEW_INBOX);
        let written = pending::append_record(&path, line);
        if let Err(err) = &written {
            self.log
                .line(&format!("cannot write {}: {err}", path.display()));
        }
        written.is_ok()
    }
}

#[path = "listen_pending.rs"]
mod pending;
pub use pending::Kept;

#[cfg(test)]
#[path = "listen_settle_tests.rs"]
mod settle_tests;

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "listen_limit_tests.rs"]
mod limit_tests;

#[cfg(test)]
#[path = "listen_failed_write_tests.rs"]
mod failed_write_tests;

#[cfg(test)]
#[path = "listen_later_tests.rs"]
mod later_tests;
