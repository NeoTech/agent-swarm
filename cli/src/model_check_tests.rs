//! Tests of the endpoint check and the `[model]` table (NeoTech/agent-swarm#355): a stub OpenAI-compatible server on a free local port; no model server, no network outside 127.0.0.1.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::model::{summary_table, PresenceModel};
use crate::model_check::{
    check, endpoint_ok, health, load, preflight_step, report_value, Down, ModelConfig,
};
use crate::preflight::Outcome;

const LIMIT: Duration = Duration::from_millis(800);
/// The limit of a check against a closed port: Windows answers a refused loopback connect only after about 2 s.
const CLOSED_LIMIT: Duration = Duration::from_secs(5);
const MODELS: &str = r#"{"object":"list","data":[{"id":"qwen3-35b-a3b","object":"model"},{"id":"other","object":"model"}]}"#;

/// A stub server that answers each of `count` connections with `answer` (status line, headers and body).
fn stub(listener: TcpListener, answer: String, count: usize) -> JoinHandle<()> {
    std::thread::spawn(move || {
        for _ in 0..count {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            assert!(request.starts_with(b"GET /v1/models HTTP/1.1\r\n"));
            let _ = socket.write_all(answer.as_bytes());
        }
    })
}

fn http(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn free_listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a free port");
    let address = listener.local_addr().expect("local address").to_string();
    (listener, address)
}

#[test]
fn a_port_open_and_the_model_listed_is_healthy() {
    let (listener, address) = free_listener();
    let server = stub(listener, http("200 OK", "application/json", MODELS), 1);
    assert_eq!(check(&address, "qwen3-35b-a3b", LIMIT), Ok(()));
    server.join().expect("stub server");
}

#[test]
fn a_chunked_answer_is_read() {
    let (listener, address) = free_listener();
    let (first, second) = MODELS.split_at(20);
    let answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
        first.len(),
        second.len()
    );
    let server = stub(listener, answer, 1);
    assert_eq!(check(&address, "qwen3-35b-a3b", LIMIT), Ok(()));
    server.join().expect("stub server");
}

#[test]
fn b_nothing_on_the_port_is_port_closed() {
    let (listener, address) = free_listener();
    drop(listener);
    assert_eq!(
        check(&address, "qwen3-35b-a3b", CLOSED_LIMIT),
        Err(Down::PortClosed)
    );
}

#[test]
fn c_a_server_that_is_not_openai_compatible_is_refused() {
    for answer in [
        http("404 Not Found", "text/plain", "not found"),
        http("200 OK", "text/html", "<html>router login</html>"),
        http(
            "200 OK",
            "application/json",
            r#"{"models":["qwen3-35b-a3b"]}"#,
        ),
        "SSH-2.0-OpenSSH_9.6\r\n".to_owned(),
    ] {
        let (listener, address) = free_listener();
        let server = stub(listener, answer.clone(), 1);
        assert_eq!(
            check(&address, "qwen3-35b-a3b", LIMIT),
            Err(Down::NotOpenAi),
            "{answer}"
        );
        server.join().expect("stub server");
    }
}

#[test]
fn d_a_model_id_that_is_not_listed_is_model_not_served() {
    let (listener, address) = free_listener();
    let server = stub(listener, http("200 OK", "application/json", MODELS), 1);
    assert_eq!(
        check(&address, "llama-70b", LIMIT),
        Err(Down::ModelNotServed)
    );
    server.join().expect("stub server");
}

#[test]
fn e_a_port_that_accepts_but_does_not_answer_is_timeout() {
    // The listener is never accepted from: the kernel completes the connection, and no byte comes back.
    let (_kept_open, address) = free_listener();
    let start = Instant::now();
    assert_eq!(
        check(&address, "qwen3-35b-a3b", Duration::from_millis(300)),
        Err(Down::Timeout)
    );
    // The time limit holds: the check does not hang.
    assert!(start.elapsed() < Duration::from_secs(3));
    // An answer that stops in the middle also ends at the limit (a new listener, so the stub gets this check).
    let (listener, address) = free_listener();
    let silent = std::thread::spawn(move || {
        if let Ok((mut socket, _)) = listener.accept() {
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\n\r\n{\"data\"");
            std::thread::sleep(Duration::from_millis(900));
        }
    });
    assert_eq!(
        check(&address, "qwen3-35b-a3b", Duration::from_millis(300)),
        Err(Down::Timeout)
    );
    silent.join().expect("silent server");
}

