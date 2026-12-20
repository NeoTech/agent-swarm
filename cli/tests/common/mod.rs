//! A local mock broker for the CLI tests: the routes of docs/protocol.md (sections 1, 5 to 8, 11 and 13) on 127.0.0.1, with no network and no real account.
#![allow(dead_code)]

#[cfg(unix)]
pub mod agent;
#[cfg(unix)]
pub mod agent_new;
#[cfg(unix)]
pub mod agent_run;
pub mod cloudflare;
pub mod cloudflare_wire;
pub mod install;
pub mod leases;
pub mod next;
pub mod next_fixtures;
mod post;
#[cfg(unix)]
pub mod pty;
mod replay;
pub mod routes;
pub mod run;
mod status;
mod stream;
pub mod tokens;

#[allow(unused_imports)]
pub use run::{wait_for, write_credentials};

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

pub const CHANNEL: &str = "NeoTech/Camcraft";
static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A name that no earlier run used. The process id and the counter alone
/// are not enough: the system uses a process id again, and a folder of an
/// earlier run stays in the temp folder (a failed test keeps it). A reused
/// folder holds old outbox entries and read-only credentials (#196).
pub fn unique() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).unwrap();
    let random: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{random}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

#[derive(Default)]
pub struct State {
    pub token: String,
    channel: &'static str,
    other_channels: Mutex<HashMap<&'static str, Arc<State>>>,
    pub health_protocol: AtomicU64,
    pub health_version: Mutex<&'static str>,
    pub log: Mutex<Vec<Value>>,
    pub nonces: Mutex<HashMap<String, u64>>,
    /// The body of each POST, also of a retry.
    pub posts: Mutex<Vec<Value>>,
    pub refused_nonces: Mutex<HashSet<String>>,
    /// The request line of each request.
    pub request_lines: Mutex<Vec<String>>,
    /// The `after` of each subscribe.
    pub subscribes: Mutex<Vec<u64>>,
    /// #463: the `X-Coor-Client-Kind` header of each stream request ("" when missing).
    pub client_kinds: Mutex<Vec<String>>,
    pub heartbeats: AtomicUsize,
    /// Store the next n POSTs but close the connection with no answer.
    pub drop_posts: AtomicUsize,
    /// A change makes each open stream drop its TCP connection.
    pub generation: AtomicUsize,
    /// Sequence numbers that the stream does not send (they stay in the log).
    pub hidden: Mutex<HashSet<u64>>,
    /// Messages with a smaller `seq` are deleted for the replay route.
    pub first_kept: AtomicU64,
    /// Earliest unread direct message position on first monitor start.
    pub inbox_after: Mutex<Option<u64>>,
    /// Text frames that the next stream sends as they are.
    pub raw_frames: Mutex<Vec<String>>,
    /// The stream refuses a subscribe with more kept messages after it (0: no limit).
    pub max_backlog: AtomicU64,
    /// Store this many messages to all right after the next replay answer
    /// (the log grows between two requests of one monitor start).
    pub grow_after_replay: AtomicU64,
    /// The lease table of the lease routes.
    pub leases: leases::Leases,
    /// More tokens, each with its agent id (see `Broker::agent_home`).
    pub agents: Mutex<HashMap<String, String>>,
    /// The tokens of the token routes.
    pub tokens: tokens::Tokens,
    /// The body of each status POST; `{"cleared": true}` for a DELETE (#357).
    pub statuses: Mutex<Vec<Value>>,
    /// Refuse the next n status requests with 503 (not recorded).
    pub fail_status: Mutex<usize>,
    /// #413: a POST of an `agent_home` token stores its agent id as `from`.
    pub from_caller: AtomicBool,
    /// #413: stamp each stored message with the current time.
    pub live_ts: AtomicBool,
    /// #413: the streams of the presence route (default: one stale reader).
    pub presence: Mutex<Option<Value>>,
    /// #537: write `pacer` to this file while the next `GET /process` is answered.
    pub file_on_process: Mutex<Option<PathBuf>>,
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
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

impl Broker {
    pub fn start() -> Broker {
        Broker::start_at(
            "127.0.0.1:0".parse().unwrap(),
            format!("test-token-{}", unique()),
        )
    }

    pub fn start_at(addr: SocketAddr, token: String) -> Broker {
        Self::start_channel(addr, token, CHANNEL)
    }

