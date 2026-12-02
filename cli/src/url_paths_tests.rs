//! Tests that each request path of the CLI gets its URL from the one checked builder (`Endpoint`), so a token in the URL is refused before any request (NeoTech/agent-swarm#244).

use std::time::Duration;

use serde_json::json;

use crate::channel::Channel;
use crate::credentials::Token;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::settings::Settings;

fn coor() -> String {
    format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43))
}

/// The refusal of the URL check, not a transport error of port 9.
fn assert_url_refusal<T>(path: &str, result: Result<T, CoorError>) {
    match result {
        Err(CoorError::Usage(text)) => assert!(text.contains("token in a URL"), "{path}: {text}"),
        Err(other) => panic!("{path}: not the URL check: {other:?}"),
        Ok(_) => panic!("{path}: the URL with a token was accepted"),
    }
}

/// Each path, with a broker address that holds a token in its path. Port 9
/// has no broker: a request that left the machine would fail as a transport
/// error, not as the usage refusal.
#[test]
fn each_request_path_refuses_a_token_in_the_endpoint() {
    let endpoint = Endpoint::parse(&format!("http://127.0.0.1:9/{}", coor())).unwrap();
    let channel = Channel::parse("NeoTech/Camcraft").unwrap();
    let token = Token::new("t").unwrap();
    let client = crate::http::Client::new(&endpoint, &channel, &token);
    assert_url_refusal("replay", client.replay(0, 100));
    assert_url_refusal("get_json", client.get_json("leases"));
    assert_url_refusal("post_json", client.post_json("messages", &json!({})));
    assert_url_refusal("put_json", client.put_json("config", &json!({})));
    assert_url_refusal("delete_json", client.delete_json("leases/issue%3A7"));
    assert_url_refusal("health", crate::http::health(&endpoint));
    assert_url_refusal(
        "compatible_health",
        crate::http::compatible_health(&endpoint),
    );
    assert_url_refusal(
        "Stream::connect",
        crate::stream::Stream::connect(&endpoint, &channel, &token, Duration::from_secs(1)),
    );
    let home = std::env::temp_dir().join(format!("coor-url-paths-{}", std::process::id()));
    let settings = Settings {
        home: home.clone(),
        endpoint,
        channel,
        agent_id: None,
        groups: Vec::new(),
    };
    assert_url_refusal(
        "login",
        crate::login::sign_in(&settings, None, None, None, &mut Vec::new()),
    );
    assert_url_refusal(
        "Outbox::open",
        crate::outbox::Outbox::open(&settings, &token),
    );
    assert!(
        !home.join("outbox").exists(),
        "no outbox file before the check"
    );
}

/// A token in the query of a route is refused also on the paths that
/// build a query (the replay) or take a tail (the lease routes).
#[test]
fn a_token_in_a_tail_or_a_query_is_refused() {
    let endpoint = Endpoint::parse("http://127.0.0.1:9").unwrap();
    let channel = Channel::parse("NeoTech/Camcraft").unwrap();
    let client = crate::http::Client::new(&endpoint, &channel, &Token::new("t").unwrap());
    let rest: String = coor()[1..]
        .bytes()
        .map(|byte| format!("%{byte:02x}"))
        .collect();
    let tail = format!("leases/issue%3A7?reason=%+c{rest}");
    assert_url_refusal("delete_json %+c", client.delete_json(&tail));
    let query = format!("tokens?x={}", coor());
    assert_url_refusal("get_json query", client.get_json(&query));
}
