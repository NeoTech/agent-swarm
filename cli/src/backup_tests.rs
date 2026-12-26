//! Tests of the backup parts of issue #630 with a scripted broker: the requests of an export and the order of a restore.

use super::*;

fn first(last_seq: u64, seqs: &[u64]) -> Value {
    json!({"format": 3, "exported_ms": 50, "last_seq": last_seq, "purged_through": 4, "messages": rows(seqs)})
}

fn rows(seqs: &[u64]) -> Vec<Value> {
    seqs.iter().map(|seq| json!({ "seq": seq })).collect()
}

/// Run `export_parts` with these answers. It gives the result and the requests.
fn export(answers: Vec<Value>) -> (Result<Value, CoorError>, Vec<Value>) {
    let mut asked = Vec::new();
    let mut answers = answers.into_iter();
    let result = export_parts(&mut |request| {
        asked.push(request.clone());
        Ok(answers.next().expect("no more answers"))
    });
    (result, asked)
}

#[test]
fn an_export_asks_for_each_part_up_to_the_last_seq_of_the_first_part() {
    let parts = vec![
        first(9, &[5, 6]),
        json!({"messages": rows(&[7])}),
        json!({"messages": rows(&[8, 9])}),
    ];
    let (result, asked) = export(parts.clone());
    assert_eq!(result.unwrap(), json!({"format": 3, "parts": parts}));
    assert_eq!(
        asked,
        [
            json!({}),
            json!({"after": 6, "last_seq": 9, "exported_ms": 50}),
            json!({"after": 7, "last_seq": 9, "exported_ms": 50}),
        ]
    );
}

#[test]
fn a_first_part_with_no_message_starts_after_the_retention_position() {
    let (result, asked) = export(vec![first(4, &[])]);
    assert!(result.is_ok());
    assert_eq!(asked.len(), 1);
    let (result, asked) = export(vec![first(5, &[]), json!({"messages": rows(&[5])})]);
    assert!(result.is_ok());
    assert_eq!(asked[1]["after"], 4);
}

#[test]
fn an_export_stops_on_a_part_that_does_not_advance_or_is_malformed() {
    for bad in [
        json!({"messages": []}),
        json!({"messages": rows(&[6])}),
        json!({"messages": [{}]}),
        json!({}),
    ] {
        let (result, _) = export(vec![first(9, &[5, 6]), bad.clone()]);
        assert!(matches!(result, Err(CoorError::Protocol(_))), "{bad}");
    }
    let (result, _) = export(vec![json!({"format": 2})]);
    assert!(matches!(result, Err(CoorError::Protocol(_))));
}

/// Run `restore` on a file. The broker says `restored` at the call `done`.
fn send(file: &Value, done: usize) -> (Result<(), CoorError>, Vec<Value>) {
    let mut sent = Vec::new();
    let result = restore(file, &mut |part| {
        sent.push(part.clone());
        Ok(json!({"restored": sent.len() == done}))
    });
    (result, sent)
}

#[test]
fn a_restore_sends_a_plain_snapshot_once_and_each_part_in_order() {
    let plain = json!({"format": 2, "messages": []});
    assert_eq!(send(&plain, 1), (Ok(()), vec![plain.clone()]));
    let file = json!({"format": 3, "parts": [{"n": 1}, {"n": 2}, {"n": 3}]});
    assert_eq!(
        send(&file, 3),
        (
            Ok(()),
            vec![json!({"n": 1}), json!({"n": 2}), json!({"n": 3})]
        )
    );
}

#[test]
fn a_restore_of_an_incomplete_file_is_an_error() {
    let file = json!({"format": 3, "parts": [{"n": 1}, {"n": 2}]});
    let (result, sent) = send(&file, 3);
    assert!(result.unwrap_err().to_string().contains("not complete"));
    assert_eq!(sent.len(), 2);
    // More parts than the broker needs: the operator must look.
    assert!(send(&file, 1).0.is_err());
    for bad in [
        json!({"format": 3, "parts": []}),
        json!({"format": 3, "parts": 7}),
        json!({"format": 2, "parts": [{"n": 1}]}),
    ] {
        let (result, sent) = send(&bad, 1);
        assert!(matches!(result, Err(CoorError::Config(_))), "{bad}");
        assert!(sent.is_empty(), "{bad}");
    }
}
