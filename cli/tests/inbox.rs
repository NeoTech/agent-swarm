//! Durable inbox CLI tests with a loopback HTTP mock; protocol in docs/console.md and RFC 9110.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use coor::{channel::Channel, credentials::Token, endpoint::Endpoint, http::Client, inbox};
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CHANNEL: &str = "example/repo";

fn unique() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn envelope(seq: u64) -> Value {
    json!({"v": 1, "seq": seq, "ts": "2026-11-30T00:00:00.000Z", "channel": CHANNEL,
        "from": "sender", "to": "reader", "kind": "msg", "body": format!("message {seq}")})
}

fn page(messages: Vec<Value>, through: u64) -> Value {
    json!({"messages": messages, "through": through, "read_through": 0, "delivered_through": through})
}

struct Mock {
    addr: SocketAddr,
    token: Token,
    stop: Arc<AtomicBool>,
    flushed: Arc<AtomicBool>,
    require_flush: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<(String, Value)>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Mock {
    fn start(pages: Vec<Value>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let token = Token::new(&format!("generated-{}", unique())).unwrap();
        let expected = token.authorization();
        let stop = Arc::new(AtomicBool::new(false));
        let flushed = Arc::new(AtomicBool::new(false));
        let require_flush = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (stopped, flushed_copy, require_copy, seen) = (
            stop.clone(),
            flushed.clone(),
            require_flush.clone(),
            requests.clone(),
        );
        let thread = std::thread::spawn(move || {
            let mut page_index = 0;
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let mut stream = stream.unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8];
                while !head.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    head.push(byte[0]);
                    assert!(head.len() < 16384);
                }
                let head = String::from_utf8(head).unwrap();
                assert!(
                    head.lines()
                        .any(|line| line.split_once(':').is_some_and(|(key, value)| {
                            key.eq_ignore_ascii_case("authorization") && value.trim() == expected
                        })),
                    "the request must use the generated credential in its header"
                );
                let request = head.lines().next().unwrap().to_string();
                let length = head
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                stream.read_exact(&mut body).unwrap();
                let body = if body.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_slice(&body).unwrap()
                };
                let answer = if request.starts_with("GET ") {
                    let answer = pages[page_index].clone();
                    page_index += 1;
                    answer
                } else {
                    assert!(request.starts_with("POST "));
                    assert!(
                        !require_copy.load(Ordering::SeqCst) || flushed_copy.load(Ordering::SeqCst),
                        "acknowledgment must follow output flush"
                    );
                    json!({"read_through": body["through"]})
                };
                seen.lock().unwrap().push((request, body));
                let text = answer.to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
            }
        });
        Self {
            addr,
            token,
            stop,
            flushed,
            require_flush,
            requests,
            thread: Some(thread),
        }
    }

    fn client(&self) -> Client {
        Client::new(
            &Endpoint::parse(&format!("http://{}", self.addr)).unwrap(),
            &Channel::parse(CHANNEL).unwrap(),
            &self.token,
        )
    }

    fn home(&self) -> PathBuf {
        let home = std::env::temp_dir().join(format!("coor-inbox-test-{}", unique()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("config.toml"),
            format!(
                "worker_url = \"http://{}\"\nchannel = \"{CHANNEL}\"\ngroups = [\"worker\"]\n",
                self.addr
            ),
        )
        .unwrap();
        let credential = self.token.authorization();
        common::write_credentials(
            &home,
            &format!(
                "token = {:?}\n",
                credential.strip_prefix("Bearer ").unwrap()
            ),
            0o600,
        );
        home
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

struct Output {
    bytes: Vec<u8>,
    flushed: Arc<AtomicBool>,
    fail_write: bool,
    fail_flush: bool,
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.fail_write {
            return Err(io::Error::other("generated output failure"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.fail_flush {
            return Err(io::Error::other("generated flush failure"));
        }
        self.flushed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn inbox_flushes_output_before_acknowledgment() {
    let mock = Mock::start(vec![page(vec![envelope(1)], 3)]);
    mock.require_flush.store(true, Ordering::SeqCst);
    let mut out = Output {
        bytes: Vec::new(),
        flushed: mock.flushed.clone(),
        fail_write: false,
        fail_flush: false,
    };
    assert_eq!(
        inbox::deliver(
            &mock.client(),
            &Channel::parse(CHANNEL).unwrap(),
            &["worker".into()],
            &mut out
        )
        .unwrap(),
        1
    );
    assert_eq!(
        common::run::seqs_of(&String::from_utf8(out.bytes).unwrap()),
        [1]
    );
    let requests = mock.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0]
        .0
        .starts_with("GET /v1/channels/example/repo/inbox?group=worker "));
    assert!(requests[1]
        .0
        .starts_with("POST /v1/channels/example/repo/inbox "));
    assert_eq!(requests[1].1, json!({"through": 3}));
}

#[test]
fn failed_output_never_acknowledges_the_page() {
    for (fail_write, fail_flush) in [(true, false), (false, true)] {
        let mock = Mock::start(vec![page(vec![envelope(1)], 1)]);
        let mut out = Output {
            bytes: Vec::new(),
            flushed: mock.flushed.clone(),
            fail_write,
            fail_flush,
        };
        assert!(inbox::deliver(
            &mock.client(),
            &Channel::parse(CHANNEL).unwrap(),
            &[],
            &mut out
        )
        .is_err());
        assert_eq!(mock.requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn invalid_message_pages_have_no_output_or_acknowledgment() {
    let mut wrong_channel = envelope(2);
    wrong_channel["channel"] = json!("example/other");
    let mut bad_message = envelope(2);
    bad_message["body"] = json!(4);
    for invalid in [
        page(vec![envelope(1), bad_message], 2),
        page(vec![envelope(1), wrong_channel], 2),
        page(vec![envelope(1), envelope(1)], 2),
        page(vec![envelope(2)], 1),
        json!({"messages": [], "through": -1}),
        json!({"through": 0}),
    ] {
        let mock = Mock::start(vec![invalid]);
        let mut out = Vec::new();
        assert!(inbox::deliver(
            &mock.client(),
            &Channel::parse(CHANNEL).unwrap(),
            &[],
            &mut out
        )
        .is_err());
        assert!(out.is_empty());
        assert_eq!(mock.requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn inbox_command_reads_and_acknowledges_all_pages() {
    let mock = Mock::start(vec![
        page((1..=100).map(envelope).collect(), 100),
        page(vec![envelope(101)], 101),
    ]);
    let home = mock.home();
    let result = common::run::coor(&home, &["inbox"]);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(result.seqs(), (1..=101).collect::<Vec<_>>());
    let requests = mock.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[1].1, json!({"through": 100}));
    assert_eq!(requests[3].1, json!({"through": 101}));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn inbox_help_needs_no_settings_or_credential() {
    let home = std::env::temp_dir().join(format!("coor-inbox-help-{}", unique()));
    let result = common::run::coor(&home, &["inbox", "--help"]);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert!(result.stdout.contains("Usage: coor inbox"));
    assert!(!home.exists());
}

#[test]
fn replay_page_preserves_the_unread_direct_message_position() {
    let page =
        coor::http::parse_page(&json!({"messages": [], "last_seq": 8, "inbox_after": 2})).unwrap();
    assert_eq!(page.inbox_after, Some(2));
    let page =
        coor::http::parse_page(&json!({"messages": [], "last_seq": 8, "inbox_after": 0})).unwrap();
    assert_eq!(page.inbox_after, Some(0));
    let legacy = coor::http::parse_page(&json!({"messages": [], "last_seq": 8})).unwrap();
    assert_eq!(legacy.inbox_after, None);
}