    fn start_channel(addr: SocketAddr, token: String, channel: &'static str) -> Broker {
        let listener = TcpListener::bind(addr).unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(State {
            token,
            channel,
            health_protocol: AtomicU64::new(1),
            health_version: Mutex::new(coor::VERSION),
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

    pub fn add_channel(&self, channel: &'static str) -> Broker {
        let other = Self::start_channel(
            "127.0.0.1:0".parse().unwrap(),
            format!("test-token-{}", unique()),
            channel,
        );
        self.state
            .other_channels
            .lock()
            .unwrap()
            .insert(channel, other.state.clone());
        other
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn token(&self) -> &str {
        &self.state.token
    }

    /// Store one message as the broker does. Returns its `seq`.
    pub fn push(&self, from: &str, to: &str, body: &str) -> u64 {
        store(
            &self.state,
            json!({"from": from, "to": to, "kind": "msg", "body": body}),
        )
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
        self.state
            .agents
            .lock()
            .unwrap()
            .insert(token.clone(), agent_id.to_string());
        let home = self.home(agent_id);
        write_credentials(&home, &format!("token = \"{token}\"\n"), 0o600);
        home
    }

    /// Make a settings folder for this broker: config.toml and credentials (0600).
    pub fn home(&self, agent_id: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("coor-test-{}", unique()));
        // `create_dir`, not `create_dir_all`: the folder must be new.
        std::fs::create_dir(&home).unwrap();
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

fn store(state: &State, mut value: Value) -> u64 {
    let mut log = state.log.lock().unwrap();
    let seq = log.len() as u64 + 1;
    value["v"] = json!(1);
    value["seq"] = json!(seq);
    value["ts"] = post::stamp(state);
    value["channel"] = json!(state.channel);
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
    let mut parts = request_line.split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let routed = state
        .other_channels
        .lock()
        .unwrap()
        .iter()
        .find_map(|(channel, target)| {
            path.strip_prefix(&format!("/v1/channels/{channel}/"))
                .map(|_| target.clone())
        });
    let state = routed.as_ref().unwrap_or(state);
    state
        .request_lines
        .lock()
        .unwrap()
        .push(request_line.clone());
    let bearer = headers
        .get("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let caller = if bearer == state.token || state.tokens.live(bearer) {
        Some(leases::DEFAULT_AGENT.to_string())
    } else {
        state.agents.lock().unwrap().get(bearer).cloned()
    };
    let authorized = caller.is_some();
    let base = format!("/v1/channels/{}", state.channel);

    if path == format!("{base}/stream") && headers.contains_key("upgrade") {
        return stream::serve_stream(stream, state, authorized);
    }
    let mut head_bytes = vec![0u8; head_len];
    if stream.read_exact(&mut head_bytes).is_err() {
        return;
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if stream.read_exact(&mut body).is_err() {
        return;
    }
    if path == "/health" && method == "GET" && !headers.contains_key("authorization") {
        return answer(
            &mut stream,
            200,
            &json!({
                "ok": true, "service": "coor", "protocol": state.health_protocol.load(Ordering::SeqCst),
                "version": *state.health_version.lock().unwrap(),
            }),
        );
    }
    if !authorized {
        return answer(
            &mut stream,
            401,
            &error_body("unauthorized", "no valid token"),
        );
    }
    let rest = path.strip_prefix(base.as_str()).unwrap_or("");
    if rest == "/presence" && method == "GET" {
        return answer(&mut stream, 200, &post::presence(state));
    }
    if rest == "/identity" && method == "GET" {
        return answer(
            &mut stream,
            200,
            &json!({"role": "worker", "agent": caller.clone().unwrap_or_default()}),
        );
    }
    if rest.starts_with("/tokens") {
        let (status, value) = tokens::handle(state, method, rest, &body);
        return answer(&mut stream, status, &value);
    }
    if rest.starts_with("/leases") || rest == "/heartbeat" || rest == "/next" {
        let agent = caller.unwrap_or_default();
        let (status, value) = leases::handle(state, &agent, method, rest, &body);
        if state.leases.loses_answer(&state.drop_posts, method) {
            return; // done, but the caller gets no answer
        }
        return answer(&mut stream, status, &value);
    }
    if rest == "/status" {
        return status::route(&mut stream, state, method, &body);
    }
    if rest == "/process" && method == "GET" {
        if let Some(file) = state.file_on_process.lock().unwrap().take() {
            std::fs::write(file, "pacer\n").unwrap();
        }
    }
    if path != format!("{base}/messages") {
        return answer(&mut stream, 404, &error_body("not_found", "unknown route"));
    }
    match method {
        "POST" => post::handle(&mut stream, state, &body, caller.as_deref()),
        "GET" => answer(&mut stream, 200, &replay::page(state, query)),
        _ => answer(&mut stream, 404, &error_body("not_found", "unknown route")),
    }
}
