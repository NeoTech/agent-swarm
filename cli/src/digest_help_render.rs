//! Text and JSON formatters for `coor digest --help-wanted` (NeoTech/agent-swarm#529).

use std::io::Write;

use serde_json::{json, Map, Value};

use crate::digest_help_eval::{HelpKind, WantedEntry};
use crate::digest_help_vendor::vendor_of;
use crate::digest_text::agent_id;
use crate::error::one_line;
use crate::merge_audit::format_time;

/// One diagnostic line. An error of the write is ignored: a stderr that
/// nobody reads must not stop the run or drop its answer (#598).
pub fn to_stderr(text: &str) {
    let _ = writeln!(crate::shown::stderr(), "coor digest: {text}");
}

/// The notes of a run whose stdout is JSON (#598).
pub fn notes_to_stderr(notes: &[String]) {
    for note in notes {
        to_stderr(&format!("note: {}", one_line(note)));
    }
}

/// The priority label of the rules (`priorities = ["P1", "P3"]` shows `P3`,
/// not the position), or `P-` without one.
fn priority_word(label: Option<&str>) -> String {
    label.map_or_else(|| "P-".to_string(), one_line)
}

/// JSON summary for `coor digest --help-wanted --json`.
pub fn to_json(entries: &[WantedEntry]) -> Value {
    let candidates: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "pr": e.pr.number,
                "kind": e.kind.word(),
                "priority": priority_word(e.priority_label.as_deref()),
                "author": e.pr.author,
                "author_agent": agent_id(&e.pr.body),
                "head": e.pr.head,
                "idle_hours": e.idle_secs / 3600,
                "reason": e.reason,
                "title": one_line(&e.pr.title),
            })
        })
        .collect();
    json!({
        "help_wanted": true,
        "candidates": candidates,
        "total": entries.len(),
    })
}

/// Combine the broker's lease object with the picked PR details.
pub fn merge_lease_json(lease: Value, entry: &WantedEntry) -> Value {
    let mut map = match lease {
        Value::Object(map) => map,
        other => {
            let mut m = Map::new();
            m.insert("lease".to_string(), other);
            m
        }
    };
    map.insert("pr".into(), json!(entry.pr.number));
    map.insert("action".into(), json!(entry.kind.word()));
    map.insert(
        "priority".into(),
        json!(priority_word(entry.priority_label.as_deref())),
    );
    map.insert("author".into(), json!(entry.pr.author));
    // #622: the writer's agent id and vendor (null when not known).
    map.insert("author_agent".into(), json!(agent_id(&entry.pr.body)));
    map.insert("author_vendor".into(), json!(vendor_of(&entry.pr.body)));
    map.insert("head".into(), json!(entry.pr.head));
    map.insert("idle_hours".into(), json!(entry.idle_secs / 3600));
    map.insert("reason".into(), json!(entry.reason));
    map.insert("title".into(), json!(one_line(&entry.pr.title)));
    Value::Object(map)
}

/// Human-readable output for `coor digest --help-wanted`.
pub fn render_text(
    repo: &str,
    rules: &str,
    now: i64,
    entries: &[WantedEntry],
    notes: &[String],
) -> String {
    let audits = entries.iter().filter(|e| e.kind == HelpKind::Audit).count();
    let reviews = entries
        .iter()
        .filter(|e| e.kind == HelpKind::Review)
        .count();
    let takeovers = entries
        .iter()
        .filter(|e| e.kind == HelpKind::Takeover)
        .count();
    let mut out = format!(
        "coor digest --help-wanted of {repo} at {} (rules: {rules}; read-only)\n{} open PRs of other agents need help: {audits} audit, {reviews} review, {takeovers} takeover.\n",
        format_time(now),
        entries.len(),
    );
    for note in notes {
        out.push_str(&format!("note: {}\n", one_line(note)));
    }
    for e in entries {
        let pri = priority_word(e.priority_label.as_deref());
        let title = one_line(&e.pr.title);
        let short = e.pr.head.get(..12).unwrap_or(&e.pr.head);
        out.push_str(&format!(
            "\n{:<8} #{} {pri} {} · {title} · {short} · {}\n",
            e.kind.word(),
            e.pr.number,
            one_line(&e.pr.author),
            one_line(&e.reason),
        ));
    }
    out
}
