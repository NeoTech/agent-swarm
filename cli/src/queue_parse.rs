//! The argument parser of `coor queue` (issues #82, #186, #190, #334, #352 and the train rules of #349): the wire body of each broker queue operation in docs/protocol.md section 20.
use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::error::CoorError;
use crate::settings;
use serde_json::{json, Map, Value};

pub(crate) fn number(text: &str, cap: u64) -> Result<Value, CoorError> {
    text.parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && *n <= cap)
        .map(|n| json!(n))
        .ok_or_else(|| CoorError::Usage("invalid queue number".into()))
}
/// A whole number from `low` to `high`; the broker checks the same range (#349).
pub(crate) fn ranged(name: &str, text: &str, low: u64, high: u64) -> Result<Value, CoorError> {
    text.parse::<u64>()
        .ok()
        .filter(|n| (low..=high).contains(n))
        .map(|n| json!(n))
        .ok_or_else(|| CoorError::Usage(format!("--{name} needs a number from {low} to {high}")))
}
/// A `true` or `false` option value.
fn boolean(name: &str, text: &str) -> Result<Value, CoorError> {
    match text {
        "true" => Ok(json!(true)),
        "false" => Ok(json!(false)),
        _ => Err(CoorError::Usage(format!("--{name} needs true or false"))),
    }
}
/// The most dependencies of one merge entry; the broker checks the same cap (#186).
const MAX_AFTER: usize = 16;
/// The most path prefixes of the rule `train_solo_paths` (#349).
pub(crate) const MAX_SOLO_PATHS: usize = 20;
/// The most characters of one path prefix of `train_solo_paths`.
const MAX_PATH_CHARS: usize = 200;
/// Add the PRs of one `--after` value (a comma list) to the dependency list of the body.
fn after(body: &mut Map<String, Value>, text: &str) -> Result<(), CoorError> {
    let list = body.entry("after").or_insert_with(|| json!([]));
    let Value::Array(items) = list else {
        return Err(CoorError::Usage("repeated queue option".into()));
    };
    for part in text.split(',') {
        let pr = number(part.trim(), crate::lease_key::MAX_NUMBER)?;
        if items.contains(&pr) {
            return Err(CoorError::Usage("--after names a PR two times".into()));
        }
        items.push(pr);
    }
    if items.len() > MAX_AFTER {
        return Err(CoorError::Usage(format!(
            "--after takes at most {MAX_AFTER} PRs"
        )));
    }
    Ok(())
}
/// The path prefixes of `--train-solo-paths`: a comma list of 1 to 20 distinct
/// relative paths, each without a space, a control character or `..` (#349).
pub(crate) fn solo_paths(text: &str) -> Result<Value, CoorError> {
    let bad = || {
        CoorError::Usage(format!(
            "--train-solo-paths needs 1 to {MAX_SOLO_PATHS} distinct path prefixes, comma separated"
        ))
    };
    let mut list: Vec<String> = Vec::new();
    for part in text.split(',') {
        let path = part.trim();
        if path.is_empty()
            || path.chars().count() > MAX_PATH_CHARS
            || path.starts_with('/')
            || path.split('/').any(|s| s == "..")
            || path.chars().any(|c| c.is_control() || c.is_whitespace())
            || list.iter().any(|p| p == path)
        {
            return Err(bad());
        }
        list.push(path.to_string());
    }
    if list.len() > MAX_SOLO_PATHS {
        return Err(bad());
    }
    Ok(json!(list))
}
/// One flag without a value that sets a boolean field of the body.
fn flag(body: &mut Map<String, Value>, field: &str, value: bool) -> Result<(), CoorError> {
    if body.insert(field.into(), json!(value)).is_some() {
        return Err(CoorError::Usage("repeated queue option".into()));
    }
    Ok(())
}
/// The value of one queue option, checked; the wire name is the option name with `_`.
fn value(name: &str, value: String) -> Result<Value, CoorError> {
    Ok(match name {
        "pr" => number(&value, crate::lease_key::MAX_NUMBER)?,
        "branch" => json!(crate::lease_args::parse_branch(&value)
            .ok_or_else(|| CoorError::Usage("--branch needs a branch name".into()))?),
        "review-limit" | "host-limit" | "agent-limit" => number(&value, 32)?,
        // The lease churn rules of issue #264; the broker checks the lower limits.
        "churn-cycles" => number(&value, 32)?,
        "churn-window-min" => number(&value, 1440)?,
        "churn-short-min" => number(&value, 240)?,
        // The entry limits of each kind (#334); the broker checks the same range.
        "review-queue-max" | "merge-queue-max" => number(&value, 100)?,
        // The train rules of #349; the broker checks the same ranges.
        "train-max" => ranged(name, &value, 2, 8)?,
        "train-start-min" | "train-timeout-min" => ranged(name, &value, 10, 240)?,
        "train-job-min" => ranged(name, &value, 5, 225)?,
        "train-split" => match value.as_str() {
            "bisect" | "prefixes" => json!(value),
            _ => {
                return Err(CoorError::Usage(
                    "--train-split needs bisect or prefixes".into(),
                ))
            }
        },
        "train-solo-paths" => solo_paths(&value)?,
        "train" => number(&value, crate::message::MAX_SEQ)?,
        "agent" if !crate::message::is_agent_id(&value) => {
            return Err(CoorError::Usage("--agent needs an agent id".into()))
        }
        "run" => number(&value, crate::message::MAX_SEQ)?,
        "result" => match value.as_str() {
            "green" | "red" => json!(value),
            _ => return Err(CoorError::Usage("--result needs green or red".into())),
        },
        "hold" | "require-clean-review" | "refresh-order" | "bisect-red-main" | "conflicting" => {
            boolean(name, &value)?
        }
        "verdict" if !["clean", "changes"].contains(&value.as_str()) => {
            return Err(CoorError::Usage("--verdict needs clean or changes".into()))
        }
        _ => json!(value),
    })
}
/// The options that take a value.
const VALUE_OPTIONS: &[&str] = &[
    "pr",
    "head",
    "base",
    "branch",
    "host",
    "lease-id",
    "hold",
    "reason",
    "priority",
    "review-limit",
    "host-limit",
    "agent-limit",
    "verdict",
    "require-clean-review",
    "refresh-order",
    "bisect-red-main",
    "conflicting",
    "churn-cycles",
    "churn-window-min",
    "churn-short-min",
    "review-queue-max",
    "merge-queue-max",
    "agent",
    "run",
    "result",
    "train-max",
    "train-split",
    "train-start-min",
    "train-timeout-min",
    "train-job-min",
    "train-solo-paths",
];
/// The fields that each operation takes (the wire names).
fn allowed(op: &str) -> Result<&'static [&'static str], CoorError> {
    Ok(match op {
        "enqueue" => &["pr", "head", "base", "host", "branch", "after", "solo"],
        "next" => &["pr", "head", "base"],
        // `train` is the train form of `check` (#349): the holder of the train lease checks a member.
        "check" => &["pr", "head", "base", "lease_id", "train"],
        "release" => &["pr", "head", "base", "lease_id", "verdict"],
        "cancel" => &["pr", "head", "base", "agent", "reason"],
        "list" => &[],
        "rules" => &[
            "review_limit",
            "host_limit",
            "agent_limit",
            "require_clean_review",
            "refresh_order",
            "bisect_red_main",
            "churn_cycles",
            "churn_window_min",
            "churn_short_min",
            "review_queue_max",
            "merge_queue_max",
            "train",
            "train_max",
            "train_split",
            "train_start_min",
            "train_timeout_min",
            "train_job_min",
            "train_solo_paths",
            "reason",
        ],
        "hold" => &["hold", "reason"],
        "priority" => &["pr", "head", "base", "priority", "reason"],
        "main_result" => &["base", "head", "run", "result"],
        "main_clear" => &["base", "reason", "reset"],
        // The refresh order of a conflicting PR (#352).
        "conflict" => &["pr", "head", "base", "conflicting"],
        "refresh_ack" => &["pr", "head", "base"],
        // Set (any worker) or clear (admin, with a reason) the `solo` mark of a merge entry (#349).
        "solo" => &["pr", "head", "base", "solo", "reason"],
        _ => return Err(CoorError::Usage("unknown queue operation".into())),
    })
}
fn usage(text: String) -> CoorError {
    CoorError::Usage(text)
}
pub(crate) fn parse(args: &[String]) -> Result<(settings::Overrides, Value, bool), CoorError> {
    let mut flags = settings::Overrides::default();
    let mut words = Words::new(args);
    let mut plain = Vec::new();
    let mut body = Map::new();
    let mut help = false;
    while let Some(word) = words.next() {
        match word {
            Word::Plain(text) => plain.push(text),
            Word::Option(name, inline) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    help = true;
                }
                "after" => after(&mut body, &words.value(&name, inline)?)?,
                "reset" => {
                    no_value(&name, &inline)?;
                    flag(&mut body, "reset", true)?;
                }
                // `--solo` marks a merge entry for a train of one (#349); `--clear` lifts the mark.
                "solo" | "clear" => {
                    no_value(&name, &inline)?;
                    flag(&mut body, "solo", name == "solo")?;
                }
                // `rules --train true|false` is the switch; `check --train <id>` names a train.
                "train" => {
                    let text = words.value(&name, inline)?;
                    let v = if ["true", "false"].contains(&text.as_str()) {
                        boolean(&name, &text)?
                    } else {
                        value("train", text)?
                    };
                    if body.insert("train".into(), v).is_some() {
                        return Err(usage("repeated queue option".into()));
                    }
                }
                n if VALUE_OPTIONS.contains(&n) => {
                    let v = value(n, words.value(&name, inline)?)?;
                    if body.insert(n.replace('-', "_"), v).is_some() {
                        return Err(usage("repeated queue option".into()));
                    }
                }
                _ => {
                    if !settings_option(&mut flags, &mut words, &name, inline)? {
                        return Err(unknown("queue", &name));
                    }
                }
            },
        }
    }
    if help {
        return Ok((flags, Value::Null, true));
    }
    if plain.len() != 2 || !["review", "merge"].contains(&plain[0].as_str()) {
        return Err(usage("use coor queue <review|merge> <operation>".into()));
    }
    // The CLI spells the post-merge operations with a dash; the wire uses `_` (#190).
    let op = match plain[1].as_str() {
        "main-result" => "main_result",
        "main-clear" => "main_clear",
        "refresh-ack" => "refresh_ack",
        op => op,
    };
    let allowed = allowed(op)?;
    if body.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(usage("option does not fit queue operation".into()));
    }
    check_needs(op, &plain[1], &plain[0], &body)?;
    if let Some(head) = body.get("head").and_then(Value::as_str) {
        if !is_sha(head) {
            return Err(usage("--head needs a full lowercase Git commit SHA".into()));
        }
    }
    if op == "solo" {
        body.entry("solo").or_insert(json!(true));
    }
    body.insert("kind".into(), json!(plain[0]));
    body.insert("op".into(), json!(op));
    Ok((flags, Value::Object(body), false))
}
/// True for a full lowercase Git commit SHA (40 hex digits).
pub(crate) fn is_sha(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
/// The cross-field rules of one operation: needed fields and the queue kind.
fn check_needs(
    op: &str,
    word: &str,
    kind: &str,
    body: &Map<String, Value>,
) -> Result<(), CoorError> {
    let has = |key: &str| body.contains_key(key);
    let merge_only = |what: &str| usage(format!("use coor queue merge {what}"));
    let identity = [
        "enqueue",
        "check",
        "release",
        "cancel",
        "priority",
        "conflict",
        "refresh_ack",
        "solo",
    ];
    if identity.contains(&op) {
        for key in ["pr", "head", "base"] {
            if !has(key) {
                return Err(usage(format!("queue {op} needs --{key}")));
            }
        }
    }
    let needs: &[&str] = match op {
        "main_result" => &["base", "head", "run", "result"],
        "main_clear" => &["base", "reason"],
        "conflict" => &["conflicting"],
        _ => &[],
    };
    if let Some(key) = needs.iter().find(|key| !has(key)) {
        return Err(usage(format!("queue {word} needs --{key}")));
    }
    let merge_ops = ["conflict", "refresh_ack", "solo"];
    if (!needs.is_empty() || merge_ops.contains(&op)) && kind != "merge" {
        return Err(merge_only(word));
    }
    if has("after") && kind != "merge" {
        return Err(usage("only a merge entry takes --after".into()));
    }
    if has("solo") && kind != "merge" {
        return Err(usage("only a merge entry takes --solo".into()));
    }
    if op == "enqueue" && body.get("solo") == Some(&json!(false)) {
        return Err(usage("queue enqueue takes --solo, not --clear".into()));
    }
    if has("verdict") && kind != "review" {
        return Err(usage("only a review release takes --verdict".into()));
    }
    if op == "enqueue" && kind == "review" && !has("host") {
        return Err(usage(
            "review enqueue needs --host with an opaque host ID".into(),
        ));
    }
    if (op == "rules" || op == "check") && has("train") && kind != "merge" {
        return Err(usage("only the merge queue has trains".into()));
    }
    // `rules --train` is the switch (true or false); `check --train` is a train id.
    match (op, body.get("train")) {
        ("rules", Some(v)) if !v.is_boolean() => {
            return Err(usage("rules --train needs true or false".into()))
        }
        ("check", Some(v)) if !v.is_u64() => {
            return Err(usage("check --train needs a train id".into()))
        }
        _ => {}
    }
    if op == "solo" {
        // A worker sets the mark; only an admin clears it, and says why (#349, section 10 rule 2).
        let clear = body.get("solo") == Some(&json!(false));
        if clear != has("reason") {
            return Err(usage(
                "queue merge solo takes --reason only with --clear".into(),
            ));
        }
    }
    for (key, needed) in [
        ("lease_id", ["check", "release"].contains(&op)),
        ("reason", ["hold", "rules", "priority"].contains(&op)),
        ("hold", op == "hold"),
        ("priority", op == "priority"),
    ] {
        if needed && !has(key) {
            return Err(usage(format!(
                "queue {op} needs --{}",
                key.replace('_', "-")
            )));
        }
    }
    // An admin cancel names the agent of the entry and says why; an own cancel has neither (#334).
    if op == "cancel" && has("agent") != has("reason") {
        return Err(usage(
            "queue cancel takes --agent and --reason together".into(),
        ));
    }
    Ok(())
}
