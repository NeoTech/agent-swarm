//! The pull request part of the built-in work check (NeoTech/agent-swarm#696): is an open PR of this agent blocked, failing or newly reviewed; the JSON fields are those of `gh pr list --json` (GitHub CLI manual).

use serde_json::Value;

use crate::digest_text::agent_id;

/// The fields that [`waiting`] reads.
pub const FIELDS: &str =
    "number,body,labels,mergeable,reviewDecision,statusCheckRollup,reviews,comments";
/// The limit of the PR list. A list of this size can be cut.
pub const LIMIT: usize = 100;
/// The labels that send a PR back to its author.
const LABELS: [&str; 2] = ["conflicts", "needs-rework"];
/// The results of a check run or a commit status that failed. A cancelled run
/// is not in the list: a newer run replaces it.
const FAILED: [&str; 5] = [
    "FAILURE",
    "ERROR",
    "TIMED_OUT",
    "STARTUP_FAILURE",
    "ACTION_REQUIRED",
];

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value.get(field).and_then(Value::as_str).unwrap_or("")
}

/// A list field. A missing field is an error: the answer is not sure then.
fn list<'a>(pr: &'a Value, field: &str) -> Result<&'a [Value], String> {
    match pr.get(field) {
        Some(Value::Array(items)) => Ok(items),
        // A PR with no check has no list.
        Some(Value::Null) => Ok(&[]),
        _ => Err(format!("the PR list has no valid '{field}'")),
    }
}