#[test]
fn a_server_that_keeps_the_connection_open_after_the_answer_is_healthy() {
    // The server ignores `Connection: close`: the check stops at Content-Length (and at the last chunk), not at EOF.
    let (first, second) = MODELS.split_at(20);
    let chunked = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
        first.len(),
        second.len()
    );
    for answer in [http("200 OK", "application/json", MODELS), chunked] {
        let (listener, address) = free_listener();
        let server = std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut byte = [0u8; 1];
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                    request.push(byte[0]);
                }
                let _ = socket.write_all(answer.as_bytes());
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
        let start = Instant::now();
        assert_eq!(
            check(&address, "qwen3-35b-a3b", Duration::from_secs(1)),
            Ok(())
        );
        assert!(start.elapsed() < Duration::from_millis(900));
        server.join().expect("open server");
    }
}

#[test]
fn f_the_endpoint_comes_back_and_the_check_is_up_again() {
    let (listener, address) = free_listener();
    drop(listener);
    let model = ModelConfig {
        local: true,
        id: "qwen3-35b-a3b".into(),
        endpoint: Some(address.clone()),
        timeout: CLOSED_LIMIT,
        key: None,
    };
    let down = health(&model);
    assert_eq!(down, Err(Down::PortClosed));
    assert_eq!(
        report_value(&model, &down)["endpoint_reason"],
        "port closed"
    );
    // The server starts again on the same port: the next heartbeat (preflight round) is up.
    let listener = TcpListener::bind(&address).expect("bind the same port again");
    let server = stub(listener, http("200 OK", "application/json", MODELS), 1);
    let up = health(&model);
    assert_eq!(up, Ok(()));
    assert_eq!(
        report_value(&model, &up),
        json!({"class": "local", "id": "qwen3-35b-a3b", "endpoint": address, "endpoint_state": "up"})
    );
    server.join().expect("stub server");
}

#[test]
#[ignore = "asks the system resolver, which can use the network"]
fn an_unknown_host_is_host_not_found() {
    assert_eq!(
        check("no-such-host.invalid:8000", "x", LIMIT),
        Err(Down::HostNotFound)
    );
}

fn config(home: &std::path::Path, text: &str) {
    std::fs::write(home.join("config.toml"), text).expect("write config.toml");
}

