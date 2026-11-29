//! A local mock broker for the CLI tests: the routes of docs/protocol.md (sections 1, 5 to 8, 11 and 13) on 127.0.0.1, with no network and no real account.
#![allow(dead_code)]

pub mod leases;
pub mod run;
pub mod tokens;

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::Message;

pub const CHANNEL: &str = "NeoTech/Camcraft";
static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn unique() -> String {
    format!("{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst))
}

#[derive(Default)]
pub struct State {
    pub token: String,
    pub log: Mutex<Vec<Value>>,
    pub nonces: Mutex<HashMap<String, u64>>,
    /// The body of each POST, also of a retry.
    pub posts: Mutex<Vec<Value>>,
    /// The request line of each request.
    pub request_lines: Mutex<Vec<String>>,
    /// The `after` of each subscribe.
    pub subscribes: Mutex<Vec<u64>>,
    pub heartbeats: AtomicUsize,
    /// Store the next n POSTs but close the connection with no answer.
    pub drop_posts: AtomicUsize,
    /// A change makes each open stream drop its TCP connection.
    pub generation: AtomicUsize,
    /// Sequence numbers that the stream does not send (they stay in the log).
    pub hidden: Mutex<HashSet<u64>>,
    /// Messages with a smaller `seq` are deleted for the replay route.
    pub first_kept: AtomicU64,
    /// Text frames that the next stream sends as they are.
    pub raw_frames: Mutex<Vec<String>>,
    /// The lease table of the lease routes.
    pub leases: leases::Leases,
    /// More tokens, each with its agent id (see `Broker::agent_home`).
    pub agents: Mutex<HashMap<String, String>>,
    /// The tokens of the token routes.
    pub tokens: tokens::Tokens,
    stop: AtomicBool,
}

pub struct Broker {
    pub addr: SocketAddr,
    pub state: Arc<State>,
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

/// An address on 127.0.0.1 with no listener.
pub fn free_addr() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap()
}

impl Broker {
    pub fn start() -> Broker {
        Broker::start_at("127.0.0.1:0".parse().unwrap(), format!("test-token-{}", unique()))
    }

    pub fn start_at(addr: SocketAddr, token: String) -> Broker {
        let listener = TcpListener::bind(addr).unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(State {
            token,
            first_kept: AtomicU64::new(1),
            ..State::default()
        });
        let shared = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = conn {
                    let state = shared.clone();
                    std::thread::spawn(move || handle(stream, &state));
                }
            }
        });
        Broker { addr, state }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn token(&self) -> &str {
        &self.state.token
    }

    /// Store one message as the broker does. Returns its `seq`.
    pub fn push(&self, from: &str, to: &str, body: &str) -> u64 {
        store(&self.state, json!({"from": from, "to": to, "kind": "msg", "body": body}))
    }

    /// Store a value with a `seq` and no check, to test bad broker data.
    pub fn push_raw(&self, mut value: Value) -> u64 {
        let mut log = self.state.log.lock().unwrap();
        let seq = log.len() as u64 + 1;
        value["seq"] = json!(seq);
        log.push(value);
        seq
    }

    pub fn drop_streams(&self) {
        self.state.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn subscribes(&self) -> Vec<u64> {
        self.state.subscribes.lock().unwrap().clone()
    }

    /// A settings folder for one more agent, with a token of its own.
    pub fn agent_home(&self, agent_id: &str) -> PathBuf {
        let token = format!("{}-{agent_id}", self.token());
        self.state.agents.lock().unwrap().insert(token.clone(), agent_id.to_string());
        let home = self.home(agent_id);
        write_credentials(&home, &format!("token = \"{token}\"\n"), 0o600);
        home
    }

    /// Make a settings folder for this broker: config.toml and credentials (0600).
    pub fn home(&self, agent_id: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("coor-test-{}", unique()));
        std::fs::create_dir_all(&home).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(
            home.join("config.toml"),
            format!(
                "worker_url = \"{}\"\nchannel = \"{CHANNEL}\"\nagent_id = \"{agent_id}\"\ngroups = [\"worker\"]\n",
                self.url()
            ),
        )
        .unwrap();
        write_credentials(&home, &format!("token = \"{}\"\n", self.token()), 0o600);
        home
    }
}

pub fn write_credentials(home: &std::path::Path, text: &str, mode: u32) {
    let path = home.join("credentials");
    std::fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = mode;
}

/// Wait until `done` is true. Panics after 10 seconds.
pub fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn store(state: &State, mut value: Value) -> u64 {
    let mut log = state.log.lock().unwrap();
    let seq = log.len() as u64 + 1;
    value["v"] = json!(1);
    value["seq"] = json!(seq);
    value["ts"] = json!("2026-11-29T10:15:02.120Z");
    value["channel"] = json!(CHANNEL);
    log.push(value);
    seq
}

