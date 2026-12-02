//! Review reservations and merge ordering for issue #82; broker queue operations in docs/protocol.md.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings};
use serde_json::{json, Map, Value};

const USAGE: &str = "Usage: coor queue <review|merge> <enqueue|next|check|release|cancel|list|hold|priority|rules> [options] [settings]\n       coor queue merge main-result --base <branch> --head <SHA> --run <N> --result <green|red> [settings]\n       coor queue merge main-clear --base <branch> --reason <text> [--reset] [settings]\n       coor queue merge audit [--repo <owner/repo>] [--base <branch>] [--since <age>] [--post]\n\n  --pr <N> --head <40 hex SHA> --base <branch>  exact PR identity\n  --host <opaque ID>      review build host (enqueue only)\n  --branch <name>         head branch of the PR (enqueue only, optional): links\n                          the entry to the issue lease of that branch\n  --after <PR[,PR]>       merge enqueue only, optional, repeatable: serve this\n                          entry only after each named PR left the merge queue;\n                          a PR that is not in the queue does not block\n  --lease-id <ID>         generation from next (check and release)\n  --hold <true|false> --reason <text>           manual hold for the whole channel:\n                          the holder of coordinator:main or an admin\n  --priority <normal|fix-hold> --reason <text>  override (admin)\n  --review-limit <N> --host-limit <N> --agent-limit <N> --reason <text>\n  main-result             the post-merge result of --head on --base (role\n                          ci-reporter or admin); --run is the run number. A red\n                          result holds the merges of the base until a later\n                          green run or an admin main-clear\n  main-clear              lift the red hold of --base (admin); --reset also\n                          forgets the stored run, so any run number counts again\n\nCheck the lease immediately before posting a review or merging. Exit 4 means\nyou do not hold the exact PR, head and generation. Check GitHub reviews, head\nand checks before each merge. A queue entry gives no approval.\n";

