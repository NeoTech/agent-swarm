//! Message POST behavior of the local mock, from docs/protocol.md nonce and refusal rules.

use super::{answer, error_body, store, State};
use serde_json::{json, Value};
use std::net::TcpStream;
use std::sync::atomic::Ordering;

pub(super) fn handle(stream: &mut TcpStream, state: &State, body: &[u8], caller: Option<&str>) {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return answer(stream, 400, &error_body("bad_request", "malformed JSON"));
    };
    state.posts.lock().unwrap().push(value.clone());
    let nonce = value["nonce"].as_str().unwrap_or("").to_string();
    if state.refused_nonces.lock().unwrap().contains(&nonce) {
        return answer(stream, 403, &error_body("forbidden", "send refused"));
    }
    let known = state.nonces.lock().unwrap().get(&nonce).copied();
    let (status, seq) = match known {
        Some(seq) => (200, seq),
        None => {
            let mut stored = value.clone();
            let from = match caller {
                Some(agent) if state.from_caller.load(Ordering::SeqCst) => agent,
                _ => "sender-from-token",
            };
            stored["from"] = json!(from);
            let seq = store(state, stored);
            state.nonces.lock().unwrap().insert(nonce, seq);
            (201, seq)
        }
    };
    let dropped = state.drop_posts.load(Ordering::SeqCst) > 0;
    if dropped {
        state.drop_posts.fetch_sub(1, Ordering::SeqCst);
    }
    if dropped {
        return; // stored, but the sender gets no answer
    }
    let stored = state.log.lock().unwrap()[seq as usize - 1].clone();
    answer(stream, status, &stored);
}

/// The `ts` of a stored message: a fixed time, or the current time with `live_ts` (#413).
pub(super) fn stamp(state: &State) -> Value {
    if !state.live_ts.load(Ordering::SeqCst) {
        return json!("2026-11-29T10:15:02.120Z");
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    json!(coor::merge_audit::format_time(secs))
}

/// The answer of the presence route: the streams of the test (#413), or one stale reader.
pub(super) fn presence(state: &State) -> Value {
    if let Some(streams) = state.presence.lock().unwrap().clone() {
        return json!({"streams": streams});
    }
    json!({"streams": [{
        "agent_id": "test-agent",
        "role": "reader",
        "connected_at": "2026-11-30T00:00:00.000Z",
        "last_seen": "2026-11-30T00:05:00.000Z",
        "streams": 1,
        "stale": true
    }]})
}
