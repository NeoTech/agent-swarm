//! Local HTTP checks of the broker feature check of NeoTech/agent-swarm#276 (docs/protocol.md, section 12): one health answer from a plain TCP listener.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use coor::endpoint::Endpoint;
use coor::error::{CoorError, EXIT_UNSUPPORTED};
use coor::features::require_on;

/// The longest time the test server waits for the client.
const SERVER_WAIT: Duration = Duration::from_secs(10);

/// Accept one connection, or panic after `SERVER_WAIT`, so a client that
/// never connects fails the test and does not hang it.
fn accept_within(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + SERVER_WAIT;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(SERVER_WAIT)).unwrap();
                stream.set_write_timeout(Some(SERVER_WAIT)).unwrap();
                return stream;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "the client did not connect in {SERVER_WAIT:?}"
                );
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("accept failed: {e}"),
        }
    }
}

/// Answer one `GET /health` with `body`, and give back the request line.
fn serve_health(body: &'static str) -> (Endpoint, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let mut stream = accept_within(&listener);
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "the request ended before its headers");
            request.extend_from_slice(&buf[..n]);
        }
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(answer.as_bytes()).unwrap();
        let text = String::from_utf8(request).unwrap();
        text.lines().next().unwrap_or_default().to_string()
    });
    let endpoint = Endpoint::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    (endpoint, handle)
}

#[test]
fn a_listed_feature_passes_with_the_health_value() {
    let (endpoint, server) = serve_health(
        r#"{"ok":true,"service":"coor","protocol":1,"version":"0.1.6","features":["preflight","status"]}"#,
    );
    let health = require_on(&endpoint, "status").unwrap();
    assert_eq!(health["version"], "0.1.6");
    assert_eq!(server.join().unwrap(), "GET /health HTTP/1.1");
}

#[test]
fn a_missing_feature_is_skipped_with_exit_code_3() {
    let (endpoint, server) = serve_health(
        r#"{"ok":true,"service":"coor","protocol":1,"version":"0.1.4","features":["preflight"]}"#,
    );
    let err = require_on(&endpoint, "status").unwrap_err();
    server.join().unwrap();
    assert_eq!(
        err,
        CoorError::Unsupported("broker v0.1.4 has no 'status': skipped".into())
    );
    assert_eq!(err.exit_code(), EXIT_UNSUPPORTED);
}

#[test]
fn an_older_broker_without_the_list_passes() {
    let (endpoint, server) =
        serve_health(r#"{"ok":true,"service":"coor","protocol":1,"version":"0.1.3"}"#);
    assert!(require_on(&endpoint, "status").is_ok());
    server.join().unwrap();
}

#[test]
fn the_protocol_check_runs_before_the_feature_check() {
    let (endpoint, server) = serve_health(
        r#"{"ok":true,"service":"coor","protocol":2,"version":"2.0.0","features":["status"]}"#,
    );
    let err = require_on(&endpoint, "status").unwrap_err();
    server.join().unwrap();
    assert!(matches!(err, CoorError::Version(_)), "{err:?}");
}
