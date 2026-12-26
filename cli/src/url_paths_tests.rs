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
    let (second, kind) = (Duration::from_secs(1), Default::default());
    let stream = crate::stream::Stream::connect(&endpoint, &channel, &token, second, &kind, None);
    assert_url_refusal("Stream::connect", stream);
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
    let mut used = vec![false; ALLOWED.len()];
    scan(&root, &root, &mut found, &mut used);
    assert!(
        found.is_empty(),
        "an outgoing URL that does not come from url_check::checked_url:\n{}",
        found.join("\n")
    );
    // An entry that excuses no line is stale: it could hide a later line (#251).
    let stale: Vec<_> = ALLOWED
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(entry, _)| entry)
        .collect();
    assert!(
        stale.is_empty(),
        "ALLOWED entries that match no line: {stale:?}"
    );
}

/// Lines with URL text that build no request URL, or give a base to a builder.
const ALLOWED: &[(&str, &str)] = &[
    // The parse of an address and its error texts (input, not a request).
    ("endpoint.rs", "let url = url.trim();"),
    ("endpoint.rs", "https://host[:port]"),
    // Bases: each request URL from them is made by `checked_url` (login, login_scope, cf_api).
    ("login.rs", "site: \"https://github.com\","),
    ("login.rs", "api: \"https://api.github.com\","),
    ("install/cf_api.rs", "pub const DEFAULT_API_URL"),
    // The GitHub reader of the console Doing line (#263): `github::fetch` builds with `checked_url`.
    (
        "console/github.rs",
        "pub(super) const API: &str = \"https://api.github.com\";",
    ),
    // The base of `coor runner` (#304): each request URL from it is made by `checked_url`.
    (
        "runner/github.rs",
        "const API: &str = \"https://api.github.com\";",
    ),
    // A compare of a GitHub answer and a loopback check of a test address.
    (
        "login_device.rs",
        "device.verification_uri != \"https://github.com/login/device\"",
    ),
    // A link in the text of a join error (#337): no request uses it.
    (
        "join/discover.rs",
        "\"https://github.com/NeoTech/agent-swarm/blob/main/docs/install.md#owner-checklist\";",
    ),
    ("install/cf_api.rs", "url.strip_prefix(\"http://\")"),
    ("install/cf_api.rs", "is refused: it is for tests"),
    // The clone base of `coor agent init` (#329): git makes the request, not
    // coor; init_args.rs refuses a token or a password in the base.
    (
        "agent/init.rs",
        "pub const GITHUB: &str = \"https://github.com\";",
    ),
    (
        "agent/init_args.rs",
        "let scheme = [\"https://\", \"ssh://\", \"file://\"]",
    ),
    (
        "agent/init_args.rs",
        "must be an https://, ssh:// or file:// address",
    ),
    // The check of a run link in a GitHub answer before coor prints or sends it (#353): a text check, not a request.
    ("bisect_github.rs", "u.starts_with(\"https://\")"),
    // The redaction of the user and password in the stderr of git (a text
    // search, not a request).
    ("agent/git.rs", "while let Some(at) = rest.find(\"://\") {"),
    // The DOCTYPE of the launchd plist of `coor agent service` (#331): a
    // name in a file, never fetched.
    (
        "agent/service_unit.rs",
        "<!DOCTYPE plist PUBLIC \\\"-//Apple//DTD PLIST 1.0//EN\\\"",
    ),
    // The XML namespace of the Task Scheduler entry (#676): a name in a
    // file, never fetched.
    (
        "agent/service_task.rs",
        "xmlns=\\\"http://schemas.microsoft.com/windows/2004/02/mit/task\\\"",
    ),
];

const BUILDERS: &[&str] = &[
    "checked_url(",
    "Self::checked(",
    ".http_url(",
    ".health_url(",
    ".stream_url(",
    "broker_url(",
];

fn scan(root: &std::path::Path, dir: &std::path::Path, found: &mut Vec<String>, used: &mut [bool]) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                scan(root, &path, found, used);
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
                let allowed = ALLOWED
                    .iter()
                    .position(|(f, part)| *f == file && line.contains(part));
                match allowed {
                    Some(index) => used[index] = true,
                    None => found.push(format!("{file}:{}: {problem}: {}", at + 1, line.trim())),
                }
            }
        }
    }
}

/// The code of a line without its `//` comment. A `//` in a string literal
/// is no comment (#251), and a `//` after `:` (a URL scheme on a line of a
/// string that opened on an earlier line) is no comment either. A raw string
/// (`r"..."`, `r#"..."#`) ends only at its own closing mark; with no closing
/// mark on the line, the rest of the line is kept as code (the safe side).
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let (mut at, mut in_string) = (0, false);
    while at < bytes.len() {
        match bytes[at] {
            b'r' if !in_string
                && (at == 0
                    || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')) =>
            {
                let hashes = bytes[at + 1..].iter().take_while(|b| **b == b'#').count();
                if bytes.get(at + 1 + hashes) == Some(&b'"') {
                    let close = format!("\"{}", "#".repeat(hashes));
                    let body = at + 2 + hashes;
                    match line[body..].find(&close) {
                        Some(end) => at = body + end + close.len() - 1,
                        None => return line,
                    }
                }
            }
            b'\\' if in_string => at += 1,
            b'"' => in_string = !in_string,
            // A char literal `'"'` or `'\"'` opens no string.
            b'\'' if !in_string && bytes.get(at + 2) == Some(&b'\'') => at += 2,
            b'\''
                if !in_string
                    && bytes.get(at + 1) == Some(&b'\\')
                    && bytes.get(at + 3) == Some(&b'\'') =>
            {
                at += 3
            }
            b'/' if !in_string
                && bytes.get(at + 1) == Some(&b'/')
                && !line[..at].ends_with(':') =>
            {
                return line[..at].trim_end();
            }
            _ => {}
        }
        at += 1;
    }
    line
}

/// The problem of one source line, if it has one. `lines[at - 2..=at]` is
/// the statement window: a builder call may open on an earlier line.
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

/// A `//` in a string literal is no comment: the text after it stays code
/// and is checked (#251).
#[test]
fn a_double_slash_in_a_string_is_no_comment() {
    let line = "let a = \"x//y\"; agent.post(format!(\"{base}/{a}\"))";
    assert_eq!(strip_comment(line), line);
    assert!(check_line(&[line], 0).is_some(), "{line}");
    assert_eq!(strip_comment("f(\"a\\\"//b\") // c"), "f(\"a\\\"//b\")");
    assert_eq!(strip_comment("let q = '\"'; // c"), "let q = '\"';");
    assert_eq!(strip_comment("let q = '\\\"'; // c"), "let q = '\\\"';");
    assert_eq!(strip_comment("x(\"//\"); //checked_url("), "x(\"//\");");
    // A raw string with a quote inside does not end at that quote.
    let raw = "let a = r#\"q\"//\"#; agent.post(format!(\"{b}\"))";
    assert_eq!(strip_comment(raw), raw);
    assert!(check_line(&[raw], 0).is_some(), "{raw}");
    assert_eq!(
        strip_comment("let a = r\"C:\\\"; // c"),
        "let a = r\"C:\\\";"
    );
    assert_eq!(strip_comment("for x in y { // c"), "for x in y {");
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