fn answer(stream: &mut TcpStream, status: u16, body: &Value) {
    let text = body.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
}

pub fn error_body(code: &str, message: &str) -> Value {
    json!({"error": {"code": code, "message": message}})
}

fn handle(mut stream: TcpStream, state: &Arc<State>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    // Look at the request head without reading it, so that the WebSocket
    // handshake of tungstenite can read it again.
    let mut buf = vec![0u8; 16384];
    let start = Instant::now();
    let head_len = loop {
        let n = match stream.peek(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        if let Some(pos) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if start.elapsed() > Duration::from_secs(5) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let head = String::from_utf8_lossy(&buf[..head_len]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("").to_string();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    state.request_lines.lock().unwrap().push(request_line.clone());
    let mut parts = request_line.split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let bearer = headers.get("authorization").and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    let caller = if bearer == state.token || state.tokens.live(bearer) {
        Some(leases::DEFAULT_AGENT.to_string())
    } else {
        state.agents.lock().unwrap().get(bearer).cloned()
    };
    let authorized = caller.is_some();
    let base = format!("/v1/channels/{CHANNEL}");

    if path == format!("{base}/stream") && headers.contains_key("upgrade") {
        return serve_stream(stream, state, authorized);
    }
    let mut head_bytes = vec![0u8; head_len];
    if stream.read_exact(&mut head_bytes).is_err() {
        return;
    }
    let length: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; length];
    if stream.read_exact(&mut body).is_err() {
        return;
    }
    if !authorized {
        return answer(&mut stream, 401, &error_body("unauthorized", "no valid token"));
    }
    let rest = path.strip_prefix(base.as_str()).unwrap_or("");
    if rest.starts_with("/tokens") {
        let (status, value) = tokens::handle(state, method, rest, &body);
        return answer(&mut stream, status, &value);
    }
    if rest.starts_with("/leases") || rest == "/heartbeat" {
        let agent = caller.unwrap_or_default();
        let (status, value) = leases::handle(state, &agent, method, rest, &body);
        if state.leases.loses_answer(&state.drop_posts, method) {
            return; // done, but the caller gets no answer
        }
        return answer(&mut stream, status, &value);
    }
    if path != format!("{base}/messages") {
        return answer(&mut stream, 404, &error_body("not_found", "unknown route"));
    }
    match method {
        "POST" => {
            let Ok(value) = serde_json::from_slice::<Value>(&body) else {
                return answer(&mut stream, 400, &error_body("bad_request", "malformed JSON"));
            };
            state.posts.lock().unwrap().push(value.clone());
            let nonce = value["nonce"].as_str().unwrap_or("").to_string();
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
            answer(&mut stream, status, &stored);
        }
        "GET" => {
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
            let log = state.log.lock().unwrap();
            let messages: Vec<Value> = log
                .iter()
                .filter(|m| m["seq"].as_u64().is_some_and(|s| s > after && s >= first_kept))
                .take(limit)
                .cloned()
                .collect();
            let mut page = json!({"messages": messages, "first_seq": first_kept, "last_seq": log.len()});
            if after + 1 < first_kept {
                page["gap"] = json!({"from": after + 1, "to": first_kept - 1});
            }
            answer(&mut stream, 200, &page);
        }
        _ => answer(&mut stream, 404, &error_body("not_found", "unknown route")),
    }
}

// The callback type of tungstenite fixes the large error type.
#[allow(clippy::result_large_err)]
fn serve_stream(stream: TcpStream, state: &Arc<State>, authorized: bool) {
    let check = |_req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        if authorized {
            return Ok(resp);
        }
        let body = error_body("unauthorized", "no valid token").to_string();
        Err(tungstenite::http::Response::builder().status(401).body(Some(body)).unwrap())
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
    state.subscribes.lock().unwrap().push(after);
    let generation = state.generation.load(Ordering::SeqCst);
    let _ = ws.get_ref().set_read_timeout(Some(Duration::from_millis(5)));
    let mut sent = after;
    loop {
        if state.stop.load(Ordering::SeqCst) || state.generation.load(Ordering::SeqCst) != generation {
            return; // drop the TCP connection with no close frame
        }
        let raw: Vec<String> = std::mem::take(&mut *state.raw_frames.lock().unwrap());
        let pending: Vec<Value> = {
            let log = state.log.lock().unwrap();
            let hidden = state.hidden.lock().unwrap();
            log.iter()
                .filter(|m| m["seq"].as_u64().is_some_and(|s| s > sent && !hidden.contains(&s)))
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
                    let _ = ws.send(Message::text(json!({"op": "heartbeat", "ok": true}).to_string()));
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {
                let _ = ws.flush();
            }
            Err(tungstenite::Error::Io(err))
                if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}