#[test]
fn an_endpoint_with_credentials_is_refused_and_the_error_does_not_repeat_it() {
    for endpoint in [
        "user:hunter2@10.0.0.5:8000",
        "http://user:hunter2@10.0.0.5:8000",
        "key@gpu:8000",
    ] {
        let why = endpoint_ok(endpoint).expect_err(endpoint);
        assert!(why.contains("credentials"), "{why}");
        let home = crate::release::TempDir::new().expect("temp dir");
        config(
            home.path.as_path(),
            &format!("[model]\nclass = \"local\"\nid = \"q\"\nendpoint = \"{endpoint}\"\n"),
        );
        let err = load(home.path.as_path()).expect_err(endpoint).to_string();
        assert!(err.contains("credentials"), "{err}");
        assert!(!err.contains("hunter2"), "{err}");
    }
    // The same host rule as the broker (worker/src/agent_model.ts), so that the broker never refuses a model
    // that the CLI took.
    for bad in [
        "gpu.:8000",
        "-gpu:8000",
        "gpu-:8000",
        "[fe80::1%en0]:8000",
        "a..b:80",
    ] {
        assert!(endpoint_ok(bad).is_err(), "{bad}");
    }
    let long_label = format!("{}:80", "a".repeat(64));
    assert!(endpoint_ok(&long_label).is_err());
    for good in [
        "10.0.0.5:8000",
        "gpu-box.lan:1",
        "[::1]:65535",
        "localhost:8000",
    ] {
        assert_eq!(endpoint_ok(good), Ok(()), "{good}");
    }
    for bad in [
        "10.0.0.5",
        "10.0.0.5:0",
        "10.0.0.5:70000",
        "http://10.0.0.5:8000",
        "a b:80",
    ] {
        assert!(endpoint_ok(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_model_table_is_checked() {
    let home = crate::release::TempDir::new().expect("temp dir");
    assert_eq!(load(home.path.as_path()).expect("no file"), None);
    config(home.path.as_path(), "channel = \"NeoTech/Camcraft\"\n");
    assert_eq!(load(home.path.as_path()).expect("no table"), None);
    config(
        home.path.as_path(),
        "[model]\nclass = \"hosted\"\nid = \"claude-opus-5-5\"\n",
    );
    let hosted = load(home.path.as_path()).expect("hosted").expect("a model");
    assert!(!hosted.local);
    assert_eq!(health(&hosted), Ok(()));
    assert_eq!(
        report_value(&hosted, &Ok(())),
        json!({"class": "hosted", "id": "claude-opus-5-5"})
    );
    for bad in [
        "[model]\nclass = \"remote\"\nid = \"x\"\n",
        "[model]\nclass = \"hosted\"\nid = \"x\"\nendpoint = \"h:1\"\n",
        "[model]\nclass = \"local\"\nid = \"x\"\n",
        "[model]\nclass = \"local\"\nid = \"x\"\nendpoint = \"h:1\"\ntimeout = 0\n",
        "[model]\nclass = \"local\"\nid = \"x y\"\nendpoint = \"h:1\"\n",
        "[model]\nclass = \"local\"\nid = \"x\"\nendpoint = \"h:1\"\nrole = \"worker\"\n",
    ] {
        assert!(load(home.path.as_path()).is_ok());
        config(home.path.as_path(), bad);
        assert!(load(home.path.as_path()).is_err(), "{bad}");
        config(home.path.as_path(), "");
    }
}

#[test]
fn preflight_gives_wait_with_the_reason_for_a_down_endpoint() {
    let home = crate::release::TempDir::new().expect("temp dir");
    let (listener, address) = free_listener();
    drop(listener);
    config(
        home.path.as_path(),
        &format!("[model]\nclass = \"local\"\nid = \"q\"\nendpoint = \"{address}\"\ntimeout = 5\n"),
    );
    let (check, value) = preflight_step(home.path.as_path())
        .expect("config")
        .expect("a model");
    assert_eq!(
        check.outcome,
        Outcome::wait(&format!("endpoint down: {address} port closed"), Some(60))
    );
    assert_eq!(
        check.outcome.line(),
        format!("WAIT endpoint down: {address} port closed retry=60")
    );
    assert_eq!(value["endpoint_state"], "down");
}

#[test]
fn who_and_the_summary_show_the_endpoint_state() {
    let model: PresenceModel = serde_json::from_value(json!({
        "class": "local", "id": "q", "endpoint": "10.0.0.5:8000",
        "endpoint_state": "down", "endpoint_reason": "timeout"
    }))
    .expect("model");
    assert!(model.valid());
    assert_eq!(
        model.line(),
        "model: local q · endpoint down: 10.0.0.5:8000 timeout"
    );
    let answer = json!({
        "agents": [{"agent_id": "local-1", "at": "2026-12-06T10:00:00.000Z", "class": "local", "id": "q",
                    "endpoint": "10.0.0.5:8000", "endpoint_state": "up", "endpoint_reason": null}],
        "tally": [{"model_id": "q", "model_class": "local", "role": "work",
                   "task": 3, "pr": 2, "finding": 1, "rework": 0, "contradicted": 0}]
    });
    let text = summary_table(&answer).expect("table");
    assert!(text.contains("q                                 local   work                3     2        1       0             0"), "{text}");
    assert!(
        text.contains("local-1  model: local q · endpoint up: 10.0.0.5:8000"),
        "{text}"
    );
    // A control character from the broker is refused, not printed.
    let bad = json!({"agents": [], "tally": [{"model_id": "q\u{1b}[2J", "model_class": "local", "role": "work",
        "task": 0, "pr": 0, "finding": 0, "rework": 0, "contradicted": 0}]});
    assert!(summary_table(&bad).is_err());
}

#[test]
fn a_connection_to_the_stub_closes_cleanly() {
    // The stub helper itself: a plain connect without a request ends the accept loop without a panic.
    let (listener, address) = free_listener();
    let server = stub(listener, String::new(), 0);
    drop(TcpStream::connect(&address));
    server.join().expect("stub server");
}
