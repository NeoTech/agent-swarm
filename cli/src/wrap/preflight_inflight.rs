//! One running check of the preflight gate of `coor wrap` (preflight.rs, NeoTech/agent-swarm#541, #579): its thread, the time at which it ended, and whether a newer `GO` or `resume` makes its `WAIT` old; rules from docs/decisions/579-wrap-preflight-cases.md.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::preflight::Outcome;

use super::preflight::{Checker, Task};

/// A check that runs on its own thread.
pub(super) struct Running {
    /// The task that a `READY` permits. `None`: a check of the other
    /// delivery, so its `READY` permits no task.
    pub task: Option<Task>,
    started: Instant,
    result: Receiver<(Outcome, Duration)>,
    /// A `GO` or a `resume` came after the start: a `WAIT` can be old.
    pub again: bool,
}

/// The result of a check.
pub(super) struct Ended {
    pub outcome: Outcome,
    /// The time at which the check ended, not the time of the poll: the gate
    /// can poll late, for example after a reconnect of the channel (#579).
    pub at: Instant,
}

impl Running {
    pub fn start(checker: &Checker, task: Task, now: Instant) -> Running {
        let (tx, result) = mpsc::channel();
        let checker = Checker::clone(checker);
        std::thread::spawn(move || {
            let begin = Instant::now();
            let outcome = checker();
            let _ = tx.send((outcome, begin.elapsed()));
        });
        Running {
            task: Some(task),
            started: now,
            result,
            again: false,
        }
    }

    /// A check that has ended with `outcome` at `at` (tests only).
    #[cfg(test)]
    pub fn ended(outcome: Outcome, task: Option<Task>, at: Instant) -> Running {
        let (tx, result) = mpsc::channel();
        let _ = tx.send((outcome, Duration::ZERO));
        Running {
            task,
            started: at,
            result,
            again: false,
        }
    }

    /// The result, or `None` while the check runs.
    pub fn poll(&self, now: Instant) -> Option<Ended> {
        match self.result.try_recv() {
            Ok((outcome, took)) => Some(Ended {
                outcome,
                at: self.started.checked_add(took).map_or(now, |at| at.min(now)),
            }),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Ended {
                outcome: Outcome::wait("preflight check ended", Some(60)),
                at: now,
            }),
        }
    }
}
