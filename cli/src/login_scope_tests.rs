//! The sign-in with a loopback broker and a loopback GitHub (NeoTech/agent-swarm#649); RFC 9112, GitHub docs "Authorizing OAuth apps".

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

use serde_json::json;

use crate::error::CoorError;
use crate::issued::tests::{new_token, settings};
use crate::login::{sign_in_at, GitHub, Identity};

/// A loopback server: one answer for each request. It returns the request heads.
fn serve(answers: Vec<(&'static str, String)>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut heads = Vec::new();
        for (header, body) in answers {
            let mut stream = crate::test_accept::accept_within_limit(&listener);
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let length = head
                .to_ascii_lowercase()
                .lines()
                .find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok())
                .unwrap_or(0);
            stream.read_exact(&mut vec![0; length]).unwrap();
            write!(stream, "HTTP/1.1 200 Test\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            heads.push(head);
        }
        heads
    });
    (base, thread)
}

struct Outcome {
    result: Result<Identity, CoorError>,
    /// What the user sees before the code.
    shown: String,
    broker: String,
    /// The heads of the broker requests.
    heads: Vec<String>,
}

/// Sign in. GitHub gives a token `<prefix>_...` and the header line `scopes`.
fn sign_in(prefix: &str, scopes: &'static str, private_repo: bool, sent: bool) -> Outcome {
    let token = new_token();
    let mut answers = vec![("", json!({"client_id": "Ov23.example"}).to_string())];
    if sent {
        let text = token.authorization()[7..].to_string();
        answers.push((
            "",
            json!({"token": text, "agent": "gh-1", "role": "worker"}).to_string(),
        ));
    }
    let (broker, broker_thread) = serve(answers);
    let device = json!({
        "device_code": "device", "user_code": "ABCD-WXYZ",
        "verification_uri": "https://github.com/login/device",
        "expires_in": 900, "interval": 5
    });
    let access = json!({"access_token": format!("{prefix}_test-only")});
    let (site, site_thread) = serve(vec![("", device.to_string()), ("", access.to_string())]);
    let (api, api_thread) = serve(vec![(scopes, "{}".into())]);
    let mut shown = Vec::new();
    let result = sign_in_at(
        &GitHub {
            site: &site,
            api: &api,
            wait: |_| {},
        },
        &settings(&broker),
        (None, None, None),
        false,
        private_repo,
        &mut shown,
    );
    if result.is_ok() {
        crate::issued::stored(&token);
    }
    site_thread.join().unwrap();
    let user = &api_thread.join().unwrap()[0];
    assert!(user.starts_with("GET /user HTTP/1.1\r\n"), "{user}");
    Outcome {
        result,
        shown: String::from_utf8(shown).unwrap(),
        broker,
        heads: broker_thread.join().unwrap(),
    }
}

#[test]
fn a_token_with_only_the_asked_scopes_goes_to_the_broker() {
    for (prefix, scopes, private_repo) in [
        ("gho", "X-OAuth-Scopes: \r\n", false),
        ("gho", "X-OAuth-Scopes: repo\r\n", true),
        ("gho", "X-OAuth-Scopes: \r\n", true),
        ("ghu", "", false),
    ] {
        let done = sign_in(prefix, scopes, private_repo, true);
        assert!(done.result.is_ok(), "{prefix} {scopes:?}");
        assert!(done.heads[1].starts_with("POST /v1/channels/example/repo/login "));
    }
}

#[test]
fn a_token_with_more_scopes_does_not_go_to_the_broker() {
    for (scopes, private_repo, part) in [
        ("X-OAuth-Scopes: repo\r\n", false, "--private-repo"),
        (
            "X-OAuth-Scopes: gist, read:org\r\n",
            false,
            "gist, read:org",
        ),
        ("X-OAuth-Scopes: repo, workflow\r\n", true, "more scopes"),
        (
            "X-OAuth-Scopes: \r\nX-OAuth-Scopes: gist\r\n",
            false,
            "more scopes",
        ),
        ("", false, "does not name them"),
    ] {
        // The broker has one answer only: the client ID.
        let done = sign_in("gho", scopes, private_repo, false);
        let error = done.result.err().unwrap().to_string();
        assert!(error.contains(part), "{error}");
        assert!(!error.contains("test-only"), "{error}");
        assert_eq!(done.heads.len(), 1);
        assert!(!done.heads[0].to_ascii_lowercase().contains("authorization"));
    }
}

#[test]
fn the_sign_in_shows_the_broker_and_the_app_before_the_code() {
    let done = sign_in("ghu", "", false, true);
    let line = format!(
        "Sign in to the broker {} with the GitHub app Ov23.example. The broker gets the GitHub token.\n",
        done.broker
    );
    assert!(done.shown.starts_with(&line), "{}", done.shown);
    assert!(done.shown.contains("ABCD-WXYZ"));
}
