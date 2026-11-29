//! The token routes of the mock broker (docs/protocol.md, section 13): issue, list and revoke, with tokens that the test run makes.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

use super::{error_body, State};

/// One issued token of the mock broker.
#[derive(Clone)]
pub struct Issued {
    pub id: String,
    pub token: String,
    pub agent: String,
    pub role: String,
    pub revoked: bool,
}

#[derive(Default)]
pub struct Tokens {
    pub issued: Mutex<Vec<Issued>>,
    /// The body of each request to a token route.
    pub requests: Mutex<Vec<Value>>,
    /// Answer each token route with HTTP 403.
    pub forbid: AtomicBool,
    /// Make the token, but leave it out of the issue answer.
    pub hide_token: AtomicBool,
    count: AtomicUsize,
}

impl Tokens {
    /// True if `bearer` is an issued token that is not revoked.
    pub fn live(&self, bearer: &str) -> bool {
        self.issued
            .lock()
            .unwrap()
            .iter()
            .any(|t| t.token == bearer && !t.revoked)
    }

    fn info(token: &Issued) -> Value {
        json!({
            "token_id": token.id,
            "agent": token.agent,
            "role": token.role,
            "state": if token.revoked { "revoked" } else { "live" },
            "issued_at": "2026-11-29T10:15:02.120Z",
            "expires_at": "2027-02-27T10:15:02.120Z",
            "issued_by": "admin secret",
            "limits": {"messages_per_minute": 60, "body_bytes": 8192, "streams": 4, "leases": 8},
        })
    }
}

/// Serve one token route. `rest` is the path after the channel.
pub fn handle(state: &State, method: &str, rest: &str, body: &[u8]) -> (u16, Value) {
    let tokens = &state.tokens;
    let input: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    tokens.requests.lock().unwrap().push(input.clone());
    if tokens.forbid.load(Ordering::SeqCst) {
        return (
            403,
            error_body(
                "forbidden",
                "the role \"worker\" does not permit this request",
            ),
        );
    }
    let mut issued = tokens.issued.lock().unwrap();
    match (method, rest) {
        ("GET", "/tokens") => (
            200,
            json!({"tokens": issued.iter().map(Tokens::info).collect::<Vec<_>>()}),
        ),
        ("POST", "/tokens") => {
            let n = tokens.count.fetch_add(1, Ordering::SeqCst) + 1;
            let id = format!("{n:016x}");
            // A text with the form of a token. It is made here and is not a secret.
            let token = Issued {
                token: format!(
                    "coor1.{id}.{}",
                    format!("{n:x}")
                        .repeat(43)
                        .chars()
                        .take(43)
                        .collect::<String>()
                ),
                id,
                agent: input["agent"].as_str().unwrap_or("").to_string(),
                role: input["role"].as_str().unwrap_or("").to_string(),
                revoked: false,
            };
            let mut answer = Tokens::info(&token);
            if !tokens.hide_token.load(Ordering::SeqCst) {
                answer["token"] = json!(token.token);
            }
            issued.push(token);
            (201, answer)
        }
        ("POST", "/tokens/revoke") => {
            let mut revoked = Vec::new();
            for token in issued.iter_mut().filter(|t| !t.revoked) {
                if input["all"] == true
                    || input["agent"] == token.agent
                    || input["token_id"] == token.id
                {
                    token.revoked = true;
                    revoked.push(token.id.clone());
                }
            }
            (200, json!({"revoked": revoked}))
        }
        _ => (404, error_body("not_found", "unknown route")),
    }
}
