//! More tests of `coor queue build take`: the error paths that must not free a held slot, and the body and text of a take.
use super::*;

#[test]
fn a_refusal_that_says_the_caller_holds_a_slot_never_frees_it() {
    // 409 build_held: the caller holds a slot on another host. Only the line is left; `leave` (which frees the slot) is not called.
    let fake = Fake::new(vec![queued(1), Err(refused(409, "build_held"))]);
    let take = Take {
        host: Some("box-2".into()),
        ..plain_take(true, 900)
    };
    let err = run_take(&fake, &take).0.unwrap_err();
    assert!(matches!(err, CoorError::Refused { .. }), "{err:?}");
    assert_eq!(*fake.left.borrow(), 0, "the slot of the caller stays");
    assert_eq!(*fake.line_left.borrow(), 1);
}

#[test]
fn a_result_file_that_cannot_be_written_leaves_the_line() {
    let path = temp("nodir2")
        .parent()
        .unwrap()
        .join("missing")
        .join("r.json");
    let take = Take {
        result_file: Some(path),
        ..plain_take(true, 900)
    };
    // the "waiting" write fails
    let fake = Fake::new(vec![queued(1)]);
    let err = run_take(&fake, &take).0.unwrap_err();
    assert!(matches!(err, CoorError::Io(_)), "{err:?}");
    assert_eq!((*fake.line_left.borrow(), *fake.left.borrow()), (1, 0));
    // the "refused" write fails: the refusal is still the error, and the line is left
    let fake = Fake::new(vec![Err(refused(403, "forbidden"))]);
    let (result, _, notes) = run_take(&fake, &take);
    assert!(matches!(result.unwrap_err(), CoorError::Refused { .. }));
    assert_eq!((*fake.line_left.borrow(), *fake.left.borrow()), (1, 0));
    assert!(notes.iter().any(|n| n.contains("result file")), "{notes:?}");
}

#[test]
fn any_is_sent_in_the_body() {
    let fake = Fake::new(vec![Ok(slot_answer("file:build/box-1/1"))]);
    let take = Take {
        any: true,
        ..plain_take(false, 900)
    };
    run_take(&fake, &take).0.unwrap();
    assert_eq!(fake.asked.borrow()[0], json!({"any": true}));
}

#[test]
fn a_slot_line_drops_control_characters_of_the_lease_and_the_time() {
    let mut slot = slot_of(&slot_answer("file:build/box-1/1")).unwrap();
    slot.lease_id = "l\u{1b}[31m1".into();
    slot.expires_at = "t\u{7}".into();
    let text = format_slot(&slot);
    assert!(
        !text.chars().any(|c| c.is_control() && c != '\n'),
        "{text:?}"
    );
}
