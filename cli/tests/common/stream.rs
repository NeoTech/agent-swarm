//! The WebSocket stream route of the mock broker: subscribe, replay, heartbeat and raw frames by docs/protocol.md (sections 5 and 8); RFC 6455 through the tungstenite crate.

use std::net::TcpStream;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::Message;

use super::{error_body, State};

// The callback type of tungstenite fixes the large error type.
#[allow(clippy::result_large_err)]
pub(super) fn serve_stream(stream: TcpStream, state: &Arc<State>, authorized: bool) {
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        let header = |name: &str| {
            req.headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let pin = req.headers().get("x-coor-pinned-version");
        let pin = pin.and_then(|value| value.to_str().ok());
        state.pins.lock().unwrap().extend(pin.map(str::to_owned));
        let deny = header("x-coor-deny-policy");
        state.deny_policies.lock().unwrap().push(deny);
        let kind = header("x-coor-client-kind");
        state.client_kinds.lock().unwrap().push(kind);
        if authorized {
            return Ok(resp);
        }
        let body = error_body("unauthorized", "no valid token").to_string();
        Err(tungstenite::http::Response::builder()
            .status(401)
            .body(Some(body))
            .unwrap())
    };
    let Ok(mut ws) = tungstenite::accept_hdr(stream, check) else {
        return;
    };
    let after = match ws.read() {
        Ok(Message::Text(text)) => {
            let value: Value = serde_json::from_str(text.as_str()).unwrap_or(Value::Null);
            if value["op"] != "subscribe" {
                return;
            }
            value["after"].as_u64().unwrap_or(0)
        }
        _ => return,
    };
    let generation = state.generation.load(Ordering::SeqCst);
    state.subscribes.lock().unwrap().push(after);
    // The backlog limit of the broker (worker/src/stream_replay.ts).
    let max_backlog = state.max_backlog.load(Ordering::SeqCst);
    let first_kept = state.first_kept.load(Ordering::SeqCst);
    let backlog = state
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|m| {
            m["seq"]
                .as_u64()
                .is_some_and(|s| s > after && s >= first_kept)
        })
        .count() as u64;
    if max_backlog > 0 && backlog > max_backlog {
        let refusal = error_body(
            "too_large",
            "more messages are after the cursor than the backlog limit",
        );
        let _ = ws.send(Message::text(refusal.to_string()));
        return;
    }
    // The answer of a good subscribe (docs/protocol.md, section 5). It has no
    // `protocol`, as on an older v1 broker, so that tests of the health check stay as they are.
    let last_seq = state.log.lock().unwrap().len() as u64;
    let subscribed =
        json!({"op": "subscribed", "after": after, "first_seq": first_kept, "last_seq": last_seq});
    if ws.send(Message::text(subscribed.to_string())).is_err() {
        return;
    }
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(5)));
    let mut sent = after;
    loop {
        if state.stop.load(Ordering::SeqCst)
            || state.generation.load(Ordering::SeqCst) != generation
        {
            return; // drop the TCP connection with no close frame
        }
        let raw: Vec<String> = std::mem::take(&mut *state.raw_frames.lock().unwrap());
        let pending: Vec<Value> = {
            let log = state.log.lock().unwrap();
            let hidden = state.hidden.lock().unwrap();
            log.iter()
                .filter(|m| {
                    m["seq"]
                        .as_u64()
                        .is_some_and(|s| s > sent && !hidden.contains(&s))
                })
                .cloned()
                .collect()
        };
        for text in raw {
            if ws.send(Message::text(text)).is_err() {
                return;
            }
        }
        for message in pending {
            sent = message["seq"].as_u64().unwrap_or(sent);
            if ws.send(Message::text(message.to_string())).is_err() {
                return;
            }
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                if text.as_str().contains("\"heartbeat\"") {
                    state.heartbeats.fetch_add(1, Ordering::SeqCst);
                    let _ = ws.send(Message::text(
                        json!({"op": "heartbeat", "ok": true}).to_string(),
                    ));
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {
                let _ = ws.flush();
            }
            Err(tungstenite::Error::Io(err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
    }
}
