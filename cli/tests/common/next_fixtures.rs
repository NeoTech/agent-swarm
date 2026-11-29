//! Shared fixtures of the `coor next` tests: the fake GitHub issue list, the hand Pick order and small file helpers (NeoTech/agent-swarm#9, docs/protocol.md section 14).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::run::Run;

pub fn issue(number: u64, day: u32, labels: &[&str]) -> Value {
    json!({"number": number, "createdAt": format!("2026-10-{day:02}T00:00:00Z"), "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(), "comments": [], "title": "ISSUE-TITLE-TEXT"})
}

/// The fake GitHub list. The hand Pick by AGENTS.md "Issue Law" gives:
/// bug lane 104, 101, 103, 102, 110, 105 and enhancement lane 203, 202, 201.
/// With a free slot in each lane, the lower priority number comes first:
/// 203 (P6) comes before 105 (P7).
pub fn fixed_set() -> Vec<Value> {
    vec![
        issue(101, 5, &["bug", "P1", "source:agent", "effort:high"]),
        issue(102, 2, &["bug", "P2", "effort:high"]),
        issue(103, 9, &["bug", "P1", "source:agent", "effort:max"]),
        issue(104, 20, &["bug", "P1", "effort:high"]),
        issue(105, 1, &["P7", "source:agent", "effort:low"]),
        issue(106, 1, &["bug", "P1", "claimed"]),
        issue(107, 1, &["bug", "P1", "blocked"]),
        issue(108, 1, &["bug", "P1", "in-review"]),
        issue(109, 1, &["bug", "P1", "needs-research"]),
        issue(110, 3, &["bug", "enhancement", "P3", "effort:medium"]),
        issue(111, 1, &["bug", "P?"]),
        issue(
            201,
            4,
            &["enhancement", "P4", "source:agent", "effort:medium"],
        ),
        issue(202, 8, &["enhancement", "P8", "effort:max"]),
        issue(203, 9, &["enhancement", "P6", "effort:high"]),
        issue(204, 1, &["enhancement", "P4", "claimed"]),
    ]
}

pub const HAND_PICK: [u64; 9] = [104, 101, 103, 102, 110, 203, 105, 202, 201];

pub fn write(home: &Path, name: &str, text: &str) -> String {
    let path: PathBuf = home.join(name);
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

pub fn issues_file(home: &Path, set: &[Value]) -> String {
    write(home, "issues.json", &Value::Array(set.to_vec()).to_string())
}

/// The built-in Pick order with no lane limit, to see the whole order.
pub fn rules_without_limits(home: &Path) -> String {
    write(
        home,
        "pick-order.toml",
        &coor::pick_rules::DEFAULT_RULES.replace("limit = 2", ""),
    )
}

pub fn line(stdout: &str) -> Value {
    assert_eq!(stdout.lines().count(), 1, "one JSON line: {stdout:?}");
    serde_json::from_str(stdout.trim()).unwrap()
}

pub fn issue_of(run: &Run) -> u64 {
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    line(&run.stdout)["key"]
        .as_str()
        .unwrap()
        .strip_prefix("issue:")
        .unwrap()
        .parse()
        .unwrap()
}
