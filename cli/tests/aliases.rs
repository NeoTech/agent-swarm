//! Alias administration and presence display against a loopback HTTP mock; RFC 9110 and docs/protocol.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::cloudflare_wire::read_request;
use common::install::{fake_token, temp_dir};
use common::run::{coor, write_credentials};
use serde_json::{json, Value};
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

#[test]
fn aliases_use_channel_admin_credentials_and_who_keeps_ids() {
    let home = temp_dir("aliases");
    let token = fake_token();
    write_credentials(&home, &format!("token = \"{token}\"\n"), 0o600);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!(
            "worker_url = \"http://{}\"\nchannel = \"example/project\"\n",
            listener.local_addr().unwrap()
        ),
    )
    .unwrap();
    let handle = std::thread::spawn(move || {
        let mut name = None;
        for step in 0..6 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_request(&mut stream).unwrap();
            if step == 4 {
                // Issue #275: `coor who` reads the update target from public health, without a token.
                assert_eq!(request.path, "/health");
                assert_eq!(request.header("authorization"), None);
            } else {
                assert!(
                    request.header("authorization") == Some(format!("Bearer {token}").as_str())
                );
            }
            let body = if step < 3 {
                assert_eq!(request.path, "/v1/channels/example/project/aliases");
                if request.method == "POST" {
                    let input = request.json();
                    assert_eq!(input["agent_id"], "gh-123");
                    name = input["name"].as_str().map(str::to_owned);
                    input
                } else {
                    assert_eq!(request.method, "GET");
                    json!({"aliases":[{"agent_id":"gh-123","name":name}]})
                }
            } else if step == 4 {
                json!({"ok":true, "version":"0.2.0"})
            } else {
                assert_eq!(request.path, "/v1/channels/example/project/presence");
                json!({"streams":[{"agent_id":"gh-123.session", "display_name":"Pilot (session)", "role":"worker", "connected_at":null, "last_seen":null, "streams":1, "stale":null, "client_version":"0.1.0"}]})
            }.to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        assert_eq!(name, None);
    });
    for (args, expected) in [
        (
            vec!["admin", "alias", "set", "gh-123", "Pilot"],
            "Alias saved.",
        ),
        (vec!["admin", "alias", "list"], "gh-123\tPilot"),
        (vec!["admin", "alias", "remove", "gh-123"], "Alias saved."),
    ] {
        let result = coor(&home, &args);
        assert_eq!(result.code, Some(0), "{}", result.stderr);
        assert!(result.stdout.contains(expected), "{}", result.stdout);
    }
    let result = coor(&home, &["who"]);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    let row = result.stdout.lines().nth(1).unwrap_or_default();
    assert!(
        row.starts_with("Pilot (session) [gh-123.session]"),
        "{}",
        result.stdout
    );
    // Issue #275: the VERSION column compares the client with the broker version.
    assert!(
        row.ends_with("update: v0.1.0 → v0.2.0"),
        "{}",
        result.stdout
    );
    let result = coor(&home, &["who", "--json"]);
    assert_eq!(result.code, Some(0));
    let body: Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(body["streams"][0]["agent_id"], "gh-123.session");
    assert_eq!(body["streams"][0]["display_name"], "Pilot (session)");
    assert_eq!(body["streams"][0]["client_version"], "0.1.0");
    handle.join().unwrap();
    std::fs::remove_dir_all(home).unwrap();
}
