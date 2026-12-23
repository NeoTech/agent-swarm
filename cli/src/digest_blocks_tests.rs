//! Tests of the fail-closed block reader of `coor digest` (NeoTech/agent-swarm#616): a text whose Markdown blocks are not clear gives no clean verdict, no merge word and no green gate record, and its holds and fails still count.

use crate::digest_eval::{maintainer_word, Note, Word};
use crate::digest_riders_text::audit_not_passed;
use crate::digest_rules::camcraft;
use crate::digest_text::findings;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const CLEAN: &str = "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT";

fn note(body: &str, at: i64) -> Note {
    Note {
        author: "NeoTech".into(),
        body: body.into(),
        url: format!("https://x/n/{at}"),
        state: "COMMENTED".into(),
        at,
    }
}

fn word(notes: &[Note]) -> Word {
    let rules = camcraft().expect("built-in profile");
    maintainer_word(notes, 30, HEAD, &rules)
}

fn merge() -> String {
    format!("Maintainer: #30 · {HEAD} · merge · \"yes\" · 2026-12-06")
}

fn hold() -> String {
    format!("Maintainer: #30 · {HEAD} · hold for the cut")
}

/// Row 1 of #616: a fence after a list continuation line.
#[test]
fn row_1_a_fence_after_a_list_continuation_hides_no_fail_and_no_hold() {
    let audit = format!("{CLEAN}\n- step\n  ~~~\n  example\n\nVerdict: FAIL");
    assert!(audit_not_passed(&audit).is_some(), "{audit}");
    let later = format!("- step\n  ~~~\n  example\n\n{}", hold());
    let notes = [note(&merge(), 1), note(&later, 2)];
    assert_eq!(word(&notes), Word::ForHead("hold for the cut".into()));
}

/// Row 2 of #616: a tab after a list mark before a fence.
#[test]
fn row_2_a_tab_before_a_fence_gives_no_merge_word() {
    for body in [
        format!("-\t~~~text\n    {}\n    ~~~", merge()),
        format!("\t-\t~~~text\n    {}\n    ~~~", merge()),
        format!("1.\t~~~text\n    {}\n    ~~~", merge()),
    ] {
        assert_ne!(word(&[note(&body, 1)]), Word::Merge, "{body}");
    }
}

/// Row 3 of #616: indented code is an example, also with a tab.
#[test]
fn row_3_an_indented_merge_line_is_no_merge_word() {
    for body in [
        format!("Example:\n\n    {}", merge()),
        format!("Example:\n\n\t{}", merge()),
    ] {
        assert_eq!(word(&[note(&body, 1)]), Word::None, "{body}");
    }
    // An indented hold is still a hold: in doubt, it is his word.
    let body = format!("- step\n\n    {}", hold());
    let notes = [note(&merge(), 1), note(&body, 2)];
    assert_eq!(word(&notes), Word::ForHead("hold for the cut".into()));
}

/// Row 4 of #616: a fence with 4 columns of indent.
#[test]
fn row_4_an_indented_fence_hides_no_fail_and_no_hold() {
    let audit = format!("{CLEAN}\n\n    ~~~\n\nVerdict: FAIL");
    assert!(audit_not_passed(&audit).is_some(), "{audit}");
    let later = format!("    ~~~\n\n{}", hold());
    let notes = [note(&merge(), 1), note(&later, 2)];
    assert_eq!(word(&notes), Word::ForHead("hold for the cut".into()));
}

/// Row 5 of #616: a quote after a list mark.
#[test]
fn row_5_a_quoted_findings_line_in_a_list_item_is_not_own() {
    let body = format!("<!-- pr-reviewer: {HEAD} -->\n- > {CLEAN}");
    assert!(findings(&body).unreadable, "{body}");
}

/// The class of #616: each text whose blocks are not clear is not clean, and
/// the reason says so.
#[test]
fn a_text_with_unclear_blocks_is_not_clean_and_says_so() {
    for body in [
        format!("{CLEAN}\n- a\n  ```\n  x\n  ```"),
        format!("{CLEAN}\n> ```\n> x\n> ```"),
        format!("{CLEAN}\n   ~~~\nx\n~~~"),
        format!("{CLEAN}\n```\nno end"),
        format!("{CLEAN}\n<!--\nhidden\n-->"),
        // GitHub does not show a findings line in a comment.
        format!("<!--\n{CLEAN}\n-->"),
        format!("\t{CLEAN}"),
        // PR #618 review: a no-break space after an end fence, and a
        // carriage return alone, keep the findings line in a block.
        format!("~~~\nx\n~~~\u{00A0}\n{CLEAN}"),
        format!("Example:\r~~~\n{CLEAN}"),
    ] {
        let found = findings(&body);
        assert!(found.unreadable, "{body}");
        assert_eq!(
            found.describe(),
            "findings unreadable (unclear Markdown blocks)",
            "{body}"
        );
    }
    // The same two texts give no merge word.
    for body in [
        format!("~~~\nx\n~~~\u{00A0}\n{}", merge()),
        format!("Example:\r~~~\n{}", merge()),
    ] {
        assert_ne!(word(&[note(&body, 1)]), Word::Merge, "{body:?}");
    }
    // PR #618 review 3: a carriage return alone starts a line, so a hold
    // or a fail after it still counts.
    let later = format!("Update\r{}", hold());
    let notes = [note(&merge(), 1), note(&later, 2)];
    assert_eq!(word(&notes), Word::ForHead("hold for the cut".into()));
    let audit = format!("{CLEAN}\nNote\rVerdict: FAIL");
    assert!(audit_not_passed(&audit).is_some(), "{audit:?}");
    // A fail after a fence with no end still counts.
    let audit = format!("{CLEAN}\n```\nVerdict: FAIL");
    assert!(audit_not_passed(&audit).is_some(), "{audit}");
    // A fence at the left edge and a one-line comment are clear.
    for body in [
        format!("<!-- pr-reviewer: {HEAD} -->\n{CLEAN}\n```\nx\n```"),
        format!("{CLEAN}\n~~~~\n```\n  ~~~\n```\n~~~~"),
        format!("{CLEAN}\n```x``` y"),
    ] {
        assert!(!findings(&body).any(), "{body}");
    }
}
