//! Review reservations and merge ordering for issue #82; broker queue operations in docs/protocol.md.
use crate::args::SETTINGS_USAGE;
use crate::error::CoorError;
#[cfg(test)]
use crate::queue_parse::parse;
use crate::queue_parse::{is_sha, parse_jq};
use crate::queue_train::check_train;
use crate::{credentials, http, settings};
#[cfg(test)]
use serde_json::json;
use serde_json::Value;

const USAGE: &str = "Usage: coor queue build <take|release|list> [options] (see coor queue build --help)\n       coor queue <review|merge> <enqueue|next|check|release|cancel|list|hold|priority|rules> [options] [settings]\n       coor queue merge solo --pr <N> --head <SHA> --base <branch> [--clear --reason <text>] [settings]\n       coor queue merge train <show|built|started|result|confirm|land|done|stop> [options] [settings]\n       coor queue merge main-result --base <branch> --head <SHA> --run <N> --result <green|red> [settings]\n       coor queue merge main-clear --base <branch> --reason <text> [--reset] [settings]\n       coor queue merge audit [--repo <owner/repo>] [--base <branch>] [--since <age>] [--post]\n       coor queue merge bisect --workflow <file> [options] (see --help)\n\n  --pr <N> --head <40 hex SHA> --base <branch>  exact PR identity\n  --host <opaque ID>      review build host (enqueue only)\n  --branch <name>         head branch of the PR (enqueue only, optional): links\n                          the entry to the issue lease of that branch\n  --after <PR[,PR]>       merge enqueue only, optional, repeatable: serve this\n                          entry only after each named PR left the merge queue;\n                          a PR that is not in the queue does not block\n  --lease-id <ID>         generation from next (check and release)\n  --verdict <clean|changes>  review release only, optional: the result of the\n                          review of this head; a merge entry shows it\n  --hold <true|false> --reason <text>           manual hold for the whole channel:\n                          the holder of coordinator:main or an admin\n  --priority <normal|fix-hold> --reason <text>  override (admin)\n  --review-limit <N> --host-limit <N> --agent-limit <N> --reason <text>\n  --require-clean-review <true|false> --reason <text>  rules (admin): refuse a\n                          merge without a clean review of its head\n  --refresh-order <true|false> --reason <text>  rules (admin): when a PR that\n                          GitHub reports as conflicting is at the front of the\n                          merge queue, order its refresh once\n  --bisect-red-main <true|false> --reason <text>  rules (admin): let the merger\n                          agent bisect a red post-merge run of several merges\n                          (coor queue merge bisect --help)\n  --conflicting <true|false>  conflict (merge): report the conflict state of a\n                          queued PR head; refresh-ack: stop the 10 minute\n                          fallback of an order\n  --review-queue-max <1-100> --merge-queue-max <1-100>
                          rules (admin): the most entries of each queue kind
                          (defaults 30 and 10); a full review queue never
                          refuses a merge
  --agent <id> --reason <text>  cancel (admin): cancel the waiting or reserved
                          entry of a different agent; an active lease ends only
                          by its release or its expiry
  --solo                  merge enqueue only, optional: this PR goes alone in a
                          train of one (a safety-floor PR); `merge solo` sets
                          the mark on a queued entry, `--clear` (admin) lifts it
  --train <id>            check only, optional: the train form of check; send
                          the train lease id as --lease-id
  --train <true|false> --reason <text>  rules (admin): the merge train mode of
                          the channel, off by default; needs
                          --require-clean-review true
  --train-max <2-8> --train-split <bisect|prefixes>
  --train-start-min <10-240> --train-timeout-min <10-240> --train-job-min <5-225>
  --train-solo-paths <path[,path]>  rules (admin): the train limits (defaults
                          4, bisect, 60, 120, 90 and .github/); run
                          'coor queue merge train --help' for the train steps
  --churn-cycles <2-32> --churn-window-min <10-1440> --churn-short-min <1-240>\n                          rules (admin): a lease key churns at this many holds\n                          shorter than the short minutes, released in the\n                          window (defaults 3, 120 and 5)\n  main-result             the post-merge result of --head on --base (role\n                          ci-reporter or admin); --run is the run number. A red\n                          result holds the merges of the base until a later\n                          green run or an admin main-clear\n  main-clear              lift the red hold of --base (admin); --reset also\n                          forgets the stored run, so any run number counts again\n\nCheck the lease immediately before posting a review or merging. Exit 4 means\nyou do not hold the exact PR, head and generation. Check GitHub reviews, head\nand checks before each merge. A queue entry gives no approval.\n";

