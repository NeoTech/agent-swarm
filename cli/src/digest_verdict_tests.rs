//! Tests of the verdict forms of `coor digest` (NeoTech/agent-swarm#351, delta review of PR #354 at 4f139aa): `Not built`, the SHOULD-FIX count forms and the clean verdict without a `Findings:` line, pinned on real NeoTech/Camcraft review texts (schema/digest-review-cases.json).

use super::*;
use crate::digest_rules::camcraft;
use crate::digest_text::Findings;

const HEAD: &str = "62fa99ec2e4b98efd7ab29ccb7bc6c88e8a32f34";
const CASES: &str = include_str!("../../schema/digest-review-cases.json");

fn pr() -> Pr {
    Pr {
        number: 5848,
        title: "fix(release): a site test".into(),
        author: "mkinney".into(),
        draft: false,
        head: HEAD.into(),
        mergeable: "MERGEABLE".into(),
        labels: vec!["P2".into()],
        created_at: 1000,
        body: "Fixes #5847\n\nAgent: m3-writer · mkinney\n".into(),
        files: vec![".github/workflows/release.yml".into()],
        ci: Ci::Unknown,
        linked: vec![5847],
    }
}

fn review(body: &str, at: i64) -> Note {
    Note {
        author: "qsmits".into(),
        body: format!("<!-- pr-reviewer: {HEAD} -->\nAgent: h1-agy · qsmits\n{body}\n"),
        url: format!("https://x/n/{at}"),
        state: "COMMENTED".into(),
        at,
    }
}

fn eval(notes: &[Note]) -> Entry {
    let rules = camcraft().expect("built-in profile");
    let collabs = vec!["mkinney".to_string(), "qsmits".to_string()];
    evaluate(
        pr(),
        vec![Reason::MaintainerPath],
        notes,
        &rules,
        &collabs,
        None,
    )
}

fn state(found: Findings) -> &'static str {
    if found.not_built {
        "not_built"
    } else if found.unreadable {
        "unreadable"
    } else if found.any() {
        "open"
    } else {
        "clean"
    }
}

#[test]
fn each_real_review_text_gives_its_recorded_findings() {
    let file: serde_json::Value = serde_json::from_str(CASES).expect("valid fixture");
    let cases = file["cases"].as_array().expect("cases");
    assert!(cases.len() >= 20, "{}", cases.len());
    for case in cases {
        let source = case["source"].as_str().expect("source");
        let found = findings(case["text"].as_str().expect("text"));
        assert_eq!(state(found), case["state"], "{source}: {found:?}");
        if !found.unreadable {
            assert_eq!(u64::from(found.blockers), case["blockers"], "{source}");
            assert_eq!(u64::from(found.should_fix), case["should_fix"], "{source}");
        }
    }
}

#[test]
fn a_not_built_review_is_never_counted_and_never_gives_the_mark() {
    // NeoTech/Camcraft#5848 review 6210522763: the only review of the head.
    let body = "Not built - needs a maintainer look (not built: needs maintainer look at \
                `.github/workflows/release.yml` first). This is not a counted clean review.\n\
                Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline).";
    let e = eval(&[review(body, 1)]);
    assert!(e.counted.is_empty(), "{:?}", e.counted);
    assert!(!e.reviewed());
    assert_eq!(
        e.missing,
        vec![
            "not built - maintainer look at 62fa99ec2e4b https://x/n/1".to_string(),
            "reviews 0/1".to_string()
        ]
    );
    assert!(has_blocker(body));
    for verdict in [
        "Verdict: Not built - needs a maintainer look.",
        "**Not built - needs a maintainer look** (touches `.github/`).",
        "Not built: outside pull request changing a process file.",
        "- verdict: **not built**",
    ] {
        let text = format!("{verdict}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT");
        assert!(findings(&text).not_built, "{verdict}");
    }
}

#[test]
fn not_built_counts_only_at_the_start_of_the_review_s_own_line() {
    for text in [
        "Run: read only, not built (the PR touches `.github/`).",
        "| Light lane | Not run | read, not built |",
        "> Not built - needs a maintainer look",
        "```text\nNot built - needs a maintainer look\n```",
    ] {
        let found = findings(&format!("{text}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"));
        assert!(!found.not_built, "{text}");
        assert!(!found.any(), "{text}");
    }
    // A later clean review of the same head counts, but the not-built
    // review of that head stays shown and holds the mark.
    let e = eval(&[
        review("Not built - needs a maintainer look", 1),
        review("Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT", 2),
    ]);
    assert_eq!(e.counted.len(), 1);
    assert!(!e.reviewed());
    assert_eq!(
        e.missing,
        vec!["not built - maintainer look at 62fa99ec2e4b https://x/n/1".to_string()]
    );
}

