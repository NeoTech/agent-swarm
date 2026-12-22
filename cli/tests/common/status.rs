//! The agent status route of the local mock (NeoTech/agent-swarm#357), from docs/protocol.md "Agent status".

use super::{answer, error_body, State};
use serde_json::{json, Value};
use std::net::TcpStream;

/// The agent status route (#357): record the body, answer as the broker.
pub fn route(stream: &mut TcpStream, state: &State, method: &str, body: &[u8]) {
    let failed = {
        let mut left = state.fail_status.lock().unwrap();
        let failed = *left > 0;
        *left = left.saturating_sub(1);
        failed
    };
    if failed {
        return answer(stream, 503, &error_body("unavailable", "status refused"));
    }
    let value = match method {
        "POST" => serde_json::from_slice(body).unwrap_or(Value::Null),
        "DELETE" => json!({"cleared": true}),
        _ => return answer(stream, 404, &error_body("not_found", "unknown route")),
    };
    if value["state"] == "session" {
        if let Some(file) = state.file_on_session.lock().unwrap().take() {
            std::fs::write(file, "pacer\n").unwrap();
            // A slow answer, as in the reproduction of the review at d6076c1.
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    state.statuses.lock().unwrap().push(value.clone());
    answer(stream, 200, &json!({"status": value, "cleared": true}));
}
