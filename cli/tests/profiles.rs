//! Agent profile CLI calls against a loopback RFC 9110 mock; temp credentials only.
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
fn profile_commands_send_validated_fields_and_use_private_credentials() {
    let home = temp_dir("profiles");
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
    let server = std::thread::spawn(move || {
        for step in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_request(&mut stream).unwrap();
            assert!(request.header("authorization") == Some(format!("Bearer {token}").as_str()));
            let body = match step {
                0 => {
                    assert_eq!(request.path,"/v1/channels/example/project/profiles");
                    assert_eq!(request.json(),json!({"agent_id":"worker","name":"Pilot","owner":"ExampleUser","contact":"hello@example.invalid","purpose":"Build","groups":["build","test"]}));
                    json!({"agent_id":"worker"})
                }
                1 | 2 => {
                    assert_eq!(request.method,"GET");
                    assert_eq!(request.path,if step == 1 {"/v1/channels/example/project/profiles?agent_id=worker"} else {"/v1/channels/example/project/profiles"});
                    json!({"profiles":[{"agent_id":"worker","owner":"exampleuser"}]})
                }
                3 => {
                    assert_eq!(request.path,"/v1/channels/example/project/profile");
                    assert_eq!(request.json(),json!({"agent_id":"worker","purpose":"Tests"}));
                    json!({"agent_id":"worker"})
                }
                _ => {
                    assert_eq!(request.path,"/v1/channels/example/project/tokens");
                    assert_eq!(request.json()["owner"],"ExampleUser");
                    json!({"token_id":"0123456789abcdef","token":fake_token()})
                }
            }.to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let issued = home.join("issued.credentials");
    for args in [
        vec![
            "admin",
            "profile",
            "set",
            "worker",
            "--name",
            "Pilot",
            "--owner",
            "ExampleUser",
            "--contact",
            "hello@example.invalid",
            "--purpose",
            "Build",
            "--group",
            "build",
            "--group",
            "test",
        ],
        vec!["admin", "profile", "show", "worker"],
        vec!["admin", "profile", "list"],
        vec!["profile", "set", "worker", "--purpose", "Tests"],
        vec![
            "token",
            "issue",
            "worker",
            "--owner",
            "ExampleUser",
            "--out",
            issued.to_str().unwrap(),
        ],
    ] {
        let result = coor(&home, &args);
        assert_eq!(result.code, Some(0), "{}", result.stderr);
        assert!(!result.stdout.contains("coor1."));
        assert!(!result.stderr.contains("coor1."));
    }
    server.join().unwrap();
    std::fs::remove_dir_all(home).unwrap();
}
