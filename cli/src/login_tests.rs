//! GitHub device login tests from GitHub OAuth device-flow documentation and RFC 9112.

use super::*;
use crate::login_device::{poll, Poll};
use std::cell::Cell;
use std::time::Duration;

#[test]
fn device_flow_polls_at_the_required_interval_and_shows_only_the_user_code() {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    let suffix: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let device_code = format!("device-{suffix}");
    let access_token = format!("gho_{suffix}");
    let calls = Cell::new(0);
    let github = |path: &str, form: &[(&str, &str)]| {
        let call = calls.get();
        calls.set(call + 1);
        if call == 0 {
            assert_eq!(path, "login/device/code");
            assert!(form.contains(&("client_id", "public-client")));
            assert!(form.contains(&("scope", "")));
            Ok(json!({
                "device_code": device_code, "user_code": "ABCD-WXYZ",
                "verification_uri": "https://github.com/login/device",
                "expires_in": 900, "interval": 5
            }))
        } else {
            assert_eq!(path, "login/oauth/access_token");
            assert!(form.contains(&("device_code", device_code.as_str())));
            Ok(match call {
                1 => json!({"error": "authorization_pending"}),
                2 => json!({"error": "slow_down"}),
                _ => json!({"access_token": access_token}),
            })
        }
    };
    let mut waits = Vec::new();
    let mut output = Vec::new();
    let found = device_flow(github, "public-client", "", &mut output, |interval| {
        waits.push(interval.as_secs());
    })
    .unwrap();
    assert!(found.access.authorization() == format!("Bearer {access_token}"));
    assert_eq!(waits, [5, 5, 10]);
    let output = String::from_utf8(output).unwrap();
    assert_eq!(
        output,
        "Open https://github.com/login/device and enter this code:\n\n    ABCD-WXYZ\n\n"
    );
    assert!(!output.contains(&suffix));
}

#[test]
fn rejects_denial_bad_options_and_plain_http_without_a_network_call() {
    assert!(poll(&json!({"error": "access_denied"})).is_err());
    assert!(poll(&json!({"error": "expired_token"})).is_err());
    assert!(parse(&["--role".into(), "admin".into()]).is_err());
    let flags = ["--worker-url", "http://localhost", "--channel", "test/repo"].map(String::from);
    let home = std::env::temp_dir().join(format!("coor-login-{}", std::process::id()));
    let env = |key: &str| (key == "COOR_HOME").then(|| home.to_string_lossy().into_owned());
    assert!(
        matches!(run(&flags, &env, &mut Vec::new()), Err(CoorError::Config(text)) if text.contains("HTTPS"))
    );
}

// Capture the request without calling GitHub or loading any credentials.
fn mock(body: String, status: u16) -> (String, std::thread::JoinHandle<String>) {
    use std::io::Read;
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut stream = crate::test_accept::accept_within_limit(&listener);
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            request.push(byte[0]);
        }
        let head = String::from_utf8(request.clone()).unwrap();
        let length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).unwrap();
        request.extend(bytes);
        write!(stream, "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        String::from_utf8(request).unwrap()
    });
    (base, thread)
}

#[test]
fn device_request_uses_github_path_and_a_length_delimited_form() {
    for scope in ["", "repo"] {
        let (base, server) = mock(
            json!({
                "device_code": "unused", "user_code": "ABCD-WXYZ",
                "verification_uri": "https://github.com/login/device",
                "expires_in": 1, "interval": 1
            })
            .to_string(),
            200,
        );
        let agent = crate::http::agent();
        let mut output = Vec::new();
        let _ = device_flow(
            |path, form| github_request(&agent, &base, path, form),
            "public.client",
            scope,
            &mut output,
            |_| {},
        );
        let request = server.join().unwrap();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /login/device/code HTTP/1.1\r\n"));
        let head = format!("{head}\r\n").to_ascii_lowercase();
        assert!(head.contains("\r\naccept: application/json\r\n"));
        assert!(head.contains("\r\ncontent-type: application/x-www-form-urlencoded\r\n"));
        assert!(head.contains(&format!("\r\ncontent-length: {}\r\n", body.len())));
        assert!(!head.contains("transfer-encoding"));
        assert_eq!(body, format!("client_id=public.client&scope={scope}"));
    }
}

