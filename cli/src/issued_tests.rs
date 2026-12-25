//! Tests of the revoke of new tokens that no file holds (#254), against a loopback mock of the broker (RFC 9112).

use super::*;
use crate::error::CoorError;
use crate::settings::Settings;
use std::io::{Read, Write};
use std::net::TcpListener;

/// A random token of the broker form `coor1.<token id>.<secret>`.
pub(crate) fn new_token() -> Token {
    let mut bytes = [0u8; 30];
    getrandom::fill(&mut bytes).unwrap();
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Token::new(&format!("coor1.{}.{}", &hex[..16], &hex[16..59])).unwrap()
}

/// A loopback broker that gives one answer to each request, in order, and
/// returns the requests (head and body).
pub(crate) fn broker(
    answers: Vec<(u16, String)>,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in answers {
            let mut stream = crate::test_accept::accept_within_limit(&listener);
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
            requests.push(String::from_utf8(request).unwrap());
        }
        requests
    });
    (base, thread)
}

/// The settings of a test: a new home folder and the mock broker.
pub(crate) fn settings(base: &str) -> Settings {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).unwrap();
    let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Settings {
        home: std::env::temp_dir().join(format!("coor-issued-{name}")),
        endpoint: Endpoint::parse(base).unwrap(),
        channel: Channel::parse("example/repo").unwrap(),
        agent_id: None,
        groups: vec![],
    }
}

/// The revoke answer of the broker for `token`.
pub(crate) fn revoked(token: &Token) -> (u16, String) {
    (200, json!({"revoked": [token.id().unwrap()]}).to_string())
}

/// Assert that `request` is the identity revoke of `token`, with the token
/// only in the `Authorization` header.
pub(crate) fn assert_self_revoke(request: &str, token: &Token) {
    assert!(
        request.starts_with("POST /v1/channels/example/repo/identity/revoke HTTP/1.1\r\n"),
        "{request}"
    );
    let header = format!("authorization: {}\r\n", token.authorization());
    assert!(request
        .to_ascii_lowercase()
        .contains(&header.to_ascii_lowercase()));
    assert_eq!(request.matches(&token.authorization()[7..]).count(), 1);
    assert!(request.ends_with("\r\n\r\n{}"), "{request}");
}

#[test]
fn a_new_token_that_no_file_holds_revokes_itself_once() {
    let token = new_token();
    let (base, server) = broker(vec![revoked(&token)]);
    let settings = settings(&base);
    track(&settings.endpoint, &settings.channel, &token);
    let report = settle(&token).unwrap();
    let id = token.id().unwrap();
    assert_eq!(
        report,
        format!("the broker issued the token {id}, but coor did not store it: coor revoked it")
    );
    // The entry is gone: a second settle sends no request.
    assert_eq!(settle(&token), None);
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 1);
    assert_self_revoke(&requests[0], &token);
}

#[test]
fn a_stored_token_is_kept_and_an_unknown_token_is_not_touched() {
    let token = new_token();
    // No broker listens: a request would fail the settle below.
    let settings = settings("http://127.0.0.1:9");
    track(&settings.endpoint, &settings.channel, &token);
    crate::credentials::store_channel(
        &settings.home,
        &settings.channel,
        &settings.endpoint,
        &token,
    )
    .unwrap();
    assert_eq!(settle(&token), None);
    assert_eq!(settle(&new_token()), None);
    std::fs::remove_dir_all(&settings.home).unwrap();
}

#[test]
fn a_failed_or_unconfirmed_revoke_is_reported_with_the_admin_command() {
    for answer in [
        (
            500,
            json!({"error": {"code": "internal", "message": "m"}}).to_string(),
        ),
        (200, json!({"revoked": []}).to_string()),
        (
            404,
            json!({"error": {"code": "not_found", "message": "unknown route"}}).to_string(),
        ),
    ] {
        let token = new_token();
        let (base, server) = broker(vec![answer.clone()]);
        let settings = settings(&base);
        track(&settings.endpoint, &settings.channel, &token);
        let report = settle(&token).unwrap();
        let id = token.id().unwrap();
        assert!(
            report.starts_with(&format!(
                "the broker issued the token {id}, but coor did not store it and could not confirm a revoke ("
            )),
            "{report}"
        );
        assert!(
            report.ends_with(&format!("); an admin must run 'coor token revoke {id}'")),
            "{report}"
        );
        assert!(!report.contains(&token.authorization()[7..]));
        assert_self_revoke(&server.join().unwrap()[0], &token);
    }
    // No broker: the transport error is reported.
    let token = new_token();
    let settings = settings("http://127.0.0.1:9");
    track(&settings.endpoint, &settings.channel, &token);
    let report = settle(&token).unwrap();
    assert!(
        report.contains("could not confirm a revoke (connection failed"),
        "{report}"
    );
}

/// The join path (`coor join`): `onboard` returns at the refusal of its
/// second `config::check` (and at a failed `config::save` or
/// `store_channel`) with `?`, so it drops the identity of the sign-in.
#[test]
fn an_identity_dropped_at_a_refusal_after_the_sign_in_revokes_its_token() {
    let token = new_token();
    let (base, server) = broker(vec![revoked(&token)]);
    let settings = settings(&base);
    track(&settings.endpoint, &settings.channel, &token);
    let join = || -> Result<String, CoorError> {
        let identity = crate::login::Identity {
            agent: "gh-2".into(),
            role: "worker".into(),
            token: token.clone(),
        };
        if identity.agent != "gh-1" {
            return Err(CoorError::Config("agent_id gh-1 in config.toml".into()));
        }
        Ok(identity.agent.clone())
    };
    assert!(join().is_err());
    assert_self_revoke(&server.join().unwrap()[0], &token);

    // The join that stores the token keeps it: the drop sends no request.
    let token = new_token();
    let settings = self::settings("http://127.0.0.1:9");
    track(&settings.endpoint, &settings.channel, &token);
    let identity = crate::login::Identity {
        agent: "gh-1".into(),
        role: "worker".into(),
        token: token.clone(),
    };
    crate::credentials::store_channel(
        &settings.home,
        &settings.channel,
        &settings.endpoint,
        &identity.token,
    )
    .unwrap();
    drop(identity);
    assert_eq!(settle(&token), None);
    std::fs::remove_dir_all(&settings.home).unwrap();
}
