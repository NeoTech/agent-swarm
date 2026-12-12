//! The labels of one existing runner, also one that coor did not make (NeoTech/agent-swarm#304, requirement of 2026-12-09): the broker checks and audits the plan, then this code changes GitHub (REST API docs, "Self-hosted runners", labels).

use std::collections::BTreeSet;
use std::io::Write;

use serde_json::json;

use super::broker::{code_of, Broker, LabelOrder};
use super::github::{Call, Failure, GitHub, Runner, Scope};
use super::serve::say;
use super::SELF_HOSTED;
use crate::error::CoorError;

/// Report the end of one order. `Err` has the code.
pub(super) fn done(
    broker: &dyn Broker,
    id: &str,
    result: Result<(), &str>,
) -> Result<(), CoorError> {
    let code = result.err().unwrap_or("done");
    let report = json!({"op": "label_done", "id": id, "ok": result.is_ok(), "code": code});
    match broker.call(report) {
        // The order ended in the broker: too old, or done by a different pass.
        Err(err) if code_of(&err) == "runner_state" => Ok(()),
        other => other.map(|_| ()),
    }
}

fn lower(labels: &[String]) -> BTreeSet<String> {
    labels
        .iter()
        .map(|label| label.to_ascii_lowercase())
        .collect()
}

/// The labels after the order. A label that stays keeps its form.
fn planned(order: &LabelOrder, old: &[String]) -> Vec<String> {
    let named = lower(&order.labels);
    let (present, mut next) = (lower(old), old.to_vec());
    match order.change.as_str() {
        "add" => next.extend(named.difference(&present).cloned()),
        "remove" => next.retain(|label| !named.contains(&label.to_ascii_lowercase())),
        _ => next = named.into_iter().collect(),
    }
    next
}

/// Do one order. An error of the broker stops the pass; an error of GitHub ends the order.
pub(super) fn change(
    broker: &dyn Broker,
    github: &GitHub,
    scope: &Scope,
    runners: &[Runner],
    order: &LabelOrder,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let Some(runner) = runners.iter().find(|runner| runner.name == order.runner) else {
        return done(broker, &order.id, Err("unknown_runner"));
    };
    let read = Call::Labels(scope.clone(), runner.id);
    let old = match github.labels(&read, None) {
        Ok(labels) => labels,
        Err(failure) => return failed(broker, order, failure, diag),
    };
    let next = planned(order, &old.custom);
    // The broker checks the true labels and writes the audit line before GitHub changes.
    let plan = json!({"op": "label_plan", "id": order.id, "old": old.custom, "new": next});
    match broker.call(plan) {
        Ok(_) => {}
        Err(err) => {
            return match code_of(&err) {
                // The broker ended the order itself, with the reason for the admin.
                "label_not_allowed" | "label_protected" | "runner_state" => Ok(()),
                "bad_request" | "runner_plan" => done(broker, &order.id, Err("label_plan")),
                _ => Err(err),
            };
        }
    }
    let (before, wanted) = (lower(&old.custom), lower(&next));
    if before == wanted {
        return done(broker, &order.id, Ok(()));
    }
    let (call, mut labels) = match order.change.as_str() {
        "add" => (
            Call::AddLabels(scope.clone(), runner.id),
            wanted.difference(&before).cloned().collect::<Vec<_>>(),
        ),
        _ => (Call::SetLabels(scope.clone(), runner.id), next),
    };
    if matches!(call, Call::SetLabels(..)) && old.self_hosted {
        // GitHub shows this label as a custom one on some runners. A change must not take it away.
        labels.push(SELF_HOSTED.into());
    }
    let body = json!({"labels": labels});
    // A lost answer can hide a good change, so the labels are read again.
    let after = github
        .labels(&call, Some(&body))
        .or_else(|failure| github.labels(&read, None).map_err(|_| failure));
    match after {
        Ok(after) if lower(&after.custom) == wanted => {
            say(diag, &format!("labels of runner {} changed", order.runner));
            done(broker, &order.id, Ok(()))
        }
        Ok(_) => done(broker, &order.id, Err("github_refused")),
        Err(failure) => failed(broker, order, failure, diag),
    }
}

fn failed(
    broker: &dyn Broker,
    order: &LabelOrder,
    failure: Failure,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let code = failure.code();
    say(diag, &CoorError::from(failure).to_string());
    done(broker, &order.id, Err(code))
}
