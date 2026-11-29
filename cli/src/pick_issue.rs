//! The open issues of a repository as `coor next` reads them: the JSON of `gh issue list --json number,labels,createdAt,comments` or of the GitHub REST API "List repository issues" (GitHub REST API docs); times per RFC 3339.

use serde_json::Value;

use crate::error::CoorError;
use crate::lease_key::MAX_NUMBER;

/// The most issues that one list can hold.
pub const MAX_ISSUES: usize = 20_000;

/// One comment of an issue. Only the start of the text is kept: a claim
/// line is at the start, and the rest of the text has no use here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub author: String,
    /// The GitHub author association (`OWNER`, `COLLABORATOR`, `NONE`...), or "".
    pub association: String,
    /// The first 80 characters, in lower case, with no space at the start.
    pub start: String,
    /// Seconds from 1970-01-01 UTC. `None` if the list gave no time.
    pub created: Option<i64>,
}

/// One open issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub number: u64,
    pub labels: Vec<String>,
    /// Seconds from 1970-01-01 UTC.
    pub created: i64,
    pub comments: Vec<Comment>,
}

/// Days from 1970-01-01 to a date of the Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Read an RFC 3339 time (`2026-11-29T10:15:02Z`, also with a fraction and
/// with an offset) as seconds from 1970-01-01 UTC. `None` for each other text.
pub fn parse_time(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes.len() > 40 || !text.is_ascii() {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse::<i64>().ok())
            .flatten()
    };
    let marks = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    if marks.iter().any(|(at, mark)| bytes[*at] != *mark)
        || !matches!(bytes[10], b'T' | b't' | b' ')
    {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut rest = text.get(19..)?;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = fraction.get(digits..)?;
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let zone = rest.get(1..)?;
            if zone.len() != 5 || zone.as_bytes()[2] != b':' {
                return None;
            }
            let hours: i64 = zone
                .get(0..2)?
                .parse()
                .ok()
                .filter(|h| (0..=23).contains(h))?;
            let minutes: i64 = zone
                .get(3..5)?
                .parse()
                .ok()
                .filter(|m| (0..=59).contains(m))?;
            sign * (hours * 3600 + minutes * 60)
        }
    };
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

fn text_of<'a>(value: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| value.get(name).and_then(Value::as_str))
}

fn parse_comment(value: &Value) -> Comment {
    let login = |field: &str| {
        value
            .get(field)
            .and_then(|who| who.get("login"))
            .and_then(Value::as_str)
    };
    let body = text_of(value, &["body"]).unwrap_or("");
    Comment {
        author: login("author")
            .or_else(|| login("user"))
            .unwrap_or("")
            .to_string(),
        association: text_of(value, &["authorAssociation", "author_association"])
            .unwrap_or("")
            .to_ascii_uppercase(),
        start: body
            .trim_start()
            .chars()
            .take(80)
            .collect::<String>()
            .to_lowercase(),
        created: text_of(value, &["createdAt", "created_at"]).and_then(parse_time),
    }
}

fn parse_issue(value: &Value) -> Result<Option<Issue>, String> {
    if !value.is_object() {
        return Err("an item of the list is not an object".into());
    }
    // The REST list also has the pull requests. A pull request is not an issue.
    if value.get("pull_request").is_some_and(|pr| !pr.is_null()) {
        return Ok(None);
    }
    let number = value
        .get("number")
        .and_then(Value::as_u64)
        .filter(|n| (1..=MAX_NUMBER).contains(n))
        .ok_or("an issue has no whole number 'number'")?;
    let created = text_of(value, &["createdAt", "created_at"])
        .and_then(parse_time)
        .ok_or_else(|| format!("the issue {number} has no RFC 3339 time 'createdAt'"))?;
    let mut labels = Vec::new();
    match value.get("labels") {
        Some(Value::Array(list)) => {
            for label in list {
                let name = label
                    .as_str()
                    .or_else(|| label.get("name").and_then(Value::as_str));
                labels.push(
                    name.ok_or_else(|| format!("a label of the issue {number} has no name"))?
                        .to_string(),
                );
            }
        }
        _ => return Err(format!("the issue {number} has no 'labels' list")),
    }
    // The REST list has only the number of comments. Then no comment is read.
    let comments = match value.get("comments") {
        Some(Value::Array(list)) => list.iter().map(parse_comment).collect(),
        _ => Vec::new(),
    };
    Ok(Some(Issue {
        number,
        labels,
        created,
        comments,
    }))
}