#[test]
fn private_scope_requires_an_explicit_login_option() {
    assert!(!parse(&[]).unwrap().private_repo);
    assert!(parse(&["--private-repo".into()]).unwrap().private_repo);
    assert!(
        parse(&["--refresh".into(), "--private-repo".into()])
            .unwrap()
            .private_repo
    );
    assert!(parse(&["--private-repo".into(), "--private-repo".into()]).is_err());
}

#[test]
fn non_success_response_shows_only_github_error_fields() {
    let (base, server) = mock(
        json!({
            "error": "incorrect_client_credentials",
            "error_description": "The client_id passed is incorrect.",
            "extra": "private response data"
        })
        .to_string(),
        422,
    );
    let error = github_request(&crate::http::agent(), &base, "login/device/code", &[])
        .unwrap_err()
        .to_string();
    server.join().unwrap();
    assert!(error.contains("HTTP 422"));
    assert!(error.contains("incorrect_client_credentials"));
    assert!(error.contains("The client_id passed is incorrect."));
    assert!(!error.contains("private response data"));
}

#[test]
fn polling_accepts_only_github_user_access_tokens() {
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes).unwrap();
    let suffix: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    for prefix in ["gho_", "ghu_"] {
        let value = json!({"access_token": format!("{prefix}{suffix}")});
        assert!(matches!(poll(&value), Ok(Poll::Token(_))));
    }
    for prefix in ["ghr_", "ghs_", "ghp_", "github_pat_", ""] {
        assert!(poll(&json!({"access_token": format!("{prefix}{suffix}")})).is_err());
    }
}

