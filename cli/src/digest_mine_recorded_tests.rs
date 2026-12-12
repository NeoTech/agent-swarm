//! The done-means test of NeoTech/agent-swarm#421: `coor digest --mine` on recorded GitHub answers (schema/digest-mine-recorded.json, the stdout of the real `gh` calls of the command), two runs on NeoTech/Camcraft and the check runs of NeoTech/agent-swarm#419.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::Value;

use super::*;
use crate::digest::run_env;
use crate::digest_mine_state::{key, load, save, LastRun, SeenPr};
use crate::pick_issue::parse_time;

const RECORDED: &str = include_str!("../../schema/digest-mine-recorded.json");

fn at(text: &str) -> i64 {
    parse_time(text).expect("a time")
}

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-mine-rec-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn seen_pr(title: &str, head: &str, mergeable: &str) -> SeenPr {
    SeenPr {
        title: title.into(),
        head: head.into(),
        base: "main".into(),
        mergeable: mergeable.into(),
    }
}

fn recorded(case: &str) -> Value {
    let all: Value = serde_json::from_str(RECORDED).expect("recorded JSON");
    all[case].clone()
}

fn timeline_text(events: &Value) -> String {
    events
        .as_array()
        .expect("events")
        .iter()
        .map(|e| format!("{e}\n"))
        .collect()
}

/// A GitHub CLI that answers from one case of the recording. Each call is
/// logged. A call that the recording does not hold fails.
fn replay<'a>(
    case: &'a Value,
    calls: &'a Mutex<Vec<Vec<String>>>,
) -> impl Fn(&[String]) -> Result<String, CoorError> + Sync + 'a {
    move |args: &[String]| {
        calls.lock().expect("calls").push(args.to_vec());
        let joined = args.join(" ");
        if joined.starts_with("pr list") {
            return Ok(case["pr_list"].to_string());
        }
        if args.len() == 5 && args[0] == "api" && args[3] == "--jq" && args[4] == TIMELINE_JQ {
            let number = args[2]
                .trim_end_matches("/timeline")
                .rsplit('/')
                .next()
                .unwrap_or("");
            if let Some(events) = case["timelines"].get(number) {
                return Ok(timeline_text(events));
            }
        }
        Err(CoorError::Transport(format!("not recorded: {joined}")))
    }
}

/// The state of a run at 2026-12-11T17:10:00Z: the open PRs of that time
/// (the recorded list without the three PRs opened later, plus #6609 that
/// closed at 18:00), #6095 and #5901 still with their `conflicts` label and
/// their older head (both recorded), and the keys of the #6609 events that
/// this run listed in its last 10 minutes.
fn camcraft_last_run(case: &Value) -> LastRun {
    let mut prs = BTreeMap::new();
    for pr in parse_list(&case["pr_list"].to_string()).expect("list") {
        if pr.created_at < at("2026-12-11T17:10:00Z") {
            prs.insert(pr.number, seen_pr(&pr.title, &pr.head, &pr.mergeable));
        }
    }
    for (n, head) in [
        (6095, "6a4a531c997736afc1a52560faeab2775980b6dc"),
        (5901, "bd447c30d6d499f4a93221be101ccac7326eeb57"),
    ] {
        let title = prs[&n].title.clone();
        prs.insert(n, seen_pr(&title, head, "CONFLICTING"));
    }
    prs.insert(
        6609,
        seen_pr(
            "train 15: #6313, #6533, #6432",
            "03a5cf720f5915b59d2ff08c8748a4546b2345c3",
            "MERGEABLE",
        ),
    );
    let earlier = parse_timeline(6609, &timeline_text(&case["timelines"]["6609"])).expect("6609");
    let seen = earlier
        .into_iter()
        .filter(|c| c.at >= at("2026-12-11T17:00:00Z") && c.at <= at("2026-12-11T17:10:00Z"))
        .map(|c| c.key)
        .collect();
    LastRun {
        at: at("2026-12-11T17:10:00Z"),
        prs,
        seen,
    }
}