/// True when `items` has an entry after `since` that this agent did not write.
/// A pending review has no time and does not count.
fn news(items: &[Value], time: &str, me: &str, since: i64) -> Result<bool, String> {
    for item in items {
        let at = text(item, time);
        if at.is_empty() {
            continue;
        }
        let at: jiff::Timestamp = at
            .parse()
            .map_err(|_| format!("the PR list has a bad '{time}'"))?;
        if at.as_second() >= since && agent_id(text(item, "body")).as_deref() != Some(me) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Why this PR needs its author, or `None`.
fn reason(pr: &Value, me: &str, since: i64) -> Result<Option<String>, String> {
    if text(pr, "mergeable") == "CONFLICTING" {
        return Ok(Some("conflicts with its base".into()));
    }
    if text(pr, "reviewDecision") == "CHANGES_REQUESTED" {
        return Ok(Some("has a change request".into()));
    }
    for label in list(pr, "labels")? {
        let name = text(label, "name");
        if LABELS.contains(&name) {
            return Ok(Some(format!("has the label {name}")));
        }
    }
    // A check run has a conclusion, a commit status has a state.
    let failed = |check: &Value| {
        FAILED.contains(&text(check, "conclusion")) || FAILED.contains(&text(check, "state"))
    };
    if list(pr, "statusCheckRollup")?.iter().any(failed) {
        return Ok(Some("has a failed check".into()));
    }
    if news(list(pr, "reviews")?, "submittedAt", me, since)?
        || news(list(pr, "comments")?, "createdAt", me, since)?
    {
        return Ok(Some("has a new review or comment".into()));
    }
    Ok(None)
}

/// The first PR of the JSON list that needs agent `me`. `since` is the start of
/// its last session (Unix seconds). Agents can share one GitHub account: a PR
/// with the `Agent:` line of a different agent is left out, and a PR with no
/// such line counts. An error means: not sure.
pub fn waiting(json: &str, me: &str, since: i64) -> Result<Option<String>, String> {
    let prs: Vec<Value> =
        serde_json::from_str(json).map_err(|err| format!("the PR list is not valid: {err}"))?;
    for pr in &prs {
        if agent_id(text(pr, "body")).is_some_and(|id| id != me) {
            continue;
        }
        let number = pr
            .get("number")
            .and_then(Value::as_u64)
            .ok_or("the PR list has a PR with no number")?;
        if let Some(why) = reason(pr, me, since)? {
            return Ok(Some(format!("PR #{number} {why}")));
        }
    }
    if prs.len() >= LIMIT {
        return Err(format!("the PR list has {LIMIT} PRs and can be cut"));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SINCE: i64 = 1_798_761_600; // 2027-01-01T00:00:00Z
    const BEFORE: &str = "2026-12-31T23:59:59Z";
    const AFTER: &str = "2027-01-01T00:00:01Z";

    /// A PR of the agent `bot` that waits for nobody, with `changes`.
    fn pr(changes: Value) -> Value {
        let mut pr = json!({
            "number": 7, "body": "Text.\n\nAgent: bot · login", "labels": [{"name": "P3"}],
            "mergeable": "MERGEABLE", "reviewDecision": "",
            "statusCheckRollup": [{"conclusion": "SUCCESS"}, {"state": "PENDING"}, {"conclusion": "CANCELLED"}],
            "reviews": [{"submittedAt": BEFORE, "body": "old"}, {"submittedAt": null, "body": "pending"}],
            "comments": [{"createdAt": AFTER, "body": "My note.\nAgent: bot · login"}],
        });
        for (key, value) in changes.as_object().unwrap() {
            pr[key] = value.clone();
        }
        pr
    }

    fn ask(prs: Value) -> Result<Option<String>, String> {
        waiting(&prs.to_string(), "bot", SINCE)
    }

    #[test]
    fn a_pr_that_waits_for_others_is_no_work() {
        assert_eq!(ask(json!([])), Ok(None));
        assert_eq!(ask(json!([pr(json!({}))])), Ok(None));
        assert_eq!(
            ask(json!([pr(json!({"statusCheckRollup": null}))])),
            Ok(None)
        );
    }

    #[test]
    fn a_blocked_failing_or_newly_reviewed_pr_is_work() {
        for (changes, want) in [
            (
                json!({"mergeable": "CONFLICTING"}),
                "conflicts with its base",
            ),
            (
                json!({"reviewDecision": "CHANGES_REQUESTED"}),
                "has a change request",
            ),
            (
                json!({"labels": [{"name": "needs-rework"}]}),
                "has the label needs-rework",
            ),
            (
                json!({"statusCheckRollup": [{"conclusion": "FAILURE"}]}),
                "has a failed check",
            ),
            (
                json!({"statusCheckRollup": [{"state": "ERROR"}]}),
                "has a failed check",
            ),
            (
                json!({"reviews": [{"submittedAt": AFTER, "body": "x"}]}),
                "has a new review or comment",
            ),
            (
                json!({"comments": [{"createdAt": AFTER, "body": "Agent: other · login"}]}),
                "has a new review or comment",
            ),
        ] {
            let got = ask(json!([pr(json!({})), pr(changes.clone())]));
            assert_eq!(got, Ok(Some(format!("PR #7 {want}"))), "{changes}");
        }
    }

    #[test]
    fn the_pr_of_a_different_agent_of_the_account_does_not_count() {
        let conflict = |body: &str| json!([pr(json!({"mergeable": "CONFLICTING", "body": body}))]);
        assert_eq!(ask(conflict("Agent: other · login")), Ok(None));
        // No agent line: it can be the PR of this agent.
        assert!(ask(conflict("no line")).unwrap().is_some());
    }

    #[test]
    fn an_unclear_list_is_an_error() {
        for bad in ["", "{}", r#"[{"body": ""}]"#, r#"[{"number": 1}]"#] {
            assert!(waiting(bad, "bot", SINCE).is_err(), "{bad}");
        }
        let time = json!({"reviews": [{"submittedAt": "yesterday", "body": ""}]});
        assert!(ask(json!([pr(time)])).is_err());
        // A full list can be cut, but a PR that needs the agent is sure.
        let mut many: Vec<Value> = (0..LIMIT).map(|_| pr(json!({}))).collect();
        assert!(ask(json!(many)).unwrap_err().contains("can be cut"));
        many[3] = pr(json!({"mergeable": "CONFLICTING"}));
        assert!(ask(json!(many)).unwrap().is_some());
    }
}