fn number(text: &str, cap: u64) -> Result<Value, CoorError> {
    text.parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && *n <= cap)
        .map(|n| json!(n))
        .ok_or_else(|| CoorError::Usage("invalid queue number".into()))
}
/// The most dependencies of one merge entry; the broker checks the same cap (#186).
const MAX_AFTER: usize = 16;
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
fn parse(args: &[String]) -> Result<(settings::Overrides, Value, bool), CoorError> {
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
                    if body.insert("reset".into(), json!(true)).is_some() {
                        return Err(CoorError::Usage("repeated queue option".into()));
                    }
                }
                "pr" | "head" | "base" | "branch" | "host" | "lease-id" | "hold" | "reason"
                | "priority" | "review-limit" | "host-limit" | "agent-limit" | "run" | "result" => {
                    let value = words.value(&name, inline)?;
                    let value = match name.as_str() {
                        "pr" => number(&value, crate::lease_key::MAX_NUMBER)?,
                        "branch" => {
                            json!(crate::lease_args::parse_branch(&value).ok_or_else(|| {
                                CoorError::Usage("--branch needs a branch name".into())
                            })?)
                        }
                        "review-limit" | "host-limit" | "agent-limit" => number(&value, 32)?,
                        "run" => number(&value, crate::message::MAX_SEQ)?,
                        "result" => match value.as_str() {
                            "green" | "red" => json!(value),
                            _ => {
                                return Err(CoorError::Usage("--result needs green or red".into()))
                            }
                        },
                        "hold" => match value.as_str() {
                            "true" => json!(true),
                            "false" => json!(false),
                            _ => return Err(CoorError::Usage("--hold needs true or false".into())),
                        },
                        _ => json!(value),
                    };
                    if body.insert(name.replace('-', "_"), value).is_some() {
                        return Err(CoorError::Usage("repeated queue option".into()));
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
        return Err(CoorError::Usage(
            "use coor queue <review|merge> <operation>".into(),
        ));
    }
    // The CLI spells the post-merge operations with a dash; the wire uses `_` (#190).
    let op = match plain[1].as_str() {
        "main-result" => "main_result",
        "main-clear" => "main_clear",
        op => op,
    };
    let allowed: &[&str] = match op {
        "enqueue" => &["pr", "head", "base", "host", "branch", "after"],
        "next" => &["pr", "head", "base"],
        "check" | "release" => &["pr", "head", "base", "lease_id"],
        "cancel" => &["pr", "head", "base"],
        "list" => &[],
        "rules" => &["review_limit", "host_limit", "agent_limit", "reason"],
        "hold" => &["hold", "reason"],
        "priority" => &["pr", "head", "base", "priority", "reason"],
        "main_result" => &["base", "head", "run", "result"],
        "main_clear" => &["base", "reason", "reset"],
        _ => return Err(CoorError::Usage("unknown queue operation".into())),
    };
    if body.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(CoorError::Usage(
            "option does not fit queue operation".into(),
        ));
    }
    if ["enqueue", "check", "release", "cancel", "priority"].contains(&op) {
        for key in ["pr", "head", "base"] {
            if !body.contains_key(key) {
                return Err(CoorError::Usage(format!("queue {op} needs --{key}")));
            }
        }
    }
    let needs: &[&str] = match op {
        "main_result" => &["base", "head", "run", "result"],
        "main_clear" => &["base", "reason"],
        _ => &[],
    };
    if let Some(key) = needs.iter().find(|key| !body.contains_key(**key)) {
        return Err(CoorError::Usage(format!(
            "queue {} needs --{key}",
            plain[1]
        )));
    }
    if !needs.is_empty() && plain[0] != "merge" {
        return Err(CoorError::Usage(format!(
            "use coor queue merge {}",
            plain[1]
        )));
    }
    if body.contains_key("after") && plain[0] != "merge" {
        return Err(CoorError::Usage("only a merge entry takes --after".into()));
    }
    if op == "enqueue" && plain[0] == "review" && !body.contains_key("host") {
        return Err(CoorError::Usage(
            "review enqueue needs --host with an opaque host ID".into(),
        ));
    }
    for (key, needed) in [
        ("lease_id", ["check", "release"].contains(&op)),
        ("reason", ["hold", "rules", "priority"].contains(&op)),
        ("hold", op == "hold"),
        ("priority", op == "priority"),
    ] {
        if needed && !body.contains_key(key) {
            return Err(CoorError::Usage(format!(
                "queue {op} needs --{}",
                key.replace('_', "-")
            )));
        }
    }
    if let Some(head) = body.get("head").and_then(Value::as_str) {
        if head.len() != 40
            || !head
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(CoorError::Usage(
                "--head needs a full lowercase Git commit SHA".into(),
            ));
        }
    }
    body.insert("kind".into(), json!(plain[0]));
    body.insert("op".into(), json!(op));
    Ok((flags, Value::Object(body), false))
}
fn map_error(err: CoorError) -> CoorError {
    match &err {
        CoorError::Refused { code, .. }
            if ["not_holder", "lease_held", "stale_head"].contains(&code.as_str()) =>
        {
            CoorError::NotHolder(err.to_string())
        }
        CoorError::Refused { code, .. } if code == "queue_wait" => {
            CoorError::NoWork(err.to_string())
        }
        _ => err,
    }
}
fn check_answer(answer: &Value, request: &Value) -> Result<(), CoorError> {
    let bad = || CoorError::Protocol("invalid queue response or lease identity".into());
    if !answer.is_object() {
        return Err(bad());
    }
    let op = request["op"].as_str().unwrap_or("");
    if !["enqueue", "next", "check", "release", "cancel", "priority"].contains(&op) {
        return Ok(());
    }
    for key in ["kind", "pr", "head", "base", "lease_id"] {
        if request.get(key).is_some_and(|v| answer.get(key) != Some(v)) {
            return Err(bad());
        }
    }
    if !answer["pr"]
        .as_u64()
        .is_some_and(|n| (1..=crate::lease_key::MAX_NUMBER).contains(&n))
        || !answer["head"].as_str().is_some_and(|s| {
            s.len() == 40
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        || !answer["base"].as_str().is_some_and(|s| !s.is_empty())
        || !answer["agent"]
            .as_str()
            .is_some_and(crate::message::is_agent_id)
        || !matches!(
            answer["state"].as_str(),
            Some("waiting" | "reserved" | "active")
        )
    {
        return Err(bad());
    }
    if ["next", "check"].contains(&op) {
        if answer["state"] != "active"
            || !answer["lease_id"].as_str().is_some_and(|s| {
                s.len() == 16
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
        {
            return Err(bad());
        }
        let times: Option<Vec<u64>> = ["taken_at", "expires_at", "hard_limit"]
            .iter()
            .map(|k| answer[k].as_u64().filter(|n| *n <= crate::message::MAX_SEQ))
            .collect();
        if !times.is_some_and(|t| t[0] <= t[1] && t[1] <= t[2]) {
            return Err(bad());
        }
    }
    Ok(())
}

pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    // The audit reads GitHub and the log; it is no broker queue operation (#187).
    if args.len() >= 2 && args[0] == "merge" && args[1] == "audit" {
        return crate::merge_audit::run(&args[2..], env);
    }
    let (flags, body, help) = parse(args)?;
    if help {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let answer = http::Client::new(&settings.endpoint, &settings.channel, &token)
        .post_json("queue", &body)
        .map_err(map_error)?;
    // The broker binds each lease to the agent of the token (a `gh-<id>` name
    // after `coor login`). The `agent_id` of config.toml is free text and is
    // not that name, so it is never compared with `answer["agent"]` (#147).
    check_answer(&answer, &body)?;
    let text = serde_json::to_string(&answer)
        .map_err(|_| CoorError::Protocol("cannot format queue response".into()))?;
    Ok(format!("{}\n", token.scrub(&text)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn exact_identity_is_required_and_settings_are_separate() {
        assert!(parse(&args(&["review", "check", "--pr", "7"])).is_err());
        assert!(parse(&args(&[
            "review",
            "enqueue",
            "--pr",
            "7",
            "--head",
            &"a".repeat(40),
            "--base",
            "main"
        ]))
        .is_err());
        let (flags, v, _) = parse(&args(&[
            "review",
            "check",
            "--pr",
            "7",
            "--head",
            &"a".repeat(40),
            "--base",
            "main",
            "--lease-id",
            "abcdefghijklmnop",
            "--home",
            "/tmp/queue-home",
        ]))
        .unwrap();
        assert_eq!(v["pr"], 7);
        assert!(flags.home.is_some());
        assert!(v.get("home").is_none());
    }
    #[test]
    fn hold_takes_no_base() {
        let hold = ["merge", "hold", "--hold", "true", "--reason", "cut"];
        assert!(parse(&args(&hold)).is_ok());
        let mut with_base = hold.to_vec();
        with_base.extend(["--base", "main"]);
        assert!(
            parse(&args(&with_base)).is_err(),
            "the hold is channel-wide"
        );
    }
    #[test]
    fn invalid_flags_and_heads_fail_before_settings_load() {
        for v in [
            vec!["merge", "next", "--priority", "fix-hold"],
            vec!["merge", "hold", "--hold", "yes", "--reason", "hold"],
            vec!["review", "list", "--pr", "1"],
            vec!["merge", "next", "--head", "bad"],
            vec![
                "merge",
                "rules",
                "--review-limit",
                "33",
                "--reason",
                "capacity",
            ],
        ] {
            assert!(parse(&args(&v)).is_err());
        }
    }
    #[test]
    fn enqueue_takes_an_optional_branch_link() {
        let base = [
            "review",
            "enqueue",
            "--pr",
            "202",
            "--head",
            &"a".repeat(40),
            "--base",
            "main",
            "--host",
            "h",
        ];
        let (_, body, _) = parse(&args(&base)).unwrap();
        assert!(
            body.get("branch").is_none(),
            "no branch: the request of an old client"
        );
        let mut linked = base.to_vec();
        linked.extend(["--branch", "issue/188-link"]);
        let (_, body, _) = parse(&args(&linked)).unwrap();
        assert_eq!(body["branch"], "issue/188-link");
        let mut bad = base.to_vec();
        bad.extend(["--branch", "a..b"]);
        assert!(parse(&args(&bad)).is_err());
        let next = ["review", "next", "--branch", "issue/188-link"];
        assert!(parse(&args(&next)).is_err(), "only enqueue takes --branch");
    }
    #[test]
    fn merge_enqueue_takes_repeatable_after() {
        let base = [
            "merge",
            "enqueue",
            "--pr",
            "20",
            "--head",
            &"a".repeat(40),
            "--base",
            "main",
        ];
        let (_, body, _) = parse(&args(&base)).unwrap();
        assert!(body.get("after").is_none(), "no --after: no field");
        let mut v = base.to_vec();
        v.extend(["--after", "10,11", "--after=12"]);
        assert_eq!(parse(&args(&v)).unwrap().1["after"], json!([10, 11, 12]));
        for extra in [["--after", "10,10"], ["--after", "x"], ["--after", "0"]] {
            let mut bad = base.to_vec();
            bad.extend(extra);
            assert!(parse(&args(&bad)).is_err(), "{extra:?}");
        }
        assert!(parse(&args(&["merge", "next", "--after", "1"])).is_err());
        let mut review = base.to_vec();
        review[0] = "review";
        review.extend(["--host", "h", "--after", "1"]);
        assert!(
            parse(&args(&review)).is_err(),
            "a review entry has no order"
        );
    }
    #[test]
    fn main_result_and_main_clear_build_the_wire_operations() {
        let head = "c".repeat(40);
        let report = [
            "merge",
            "main-result",
            "--base",
            "main",
            "--head",
            &head,
            "--run",
            "41",
            "--result",
            "red",
        ];
        let (_, body, _) = parse(&args(&report)).unwrap();
        assert_eq!(
            body,
            json!({"op": "main_result", "kind": "merge", "base": "main", "head": head, "run": 41, "result": "red"})
        );
        let clear = ["merge", "main-clear", "--base", "main", "--reason", "flaky"];
        assert_eq!(parse(&args(&clear)).unwrap().1["op"], "main_clear");
        assert!(parse(&args(&clear)).unwrap().1.get("reset").is_none());
        let mut reset = clear.to_vec();
        reset.push("--reset");
        assert_eq!(parse(&args(&reset)).unwrap().1["reset"], true);
        assert!(parse(&args(&[&report[..], &["--reset"]].concat())).is_err());
        let mut review = report.to_vec();
        review[0] = "review";
        let bad: [&[&str]; 7] = [
            &report[..8],
            &review,
            &[
                "merge",
                "main-result",
                "--base",
                "main",
                "--head",
                &head,
                "--run",
                "0",
                "--result",
                "red",
            ],
            &[
                "merge",
                "main-result",
                "--base",
                "main",
                "--head",
                &head,
                "--run",
                "1",
                "--result",
                "blue",
            ],
            &[
                "merge",
                "main-result",
                "--base",
                "main",
                "--head",
                "abc",
                "--run",
                "1",
                "--result",
                "red",
            ],
            &["merge", "main-clear", "--base", "main"],
            &[
                "merge",
                "main-clear",
                "--base",
                "main",
                "--reason",
                "x",
                "--pr",
                "1",
            ],
        ];
        for words in bad {
            assert!(parse(&args(words)).is_err(), "{words:?}");
        }
    }
    #[test]
    fn exit_codes_refuse_posting_without_ownership() {
        for code in ["not_holder", "lease_held", "stale_head"] {
            assert_eq!(
                map_error(CoorError::Refused {
                    status: 409,
                    code: code.into(),
                    message: "refused".into()
                })
                .exit_code(),
                4
            );
        }
    }
    #[test]
    fn help_needs_no_home_or_credential() {
        assert!(run(&args(&["--help"]), &|_| None)
            .unwrap()
            .contains("--lease-id"));
    }
}
