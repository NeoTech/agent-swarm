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

#[test]
fn a_string_with_a_control_character_prints_as_one_quoted_line() {
    let input = json!({"a": "x\ny", "b": "e\u{1b}[2J", "c": "q\"\\", "d": "a\u{85}b\u{2028}", "e": "plain é"});
    assert_eq!(run(".a", &input), [r#""x\ny""#]);
    assert_eq!(run(".b", &input), [r#""e\u001b[2J""#]);
    assert_eq!(run(".d", &input), [r#""a\u0085b\u2028""#]);
    assert_eq!(run(".e", &input), ["plain é"]);
    assert_eq!(run(".c", &input), [r#"q"\"#]);
    for text in run(".a, .b, .d", &input) {
        assert!(!text.contains(['\n', '\u{1b}', '\u{85}', '\u{2028}']));
    }
}

#[test]
fn a_string_with_a_text_direction_character_prints_in_quotes() {
    for c in ('\u{202a}'..='\u{202e}').chain('\u{2066}'..='\u{2069}') {
        let input = json!({ "a": format!("x\"{c}y") });
        let text = format!("\"x\\\"\\u{:04x}y\"", u32::from(c));
        assert_eq!(run(".a", &input), [text.as_str()]);
        // The quoted text is the same JSON value.
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back, input["a"]);
    }
    // A joiner and a direction mark are in normal text: no quotes.
    let input = json!("a\u{200d}b\u{200f}");
    assert_eq!(run(".", &input), ["a\u{200d}b\u{200f}"]);
}

#[test]
fn an_object_or_array_result_escapes_c1_and_the_unicode_line_breaks() {
    let input = json!({"body": "a\u{85}b\u{2028}c\u{9b}2J\u{2029}d é"});
    let object = run("{b: .body}", &input);
    // The escapes as text: a backslash, then u and four hex digits.
    let esc = |hex: &str| format!("{}u{hex}", '\\');
    let text = format!(
        "\"a{}b{}c{}2J{}d é\"",
        esc("0085"),
        esc("2028"),
        esc("009b"),
        esc("2029")
    );
    assert_eq!(object, [format!("{{\"b\":{text}}}")]);
    let array = run("[.body]", &input);
    assert_eq!(array, [format!("[{text}]")]);
    // The escaped text is the same JSON value.
    let back: Value = serde_json::from_str(&object[0]).unwrap();
    assert_eq!(back["b"], input["body"]);
    for text in object.iter().chain(&array) {
        assert!(!text.contains(['\u{85}', '\u{9b}', '\u{2028}', '\u{2029}']));
    }
}

#[test]
fn an_object_result_escapes_del_as_a_string_result_does() {
    let input = json!({"body": "a\u{7f}b"});
    let object = run("{b: .body}", &input);
    assert_eq!(object, [format!("{{\"b\":\"a{}u007fb\"}}", '\\')]);
    assert_eq!(run(".body", &input), [format!("\"a{}u007fb\"", '\\')]);
}

#[test]
fn render_lines_filters_each_json_line_and_prints_nothing_on_an_error() {
    let jq = Jq::compile(".a").unwrap();
    assert_eq!(
        jq.render_lines("{\"a\":1}\n\n{\"a\":\"x\"}\n").unwrap(),
        "1\nx\n"
    );
    assert_eq!(jq.render_lines("").unwrap(), "");
    let err = Jq::compile(".a | keys")
        .unwrap()
        .render_lines("{\"a\":{}}\n{\"a\":1}\n")
        .unwrap_err();
    assert_eq!(err.exit_code(), 1);
    let bad = jq.render_lines("not json\n").unwrap_err();
    assert!(matches!(bad, CoorError::Protocol(_)), "{bad:?}");
}

#[test]
fn filter_text_keeps_the_text_without_a_filter() {
    assert_eq!(
        filter_text(None, "{\"a\":1}\n".into()).unwrap(),
        "{\"a\":1}\n"
    );
    assert_eq!(
        filter_text(Some(".a"), "{\"a\":1}\n".into()).unwrap(),
        "1\n"
    );
    assert_eq!(only_for("coor churn list").exit_code(), 2);
    assert!(only_for("coor churn list")
        .to_string()
        .contains("'coor churn list'"));
}

#[test]
fn a_filter_that_fails_on_the_data_is_not_a_usage_error() {
    let err = Jq::compile("keys").unwrap().apply(&json!(1)).unwrap_err();
    assert!(matches!(err, CoorError::Io(_)), "{err:?}");
    assert_eq!(err.exit_code(), 1);
}
