//! Tests of the GraphQL answers of `coor digest` (NeoTech/agent-swarm#634): the form of the reads that they replace, and answers that are not whole.

use super::*;
use crate::digest_eval::Ci;
use crate::digest_github::{parse_notes, parse_prs};
use crate::digest_riders_github::parse_edits;

fn node() -> Value {
    json!({
        "number": 7, "title": "a", "state": "OPEN", "isDraft": false, "headRefOid": "aa",
        "headRefName": "x", "baseRefName": "main", "mergeable": "MERGEABLE",
        "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z", "body": "Fixes #3",
        "author": {"__typename": "Bot", "login": "dependabot"},
        "labels": {"nodes": [{"name": "P1"}]}, "files": null,
        "closingIssuesReferences": {"nodes": [{"number": 4, "repository": {"name": "b", "owner": {"login": "a"}}}]},
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
            {"__typename": "StatusContext", "context": "ci", "state": "PENDING", "createdAt": "2026-12-20T06:00:00Z"}
        ]}}}}]},
    })
}

#[test]
fn a_pr_has_the_form_of_the_github_cli() {
    let item = list_item(&node()).unwrap();
    assert_eq!(item["author"]["login"], "app/dependabot");
    assert_eq!(
        item["statusCheckRollup"][0]["startedAt"],
        "2026-12-20T06:00:00Z"
    );
    let pr = parse_prs(&json!([item]).to_string(), "a/b")
        .unwrap()
        .remove(0);
    assert_eq!((pr.linked, pr.labels), (vec![3, 4], vec!["P1".to_string()]));
    assert_eq!((pr.ci, pr.files.len()), (Ci::Pending, 0));
    let mut no_checks = node();
    no_checks["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = Value::Null;
    let item = list_item(&no_checks).unwrap();
    let pr = parse_prs(&json!([item]).to_string(), "a/b")
        .unwrap()
        .remove(0);
    assert_eq!(pr.ci, Ci::Unknown);
}

#[test]
fn a_page_that_is_not_whole_is_not_a_list() {
    let page = |nodes: Value, info: Value| json!({"data": {"repository": {"pullRequests": {"nodes": nodes, "pageInfo": info}}}});
    let last = json!({"hasNextPage": false, "endCursor": null});
    let good = page(json!([node()]), last.clone());
    assert_eq!(list_page(&good.to_string()).unwrap().0.len(), 1);
    let more = page(json!([]), json!({"hasNextPage": true, "endCursor": "c"}));
    assert_eq!(
        list_page(&more.to_string()).unwrap().1.as_deref(),
        Some("c")
    );
    let mut error = good.clone();
    error["errors"] = json!([{"type": "RESOURCE_LIMITS_EXCEEDED"}]);
    let mut headless = node();
    headless["headRefOid"] = Value::Null;
    for bad in [
        error,
        page(json!([node(), null]), last.clone()),
        page(json!([headless]), last),
        page(
            json!([node()]),
            json!({"hasNextPage": true, "endCursor": null}),
        ),
        page(json!([node()]), json!({})),
        json!({"data": {"repository": null}}),
        json!("text"),
    ] {
        assert_eq!(list_page(&bad.to_string()), None, "{bad}");
    }
    assert_eq!(list_page(""), None);
}

#[test]
fn the_talk_of_a_pr_has_the_lines_of_the_paged_reads() {
    let last = json!({"hasNextPage": false});
    let note = |login: Value, editor: Value| {
        json!({"url": "https://x/1", "body": "text\nmore", "createdAt": "2026-12-20T06:00:00Z",
            "author": login, "editor": editor})
    };
    let pr = json!({
        "number": 7, "author": {"login": "w"}, "editor": {"login": "other"},
        "comments": {"pageInfo": last, "nodes": [
            note(json!({"__typename": "Bot", "login": "app"}), json!(null)),
            note(json!(null), json!({"login": "z"})),
        ]},
        "reviews": {"pageInfo": {"hasNextPage": true}, "nodes": []},
        "commits": {"pageInfo": last, "nodes": [{"commit": {"message": "a\n\nAgent: w1", "committedDate": null, "authoredDate": "2026-12-20T06:00:00Z"}}]},
    });
    let found = talk_answers(&pr);
    let notes = parse_notes(&found[&Talk::Comments]).unwrap();
    assert_eq!(
        (notes[0].author.as_str(), notes[1].author.as_str()),
        ("app[bot]", "ghost")
    );
    assert_eq!(
        (notes[0].body.as_str(), notes[0].at),
        ("text\nmore", 1_797_746_400)
    );
    let edits = parse_edits(&found[&Talk::CommentEdits]).unwrap();
    assert!(edits.body_by_other && edits.by_other.contains("https://x/1"));
    assert_eq!(found[&Talk::CommitTimes], "2026-12-20T06:00:00Z\n");
    assert_eq!(found[&Talk::CommitMessages], "a\n\nAgent: w1\n");
    // A second page: the paged read gives the whole list.
    assert!(!found.contains_key(&Talk::Reviews) && !found.contains_key(&Talk::ReviewEdits));
}

#[test]
fn only_a_missing_number_is_an_error_that_leaves_an_answer() {
    let text = r#"{"data":{"repository":{"n1":{"state":"OPEN"},"n2":null}},"errors":[{"type":"NOT_FOUND"}]}"#;
    let repo = repository(text).unwrap();
    assert!(numbered(&repo, 1).unwrap().is_some());
    assert_eq!(numbered(&repo, 2), Some(None));
    assert_eq!(numbered(&repo, 3), None);
    assert_eq!(repository(&text.replace("NOT_FOUND", "FORBIDDEN")), None);
}
