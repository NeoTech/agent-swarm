//! The steps of `coor queue merge bisect` (issue #353): the rule check, the checks against GitHub, the search and the report (PR comment, directed message, channel line); docs/protocol.md section 20 and docs/decisions/353-red-main-bisect.md.

use std::time::Duration;

use serde_json::Value;

use crate::bisect::{agent_of, first_parent, search, Broker, Found, GitHub, MergedPr, RunState};
use crate::error::CoorError;

/// The values of one bisect that the steps need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub base: String,
    pub good: Option<String>,
    pub bad: Option<String>,
    pub poll: Duration,
    pub timeout: Duration,
}

fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// The text of the report: the same text goes to the PR, the author agent and the channel.
pub fn report_text(
    base: &str,
    found: &Found,
    pr: Option<&MergedPr>,
    run: u64,
    bad: &str,
    merges: usize,
) -> String {
    let pr_text = pr.map_or_else(
        || "no PR found".to_string(),
        |pr| format!("PR #{}", pr.number),
    );
    let gate_of = |at: &str| found.tested.iter().find(|(sha, _)| sha == at);
    let red_url = gate_of(&found.red).map_or("(no URL)", |(_, run)| run.url.as_str());
    let parent = short(&found.green);
    // The first commit of the line has the good commit as parent: no gate ran on it.
    let green = if gate_of(&found.green).is_some() {
        format!("The gate is green at its first parent {parent} and red at it ({red_url}).")
    } else {
        format!(
            "Its first parent {parent} is the last green commit (the post-merge run or --good; \
             no gate run). The gate is red at it ({red_url})."
        )
    };
    format!(
        "red main bisect (report only): the first red merge of {base} is {} ({pr_text}). \
         {green} \
         The post-merge run {run} was red at {} and covered {merges} merges. \
         coor reverted nothing; the red-main rules of the repository decide the fix.",
        found.red,
        short(bad),
    )
}

/// The stored post-merge result of `base` in a `queue merge list` answer.
fn stored_result(list: &Value, base: &str) -> Option<Value> {
    list["main"]
        .as_array()?
        .iter()
        .find(|r| r["base"].as_str() == Some(base))
        .cloned()
}

/// Run one bisect. With the rule off, the answer says so and nothing else is read or written.
pub fn bisect(
    plan: &Plan,
    gh: &dyn GitHub,
    broker: &dyn Broker,
    sleep: &dyn Fn(Duration),
) -> Result<String, CoorError> {
    let list = broker.list()?;
    if list["rules"]["bisect_red_main"] != Value::Bool(true) {
        return Ok(
            "red main bisect is off for this channel (rule bisect_red_main): nothing done\n".into(),
        );
    }
    let base = plan.base.as_str();
    let stored = stored_result(&list, base)
        .filter(|r| r["result"] == "red")
        .ok_or_else(|| {
            CoorError::NoWork(format!("the broker has no red post-merge result of {base}"))
        })?;
    let run = stored["run"].as_u64().unwrap_or(0);
    let bad = match &plan.bad {
        Some(bad) => bad.clone(),
        None => stored["head"]
            .as_str()
            .filter(|s| crate::bisect::is_sha(s))
            .map(str::to_string)
            .ok_or_else(|| CoorError::Protocol("the stored red result has no valid head".into()))?,
    };
    // The broker result comes from a CI token: check it against GitHub before any gate run (threat model).
    if !gh.red_at(&bad)? {
        return Err(CoorError::Refused {
            status: 409,
            code: "not_red".into(),
            message: format!("GitHub has no failed post-merge run at {bad}"),
        });
    }
    let good = match &plan.good {
        Some(good) => good.clone(),
        None => gh.last_green()?.ok_or_else(|| {
            CoorError::NoWork(format!("GitHub has no green post-merge run of {base}"))
        })?,
    };
    let line = first_parent(&gh.commits(&good, &bad)?, &good, &bad)?;
    let mut out = format!(
        "red post-merge run {run} of {base} at {bad}: {} merges after the green {good}\n",
        line.len()
    );
    if line.len() < 2 {
        out.push_str("one merge or less: no bisect\n");
        return Ok(out);
    }
    let polls = plan.timeout.as_secs() / plan.poll.as_secs().max(1);
    let found = search(gh, &good, &line, polls, plan.poll, sleep)?;
    for (sha, gate) in &found.tested {
        let state = if gate.state == RunState::Green {
            "green"
        } else {
            "red"
        };
        out.push_str(&format!("gate {sha}: {state} {}\n", gate.url));
    }
    let nonce = |end: &str| format!("bisect-{}-{}-{end}", short(&found.red), short(&bad));
    // A green gate at the red head: the post-merge red has a cause that the gate does not see. Blame no PR.
    if found
        .tested
        .iter()
        .any(|(sha, gate)| *sha == found.red && gate.state == RunState::Green)
    {
        let text = format!(
            "red main bisect (report only): the gate does not reproduce the red result of {base}. \
             The gate is green at {}, where the post-merge run {run} was red. \
             No PR is blamed. coor reverted nothing.",
            short(&bad)
        );
        broker.post("all", &text, &nonce("n"))?;
        out.push_str(&format!("{text}\nsent to all\n"));
        return Ok(out);
    }
    let pr = gh.pr_of(&found.red)?;
    let text = report_text(base, &found, pr.as_ref(), run, &bad, line.len());
    out.push_str(&text);
    out.push('\n');
    if let Some(pr) = &pr {
        let marker = format!("<!-- coor-bisect {} {} -->", found.red, bad);
        if gh.has_comment(pr.number, &marker)? {
            out.push_str(&format!("PR #{} has the report already\n", pr.number));
        } else {
            gh.comment(pr.number, &format!("{marker}\n{text}"))?;
            out.push_str(&format!("commented on PR #{}\n", pr.number));
        }
        if let Some(agent) = agent_of(&pr.body) {
            broker.post(&agent, &text, &nonce("a"))?;
            out.push_str(&format!("sent to {agent}\n"));
        }
    }
    broker.post("all", &text, &nonce("c"))?;
    out.push_str("sent to all\n");
    Ok(out)
}
