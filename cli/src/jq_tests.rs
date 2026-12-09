//! Tests of the `--jq` filter of #393: the output rules of `gh --jq` and the jq language of the public jq manual.

use super::*;
use serde_json::json;

fn run(expression: &str, input: &Value) -> Vec<String> {
    Jq::compile(expression).unwrap().apply(input).unwrap()
}

#[test]
fn strings_print_raw_and_other_values_print_as_compact_json() {
    let input =
        json!({"streams": [{"agent_id": "a-1", "streams": 2}, {"agent_id": "b-2", "streams": 1}]});
    assert_eq!(run(".streams[].agent_id", &input), ["a-1", "b-2"]);
    assert_eq!(run(".streams | length", &input), ["2"]);
    assert_eq!(
        run(".streams[0]", &input),
        [r#"{"agent_id":"a-1","streams":2}"#]
    );
    assert_eq!(run(".missing", &input), ["null"]);
    assert_eq!(run("[.streams[].streams] | add", &input), ["3"]);
    assert_eq!(
        run(".streams[] | select(.streams > 1) | .agent_id", &input),
        ["a-1"]
    );
    assert!(run("empty", &input).is_empty());
}

#[test]
fn render_ends_each_output_with_a_new_line() {
    let jq = Jq::compile(".[]").unwrap();
    assert_eq!(jq.render(&json!(["x", 1, null])).unwrap(), "x\n1\nnull\n");
}

#[test]
fn a_bad_expression_is_a_usage_error() {
    for bad in [".[", "this is not jq", "{", "foo(", "$nope"] {
        let err = Jq::compile(bad).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad}");
        assert!(err.to_string().contains("--jq"), "{bad}: {err}");
    }
}

#[test]
fn a_runtime_error_is_a_clean_error() {
    let jq = Jq::compile(".a | keys").unwrap();
    let err = jq.apply(&json!({"a": 1})).unwrap_err();
    assert!(err.to_string().contains("--jq failed"), "{err}");
}

#[test]
fn the_option_takes_one_non_empty_value() {
    let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let args = words(&[".a"]);
    let mut reader = Words::new(&args);
    let mut slot = None;
    option(&mut slot, &mut reader, None).unwrap();
    assert_eq!(slot.as_deref(), Some(".a"));
    let args = words(&["."]);
    let mut reader = Words::new(&args);
    assert_eq!(
        option(&mut slot, &mut reader, None)
            .unwrap_err()
            .exit_code(),
        2
    );
    let args = words(&[]);
    let mut reader = Words::new(&args);
    let mut empty = None;
    assert_eq!(
        option(&mut empty, &mut reader, None)
            .unwrap_err()
            .exit_code(),
        2
    );
    let args = words(&[]);
    let mut reader = Words::new(&args);
    assert_eq!(
        option(&mut empty, &mut reader, Some("  ".into()))
            .unwrap_err()
            .exit_code(),
        2
    );
}
