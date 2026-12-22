//! Tests of the quick gate record forms of `coor digest --riders` (NeoTech/agent-swarm#594, row 5), with lines of the open PRs of NeoTech/Camcraft of 2026-12-22.

use super::*;
use crate::digest_riders_text::{gate_line_green, has_gate_record, tokens};
use crate::digest_rules;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OTHER: &str = "4ebf175a35401abf12ab6e18f33db3a894ecf3af";

fn riders() -> RiderRules {
    digest_rules::camcraft()
        .expect("profile")
        .riders
        .expect("riders table")
}

/// The record lines of four real PR bodies. `{HEAD}` is in the place of
/// the head of the PR, `{OTHER}` in the place of its merge base.
fn real_records() -> Vec<(&'static str, String)> {
    let short = HEAD.get(..10).unwrap_or(HEAD);
    vec![
        ("NeoTech/Camcraft#8216", format!("**Quick gate record**\n`cargo xtask gate quick --base upstream/main`, log `quick-20261222-171314`, on head `{HEAD}`: 14 steps, 0 failed, 0 stalled, 22.1 min, 8 jobs.")),
        ("NeoTech/Camcraft#8204", format!("Tests on head `{HEAD}`. The quick gate `quick-20261222-161652` ran on this tree (`--base upstream/main`, 5 steps, 0 failed) and no file changed after it:")),
        // The start of the line.
        ("NeoTech/Camcraft#8162", format!("Gate record: `cargo xtask gate quick --base upstream/main` (merge base `{OTHER}`) on head `{HEAD}`: **green**, 383 steps, 0 failed, 0 stalled, 19.8 min, with clippy `-D warnings` on `camcraft-app` and `camcraft-ui`.")),
        // Its body names the head by 10 digits; a different line names a different full id.
        ("NeoTech/Camcraft#8201", format!("Base `{OTHER}`.\n\n- `cargo xtask gate quick --base origin/main` on {short}: 18 steps, 0 failed (app lib, model_link, rotary_height_rows_8034, view_prefs; ui lib and the ui suites; clippy `-D warnings`; site tests; boundary ratchet).")),
    ]
}

#[test]
fn the_real_record_forms_of_camcraft_are_read() {
    let rules = riders();
    for (source, text) in real_records() {
        assert!(has_gate_record(&text, HEAD, &rules), "{source}: {text}");
        // The same text is not the record of a different head.
        assert!(!has_gate_record(&text, OTHER, &rules), "{source}");
    }
    // NeoTech/Camcraft#8240: the summary line names the gate by its name.
    let summary = "- Quick gate summary: `wall 19.7 min, 5 step(s), 0 failed, 0 stalled`";
    assert!(gate_line_green(summary, HEAD, &rules));
    assert!(has_gate_record(
        &format!("On head `{HEAD}`:\n\n{summary}"),
        HEAD,
        &rules
    ));
    let unsure = format!("On head `{HEAD}`, base `{OTHER}`:\n\n{summary}");
    assert!(!has_gate_record(&unsure, HEAD, &rules));
}

#[test]
fn a_record_with_no_clear_result_is_still_not_read() {
    let rules = riders();
    let cmd = "`cargo xtask gate quick --base origin/main`";
    for text in [
        // NeoTech/Camcraft#8227: a plan with no step.
        format!("- {cmd}: 0 steps. Nothing in `crates/` changed."),
        // NeoTech/Camcraft#8052 (the start of the line): a failed step.
        format!("- {cmd}: 4 of 5 steps passed (`pathkernel` build ok, `pathkernel:lib` ok, `motion:kernel_laws` ok, `clippy -D warnings` ok). `pathkernel:laws` passed 334 of 335 tests and failed only on a test that fails on main."),
        // NeoTech/Camcraft#7667 (the start of the row).
        "| `cargo xtask gate quick` | 1020 steps, 1 failed (the known offline test), 0 stalled |".to_string(),
        // NeoTech/Camcraft#8221: the line has no result.
        "Quick gate `cargo xtask gate quick --base upstream/main` (`CAMCRAFT_NO_SCCACHE=1`, `CAMCRAFT_GATE_JOBS=4`). Log `gate-logs/quick-20261222-175843`. No file changed after it.".to_string(),
        format!("{cmd}: 0 failed"),
        format!("{cmd}: 12 steps"),
        format!("{cmd}: 12 steps, 12 failed"),
        format!("{cmd}: 12 steps, 0 failed, exit 1"),
        format!("{cmd}: 12 steps, 0 failed, 2 stalled"),
        "The quick gate will run 12 steps, 0 failed is the aim".to_string(),
        "The quick gate did not run: 12 steps, 0 failed on the parent".to_string(),
        // No name of the gate.
        "12 steps, 0 failed".to_string(),
    ] {
        let text = format!("head {HEAD}\n\n{text}");
        assert!(!has_gate_record(&text, HEAD, &rules), "{text}");
    }
    // A phrase that is cut hides no red line of the record.
    let red = format!("head {HEAD}\n\n- {cmd}: 12 steps, 0 failed\n- no file changed after it; site tests: not run");
    assert!(!has_gate_record(&red, HEAD, &rules));
}

#[test]
fn the_counts_the_base_and_the_short_head_are_read_strictly() {
    let words = |line: &str| tokens(line);
    assert!(steps_without_fail(&words("14 steps, 0 failed, 0 stalled")));
    assert!(steps_without_fail(&words("5 step(s), 0 failed")));
    assert!(steps_without_fail(&words(
        "failures: none; 0 failures in 3 steps"
    )));
    for no in [
        "0 steps, 0 failed",
        "14 steps, 10 failed",
        "steps 14, failed 0",
        "14 steps",
        "0 failed",
        "14 tests, 0 failed",
    ] {
        assert!(!steps_without_fail(&words(no)), "{no}");
    }
    assert!(!names_other_full(
        &words(&format!("merge base {OTHER} on head {HEAD}")),
        HEAD
    ));
    assert!(names_other_full(
        &words(&format!("based on {OTHER}, head {HEAD}")),
        HEAD
    ));
    assert!(names_other_full(&words(&format!("on {OTHER}")), HEAD));
    let short = HEAD.get(..10).unwrap_or(HEAD);
    assert!(names_short_head(&format!("on {short}: ok"), HEAD));
    assert!(names_short_head("at head c0bc617", HEAD));
    for no in [
        "on c0bc61",
        "on 4ebf175a35",
        "run c0bc6178x",
        "the head",
        HEAD,
    ] {
        assert!(!names_short_head(no, HEAD), "{no}");
    }
    let mut rules = riders();
    assert!(names_gate("The Quick Gate ran", &rules));
    assert!(!names_gate("the gate ran quick", &rules));
    rules.gate_names.clear();
    rules.gate_ignore_phrases.clear();
    assert!(!names_gate("The quick gate ran", &rules));
    assert_eq!(cut_phrases("No File changed", &rules), "no file changed");
}