#[test]
fn a_should_fix_count_in_each_written_form_is_read() {
    for (text, should_fix) in [
        ("Findings: 0 BLOCKER, 2 SHOULD-FIXES, 0 NIT", 2),
        ("Findings: 0 BLOCKER, 2 should-fix", 2),
        ("Findings: 0 BLOCKER, SHOULD-FIX: 2", 2),
        ("Findings: 0 BLOCKER, no SHOULD-FIX", 0),
        ("Findings: 0 BLOCKER", 0),
    ] {
        let found = findings(text);
        assert!(!found.unreadable, "{text}");
        assert_eq!(found.should_fix, should_fix, "{text}");
    }
    let blockers = findings("Findings: 2 blockers, 0 SHOULD-FIX");
    assert_eq!((blockers.blockers, blockers.unreadable), (2, false));
    assert_eq!(findings("Findings: BLOCKER: 3, 0 SHOULD-FIX").blockers, 3);
}

#[test]
fn an_unreadable_should_fix_count_fails_closed() {
    for text in [
        "Findings: 0 BLOCKER, some SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, one SHOULD-FIX",
        "Findings: 0 BLOCKER, #12 SHOULD-FIX",
        "Findings: 0 BLOCKER, SHOULD-FIX: many",
    ] {
        let found = findings(text);
        assert!(found.unreadable, "{text}");
        assert!(found.any(), "{text}");
        assert_eq!(found.describe(), "findings unreadable", "{text}");
    }
    // Only a BLOCKER stops the count; an unreadable count stops it too.
    assert!(has_blocker("Findings: 0 BLOCKER, one SHOULD-FIX"));
}

#[test]
fn a_clean_verdict_without_a_findings_line_counts() {
    for text in [
        "Clean: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT.",
        "Verdict: clean",
        "Verdict: **clean** - 0 BLOCKER, 0 SHOULD-FIX, 0 NIT, 1 checked.",
        "No findings.",
        "Counted review of `33dc373dd`: **clean**. 0 BLOCKER, 0 SHOULD-FIX, 1 NIT.",
    ] {
        assert!(!findings(text).any(), "{text}: {:?}", findings(text));
        let e = eval(&[review(text, 1)]);
        assert!(e.reviewed(), "{text}: {:?}", e.missing);
    }
}

#[test]
fn an_ambiguous_verdict_stays_held() {
    for text in [
        // A clean verdict, but a SHOULD-FIX line without a count.
        "Verdict: clean\nSHOULD-FIX: the pin is missing.",
        "Looks good to me.",
        "The verdict is clean.",
        "Clean merge with main.",
        "Counted review of `33dc373dd` (a trial merge is clean).",
        "> Verdict: clean",
    ] {
        let found = findings(text);
        assert!(found.unreadable, "{text}: {found:?}");
        assert!(!eval(&[review(text, 1)]).reviewed(), "{text}");
    }
}

#[test]
fn the_first_own_counts_line_wins_and_a_quote_is_not_read() {
    let two = "Findings: 1 BLOCKER, 0 SHOULD-FIX\nFindings: 0 BLOCKER, 0 SHOULD-FIX";
    assert_eq!(findings(two).blockers, 1);
    let two = "Findings: 0 BLOCKER, 0 SHOULD-FIX\nFindings: 1 BLOCKER, 0 SHOULD-FIX";
    assert_eq!(findings(two).blockers, 0);
    let quoted = "> Verdict: changes requested\nFindings: 0 BLOCKER, 0 SHOULD-FIX";
    assert_eq!(findings(quoted).blockers, 0);
    let listed = "- Verdict: changes requested\nFindings: 0 BLOCKER, 0 SHOULD-FIX";
    assert_eq!(findings(listed).blockers, 1);
    let quoted_counts = "> Findings: 3 BLOCKER\nFindings: 0 BLOCKER, 0 SHOULD-FIX";
    assert_eq!(findings(quoted_counts).blockers, 0);
}