pub(crate) fn map_error(err: CoorError) -> CoorError {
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
pub(crate) fn check_answer(answer: &Value, request: &Value) -> Result<(), CoorError> {
    let bad = || CoorError::Protocol("invalid queue response or lease identity".into());
    if !answer.is_object() {
        return Err(bad());
    }
    let op = request["op"].as_str().unwrap_or("");
    // In train mode a merge `next` answers the train with its lease, and the
    // train form of `check` answers the train too (#349).
    if let Some(train) = answer.get("train").filter(|t| t.is_object()) {
        if request["kind"] == "merge"
            && (op == "next" || (op == "check" && request.get("train").is_some()))
        {
            return check_train(train, request);
        }
        return Err(bad());
    }
    if ![
        "enqueue",
        "next",
        "check",
        "release",
        "cancel",
        "priority",
        "conflict",
        "refresh_ack",
        "solo",
    ]
    .contains(&op)
    {
        return Ok(());
    }
    // The train form of `check` sends the train lease id: the member entry has no lease of its own.
    let train_check = op == "check" && request.get("train").is_some();
    for key in ["kind", "pr", "head", "base", "lease_id"] {
        if train_check && key == "lease_id" {
            continue;
        }
        if request.get(key).is_some_and(|v| answer.get(key) != Some(v)) {
            return Err(bad());
        }
    }
    if !answer["pr"]
        .as_u64()
        .is_some_and(|n| (1..=crate::lease_key::MAX_NUMBER).contains(&n))
        || !answer["head"].as_str().is_some_and(is_sha)
        || !answer["base"].as_str().is_some_and(|s| !s.is_empty())
        || !answer["agent"]
            .as_str()
            .is_some_and(crate::message::is_agent_id)
        || !matches!(
            answer["state"].as_str(),
            // `train`: a merge entry that is a member of a live train (#349).
            Some("waiting" | "reserved" | "active" | "train")
        )
    {
        return Err(bad());
    }
    if train_check {
        // The train form of `check` answers the member entry: it must be in the train.
        return if answer["state"] == "train" && answer.get("train") == request.get("train") {
            Ok(())
        } else {
            Err(bad())
        };
    }
    if ["next", "check"].contains(&op) {
        if answer["state"] != "active"
            || !answer["lease_id"]
                .as_str()
                .is_some_and(crate::queue_train::is_lease_id)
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
    // The red-main bisect reads GitHub and starts gate runs; it is no broker queue operation (#353).
    if args.len() >= 2 && args[0] == "merge" && args[1] == "bisect" {
        return crate::bisect::run(&args[2..], env);
    }
    // The build slots of the hosts: leases with a waiting line (#389).
    if args.first().is_some_and(|word| word == "build") {
        return crate::queue_build::run(&args[1..], env);
    }
    // The merge train operations of the merger and the gate workflow (#349).
    if args.len() >= 2 && args[0] == "merge" && args[1] == "train" {
        return crate::queue_train::run(&args[2..], env);
    }
    let (flags, body, help, jq) = parse_jq(args)?;
    if help {
        return Ok(format!(
            "{USAGE}\n{}\n  Only 'queue <kind> list' takes --jq; the other verbs refuse it.\n\n{SETTINGS_USAGE}",
            crate::jq::JQ_USAGE
        ));
    }
    let jq = jq.as_deref().map(crate::jq::Jq::compile).transpose()?;
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let answer = http::Client::new(&settings.endpoint, &settings.channel, &token)
        .post_json("queue", &body)
        .map_err(map_error)?;
    // The broker binds each lease to the agent of the token (a `gh-<id>` name
    // after `coor login`). The `agent_id` of config.toml is free text and is
    // not that name, so it is never compared with `answer["agent"]` (#147).
    check_answer(&answer, &body)?;
    if let Some(jq) = jq {
        return Ok(token.scrub(&jq.render(&answer)?));
    }
    let text = serde_json::to_string(&answer)
        .map_err(|_| CoorError::Protocol("cannot format queue response".into()))?;
    Ok(format!("{}\n", token.scrub(&text)))
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "queue_refresh_tests.rs"]
mod refresh_tests;
