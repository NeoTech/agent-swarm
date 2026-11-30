//! Message POST behavior of the local mock, from docs/protocol.md nonce and refusal rules.

use super::{answer, error_body, store, State};
use serde_json::{json, Value};
use std::net::TcpStream;
use std::sync::atomic::Ordering;

pub(super) fn handle(stream: &mut TcpStream, state: &State, body: &[u8]) {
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
            stored["from"] = json!("sender-from-token");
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
