//! The leases of the agent of `coor agent run` (NeoTech/agent-swarm#330, #528): the list of its keys and the release of each lease that no session holds; the calls are in `lease_release` (docs/protocol.md, section 7).

use crate::lease_release::{self, Failure, Held};

use super::run::Loop;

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
    /// of the released keys are released too.
    pub fn release_left(&mut self, when: &str) -> usize {
        let mut released = Vec::new();
        let held = self.my_held();
        let keys: Vec<String> = held.iter().map(|lease| lease.key.clone()).collect();
        // Before the first release: a kill later must not lose the records.
        let stop = self.owe_records(&keys, when);
        for lease in held {
            let key = &lease.key;
            match lease_release::release(&self.client, &lease, None) {
                Ok(()) => {
                    self.log.line(&format!("released the lease {key} {when}"));
                    released.push(lease.key.clone());
                }
                Err(Failure::BadKey) => self
                    .log
                    .line(&format!("lease {key:?} has a key that coor cannot release")),
                Err(Failure::Refused(err)) => self
                    .log
                    .line(&format!("cannot release the lease {key}: {err}")),
            }
        }
        self.release_records(stop, &released);
        released.len()
    }
}
