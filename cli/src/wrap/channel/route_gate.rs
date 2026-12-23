//! The tasks that the preflight gate holds in the channel delivery of `coor wrap` (route.rs, NeoTech/agent-swarm#541): the check before each task, and what an older held task does when a stop order arrives; the rules are in docs/decisions/541-wrap-preflight.md.

use std::time::Instant;

use super::{level, now_s, record, Pending, Router, State};
use crate::wrap::classify::{Action, Envelope};
use crate::wrap::preflight::Task;

impl Router {
    pub(super) fn check_gated_tasks(&mut self, now: Instant) {
        let Some(gate) = self.gate.as_mut() else {
            return;
        };
        let task = (!self.pending_tasks.is_empty()).then_some(Task::Queued(self.handed));
        let decision = gate.poll(now, task, &mut *self.note);
        if !decision.hold {
            gate.task_handed();
        }
        if let Some(text) = decision.notice {
            self.append(&level(text), Pending::Notice(text.into()));
        }
        // After a failed append the tasks are in the typed delivery.
        if decision.hold || self.state != State::Live {
            return;
        }
        self.hand_first();
    }

    /// Hold one task for the gate. Nudges next to each other become one, with
    /// the newest envelope: each one would need its own check (#579).
    pub(super) fn hold_task(&mut self, action: Action, envelope: Envelope) {
        match self.pending_tasks.back_mut() {
            Some((Action::Nudge, last)) if action == Action::Nudge => *last = envelope,
            _ => self.pending_tasks.push_back((action, envelope)),
        }
    }

    /// A stop order arrived: after it, an old `GO` would undo it. One nudge
    /// replaces the held tasks, as in `Deliverer::order_before_stop`.
    pub(super) fn order_before_stop(&mut self) {
        if let Some((_, last)) = self.pending_tasks.pop_back() {
            self.pending_tasks.clear();
            self.pending_tasks.push_back((Action::Nudge, last));
        }
    }

    /// Give the first held task to the channel.
    fn hand_first(&mut self) {
        if let Some((action, envelope)) = self.pending_tasks.pop_front() {
            self.handed = self.handed.wrapping_add(1);
            let nudge = self.options.nudge.as_deref();
            if let Some(record) = record(&action, &envelope, now_s(), nudge) {
                self.append(&record, Pending::Action(action));
            }
        }
    }
}