#[test]
fn recorded_camcraft_answers_give_each_change_once_newest_first() {
    let case = recorded("camcraft");
    let home = temp_home("camcraft");
    let id = key("NeoTech/Camcraft", "NeoTech");
    save(&home, &id, camcraft_last_run(&case)).expect("save");
    let calls = Mutex::new(Vec::new());
    let gh = replay(&case, &calls);
    let now = at("2026-12-12T01:22:31Z");
    let args: Vec<String> = ["--author", "NeoTech", "--repo", "NeoTech/Camcraft"]
        .iter()
        .map(|w| w.to_string())
        .collect();
    let flags = |k: &str| (k == "COOR_HOME").then(|| home.display().to_string());
    let text = run_env(&args, &gh, now, &flags).expect("digest --mine");
    assert!(
        text.starts_with("coor digest --mine of NeoTech/Camcraft for NeoTech at 2026-12-12T01:22:31Z (since the last run at 2026-12-11T17:10:00Z; read-only)\n41 changes on 6 PRs, newest first.\n"),
        "{text}"
    );
    let lines: Vec<&str> = text.lines().skip(2).collect();
    assert_eq!(lines.len(), 41, "{text}");
    assert_eq!(
        lines[0],
        "2026-12-12T01:22:31Z #6095 no conflict with main now · feat(ui): rest machining group on the 2D Adap..."
    );
    assert_eq!(
        lines[1],
        "2026-12-12T01:22:31Z #5901 no conflict with main now · fix(verify): stand down the crossing law for ..."
    );
    assert_eq!(
        lines[2],
        "2026-12-12T00:32:30Z #6660 opened · feat(sim): carry machined stock into a setup ..."
    );
    for want in [
        "2026-12-11T23:24:57Z #5901 label +clean-head by mkinney · ",
        "2026-12-11T23:24:45Z #5901 review commented by mkinney (agent agent-12) · fix(verify): stand down the crossing law for ... · https://github.com/NeoTech/Camcraft/pull/5901#pullrequestreview-6308271736",
        "2026-12-11T22:05:20Z #5901 commit 63a2fdef9658 Merge main into issue/5811-crossing-slots-post (generate.rs, posted_gates/mod.rs, verify/types.rs, boundary_arc_planes.rs: keep both sides) · ",
        "2026-12-11T19:46:36Z #6620 label +P4 by NeoTech · ",
        "2026-12-11T19:26:35Z #6620 ready for review by NeoTech · ",
        "2026-12-11T19:26:34Z #6620 comment by NeoTech (agent agent-4) · ",
        "2026-12-11T19:06:40Z #6095 label -conflicts by NeoTech · ",
        "2026-12-11T18:39:23Z #6095 comment by NeoTech (agent agent-8) · feat(ui): rest machining group on the 2D Adap... · https://github.com/NeoTech/Camcraft/pull/6095#issuecomment-7630911923",
        "2026-12-11T18:00:18Z #6609 closed by NeoTech · train 15: #6313, #6533, #6432",
        "2026-12-11T17:20:20Z #6609 label +needs-rework by mkinney · ",
        "2026-12-11T17:20:20Z #6609 label -clean-head by mkinney · ",
        "2026-12-11T17:17:27Z #6609 comment by mkinney (agent agent-2) · ",
    ] {
        assert!(lines.iter().any(|l| l.starts_with(want)), "{want}\n{text}");
    }
    assert!(
        lines[40].starts_with("2026-12-11T17:17:27Z #6609 comment"),
        "{text}"
    );
    // Listed by the run before: the merge commits and the first review.
    assert!(!text.contains("Merge PR #6313"), "{text}");
    assert!(!text.contains("pullrequestreview-6302989285"), "{text}");
    // No new head line: each new head has its commit line.
    assert!(!text.contains("new head"), "{text}");
    let mut newest = i64::MAX;
    for line in &lines {
        let time = at(line.get(..20).expect("time"));
        assert!(time <= newest, "order: {line}");
        newest = time;
    }
    let mut read: Vec<String> = calls
        .lock()
        .expect("calls")
        .iter()
        .filter(|c| c[0] == "api")
        .map(|c| c[2].clone())
        .collect();
    read.sort();
    assert_eq!(
        read,
        [5901, 6095, 6609, 6620, 6640, 6660]
            .iter()
            .map(|n| format!("repos/NeoTech/Camcraft/issues/{n}/timeline"))
            .collect::<Vec<_>>(),
        "only the PRs that GitHub updated in the window, and the PR that left"
    );
    let list = calls.lock().expect("calls")[0].clone();
    assert!(
        list.windows(2).any(|w| w == ["--author", "NeoTech"]),
        "{list:?}"
    );

    // A second run a minute later lists nothing and reads no timeline.
    calls.lock().expect("calls").clear();
    let text = run_env(&args, &gh, now + 60, &flags).expect("second run");
    assert!(
        text.contains("\n0 changes on 0 PRs, newest first.\n"),
        "{text}"
    );
    assert_eq!(calls.lock().expect("calls").len(), 1, "only the PR list");
    let stored = load(&home, &id).expect("load").expect("stored");
    assert_eq!(stored.at, now + 60);
    assert!(!stored.prs.contains_key(&6609));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn recorded_check_runs_give_one_line_for_each_completed_check() {
    let case = recorded("ci");
    let home = temp_home("ci");
    let mut prs = BTreeMap::new();
    prs.insert(
        419,
        seen_pr("x", "eefa8258dfa1ee1703044de49d26dbac88544322", "MERGEABLE"),
    );
    let last = LastRun {
        at: at("2026-12-11T12:01:00Z"),
        prs,
        seen: Default::default(),
    };
    save(&home, &key("NeoTech/agent-swarm", "mkinney"), last).expect("save");
    let calls = Mutex::new(Vec::new());
    let gh = replay(&case, &calls);
    let text = run_with(
        "NeoTech/agent-swarm",
        Some("mkinney"),
        &home,
        &gh,
        at("2026-12-12T01:30:00Z"),
    )
    .expect("digest --mine");
    assert!(
        text.contains("\n9 changes on 1 PR, newest first.\n"),
        "{text}"
    );
    assert!(text.contains("2026-12-11T12:05:59Z #419 CI Rust (windows-latest): success · fix(agent): coor agent service says 1 of 1 ag... · https://github.com/NeoTech/agent-swarm/actions/runs/48778498663/job/149960451996\n"), "{text}");
    assert!(
        text.contains("#419 CI Worker and lint (ubuntu-latest): success"),
        "{text}"
    );
    assert!(
        text.contains("2026-12-11T12:20:24Z #419 merged by mkinney · "),
        "{text}"
    );
    assert!(
        !text.contains("closed by"),
        "a merged PR lists merged only: {text}"
    );
    // UNKNOWN is not a conflict.
    assert!(!text.contains("conflict"), "{text}");
    let _ = std::fs::remove_dir_all(&home);
}
