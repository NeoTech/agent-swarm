//! The lease routes of the mock broker: take, renew, release, list and heartbeat by docs/protocol.md (sections 7, 8 and 11). The expiry is the work of the real broker and is not here.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

use super::{error_body, State};

/// The agent id of the first token of the mock broker.
pub const DEFAULT_AGENT: &str = "sender-from-token";

#[derive(Default)]
pub struct Leases {
    /// key -> lease object.
    pub table: Mutex<BTreeMap<String, Value>>,
    /// The `overlap` list of the next take answer.
    pub overlap: Mutex<Vec<String>>,
    /// The dispatcher retry keys: "agent nonce" -> lease key.
    pub picks: Mutex<BTreeMap<String, String>>,
    /// Each lease request: "METHOD rest".
    pub calls: Mutex<Vec<String>>,
    /// Do the next n lease calls of each method, but close the connection with no answer.
    pub drop_answers: AtomicUsize,
    /// #528: run once at the next lease list, before the answer.
    pub on_list: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #528: while true, each lease list gets `503` (checked before `on_list`).
    pub refuse_lists: AtomicBool,
    /// #566: while true, the broker is an older one that knows no `lease_id` of a release.
    pub no_lease_id: AtomicBool,
    /// #566: run once after the next release, before its answer is sent or lost.
    pub on_release: Mutex<Option<OnRelease>>,
    /// #590: run once at the next release, before the broker reads the table
    /// (a different run that releases the lease first).
    pub before_release: Mutex<Option<OnRelease>>,
    /// #590: while true, a release writes its channel line as the Worker does
    /// (`<agent> released <key> (<reason>)`, with the released lease).
    pub log_releases: AtomicBool,
    /// #590: the next n releases get `503` after `before_release`, and do
    /// nothing.
    pub fail_releases: AtomicUsize,
}

/// A change of the lease table that a test makes between two calls.
pub type OnRelease = Box<dyn FnOnce(&mut BTreeMap<String, Value>) + Send>;

impl Leases {
    /// True if the answer of this call must be lost. The call was done.
    pub fn loses_answer(&self, drop_posts: &AtomicUsize, method: &str) -> bool {
        take_one(&self.drop_answers) || (method == "POST" && take_one(drop_posts))
    }
}

/// Decrement a counter that is not 0. True if it was decremented.
fn take_one(count: &AtomicUsize) -> bool {
    let mut seen = count.load(Ordering::SeqCst);
    while seen > 0 {
        match count.compare_exchange(seen, seen - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(now) => seen = now,
        }
    }
    false
}

fn decode(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| part.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn held_by(leases: &BTreeMap<String, Value>, agent: &str) -> Vec<Value> {
    leases
        .values()
        .filter(|l| l["holder"] == agent)
        .cloned()
        .collect()
}

pub fn handle(
    state: &State,
    agent: &str,
    method: &str,
    rest: &str,
    query: &str,
    body: &[u8],
) -> (u16, Value) {
    state
        .leases
        .calls
        .lock()
        .unwrap()
        .push(format!("{method} {rest}"));
    if (method, rest) == ("GET", "/leases") {
        if state.leases.refuse_lists.load(Ordering::SeqCst) {
            return (503, error_body("unavailable", "lease list refused"));
        }
        let hook = state.leases.on_list.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
    }
    let mut table = state.leases.table.lock().unwrap();
    let now = "2026-11-29T10:15:02.120Z";
    match (method, rest) {
        ("POST", "/heartbeat") => (200, json!({"leases": held_by(&table, agent), "now": now})),
        ("GET", "/leases") => (
            200,
            json!({"leases": table.values().cloned().collect::<Vec<_>>(), "now": now}),
        ),
        ("POST", "/next") => super::next::handle(state, agent, &mut table, body),
        ("POST", "/leases") => {
            let Ok(input) = serde_json::from_slice::<Value>(body) else {
                return (400, error_body("bad_request", "malformed JSON"));
            };
            state.posts.lock().unwrap().push(input.clone());
            let key = input["key"].as_str().unwrap_or("").to_string();
            if let Some(held) = table.get(&key) {
                if held["holder"] != agent {
                    let text = format!(
                        "{} holds {key} until {}",
                        held["holder"].as_str().unwrap_or(""),
                        held["expires_at"].as_str().unwrap_or("")
                    );
                    let mut refusal = error_body("lease_held", &text);
                    refusal["lease"] = held.clone();
                    return (409, refusal);
                }
                return (200, held.clone());
            }
            let mut lease = json!({
                "op": "take", "key": key, "kind": input["kind"], "holder": agent,
                "lease_id": format!("lease-id-{:04}", table.len() + 1),
                "modules": input.get("modules").cloned().unwrap_or(json!([])),
                "expires_at": "2026-11-29T10:30:02.120Z", "overlap": [],
            });
            if let Some(pr) = input.get("pr") {
                lease["pr"] = pr.clone();
            }
            table.insert(key, lease.clone());
            lease["overlap"] = json!(std::mem::take(&mut *state.leases.overlap.lock().unwrap()));
            (201, lease)
        }
        ("DELETE", path) => {
            let key = decode(path.strip_prefix("/leases/").unwrap_or(""));
            if let Some(hook) = state.leases.before_release.lock().unwrap().take() {
                hook(&mut table);
            }
            if take_one(&state.leases.fail_releases) {
                return (503, error_body("unavailable", "release refused"));
            }
            let named = query.split('&').find_map(|p| p.strip_prefix("lease_id="));
            if named.is_some() && state.leases.no_lease_id.load(Ordering::SeqCst) {
                let text = "a release takes only the query parameter \"reason\"";
                return (400, error_body("bad_request", text));
            }
            // Before the holder: also an admin does not end a different lease (#566).
            if let (Some(id), Some(live)) = (named, table.get(&key)) {
                if live["lease_id"] != id {
                    return (409, error_body("lease_changed", "a different lease"));
                }
            }
            let admin = *state.identity_role.lock().unwrap() == Some("admin");
            let holder = table
                .get(&key)
                .map(|l| l["holder"].as_str().unwrap_or("").to_string());
            match holder {
                None => (
                    404,
                    error_body("not_found", &format!("no live lease has the key {key}")),
                ),
                Some(holder) if holder != agent && !admin => (
                    403,
                    error_body(
                        "not_holder",
                        &format!("{holder} holds {key}: only the holder can release it"),
                    ),
                ),
                Some(_) => {
                    let mut lease = table.remove(&key).unwrap_or(Value::Null);
                    lease["op"] = json!("release");
                    if state.leases.log_releases.load(Ordering::SeqCst) {
                        let reason = query.split('&').find_map(|p| p.strip_prefix("reason="));
                        let reason = reason.map(decode);
                        let note = reason.as_ref().map_or(String::new(), |r| format!(" ({r})"));
                        let body = format!("{agent} released {key}{note}");
                        let mut released = lease.clone();
                        if let Some(why) = reason {
                            released["reason"] = json!(why);
                        }
                        let line = json!({"from": agent, "to": "all", "kind": "lease",
                            "body": body, "lease": released});
                        super::store(state, line);
                    }
                    if let Some(hook) = state.leases.on_release.lock().unwrap().take() {
                        hook(&mut table);
                    }
                    (200, lease)
                }
            }
        }
        _ => (
            405,
            error_body("method_not_allowed", "this route does not take this method"),
        ),
    }
}
