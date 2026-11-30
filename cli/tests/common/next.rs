//! The dispatcher route of the mock broker: `POST .../next` by docs/protocol.md (section 14): the first candidate with no lease and a free lane slot, and the retry key.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::{error_body, State};

pub fn handle(
    state: &State,
    agent: &str,
    table: &mut BTreeMap<String, Value>,
    body: &[u8],
) -> (u16, Value) {
    let Ok(input) = serde_json::from_slice::<Value>(body) else {
        return (400, error_body("bad_request", "malformed JSON"));
    };
    state.posts.lock().unwrap().push(input.clone());
    let (Some(candidates), Some(nonce)) = (input["candidates"].as_array(), input["nonce"].as_str())
    else {
        return (
            400,
            error_body("bad_request", "candidates and nonce are necessary"),
        );
    };
    let pick = format!("{agent} {nonce}");
    let mut picks = state.leases.picks.lock().unwrap();
    if let Some(lease) = picks
        .get(&pick)
        .and_then(|key| table.get(key))
        .filter(|lease| lease["holder"] == agent)
    {
        return (200, lease.clone());
    }
    let (mut leased, mut lane_full) = (Vec::new(), Vec::new());
    for candidate in candidates {
        let (Some(issue), Some(lane)) = (candidate["issue"].as_u64(), candidate["lane"].as_str())
        else {
            return (
                400,
                error_body("bad_request", "a candidate needs issue and lane"),
            );
        };
        let key = format!("issue:{issue}");
        if table.contains_key(&key) {
            leased.push(issue);
            continue;
        }
        let in_lane = table.values().filter(|lease| lease["lane"] == lane).count() as u64;
        let used = input["used"][lane].as_u64().unwrap_or(0);
        if input["limits"][lane]
            .as_u64()
            .is_some_and(|limit| in_lane + used >= limit)
        {
            lane_full.push(issue);
            continue;
        }
        let lease = json!({
            "op": "take", "key": key, "kind": "work", "holder": agent,
            "lease_id": format!("lease-id-{:04}", table.len() + 1),
            "modules": [], "expires_at": "2026-11-29T10:30:02.120Z", "overlap": [], "lane": lane,
        });
        table.insert(key.clone(), lease.clone());
        picks.insert(pick, key);
        return (201, lease);
    }
    let mut refusal = error_body("no_candidate", "no candidate is free");
    refusal["skipped"] = json!({"leased": leased, "lane_full": lane_full});
    (409, refusal)
}
