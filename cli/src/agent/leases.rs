//! The leases of the agent of `coor agent run` (NeoTech/agent-swarm#330, #528): the list of its keys and the release of each lease that no session holds; the calls are in `lease_release` (docs/protocol.md, section 7).

use crate::error::CoorError;
use crate::lease_release::{self, Failure, Held};

use super::run::Loop;

/// What one stop did with the leases that the agent held.
#[derive(Default)]
pub struct Ended {
    pub released: Vec<Held>,
    /// The agent can still hold these leases.
    pub refused: Vec<Held>,
    /// #626: the broker gave no answer, and no list showed the result.
    pub unknown: Vec<Held>,
}

impl Loop<'_> {
    /// The keys of the leases that this agent holds.
    pub fn my_leases(&self) -> Vec<String> {
        self.my_held().into_iter().map(|lease| lease.key).collect()
    }

    /// The leases that this agent holds. The call is tried one more time
    /// after a failure (#528); then a failed call is an empty list.
    fn my_held(&self) -> Vec<Held> {
        match lease_release::held_retry(&self.client, &self.me) {
            Ok(leases) => leases,
            Err(err) => {
                self.log.line(&format!("cannot list the leases: {err}"));
                Vec::new()
            }
        }
    }

    /// Release each lease of this agent: no session runs now, so a lease
    /// that is left would get the monitor heartbeat for ever. The answer is
    /// the number of released leases.
    /// #623: then the open ownership records of this agent on the threads
    /// of the released leases are released too.
    pub fn release_left(&mut self, when: &str) -> usize {
        let held = self.my_held();
        // Before the first release: a kill later must not lose the records.
        let owed = self.owe_records(&held, when);
        let mut ended = Ended::default();
        let mut unclear = Vec::new();
        for lease in held {
            let key = &lease.key;
            match lease_release::release(&self.client, &lease, None) {
                Ok(()) => {
                    self.log.line(&format!("released the lease {key} {when}"));
                    ended.released.push(lease);
                }
                Err(Failure::BadKey) => {
                    self.log
                        .line(&format!("lease {key:?} has a key that coor cannot release"));
                    ended.refused.push(lease);
                }
                Err(Failure::Refused(err)) if err.is_transient() => unclear.push((lease, err)),
                Err(Failure::Refused(err)) => {
                    self.log
                        .line(&format!("cannot release the lease {key}: {err}"));
                    ended.refused.push(lease);
                }
            }
        }
        self.settle_unclear(unclear, when, &mut ended);
        self.release_records(owed, &ended);
        ended.released.len()
    }

    /// #626: the broker can do a release whose answer is lost. One lease list
    /// for all such releases of a stop says which leases are gone.
    fn settle_unclear(&self, unclear: Vec<(Held, CoorError)>, when: &str, ended: &mut Ended) {
        if unclear.is_empty() {
            return;
        }
        let live = lease_release::held_retry(&self.client, &self.me);
        for (lease, err) in unclear {
            let key = &lease.key;
            match &live {
                Ok(live) if live.iter().any(|l| l.key == *key) => {
                    self.log
                        .line(&format!("cannot release the lease {key}: {err}"));
                    ended.refused.push(lease);
                }
                Ok(_) => {
                    self.log.line(&format!(
                        "released the lease {key} {when} (its answer was lost: {err})"
                    ));
                    ended.released.push(lease);
                }
                Err(_) => {
                    self.log.line(&format!(
                        "the result of the release of the lease {key} is not known: {err}"
                    ));
                    ended.unknown.push(lease);
                }
            }
        }
    }
}
