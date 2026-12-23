//! Tests of the options and exclusions of `coor digest --help-wanted` and of `--riders --all-authors` from NeoTech/agent-swarm#590, through whole runs with a fake GitHub CLI.

use std::sync::Mutex;

use serde_json::{json, Value};

use crate::digest::{parse, run_with};
use crate::error::CoorError;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const NOW: i64 = 1_797_768_000;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn pr(number: u64, author: &str, mergeable: &str) -> Value {
    json!({
        "number": number, "title": format!("fix: pr {number}"), "author": {"login": author},
        "isDraft": false, "headRefOid": HEAD, "headRefName": format!("issue/{number}-a"),
        "baseRefName": "main", "state": "OPEN",
        "mergeable": mergeable, "labels": [{"name": "P3"}],
        "createdAt": "2026-12-19T05:00:00Z", "updatedAt": "2026-12-19T06:00:00Z",
        "body": format!("Agent: q1 · {author}"), "files": [{"path": "crates/post/src/a.rs"}],
        "statusCheckRollup": [], "closingIssuesReferences": []
    })
}

/// #31 needs a review, #32 has a review and needs an audit, #33 conflicts.
/// `comment` is a comment of `mkinney` on each PR, `commits` the messages.
fn gh<'a>(
    calls: &'a Mutex<Vec<String>>,
    comment: &'a (&'a str, &'a str),
    commits: Result<&'a str, ()>,
) -> impl Fn(&[String]) -> Result<String, CoorError> + Sync + 'a {
    move |args: &[String]| {
        let joined = args.join(" ");
        calls.lock().expect("calls").push(joined.clone());
        let note = |login: &str, body: &str| {
            json!({"a": login, "b": body, "u": "https://x/c", "s": "COMMENTED", "t": "2026-12-19T07:00:00Z"})
                .to_string()
        };
        Ok(match joined.as_str() {
            j if j.contains("digest.toml") => {
                return Err(CoorError::Transport("HTTP 404".into()))
            }
            j if j.starts_with("pr list") => json!([
                pr(31, "qsmits", "MERGEABLE"),
                pr(32, "NeoTech", "MERGEABLE"),
                pr(33, "qsmits", "CONFLICTING")
            ])
            .to_string(),
            j if j.contains("/collaborators") => "mkinney\nqsmits\nNeoTech\n".into(),
            j if j.starts_with("issue list") => "[]".into(),
            j if j.contains("pulls/32/reviews") => note(
                "mkinney",
                &format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r1 · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
            ),
            j if j.contains("/comments") && !comment.1.is_empty() => note(comment.0, comment.1),
            j if j.contains("/commits") && j.contains("commit.message") => {
                return commits
                    .map(str::to_string)
                    .map_err(|()| CoorError::Transport("HTTP 502".into()))
            }
            _ => String::new(),
        })
    }
}

fn listed(extra: &[&str], comment: (&str, &str), commits: Result<&str, ()>) -> String {
    let calls = Mutex::new(Vec::new());
    let mut args = s(&["--help-wanted", "--agent", "w1"]);
    args.extend(s(extra));
    let gh = gh(&calls, &comment, commits);
    run_with(&args, &gh, NOW).expect("run")
}

/// The PR numbers of the list, in the order 31, 32, 33.
fn numbers(text: &str) -> Vec<u64> {
    (31..=33)
        .filter(|n| text.contains(&format!(" #{n} P3 ")))
        .collect()
}

#[test]
fn skip_and_capacity_leave_prs_out() {
    let none = ("mkinney", "");
    let run = |extra: &[&str]| numbers(&listed(extra, none, Ok("")));
    assert_eq!(run(&[]), [31, 32, 33]);
    assert_eq!(run(&["--skip", "31,#33"]), [32]);
    assert_eq!(run(&["--capacity", "review-only"]), [31]);
    assert_eq!(
        run(&["--capacity", "REVIEW-ONLY", "--kind", "audit"]),
        [0; 0]
    );
    assert_eq!(run(&["--capacity", "none"]), [0; 0]);
    assert_eq!(run(&["--capacity", "one-build"]), [31, 32, 33]);
    // Nothing is permitted: no broker call and no lease.
    let calls = Mutex::new(Vec::new());
    let take = run_with(
        &s(&["--help-wanted", "--take", "--capacity", "none"]),
        &gh(&calls, &none, Ok("")),
        NOW,
    );
    assert!(matches!(take, Err(CoorError::NoWork(_))), "{take:?}");
    assert!(calls.lock().expect("calls").is_empty());
}

