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
        head_ref_name: "issue/5847-site".into(),
        mergeable: "MERGEABLE".into(),
        labels: vec!["P2".into()],
        created_at: 1000,
        updated_at: 1000,
        last_commit_at: None,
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

fn assert_held(text: &str) {
    let found = findings(text);
    assert!(found.unreadable, "{text}: {found:?}");
    assert!(has_blocker(text), "{text}");
    assert_eq!(found.describe(), "findings unreadable", "{text}");
    let e = eval(&[review(text, 1)]);
    assert!(e.counted.is_empty(), "{text}: {:?}", e.counted);
    assert!(!e.reviewed(), "{text}");
}

#[test]
fn only_the_canonical_findings_line_is_read() {
    for (text, blockers, should_fix) in [
        ("Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT", 0, 0),
        ("Findings: 0 BLOCKER, 0 SHOULD-FIX, 3 NIT.", 0, 0),
        ("Findings: 0 BLOCKER, 2 SHOULD-FIX, 1 NIT (inline)", 0, 2),
        ("Findings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline).", 1, 0),
        ("New findings: 0 BLOCKER, 2 SHOULD-FIX, 2 NIT.", 0, 2),
        ("Findings:  0 BLOCKER,  0 SHOULD-FIX,  0 NIT", 0, 0),
        ("- Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT", 0, 0),
        (
            "Ready to merge\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
            0,
            0,
        ),
    ] {
        let found = findings(text);
        assert!(!found.unreadable, "{text}");
        assert_eq!(
            (found.blockers, found.should_fix),
            (blockers, should_fix),
            "{text}"
        );
    }
    let e = eval(&[review(
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline)",
        1,
    )]);
    assert!(e.reviewed(), "{:?}", e.missing);
}

/// Delta review of PR #354 at 2b952cb, SHOULD-FIX 1 (the `<TAG>: <n>`
/// order) and each other counts form: held.
#[test]
fn each_other_counts_form_is_unreadable() {
    for text in [
        "Findings: BLOCKER: 0, SHOULD-FIX: 2",
        "Findings: BLOCKER: 0, SHOULD-FIX: 2, NIT: 1",
        "Findings: SHOULD-FIX: 0, BLOCKER: 2, NIT: 0",
        "Findings: NIT: 0, BLOCKER: 2",
        "Findings: BLOCKER: 1, SHOULD-FIX: 0",
        "findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
        "Findings: 0 blocker, 0 should-fix, 0 nit",
        "Findings: 0 BLOCKERS, 0 SHOULD-FIXES, 0 NITS",
        "Findings: 0 SHOULD-FIX, 0 BLOCKER, 0 NIT",
        "Findings: 0 BLOCKER, 0 NIT",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX",
        "Findings: no BLOCKER, no SHOULD-FIX, no NIT",
        "Findings: 0 BLOCKER, one SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, #12 SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, -1 SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, 99999999999 SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT, 1 checked.",
        // #594: a remark in brackets is free text, but not with a finding
        // tag, not with brackets in it and not empty.
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (1 BLOCKER in the body).",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (2 should-fix below)",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (see (a) and (b))",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT ()",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (not built)",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT(inline)",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX (inline), 0 NIT",
        "Findings: 0 BLOCKER, 0 new SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT. Not counted: the build failed.",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT?",
        "**Findings:** 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
        "Findings (inline): 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
        "Findings: none",
        "Looks good to me.",
    ] {
        assert_held(text);
    }
}

/// Delta review SHOULD-FIX 2: an own line that starts with a tag whose
/// count is 0 contradicts the counts.
#[test]
fn a_tag_line_against_a_zero_count_is_unreadable() {
    for text in [
        "Verdict: clean\n### BLOCKER\n1. a real blocker at x.rs:3",
        "Verdict: clean\n## BLOCKER\n- the lease can double",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\n### BLOCKER\n1. a real blocker at x.rs:3",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nBLOCKER: x.rs:3 - the lease can double",
        "Findings: 0 BLOCKER, 0 NIT.\n### SHOULD-FIX\n1. the pin is missing",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\n### SHOULD-FIX\n1. the pin is missing",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\n1. **SHOULD-FIX (same class).** x",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\n## Blockers\n- one",
    ] {
        assert_held(text);
    }
    // A tag later in a line, in a quote or in a table is not a finding line.
    let text = "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nThe BLOCKER of review 1 is fixed.\n\
                > BLOCKER: old\n| 1 | BLOCKER: the lease leaks | fixed |";
    assert!(!findings(text).any(), "{:?}", findings(text));
}

