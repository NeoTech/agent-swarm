//! `coor admin console allow|deny|list` against a loopback HTTP mock (NeoTech/agent-swarm#121); RFC 9110 and docs/protocol.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::cloudflare_wire::read_request;
use common::install::{fake_token, temp_dir};
use common::run::{coor, write_credentials};
use serde_json::json;
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

#[test]
fn console_allow_list_uses_the_admin_credential_and_the_login_console_route() {
    let home = temp_dir("console-access");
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
        let mut allowed = false;
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_request(&mut stream).unwrap();
            assert!(request.header("authorization") == Some(format!("Bearer {token}").as_str()));
            assert_eq!(request.path, "/v1/channels/example/project/login/console");
            let body = if request.method == "POST" {
                let input = request.json();
                assert_eq!(input["login"], "ExampleUser");
                let allow = input["allow"].as_bool().unwrap();
                allowed = allow;
                json!({"login": "ExampleUser", "allowed": allow, "changed": true})
            } else {
                assert_eq!(request.method, "GET");
                let logins = if allowed {
                    json!([{"login": "ExampleUser", "added_at": "2026-12-02T10:00:00.000Z", "added_by": "admin secret", "github_id": 123}])
                } else {
                    json!([])
                };
                json!({ "logins": logins })
            }
            .to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    for (args, expected) in [
        (
            vec!["admin", "console", "allow", "ExampleUser"],
            "ExampleUser is on the console allow-list.",
        ),
        (
            vec!["admin", "console", "list"],
            "ExampleUser\t123\t2026-12-02T10:00:00.000Z\tadmin secret",
        ),
        (
            vec!["admin", "console", "deny", "ExampleUser"],
            "ExampleUser is removed from the console allow-list.",
        ),
        (
            vec!["admin", "console", "list"],
            "The console allow-list is empty.",
        ),
    ] {
        let result = coor(&home, &args);
        assert_eq!(result.code, Some(0), "{}", result.stderr);
        assert!(result.stdout.contains(expected), "{}", result.stdout);
    }
    handle.join().unwrap();
    // A bad login is refused before any request: the mock is gone.
    let result = coor(&home, &["admin", "console", "allow", "bad/login"]);
    assert_ne!(result.code, Some(0));
    std::fs::remove_dir_all(home).unwrap();
}