#[test]
fn a_writer_record_leaves_only_the_takeover() {
    let record = "<!-- ownership: writer -->\nOwner: mkinney / session 4 / w1\nState: active";
    assert_eq!(numbers(&listed(&[], ("mkinney", record), Ok(""))), [33]);
    let takeover = "Continued.\n<!-- ownership: takeover -->\nAgent: w1 · mkinney";
    assert_eq!(numbers(&listed(&[], ("mkinney", takeover), Ok(""))), [33]);
    // A different agent, a reviewer record, and an account with no push access.
    for (login, text) in [
        (
            "mkinney",
            "<!-- ownership: writer -->\nOwner: mkinney / w10",
        ),
        (
            "mkinney",
            "<!-- ownership: reviewer -->\nOwner: mkinney / w1",
        ),
        ("stranger", record),
    ] {
        let text = listed(&[], (login, text), Ok(""));
        assert_eq!(numbers(&text), [31, 32, 33], "{text}");
    }
}

#[test]
fn an_agent_line_in_a_commit_message_leaves_only_the_takeover() {
    let none = ("mkinney", "");
    let message = "fix: a\n\nAgent: q1 · qsmits\nfix: b\n\nAgent: w1 (refresh) · mkinney\n";
    assert_eq!(numbers(&listed(&[], none, Ok(message))), [33]);
    let other = "fix: a\n\nAgent: w10 · mkinney\n";
    assert_eq!(numbers(&listed(&[], none, Ok(other))), [31, 32, 33]);
    // In doubt the caller is a writer, and a note says so.
    let text = listed(&[], none, Err(()));
    assert_eq!(numbers(&text), [33], "{text}");
    for number in [31, 32] {
        let note = format!("note: the commit messages of #{number} could not be read;");
        assert!(text.contains(&note), "{text}");
    }
}

#[test]
fn without_an_agent_id_no_commit_message_is_read() {
    let calls = Mutex::new(Vec::new());
    let args = s(&["--help-wanted", "--account", "mkinney"]);
    let text = run_with(&args, &gh(&calls, &("mkinney", ""), Err(())), NOW).expect("run");
    assert_eq!(numbers(&text), [31, 33], "{text}");
    let calls = calls.lock().expect("calls");
    assert!(!calls.iter().any(|c| c.contains("commit.message")));
}

#[test]
fn riders_of_all_authors_reads_one_list_with_no_author() {
    let calls = Mutex::new(Vec::new());
    let args = s(&["--riders", "--all-authors"]);
    let text = run_with(&args, &gh(&calls, &("mkinney", ""), Ok("")), NOW).expect("riders");
    assert!(
        text.starts_with("coor digest --riders of NeoTech/Camcraft for all authors at "),
        "{text}"
    );
    for number in [31, 32, 33] {
        assert!(
            text.contains(&format!("\n#{number} c0bc61782fc9 ")),
            "{text}"
        );
    }
    let calls = calls.lock().expect("calls");
    assert!(!calls
        .iter()
        .any(|c| c.contains("--author") || c.starts_with("api user")));
}

#[test]
fn the_new_options_are_refused_where_they_mean_nothing() {
    let ok = parse(&s(&[
        "--help-wanted",
        "--refuse",
        "#51",
        "--reason",
        "I wrote a commit",
        "--home",
        "h",
    ]))
    .expect("refuse");
    assert_eq!(
        (ok.refuse, ok.reason.as_deref()),
        (Some(51), Some("I wrote a commit"))
    );
    for bad in [
        &["--all-authors"][..],
        &["--riders", "--all-authors", "--author", "qsmits"],
        &["--help-wanted", "--all-authors"],
        &["--skip", "5"],
        &["--capacity", "full"],
        &["--help-wanted", "--skip", "5,"],
        &["--help-wanted", "--skip", "x"],
        &["--help-wanted", "--capacity", "two"],
        &["--refuse", "5", "--reason", "x"],
        &["--help-wanted", "--refuse", "5"],
        &["--help-wanted", "--reason", "x"],
        &["--help-wanted", "--refuse", "0", "--reason", "x"],
        &["--help-wanted", "--refuse", "5", "--reason", "a\nb"],
        &["--help-wanted", "--refuse", "5", "--reason", "x", "--take"],
        &[
            "--help-wanted",
            "--refuse",
            "5",
            "--reason",
            "x",
            "--agent",
            "w1",
        ],
        &[
            "--help-wanted",
            "--refuse",
            "5",
            "--reason",
            "x",
            "--skip",
            "6",
        ],
    ] {
        let parsed = parse(&s(bad));
        assert!(matches!(parsed, Err(CoorError::Usage(_))), "{bad:?}");
    }
}
