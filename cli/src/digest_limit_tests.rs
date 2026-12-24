//! Tests of the rate limit reader of `coor digest` (NeoTech/agent-swarm#634); the first answer has the header form that `gh api --include` printed on 2026-12-24.

use super::*;

const NOW: i64 = 1_798_124_438;
const PRIMARY: &str = "HTTP/2.0 403 Forbidden\r\nAccess-Control-Expose-Headers: ETag, Link, Retry-After, X-RateLimit-Reset\r\nX-Ratelimit-Limit: 5000\r\nX-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: 1798125454\r\nX-Ratelimit-Resource: core\r\n\r\n{\n\t\"message\": \"API rate limit exceeded for user ID 1.\"}";

fn limit(text: &str, error: &str) -> Option<Limit> {
    limit_of(Http::split(text).as_ref(), error, NOW)
}

#[test]
fn the_line_says_what_ran_out_and_when_it_resets() {
    let found = limit(PRIMARY, "gh: API rate limit exceeded (HTTP 403)").unwrap();
    assert_eq!(
        stop_line(&found, NOW, 7),
        "GitHub rate limit: the 5000 REST requests of this account ran out; it resets at 2026-12-24T15:17:34Z, in 17 min. No list is shown (GitHub requests: 7)"
    );
}

#[test]
fn each_form_of_a_limit_is_a_limit() {
    let second = "HTTP/2.0 403 Forbidden\r\nRetry-After: 60\r\n\r\n{\"message\":\"You have exceeded a secondary rate limit\"}";
    let found = limit(
        second,
        "gh: You have exceeded a secondary rate limit (HTTP 403)",
    )
    .unwrap();
    assert_eq!(found.reset, Some(NOW + 60));
    assert!(found.what.contains("secondary"));
    let graph = "HTTP/2.0 200 OK\r\nX-RateLimit-Remaining: 0\r\nx-ratelimit-reset: 1798125454\r\nX-RateLimit-Resource: graphql\r\n\r\n{\"errors\":[{\"type\":\"RATE_LIMITED\"}]}";
    let found = limit(graph, "gh: API rate limit already exceeded for user ID 1.").unwrap();
    assert!(found.what.contains("GraphQL points") && found.reset == Some(1_798_125_454));
    // The type alone, with points left in the header.
    let kind = "HTTP/2.0 200 OK\r\nX-RateLimit-Remaining: 9\r\n\r\n{\"errors\":[{\"type\":\"RATE_LIMITED\"}]}\n";
    assert!(limit(kind, "gh: a message").is_some());
    assert!(limit("HTTP/1.1 429 Too Many Requests\r\n\r\n", "gh: HTTP 429").is_some());
    // A command that has no headers.
    let found = limit("", "GraphQL: API rate limit exceeded for user ID 1.").unwrap();
    assert_eq!(found.reset, None);
    assert!(stop_line(&found, NOW, 1).contains("no reset time"));
    let free = r#"{"resources":{"core":{"limit":5000,"remaining":12,"reset":1},"graphql":{"limit":5000,"remaining":0,"reset":1798125454}}}"#;
    let found = empty_limit(free).unwrap();
    assert!(found.what.contains("5000 GraphQL") && found.reset == Some(1_798_125_454));
    assert_eq!(empty_limit("{}"), None);
}

#[test]
fn other_errors_are_not_a_limit() {
    let head = "X-Ratelimit-Remaining: 4000\r\n\r\n";
    for (text, error) in [
        (
            format!("HTTP/2.0 403 Forbidden\r\n{head}{{\"message\":\"Resource not accessible\"}}"),
            "gh: Resource not accessible (HTTP 403)",
        ),
        (
            format!("HTTP/2.0 404 Not Found\r\n{head}{{}}"),
            "gh: Not Found (HTTP 404)",
        ),
        // A PR text about rate limits in an answer with a different error.
        (
            format!("HTTP/2.0 200 OK\r\n{head}{{\"body\":\"secondary rate limit\"}}"),
            "gh: Could not resolve",
        ),
        (
            format!(
                "HTTP/2.0 200 OK\r\n{head}{}",
                r#"{"data":{"body":"the key \"rate_limit\" of the file"},"errors":[{"type":"NOT_FOUND","message":"\"RATE_LIMITED\""}]}"#
            ),
            "gh: Could not resolve",
        ),
        (String::new(), "HTTP 502"),
    ] {
        assert_eq!(limit(&text, error), None, "{text}");
    }
}

#[test]
fn the_headers_and_the_next_page() {
    let text = "HTTP/2.0 200 OK\r\nLink: <https://api.github.com/repositories/1/x?page=1>; rel=\"prev\", <https://api.github.com/repositories/1/x?page=3>; rel=\"next\"\r\n\r\na\n\nb\n";
    let http = Http::split(text).unwrap();
    assert_eq!((http.status, http.body), (200, "a\n\nb\n"));
    assert_eq!(http.next(), Some("page=3"));
    assert_eq!(http.header("LINK"), http.header("link"));
    assert_eq!(Http::split("[]"), None);
    let last = Http::split("HTTP/2.0 200 OK\r\nLink: <no-query>; rel=\"next\"\r\n\r\n").unwrap();
    assert_eq!(last.next(), None);
}