#[test]
fn token_request_encodes_the_device_grant_as_a_length_delimited_form() {
    let (base, server) = mock("{}".into(), 200);
    github_request(
        &crate::http::agent(),
        &base,
        "login/oauth/access_token",
        &[
            ("client_id", "public.client"),
            ("device_code", "encoding +&=/test"),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )
    .unwrap();
    let request = server.join().unwrap();
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /login/oauth/access_token HTTP/1.1\r\n"));
    assert!(!head.to_ascii_lowercase().contains("transfer-encoding"));
    assert_eq!(body, "client_id=public.client&device_code=encoding+%2B%26%3D%2Ftest&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code");
}

#[test]
fn github_error_details_are_bounded_and_stay_on_one_line() {
    let (base, server) = mock(
        json!({
            "error": "invalid_request\n", "error_description": "x".repeat(2000)
        })
        .to_string(),
        400,
    );
    let error = github_request(&crate::http::agent(), &base, "login/device/code", &[])
        .unwrap_err()
        .to_string();
    server.join().unwrap();
    assert!(error.contains("invalid_request"));
    assert!(!error.contains('\n'));
    assert!(error.len() < 1200);
}

#[test]
fn invalid_error_bodies_keep_the_http_status_and_broker_errors_stay_private() {
    for body in [
        "not JSON".to_string(),
        "x".repeat(16_385),
        json!({"error": 42, "error_description": null}).to_string(),
    ] {
        let (base, server) = mock(body, 422);
        let error = github_request(&crate::http::agent(), &base, "login/device/code", &[])
            .unwrap_err()
            .to_string();
        server.join().unwrap();
        assert!(error.ends_with("GitHub refused login (HTTP 422 Unprocessable Entity)"));
    }
    let (base, server) = mock(json!({"error": "private broker data"}).to_string(), 403);
    let error = response(crate::http::agent().get(&base).call(), "broker")
        .unwrap_err()
        .to_string();
    server.join().unwrap();
    assert!(error.contains("HTTP 403"));
    assert!(!error.contains("private broker data"));
}

use crate::issued::tests::{assert_self_revoke, broker, new_token, revoked, settings};

/// `coor login` and `coor login --refresh` (#254): a credentials file that
/// cannot be written revokes the new token, for an agent and a console.
#[test]
fn a_login_that_cannot_store_its_token_revokes_it() {
    for console in [false, true] {
        let token = new_token();
        let (base, server) = broker(vec![revoked(&token)]);
        let settings = settings(&base);
        // A file where the home folder must be: the store fails.
        std::fs::write(&settings.home, "").unwrap();
        crate::issued::track(&settings.endpoint, &settings.channel, &token);
        let identity = Identity {
            agent: "gh-1".into(),
            role: if console { "console" } else { "worker" }.into(),
            token: token.clone(),
        };
        assert!(save(&settings, console, &identity).is_err());
        drop(identity);
        assert_self_revoke(&server.join().unwrap()[0], &token);
        std::fs::remove_file(&settings.home).unwrap();
    }
}

fn grant(refresh: Option<&str>) -> Grant {
    Grant {
        access: Token::new("gho_test-only-github-token").unwrap(),
        refresh: refresh.map(|text| Token::new(text).unwrap()),
    }
}

/// The broker answer of the login exchange, with the token of the test.
fn login_answer(token: &Token, agent: &str, role: &str) -> (u16, String) {
    let text = &token.authorization()[7..];
    (
        201,
        json!({"token": text, "agent": agent, "role": role}).to_string(),
    )
}

/// A broker answer with a token but no valid agent or role revokes the token
/// before the error (#254). A complete answer is revoked when it is dropped.
#[test]
fn an_incomplete_or_dropped_login_answer_revokes_its_token() {
    for (agent, role, complete) in [
        ("not-github", "worker", false),
        ("gh-1", "admin", false),
        ("gh-1", "worker", true),
    ] {
        let token = new_token();
        let (base, server) = broker(vec![login_answer(&token, agent, role), revoked(&token)]);
        let settings = settings(&base);
        let url = settings
            .endpoint
            .http_url(&settings.channel, "login")
            .unwrap();
        let github = grant(None);
        let result = exchange(
            &crate::http::agent(),
            &settings,
            &url,
            github,
            None,
            None,
            None,
        );
        match result {
            Ok(identity) => {
                assert!(complete);
                assert_eq!(
                    (identity.agent.as_str(), identity.role.as_str()),
                    (agent, role)
                );
            }
            Err(err) => assert!(!complete && matches!(err, CoorError::Protocol(_))),
        }
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("POST /v1/channels/example/repo/login HTTP/1.1"));
        assert_self_revoke(&requests[1], &token);
    }
}

/// An account with read access only to a public repository (#336): the
/// broker records an access request and issues no token. The CLI shows a
/// fixed text with the approve command, and a refusal code of the broker
/// gets a fixed text too. Nothing is revoked: there is no token.
#[test]
fn an_access_request_answer_is_an_error_with_the_next_step() {
    let pending =
        json!({"access": "pending", "login": "OutsideUser", "role": "worker", "agent": "gh-777"});
    let waiting = json!({"error": {"code": "access_pending", "message": "private broker data"}});
    for (status, body, text) in [
        (202, pending, "coor admin access approve OutsideUser"),
        (409, waiting, "waits for an admin"),
    ] {
        let (base, server) = broker(vec![(status, body.to_string())]);
        let settings = settings(&base);
        let url = settings
            .endpoint
            .http_url(&settings.channel, "login")
            .unwrap();
        let github = grant(None);
        let result = exchange(
            &crate::http::agent(),
            &settings,
            &url,
            github,
            None,
            None,
            None,
        );
        let Err(CoorError::Refused {
            status: got,
            code,
            message,
        }) = result
        else {
            panic!("an access answer must be a refusal");
        };
        assert_eq!((got, code.as_str()), (status, "access_pending"));
        assert!(message.contains(text), "{message}");
        assert!(!message.contains("private"));
        assert_eq!(server.join().unwrap().len(), 1);
    }
}
