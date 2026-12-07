//! Tests of the refresh order options of `coor queue` (issue #352).

use super::*;

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
fn with(op: &str, extra: &[&str]) -> Result<(settings::Overrides, Value, bool), CoorError> {
    let head = "a".repeat(40);
    let mut v = vec![
        "merge",
        op,
        "--pr",
        "7",
        "--head",
        head.as_str(),
        "--base",
        "main",
    ];
    v.extend_from_slice(extra);
    parse(&args(&v))
}
#[test]
fn rules_take_the_refresh_order_rule() {
    let rules = parse(&args(&[
        "merge",
        "rules",
        "--refresh-order",
        "true",
        "--reason",
        "queue refresh",
    ]))
    .unwrap()
    .1;
    assert_eq!(rules["refresh_order"], json!(true));
    assert!(parse(&args(&[
        "merge",
        "rules",
        "--refresh-order",
        "on",
        "--reason",
        "r"
    ]))
    .is_err());
    assert!(parse(&args(&["merge", "next", "--refresh-order", "true"])).is_err());
}
#[test]
fn conflict_and_refresh_ack_build_the_wire_operations() {
    let conflict = with("conflict", &["--conflicting", "true"]).unwrap().1;
    assert_eq!(conflict["op"], "conflict");
    assert_eq!(conflict["conflicting"], json!(true));
    assert!(
        with("conflict", &[]).is_err(),
        "conflict needs --conflicting"
    );
    assert!(with("conflict", &["--conflicting", "yes"]).is_err());
    assert_eq!(with("refresh-ack", &[]).unwrap().1["op"], "refresh_ack");
    assert!(with("refresh-ack", &["--conflicting", "true"]).is_err());
}
#[test]
fn only_a_merge_entry_has_a_conflict_state() {
    let head = "a".repeat(40);
    let review = [
        "review",
        "conflict",
        "--pr",
        "7",
        "--head",
        head.as_str(),
        "--base",
        "main",
        "--conflicting",
        "true",
    ];
    assert!(parse(&args(&review)).is_err());
}

#[test]
fn rules_take_the_red_main_bisect_rule() {
    // Issue #353: the admin switch of coor queue merge bisect.
    let rules = parse(&args(&[
        "merge",
        "rules",
        "--bisect-red-main",
        "true",
        "--reason",
        "r",
    ]))
    .unwrap()
    .1;
    assert_eq!(rules["bisect_red_main"], json!(true));
    assert!(parse(&args(&[
        "merge",
        "rules",
        "--bisect-red-main",
        "on",
        "--reason",
        "r"
    ]))
    .is_err());
    assert!(with("next", &["--bisect-red-main", "true"]).is_err());
}

#[test]
fn the_queue_usage_lists_the_bisect_command_one_time() {
    // Review of PR 363: the line was there two times.
    assert_eq!(
        USAGE.matches("coor queue merge bisect --workflow").count(),
        1
    );
}
