//! Tests that each request path of the CLI gets its URL from the one checked builder (`url_check::checked_url`, also behind `Endpoint`), so a token in the URL is refused before any request (NeoTech/agent-swarm#244, #247).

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

/// The request paths outside the broker: the GitHub device flow and the
/// Cloudflare API refuse a URL with a token before any connection (#247).
#[test]
fn the_github_and_cloudflare_paths_refuse_a_token_in_the_url() {
    let agent = crate::http::agent();
    let path = format!("login/{}", coor());
    assert_url_refusal(
        "github_request",
        crate::login::github_request(&agent, "http://127.0.0.1:9", &path, &[]),
    );
    let api = crate::install::cf_api::Api::new("http://127.0.0.1:9", &Token::new("t").unwrap());
    let path = format!("/user/tokens/{}", coor());
    assert_url_refusal(
        "cf_api::call",
        api.call(
            crate::install::cf_api::Method::Get,
            &path,
            crate::install::cf_api::Body::None,
        ),
    );
}

/// The source rule of #247: each outgoing URL of the CLI comes from the one
/// checked builder (`url_check::checked_url`, also behind `Endpoint`). The
/// scan reads each source file up to its inline test module and refuses:
/// a URL literal (`://` in a string) that is not given to the builder; a
/// request call (`.get(`, `.post(`, `.put(`, `.delete(`) with a literal or a
/// `format!` argument; and a `let url` binding that does not come from a
/// builder. `ALLOWED` names each other line, with the reason.
#[test]
fn each_outgoing_url_comes_from_the_checked_builder() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    scan(&root, &root, &mut found);
    assert!(
        found.is_empty(),
        "an outgoing URL that does not come from url_check::checked_url:\n{}",
        found.join("\n")
    );
}

/// Lines with URL text that build no request URL, or give a base to a builder.
const ALLOWED: &[(&str, &str)] = &[
    // The parse of an address and its error texts (input, not a request).
    ("endpoint.rs", "let url = url.trim();"),
    ("endpoint.rs", "https://host[:port]"),
    ("endpoint.rs", "the scheme must be https"),
    // Bases: each request URL from them is made by `checked_url` (login, cf_api).
    ("login.rs", "const GITHUB: &str = \"https://github.com\";"),
    ("install/cf_api.rs", "pub const DEFAULT_API_URL"),
    // A compare of a GitHub answer and a loopback check of a test address.
    (
        "login.rs",
        "device.verification_uri != \"https://github.com/login/device\"",
    ),
    ("install/cf_api.rs", "url.strip_prefix(\"http://\")"),
    ("install/cf_api.rs", "is refused: it is for tests"),
];

const BUILDERS: &[&str] = &[
    "checked_url(",
    "Self::checked(",
    ".http_url(",
    ".health_url(",
    ".stream_url(",
    "broker_url(",
];

fn scan(root: &std::path::Path, dir: &std::path::Path, found: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                scan(root, &path, found);
            }
            continue;
        }
        if !name.ends_with(".rs") || name.ends_with("tests.rs") || name == "test_accept.rs" {
            continue;
        }
        let file = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text
            .lines()
            .take_while(|line| line.trim() != "mod tests {")
            .collect();
        for (at, line) in lines.iter().enumerate() {
            if let Some(problem) = check_line(&lines, at) {
                if !ALLOWED
                    .iter()
                    .any(|(f, part)| *f == file && line.contains(part))
                {
                    found.push(format!("{file}:{}: {problem}: {}", at + 1, line.trim()));
                }
            }
        }
    }
}

/// The problem of one source line, if it has one. `lines[at - 2..=at]` is
/// the statement window: a builder call may open on an earlier line.
/// The code of a line without its `//` comment. A `//` after `:` (a URL scheme) is no comment.
fn strip_comment(line: &str) -> &str {
    let mut from = 0;
    while let Some(found) = line[from..].find("//") {
        let at = from + found;
        if !line[..at].ends_with(':') {
            return line[..at].trim_end();
        }
        from = at + 2;
    }
    line
}

fn check_line(lines: &[&str], at: usize) -> Option<&'static str> {
    let code = strip_comment(lines[at]).trim();
    if code.is_empty() {
        return None;
    }
    // A builder name in a comment is no builder: strip comments from the window too.
    let window = lines[at.saturating_sub(2)..=at]
        .iter()
        .map(|line| strip_comment(line))
        .collect::<Vec<_>>()
        .join(" ");
    let built = BUILDERS.iter().any(|builder| window.contains(builder));
    if code.contains("://") && code.contains('"') && !built {
        return Some("URL text outside the builder");
    }
    for call in [".get(", ".post(", ".put(", ".delete("] {
        let argument = code.split(call).skip(1);
        for rest in argument {
            // A JSON or header read (`value.get("seq")`) is no request.
            let literal_url = rest.starts_with("\"http") || rest.starts_with("\"ws");
            if literal_url || rest.starts_with("format!") || rest.starts_with("&format!") {
                return Some("request URL not from the builder");
            }
        }
    }
    if (code.starts_with("let url =") || code.starts_with("let url:")) && !built {
        return Some("URL binding not from the builder");
    }
    None
}

#[test]
fn the_source_rule_finds_each_unchecked_form() {
    let bad = [
        "agent.get(\"https://example.com/x\").call()",
        "agent.post(format!(\"{base}/{path}\"))",
        "let url = format!(\"{}{path}\", self.base);",
        "let text = \"https://raw.githubusercontent.com/{}/HEAD\";",
    ];
    for line in bad {
        assert!(check_line(&[line], 0).is_some(), "{line}");
    }
    let good = [
        "let url = crate::url_check::checked_url(format!(\"{base}/{path}\"))?;",
        "agent.get(&url).call()",
        "// see https://example.com",
        "let url = endpoint.stream_url(channel)?;",
    ];
    for line in good {
        assert!(check_line(&[line], 0).is_none(), "{line}");
    }
    assert!(check_line(&["checked_url(format!(", "    \"https://{}.x\",", "))"], 1).is_none());
}

/// A builder name in a `//` comment does not excuse a raw URL (#237).
#[test]
fn a_builder_name_in_a_comment_is_no_builder() {
    let name = BUILDERS[0];
    let raw = "let text = \"https://example.com/{}\";";
    let spaced = format!("// {name}");
    let tight = format!("//{name}");
    let trailing = format!("let a = 1; //{name}");
    for comment in [&spaced, &tight, &trailing] {
        assert!(
            check_line(&[comment, raw], 1).is_some(),
            "comment hides raw URL: {comment}"
        );
    }
    // The same text as code still counts as a builder.
    let code = format!("{name}(x);");
    assert!(check_line(&[&code, raw], 1).is_none());
    // A trailing comment after code, without a space, is cut.
    let line = format!("let a = 1;//{name}");
    assert_eq!(strip_comment(&line), "let a = 1;");
    assert_eq!(strip_comment("get(\"https://x\")"), "get(\"https://x\")");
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
