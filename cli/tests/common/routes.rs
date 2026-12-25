//! A small route mock for the `--jq` tests of #393: one fixed JSON answer for each route of docs/protocol.md that a test names, over HTTP/1.1 (RFC 9110) on 127.0.0.1.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::run::{coor, credentials_for, Run};
use super::Broker;

/// A mock broker: the first route whose text is in the request line gives the answer.
pub struct Mock {
    pub url: String,
    pub requests: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Mock {
    pub fn start(routes: Vec<(&'static str, Value)>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut head = Vec::new();
                let mut byte = [0u8];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read_exact(&mut byte).is_err() {
                        break;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let line = head.lines().next().unwrap_or("").to_string();
                let length = head
                    .lines()
                    .find_map(|l| {
                        let (key, value) = l.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                let _ = stream.read_exact(&mut body);
                let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let answer = routes
                    .iter()
                    .find(|(route, _)| line.contains(route))
                    .map(|(_, answer)| answer.clone());
                let (status, text) = match answer {
                    Some(answer) => (200, answer.to_string()),
                    None => (
                        404,
                        json!({"error": {"code": "not_found", "message": "no route"}}).to_string(),
                    ),
                };
                if !line.contains("/health") {
                    seen.lock().unwrap().push((line, body));
                }
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            }
        });
        Mock { url, requests }
    }

    /// The request lines, without the health reads.
    pub fn lines(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|(line, _)| line.clone())
            .collect()
    }
}

/// The health answer of a broker with the features `host-metrics` and `models`.
pub fn health() -> (&'static str, Value) {
    (
        "/health",
        json!({"ok": true, "service": "coor", "protocol": coor::PROTOCOL_VERSION,
            "protocols": [coor::PROTOCOL_VERSION], "features": ["host-metrics", "models"]}),
    )
}

/// A settings folder with a token; the commands get the mock URL with `--worker-url`.
pub fn home(broker: &Broker) -> PathBuf {
    broker.home("m5-scout-3")
}

/// Run coor against the mock.
pub fn run(home: &Path, mock: &Mock, args: &[&str]) -> Run {
    credentials_for(home, &mock.url);
    let mut all = args.to_vec();
    all.extend(["--worker-url", &mock.url]);
    coor(home, &all)
}

/// Exit 0 and exactly this stdout.
pub fn ok(run: &Run, stdout: &str) {
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, stdout, "{}", run.stderr);
}
