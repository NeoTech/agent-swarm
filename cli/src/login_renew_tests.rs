//! Tests of the renewal and of the refresh token of NeoTech/agent-swarm#381, with a local mock broker (docs/protocol.md; RFC 9112).

use serde_json::{json, Value};

use super::*;
use crate::issued::tests::{broker, new_token, settings};
use crate::login_device::{poll, Poll};

fn run(status: u16, body: Value) -> (Result<Option<String>, CoorError>, String, String) {
    let (base, server) = broker(vec![(status, body.to_string())]);
    let settings = settings(&base);
    let mut output = Vec::new();
    let result = renew_console(&settings, &new_token(), &mut output);
    // A renewal never writes the credentials file.
    assert!(!settings.home.exists());
    let request = server.join().unwrap().remove(0);
    (result, String::from_utf8(output).unwrap(), request)
}

#[test]
fn a_renewal_needs_no_device_flow() {
    let (result, output, request) = run(200, json!({"state": "renewed"}));
    assert_eq!(result.unwrap().as_deref(), Some(RENEWED));
    assert!(output.is_empty());
    assert!(request.starts_with("POST /v1/channels/example/repo/console/renew HTTP/1.1"));
}

#[test]
fn only_a_refused_or_impossible_renewal_signs_in_again_and_says_why() {
    let refused = |message: &str| json!({"error": {"code": "sign_in_needed", "message": message}});
    let unknown = json!({"error": {"code": "not_found", "message": "unknown route"}});
    for (status, body, why) in [
        (
            409,
            refused("GitHub refused the stored renewal"),
            "GitHub refused the stored renewal",
        ),
        (
            409,
            refused("this session has no stored renewal\n\u{1b}[31m"),
            "this session has no stored renewal[31m",
        ),
        (404, unknown, "this broker cannot renew sessions"),
    ] {
        let (result, output, _) = run(status, body);
        assert_eq!(result.unwrap(), None);
        assert_eq!(
            output,
            format!("{why}: sign in again. The new session replaces this one.\n")
        );
    }
}

#[test]
fn each_other_answer_is_an_error_with_no_device_flow() {
    for (status, code) in [
        (502, "github_unavailable"),
        (403, "session_suspended"),
        (403, "login_disabled"),
        (409, "other"),
        (401, "unauthorized"),
        (500, "internal"),
    ] {
        let (result, output, _) = run(status, json!({"error": {"code": code, "message": "why"}}));
        let text = result.unwrap_err().to_string();
        assert!(text.contains(code), "{text}");
        assert!(output.is_empty());
        assert_eq!(
            status == 401,
            text.contains("'coor login --console'"),
            "{text}"
        );
    }
    let (result, ..) = run(200, json!({}));
    assert!(matches!(result, Err(CoorError::Protocol(_))));
}

#[test]
fn polling_keeps_a_good_refresh_token_and_ignores_a_bad_one() {
    let refresh =
        |value: Value| match poll(&json!({"access_token": "ghu_TEST", "refresh_token": value})) {
            Ok(Poll::Token(grant)) => grant.refresh.map(|token| token.authorization()),
            _ => panic!("the access token is good"),
        };
    assert_eq!(
        refresh(json!("ghr_TEST_1")).as_deref(),
        Some("Bearer ghr_TEST_1")
    );
    for bad in [
        json!(null),
        json!(7),
        json!("ghr_"),
        json!("ghu_TEST"),
        json!("ghr_TEST x"),
        json!("ghr_TEST-x"),
        json!(format!("ghr_{}", "a".repeat(1021))),
    ] {
        assert_eq!(refresh(bad), None);
    }
}

#[test]
fn the_help_text_says_that_refresh_renews_a_console_session() {
    let env = |_: &str| None;
    let help = crate::login::run(&["--help".into()], &env, &mut Vec::new()).unwrap();
    assert!(help.contains("renews the GitHub sign-in"), "{help}");
}

/// The login exchange sends the refresh token in its header and never in the
/// body. A sign-in with none sends no header.
#[test]
fn the_exchange_sends_the_refresh_token_in_a_header_only() {
    for refresh in [Some("ghr_TEST_exchange"), None] {
        let refused = json!({"error": {"code": "access_pending", "message": "x"}});
        let (base, server) = broker(vec![(409, refused.to_string())]);
        let settings = settings(&base);
        let url = settings
            .endpoint
            .http_url(&settings.channel, "login")
            .unwrap();
        let grant = crate::login_device::Grant {
            access: Token::new("gho_TEST_access").unwrap(),
            refresh: refresh.and_then(Token::new),
        };
        let agent = crate::http::agent();
        let role = Some("console".to_string());
        assert!(crate::login::exchange(&agent, &settings, &url, grant, None, role, None).is_err());
        let request = server.join().unwrap().remove(0);
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let head = head.to_ascii_lowercase();
        assert_eq!(
            head.contains("\r\nx-coor-github-refresh: ghr_test_exchange"),
            refresh.is_some()
        );
        assert_eq!(head.contains("x-coor-github-refresh"), refresh.is_some());
        assert!(!body.contains("ghr_"));
    }
}
