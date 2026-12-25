//! Tests of the API key of a local model server (NeoTech/agent-swarm#355, review of #362): bearer token from RFC 6750, a stub OpenAI-compatible server on a free 127.0.0.1 port.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::credentials::{self, Token};
use crate::model_check::{check, check_with_key, health, load, preflight_step, Down};
use crate::preflight::Outcome;

const LIMIT: Duration = Duration::from_millis(800);
const KEY: &str = "sk-local-model-key-0123456789";
const MODELS: &str = r#"{"object":"list","data":[{"id":"qwen3-35b-a3b","object":"model"}]}"#;

fn answer(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A stub like vLLM with `--api-key KEY`: `200` with the list for the right bearer token, else `401`.
/// It sends each request head to the receiver.
fn keyed_stub(count: usize) -> (String, mpsc::Receiver<String>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a free port");
    let address = listener.local_addr().expect("local address").to_string();
    let (seen, heads) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for _ in 0..count {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&request).into_owned();
            let good = head.contains(&format!("\r\nAuthorization: Bearer {KEY}\r\n"));
            let reply = if good {
                answer("200 OK", MODELS)
            } else {
                answer("401 Unauthorized", r#"{"error":"Unauthorized"}"#)
            };
            let _ = socket.write_all(reply.as_bytes());
            let _ = seen.send(head);
        }
    });
    (address, heads, server)
}

fn local_config(address: &str) -> String {
    format!(
        "[model]\nclass = \"local\"\nid = \"qwen3-35b-a3b\"\nendpoint = \"{address}\"\ntimeout = 5\n"
    )
}

fn home_with(config: &str, credentials_text: Option<&str>) -> crate::release::TempDir {
    let home = crate::release::TempDir::new().expect("temp dir");
    std::fs::write(home.path.join("config.toml"), config).expect("write config.toml");
    if let Some(text) = credentials_text {
        crate::install::secret_file::replace_private(
            &home.path.join(credentials::CREDENTIALS_FILE),
            text,
        )
        .expect("write credentials");
    }
    home
}

#[test]
fn a_keyed_server_without_a_key_is_key_refused_not_another_reason() {
    let (address, _heads, server) = keyed_stub(1);
    assert_eq!(
        check(&address, "qwen3-35b-a3b", LIMIT),
        Err(Down::KeyRefused)
    );
    server.join().expect("stub server");
    assert_eq!(Down::KeyRefused.word(), "key refused");
}

#[test]
fn a_403_answer_is_key_refused() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address").to_string();
    let server = std::thread::spawn(move || {
        if let Ok((mut socket, _)) = listener.accept() {
            let mut buffer = [0u8; 1024];
            let _ = socket.read(&mut buffer);
            let _ = socket.write_all(answer("403 Forbidden", "{}").as_bytes());
        }
    });
    assert_eq!(
        check(&address, "qwen3-35b-a3b", LIMIT),
        Err(Down::KeyRefused)
    );
    server.join().expect("stub server");
}

#[test]
fn the_right_key_is_sent_as_a_bearer_token_and_the_check_is_up() {
    let (address, heads, server) = keyed_stub(2);
    let key = Token::new(KEY).expect("key");
    assert_eq!(
        check_with_key(&address, "qwen3-35b-a3b", LIMIT, Some(&key)),
        Ok(())
    );
    let wrong = Token::new("sk-wrong").expect("key");
    assert_eq!(
        check_with_key(&address, "qwen3-35b-a3b", LIMIT, Some(&wrong)),
        Err(Down::KeyRefused)
    );
    server.join().expect("stub server");
    let first = heads.recv().expect("first request");
    assert!(first.starts_with("GET /v1/models HTTP/1.1\r\n"));
    assert!(first.contains(&format!("Authorization: Bearer {KEY}\r\n")));
}

#[test]
fn the_key_comes_from_the_credentials_file_and_never_goes_into_the_report() {
    let (address, _heads, server) = keyed_stub(2);
    let home = home_with(
        &local_config(&address),
        Some(&format!("token = \"coor-token\"\nmodel_key = \"{KEY}\"\n")),
    );
    let model = load(home.path.as_path()).expect("config").expect("a model");
    assert!(!format!("{model:?}").contains(KEY), "Debug shows the key");
    assert_eq!(health(&model), Ok(()));
    let (step, value) = preflight_step(home.path.as_path())
        .expect("config")
        .expect("a model");
    assert_eq!(step.outcome, Outcome::Ready(crate::preflight::Level::Full));
    // The report to the broker and the check line have no key.
    assert!(!value.to_string().contains(KEY));
    assert!(!step.detail.contains(KEY));
    server.join().expect("stub server");
}

#[test]
fn no_key_in_the_credentials_gives_wait_key_refused_for_a_keyed_server() {
    let (address, _heads, server) = keyed_stub(1);
    let home = home_with(&local_config(&address), None);
    let (step, value) = preflight_step(home.path.as_path())
        .expect("config")
        .expect("a model");
    assert_eq!(
        step.outcome.line(),
        format!("WAIT endpoint down: {address} key refused retry=60")
    );
    assert_eq!(value["endpoint_reason"], "key refused");
    server.join().expect("stub server");
}

#[test]
fn a_bad_model_key_is_refused_and_the_error_does_not_repeat_it() {
    let home = home_with(
        "[model]\nclass = \"local\"\nid = \"q\"\nendpoint = \"127.0.0.1:9\"\n",
        Some("token = \"coor-token\"\nmodel_key = \"sk-secret has a space\"\n"),
    );
    let err = load(home.path.as_path())
        .expect_err("a bad key")
        .to_string();
    assert!(err.contains("model_key"), "{err}");
    assert!(
        !err.contains("sk-secret"),
        "the error repeats the key: {err}"
    );
}

#[test]
fn storing_a_channel_token_keeps_the_model_key() {
    let home = home_with(
        "",
        Some(&format!("token = \"coor-token\"\nmodel_key = \"{KEY}\"\n")),
    );
    let channel = crate::channel::Channel::parse("example/repo").expect("channel");
    credentials::store_channel(
        home.path.as_path(),
        &channel,
        &crate::endpoint::Endpoint::parse("https://broker.example").expect("endpoint"),
        &Token::new("coor-other").expect("token"),
    )
    .expect("store");
    assert_eq!(
        credentials::load_model_key(home.path.as_path()).expect("read"),
        Some(Token::new(KEY).expect("key"))
    );
}
