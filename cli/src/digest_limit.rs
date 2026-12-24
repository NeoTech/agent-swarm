//! The HTTP answer of `gh api --include` and the rate limits of GitHub for `coor digest` (NeoTech/agent-swarm#634); GitHub REST API docs ("Rate limits for the REST API", "Using pagination in the REST API") and GraphQL API docs ("Rate limits and query limits").

use serde_json::Value;

use crate::merge_audit::format_time;

/// One answer: the status, the headers and the text after them.
#[derive(Debug, PartialEq, Eq)]
pub struct Http<'a> {
    pub status: u16,
    headers: Vec<(&'a str, &'a str)>,
    pub body: &'a str,
}

impl<'a> Http<'a> {
    /// Split the output of `gh api --include`. `None`: it has no status line
    /// (the program of COOR_GH is not the GitHub CLI).
    pub fn split(text: &'a str) -> Option<Http<'a>> {
        let status = text
            .strip_prefix("HTTP/")?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        let mut headers = Vec::new();
        let mut rest = text;
        while let Some((line, after)) = rest.split_once('\n') {
            rest = after;
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim(), value.trim()));
            }
        }
        Some(Http {
            status,
            headers,
            body: rest,
        })
    }

    pub fn header(&self, name: &str) -> Option<&'a str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| *value)
    }

    fn number(&self, name: &str) -> Option<i64> {
        self.header(name)?.parse().ok()
    }

    /// The query of the next page (`Link: <address?query>; rel="next"`). The
    /// caller puts it after its own path, so no address comes from GitHub.
    pub fn next(&self) -> Option<&'a str> {
        self.header("link")?.split(',').find_map(|part| {
            let (target, rel) = part.split_once(';')?;
            let (_, query) = target.trim().strip_suffix('>')?.split_once('?')?;
            rel.contains("rel=\"next\"").then_some(query)
        })
    }
}

/// A limit that ran out: which one, and when it resets (seconds since 1970).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    pub what: String,
    pub reset: Option<i64>,
}

fn resource(name: &str, limit: Option<i64>) -> String {
    let name = match name {
        "core" => "REST requests",
        "graphql" => "GraphQL points",
        "search" => "search requests",
        _ => "requests",
    };
    match limit {
        Some(limit) => format!("the {limit} {name} of this account ran out"),
        None => format!("the {name} of this account ran out"),
    }
}

/// True for a GraphQL answer with an error of the type `RATE_LIMITED`. Only
/// the types count: the same answer can have the text of PRs and comments.
fn graph_limit(body: &str) -> bool {
    let answer: Value = serde_json::from_str(body.trim()).unwrap_or_default();
    let is_limit = |error: &Value| {
        error["type"]
            .as_str()
            .is_some_and(|kind| kind.starts_with("RATE_LIMIT"))
    };
    answer["errors"]
        .as_array()
        .is_some_and(|errors| errors.iter().any(is_limit))
}

/// The limit that a failed read names, or `None` for each other error. A
/// 403 that is not a limit (no access to one resource) is not one. `error`
/// is the error text of the program, `http` its answer.
pub fn limit_of(http: Option<&Http<'_>>, error: &str, now: i64) -> Option<Limit> {
    let error = error.to_ascii_lowercase();
    let body = http.map_or("", |http| http.body).to_ascii_lowercase();
    let status = http.map(|http| http.status);
    let refused = matches!(status, Some(403 | 429));
    let says = |text: &str| error.contains(text) || (refused && body.contains(text));
    let graph = status == Some(200) && http.is_some_and(|http| graph_limit(http.body));
    let empty = http.and_then(|http| http.number("x-ratelimit-remaining")) == Some(0);
    let after = http.and_then(|http| http.number("retry-after"));
    let is_limit = status == Some(429)
        || error.contains("http 429")
        || (refused && (empty || after.is_some()))
        || graph
        || says("rate limit exceeded")
        || says("secondary rate limit")
        || says("abuse detection");
    if !is_limit {
        return None;
    }
    if let (Some(http), true) = (http, empty) {
        return Some(Limit {
            what: resource(
                http.header("x-ratelimit-resource").unwrap_or(""),
                http.number("x-ratelimit-limit"),
            ),
            reset: http.number("x-ratelimit-reset"),
        });
    }
    let second = says("secondary rate limit") || says("abuse detection") || after.is_some();
    Some(Limit {
        what: if second {
            "GitHub got too many requests in a short time (secondary rate limit)".into()
        } else {
            resource("", None)
        },
        reset: after.map(|seconds| now.saturating_add(seconds.max(0))),
    })
}

/// The empty limit in the answer of `gh api rate_limit` that resets last.
/// This read costs nothing of a limit.
pub fn empty_limit(text: &str) -> Option<Limit> {
    let answer: Value = serde_json::from_str(text).ok()?;
    ["core", "graphql", "search"]
        .iter()
        .filter_map(|name| {
            let item = &answer["resources"][*name];
            (item["remaining"].as_i64()? == 0).then(|| Limit {
                what: resource(name, item["limit"].as_i64()),
                reset: item["reset"].as_i64(),
            })
        })
        .max_by_key(|limit| limit.reset)
}

/// The one line of a run that stopped.
pub fn stop_line(limit: &Limit, now: i64, used: usize) -> String {
    let reset = match limit.reset {
        Some(at) => format!(
            "it resets at {}, in {} min",
            format_time(at),
            at.saturating_sub(now).max(0).saturating_add(59) / 60
        ),
        None => "GitHub gives no reset time; wait some minutes".into(),
    };
    format!(
        "GitHub rate limit: {}; {reset}. No list is shown (GitHub requests: {used})",
        limit.what
    )
}

#[cfg(test)]
#[path = "digest_limit_tests.rs"]
mod tests;