/// Read an issue list. The error text names an issue number at most: it has
/// no title and no comment text.
pub fn parse_issues(text: &str) -> Result<Vec<Issue>, CoorError> {
    let bad = |what: String| CoorError::Protocol(format!("the issue list is not valid: {what}"));
    let value: Value = serde_json::from_str(text).map_err(|_| bad("it is not JSON".into()))?;
    let Value::Array(items) = value else {
        return Err(bad("it is not a JSON list".into()));
    };
    if items.len() > MAX_ISSUES {
        return Err(bad(format!("it has more than {MAX_ISSUES} items")));
    }
    let mut issues: Vec<Issue> = Vec::with_capacity(items.len());
    let mut seen = std::collections::BTreeSet::new();
    for item in &items {
        if let Some(issue) = parse_issue(item).map_err(bad)? {
            if !seen.insert(issue.number) {
                return Err(bad(format!(
                    "the issue {} is there two times",
                    issue.number
                )));
            }
            issues.push(issue);
        }
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rfc_3339_times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-11-29T10:15:02Z"), Some(1_795_947_302));
        assert_eq!(parse_time("2026-11-29T10:15:02.120Z"), Some(1_795_947_302));
        assert_eq!(parse_time("2026-11-29T12:15:02+02:00"), Some(1_795_947_302));
        assert_eq!(parse_time("2026-11-29T05:15:02-05:00"), Some(1_795_947_302));
        assert_eq!(parse_time("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        assert_eq!(parse_time("2000-03-01T00:00:00Z"), Some(951_868_800));
        for bad in [
            "",
            "2026-11-29",
            "2026-11-29T10:15:02",
            "2026-13-01T00:00:00Z",
            "2026-11-29T24:00:00Z",
            "2026-11-29T10:15:02.Z",
            "2026-11-29T10:15:02+0200",
            "x026-11-29T10:15:02Z",
            "2026-11-29T10:15:02Zé",
        ] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_gh_form_and_the_rest_form() {
        let gh = json!([{
            "number": 7, "createdAt": "2026-11-01T00:00:00Z",
            "labels": [{"name": "bug", "color": "d73a4a"}, {"name": "P1"}],
            "comments": [{"author": {"login": "sam"}, "authorAssociation": "NONE", "body": "  /Claim this one\nmore", "createdAt": "2026-11-02T00:00:00Z"}],
            "title": "a title that is not read",
        }]);
        let issues = parse_issues(&gh.to_string()).unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(
            (issues[0].number, &issues[0].labels),
            (7, &vec!["bug".to_string(), "P1".to_string()])
        );
        let comment = &issues[0].comments[0];
        assert_eq!(
            (
                comment.author.as_str(),
                comment.association.as_str(),
                comment.start.as_str()
            ),
            ("sam", "NONE", "/claim this one\nmore")
        );
        assert_eq!(comment.created, parse_time("2026-11-02T00:00:00Z"));
        let rest = json!([
            {"number": 8, "created_at": "2026-11-01T00:00:00Z", "labels": ["P2"], "comments": 4},
            {"number": 9, "created_at": "2026-11-01T00:00:00Z", "labels": [], "pull_request": {"url": "x"}},
        ]);
        let issues = parse_issues(&rest.to_string()).unwrap();
        assert_eq!(issues.len(), 1, "a pull request is not an issue");
        assert_eq!((issues[0].number, issues[0].comments.len()), (8, 0));
    }

    #[test]
    fn a_bad_list_is_a_clean_error_without_issue_text() {
        let item = |patch: Value| {
            let mut issue = json!({"number": 7, "createdAt": "2026-11-01T00:00:00Z", "labels": [], "title": "SECRET-TITLE"});
            for (key, value) in patch.as_object().unwrap() {
                issue[key] = value.clone();
            }
            json!([issue]).to_string()
        };
        for bad in [
            "".to_string(),
            "{}".to_string(),
            "[1]".to_string(),
            "[\u{0}]".to_string(),
            item(json!({"number": 0})),
            item(json!({"number": "7"})),
            item(json!({"number": -7})),
            item(json!({"createdAt": "yesterday"})),
            item(json!({"createdAt": null})),
            item(json!({"labels": null})),
            item(json!({"labels": [7]})),
            json!([{"number": 7, "createdAt": "2026-11-01T00:00:00Z", "labels": []}, {"number": 7, "createdAt": "2026-11-01T00:00:00Z", "labels": []}]).to_string(),
        ] {
            let err = parse_issues(&bad).unwrap_err();
            assert_eq!(err.exit_code(), 1, "{bad}");
            assert!(!err.to_string().contains("SECRET-TITLE"));
        }
        assert_eq!(parse_issues("[]").unwrap(), vec![]);
    }
}
