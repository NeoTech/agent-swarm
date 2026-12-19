//! The replay route of the mock broker (docs/protocol.md, section 5): one page of the log after a sequence number, with the gap of removed messages.

use std::sync::atomic::Ordering;

use serde_json::{json, Value};

use super::State;

/// The answer of `GET .../messages?after=<seq>&limit=<n>` for this log.
pub fn page(state: &State, query: &str) -> Value {
    let param = |key: &str| {
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.parse::<u64>().ok())
    };
    let after = param("after").unwrap_or(0);
    let limit = param("limit").unwrap_or(100) as usize;
    let first_kept = state.first_kept.load(Ordering::SeqCst);
    let page = answer(state, after, limit, first_kept);
    for n in 0..state.grow_after_replay.swap(0, Ordering::SeqCst) {
        super::store(
            state,
            json!({"from": "m5-coordinator", "to": "all", "kind": "msg", "body": format!("grown {n}")}),
        );
    }
    page
}

fn answer(state: &State, after: u64, limit: usize, first_kept: u64) -> Value {
    let log = state.log.lock().unwrap();
    let messages: Vec<Value> = log
        .iter()
        .filter(|m| {
            m["seq"]
                .as_u64()
                .is_some_and(|s| s > after && s >= first_kept)
        })
        .take(limit)
        .cloned()
        .collect();
    let mut page = json!({"messages": messages, "first_seq": first_kept, "last_seq": log.len()});
    if let Some(after) = *state.inbox_after.lock().unwrap() {
        page["inbox_after"] = json!(after);
    }
    if after + 1 < first_kept {
        page["gap"] = json!({"from": after + 1, "to": first_kept - 1});
    }
    page
}
