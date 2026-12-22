//! The pass verdict of a review audit for `coor digest --riders` (NeoTech/agent-swarm#594): an own `Verdict: PASS` line, as the audits of NeoTech/Camcraft write it (docs/process/review.md, "Review audit" and "Audit marker", which ask for no findings line).

use crate::digest_riders_text::VERDICT_LABELS;
use crate::digest_text::strip_list_number;

/// Words that put a pass in doubt: a negation, a condition or a part.
const DOUBT: [&str; 16] = [
    "not",
    "no",
    "but",
    "if",
    "once",
    "unless",
    "except",
    "only",
    "provided",
    "partial",
    "partly",
    "condition",
    "conditions",
    "conditional",
    "pending",
    "after",
];

/// True for an own line of an audit that starts with a verdict label,
/// after list, number, heading and emphasis marks, whose first word after
/// the label is `pass`, `passed` or `passes` in any case, and that has no
/// word of doubt and no fail word (`Verdict: PASS`, `**Verdict: PASS.** The
/// review holds`). In doubt, the line does not say pass.
pub(crate) fn verdict_passes(line: &str) -> bool {
    const MARKS: [char; 6] = ['-', '*', '_', '#', '`', ' '];
    let line = strip_list_number(line.trim_start_matches(MARKS))
        .trim_start_matches(MARKS)
        .to_ascii_lowercase();
    let Some(rest) = VERDICT_LABELS
        .iter()
        .find_map(|label| line.strip_prefix(label))
    else {
        return false;
    };
    // The label ends here: `verdicts` or `resulting` is not a label.
    if rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return false;
    }
    let words: Vec<&str> = rest
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| word.chars().any(|c| c.is_ascii_alphanumeric()))
        .collect();
    let doubt = |word: &&str| {
        DOUBT.contains(word)
            || word.starts_with("fail")
            || word.starts_with("pre-check")
            || word.starts_with("precheck")
    };
    matches!(words.first(), Some(&("pass" | "passed" | "passes"))) && !words.iter().any(doubt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest_riders_text::audit_not_passed;

    /// NeoTech/Camcraft#8161, issuecomment-7951856512 (the first lines).
    const AUDIT_8161: &str = "<!-- review-audit: 12e7ab1c3ca30870c677a341c86da6c878b59d48 -->\nAgent: tank-tnancy · mkinney\nReview audit of https://github.com/NeoTech/Camcraft/pull/8161#pullrequestreview-6460046093 (`rock-jay`, level safety floor).\n\n**Verdict: PASS.** The review holds at its level on this head.\n\n| Row | Result |\n|---|---|\n| Auditor | `tank-tnancy`. It is not the agent of the review (`rock-jay`) and not the author agent (`uma-tnancy`). It wrote no commit of this PR |";
    /// NeoTech/Camcraft#8199, issuecomment-7963337928 (the first lines).
    const AUDIT_8199: &str = "<!-- review-audit: 33346ddcc30f97d30a9b67df771bbb5f5528074e -->\nAgent: tank-tbacon · mkinney\nSlot: 3J0pxBl1wFZ7dtZT\n\n**The two reviews hold.** Audit of the two counted reviews of this `P1` PR:\n\n1. https://github.com/NeoTech/Camcraft/pull/8199#pullrequestreview-6464455789 (`qsmits-rev-8199`)\n2. https://github.com/NeoTech/Camcraft/pull/8199#pullrequestreview-6464711118 (`tank-tmike`)\n\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 new NIT.\n\n| Audit row | Result |\n|---|---|\n| Order | https://github.com/NeoTech/Camcraft/pull/8199#issuecomment-7962834320, 2026-12-22T18:30:36Z |";

    #[test]
    fn the_real_audits_of_camcraft_pass() {
        assert_eq!(audit_not_passed(AUDIT_8161), None);
        assert_eq!(audit_not_passed(AUDIT_8199), None);
    }

    #[test]
    fn a_verdict_line_says_pass_only_with_no_doubt() {
        for pass in [
            "Verdict: PASS",
            "**Verdict: PASS.** The review holds at its level on this head.",
            "- Verdict: **passed**",
            "2) Result: passes the audit",
            "## Verdict - PASS",
        ] {
            assert!(verdict_passes(pass), "{pass}");
            assert_eq!(audit_not_passed(pass), None, "{pass}");
        }
        for other in [
            "Verdict: FAIL",
            "Verdict: not a pass",
            "Verdict: PASS, but one test did not run",
            "Verdict: pass if the author adds the test",
            "Verdict: partial pass",
            "Verdict: pass after the fix",
            "Verdict: passable",
            "Verdict: clean",
            "Verdicts: pass",
            "The verdict is pass",
            "Pass",
            "> Verdict: PASS",
        ] {
            assert!(!verdict_passes(other), "{other}");
        }
    }

    #[test]
    fn an_audit_that_cannot_be_read_is_still_not_a_pass() {
        let unreadable = Some("findings unreadable".to_string());
        // No verdict and no findings line.
        assert_eq!(
            audit_not_passed("| Row | Result |\n|---|---|\n| Head | ok |"),
            unreadable
        );
        // A pass verdict does not repair a findings line that cannot be read.
        for text in [
            "Verdict: PASS\nFindings: none",
            "Verdict: PASS\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (1 BLOCKER in the body)",
            "Verdict: PASS\nBLOCKER: x.rs:3 - the mutant passes",
            "Verdict: PASS\nReady to merge: no.",
            "> Verdict: PASS",
            "```\nVerdict: PASS\n```",
        ] {
            assert_eq!(audit_not_passed(text), unreadable, "{text}");
        }
        // A verdict that fails wins against a verdict that passes.
        assert_eq!(
            audit_not_passed("Verdict: PASS\nVerdict: FAIL").as_deref(),
            Some("verdict fail or pre-check")
        );
        // Findings in the audit still hold it.
        assert_eq!(
            audit_not_passed("Verdict: PASS\nFindings: 0 BLOCKER, 1 SHOULD-FIX, 0 NIT").as_deref(),
            Some("0 BLOCKER, 1 SHOULD-FIX")
        );
        assert_eq!(
            audit_not_passed("Verdict: PASS\nVerdict: needs rework"),
            unreadable
        );
    }
}