#[test]
fn exactly_one_own_findings_line_counts() {
    for text in [
        "Findings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nFindings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT",
        "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nFindings: see below",
        "New findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nFindings: 2 BLOCKER, 0 SHOULD-FIX",
    ] {
        assert_held(text);
    }
    let quoted = "> Findings: 3 BLOCKER, 0 SHOULD-FIX, 0 NIT\n\
                  ```\nFindings: 4 BLOCKER, 0 SHOULD-FIX, 0 NIT\n```\n\
                  Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT";
    assert!(!findings(quoted).any(), "{:?}", findings(quoted));
    let listed = "- Verdict: changes requested\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT";
    assert_eq!(findings(listed).blockers, 1);
    let quoted = "> Verdict: changes requested\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT";
    assert_eq!(findings(quoted).blockers, 0);
}

/// Delta review NIT 3: a clean verdict alone is never read, and a negated
/// clean verdict holds a review with a clean findings line too.
#[test]
fn a_clean_verdict_is_not_a_findings_line_and_a_negated_one_holds() {
    for verdict in [
        "Verdict: clean",
        "Verdict: clean. 0 BLOCKER, 0 SHOULD-FIX, 0 NIT.",
        "Clean: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT.",
        "No findings.",
        "Ready to merge",
        "Counted review of `33dc373dd`: **clean**. 0 BLOCKER, 0 SHOULD-FIX, 1 NIT.",
        "> Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
        "```\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\n```",
    ] {
        assert_held(verdict);
    }
    for verdict in [
        "Ready to merge: no.",
        "Clean: no.",
        "Verdict: ready? No.",
        "Verdict: Clean? No: the lease can double.",
        "**Verdict: not clean** - see below.",
        "Verdict: not ready to merge",
    ] {
        assert_held(verdict);
        assert_held(&format!(
            "{verdict}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"
        ));
    }
    // A clean word with more text is not a negation.
    for verdict in [
        "Ready to merge (no blocker)",
        "**Verdict: clean (no blocker).**",
    ] {
        let text = format!("{verdict}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT");
        assert!(!findings(&text).any(), "{verdict}");
    }
}

/// Delta review NIT 4: `Not built` after a word label, a number list mark
/// or a dash is read.
#[test]
fn not_built_after_a_label_a_number_or_a_dash_is_read() {
    for verdict in [
        "Result: Not built - the runner is down.",
        "Status: not built (no runner).",
        "1. Not built - needs a maintainer look",
        "2) **Not built**: x",
        "Verdict — Not built, read only.",
        "Verdict - not built",
        "**Verdict**: Not built",
    ] {
        let text = format!("{verdict}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT");
        let found = findings(&text);
        assert!(found.not_built, "{verdict}");
        assert!(has_blocker(&text), "{verdict}");
        assert!(!eval(&[review(&text, 1)]).reviewed(), "{verdict}");
    }
}

/// #594: the remark in brackets after the `NIT` count says where the
/// findings are. The real reviews of NeoTech/Camcraft write more than
/// `(inline)`.
#[test]
fn a_free_remark_in_brackets_after_the_counts_is_read() {
    for (text, blockers, should_fix) in [
        // NeoTech/Camcraft#7998 review 6467081908.
        ("Findings: 0 BLOCKER, 0 SHOULD-FIX, 1 NIT (in this body)", 0, 0),
        // NeoTech/Camcraft#8004 issuecomment-7925555560.
        ("Findings: 0 BLOCKER, 0 SHOULD-FIX, 2 NIT (both carried over from the review of `fdff72e3b8`, still open, non-blocking)", 0, 0),
        ("Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (1 inline, 1 below).", 0, 0),
        ("Findings: 1 BLOCKER, 2 SHOULD-FIX, 3 NIT (in body; `gh api` is unavailable in this environment)", 1, 2),
        // NeoTech/Camcraft#8199 issuecomment-7963337928 (an audit).
        ("Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 new NIT.", 0, 0),
    ] {
        let found = findings(text);
        assert!(!found.unreadable, "{text}: {found:?}");
        assert_eq!((found.blockers, found.should_fix), (blockers, should_fix), "{text}");
    }
}
