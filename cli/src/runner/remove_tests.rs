//! Tests of the wait of `coor runner remove` with a fake broker (NeoTech/agent-swarm#304; docs/protocol.md, section 31).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;

use serde_json::{json, Value};

use super::broker::Broker;
use super::fakes::work;
use crate::error::CoorError;
use crate::http::ReplayPage;

/// A broker with so many newer rows that its list does not have the runner.
struct FullList {
    removes: Cell<u32>,
    /// The `remove` call that finds the runner gone from GitHub.
    clean_at: u32,
}

impl Broker for FullList {
    fn call(&self, order: Value) -> Result<Value, CoorError> {
        if order["op"] == "list" {
            return Ok(json!({
                "settings": work(|_| {})["settings"], "hosts": [], "runners": [],
                "github": {"at": null, "runners": []},
            }));
        }
        assert_eq!(order, json!({"op": "remove", "name": "coor-a"}));
        self.removes.set(self.removes.get() + 1);
        Ok(json!({
            "name": "coor-a", "host": "h", "labels": [], "state": "ended", "outcome": "removed",
            "code": null, "clean": self.removes.get() >= self.clean_at,
        }))
    }

    fn replay(&self, _after: u64, _limit: u32) -> Result<ReplayPage, CoorError> {
        panic!("remove reads no message")
    }
}

#[test]
fn remove_waits_for_the_named_runner_also_when_the_list_does_not_have_it() {
    let broker = FullList {
        removes: Cell::new(0),
        clean_at: 3,
    };
    let worked = Cell::new(0);
    let text = super::remove_with(&broker, "coor-a", || worked.set(broker.removes.get())).unwrap();
    assert_eq!(text, "coor-a is removed, also on GitHub.\n");
    assert_eq!(worked.get(), 1, "the work comes after the order");
    assert_eq!(broker.removes.get(), 3, "no success before it is clean");
}
