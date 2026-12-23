//! Tests of the settle time of a lost line of `coor wrap` and of the Enter of a lost line that shows later (deliver.rs, NeoTech/agent-swarm#491); rules from docs/decisions/491-wrap-lost-settle.md.
use super::late_tests::{owed, text};
use super::tests::{deliverer, direct, ms, shows, view};
use super::*;
use crate::wrap::preflight::REVIEW_ONLY_NOTICE;

/// An empty field, and the last output of the tool came at `out` ms.
fn out_at(t0: Instant, now: u64, out: u64) -> (Instant, View) {
    let view = View {
        quiet: Duration::from_millis(now - out),
        ..view(Field::Empty)
    };
    (ms(t0, now), view)
}

/// The log reason of a line that counts as lost.
fn lost_why() -> String {
    format!("{STILL_EMPTY} in 60 s and for 5 s after output of the tool: the line counts as lost")
}

/// The tool was stopped from before the text to 70 s (as `kill -STOP`):
/// nothing since the text, then one Note at the bound.
fn stopped_to_the_bound() -> (Deliverer, Instant) {
    let (mut d, t0) = owed();
    let silent = d.step(ms(t0, 60_100), view(Field::Empty));
    assert_eq!(silent, Step::Note(SILENT_TOOL.into()));
    assert_eq!(d.step(ms(t0, 69_900), view(Field::Empty)), Step::Wait);
    (d, t0)
}

#[test]
fn output_after_the_bound_and_then_the_text_2_s_later_gives_a_late_enter() {
    let (mut d, t0) = stopped_to_the_bound();
    // The tool continues at 70 s. Its first output draws the empty field,
    // before it shows the typed text: the line is not lost yet.
    let (at, first) = out_at(t0, 70_000, 69_990);
    assert_eq!(d.step(at, first), Step::Wait);
    let (at, more) = out_at(t0, 71_000, 70_900);
    assert_eq!(d.step(at, more), Step::Wait);
    let late = d.step(ms(t0, 72_000), text(Typed::Line));
    assert_eq!(late, Step::LateEnter(Duration::from_secs(72)));
}

#[test]
fn an_empty_field_for_the_settle_time_after_output_loses_the_line_and_the_next_goes() {
    let (mut d, t0) = stopped_to_the_bound();
    for (now, out) in [(70_000, 69_990), (72_000, 71_950), (74_900, 74_850)] {
        let (at, seen) = out_at(t0, now, out);
        assert_eq!(d.step(at, seen), Step::Wait, "{now}");
    }
    // 5 s after the first output after the bound, the field is still empty.
    let (at, seen) = out_at(t0, 75_000, 74_950);
    assert_eq!(d.step(at, seen), Step::Lost(lost_why()));
    // The next line goes when the tool is quiet.
    assert_eq!(
        d.step(ms(t0, 76_000), view(Field::Empty)),
        Step::Type("D2".into())
    );
}

#[test]
fn a_field_that_does_not_stay_empty_starts_the_settle_time_again() {
    let (mut d, t0) = stopped_to_the_bound();
    let (at, seen) = out_at(t0, 70_000, 69_990);
    assert_eq!(d.step(at, seen), Step::Wait);
    // A dialog shows from 72 s to 73 s: the field is absent.
    let dialog = View {
        quiet: Duration::from_millis(50),
        ..view(Field::Absent)
    };
    assert_eq!(d.step(ms(t0, 72_000), dialog), Step::Wait);
    let (at, seen) = out_at(t0, 73_000, 72_950);
    assert_eq!(d.step(at, seen), Step::Wait);
    let (at, seen) = out_at(t0, 77_900, 77_850);
    assert_eq!(d.step(at, seen), Step::Wait);
    let (at, seen) = out_at(t0, 78_000, 77_950);
    assert_eq!(d.step(at, seen), Step::Lost(lost_why()));
}

#[test]
fn output_only_before_the_bound_counts_the_settle_time_from_the_bound() {
    let (mut d, t0) = owed();
    // The tool wrote at 10 s and 59 s, then nothing (the text was dropped,
    // the tool is idle). The wait is neither endless nor instant.
    let (at, seen) = out_at(t0, 10_000, 9_900);
    assert_eq!(d.step(at, seen), Step::Wait);
    for now in [60_100, 62_000, 64_900] {
        let (at, seen) = out_at(t0, now, 59_000);
        assert_eq!(d.step(at, seen), Step::Wait, "{now}");
    }
    let (at, seen) = out_at(t0, 65_000, 59_000);
    assert_eq!(d.step(at, seen), Step::Lost(lost_why()));
}

/// The line D1 counts as lost at 75 s.
fn lost() -> (Deliverer, Instant) {
    let (mut d, t0) = stopped_to_the_bound();
    let (at, seen) = out_at(t0, 70_000, 69_990);
    assert_eq!(d.step(at, seen), Step::Wait);
    let (at, seen) = out_at(t0, 75_000, 74_950);
    assert_eq!(d.step(at, seen), Step::Lost(lost_why()));
    (d, t0)
}

#[test]
fn a_lost_line_that_shows_alone_later_gets_its_enter() {
    let (mut d, t0) = lost();
    // The tool still writes: D2 waits for a quiet tool (no type_when_busy).
    let (at, seen) = out_at(t0, 75_500, 75_450);
    assert_eq!(d.step(at, seen), Step::Wait);
    let late = d.step(ms(t0, 76_000), text(Typed::Line));
    assert_eq!(late, Step::LateEnter(Duration::from_secs(76)));
    // Then D2 goes after the gap, as after each Enter.
    assert_eq!(d.step(ms(t0, 77_000), view(Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(ms(t0, 79_100), view(Field::Empty)),
        Step::Type("D2".into())
    );
}

#[test]
fn a_lost_line_gets_no_enter_after_a_key_of_the_user() {
    let (mut d, t0) = lost();
    let key = View {
        keys_idle: Duration::from_secs(1),
        ..text(Typed::Line)
    };
    assert_eq!(d.step(ms(t0, 76_000), key), Step::Wait);
    assert_eq!(d.step(ms(t0, 80_000), text(Typed::Line)), Step::Wait);
}

#[test]
fn a_lost_line_under_the_next_typed_line_gets_no_enter() {
    let (mut d, t0) = lost();
    assert_eq!(
        d.step(ms(t0, 75_100), view(Field::Empty)),
        Step::Type("D2".into())
    );
    // The tool shows the lost line and the next line together: no Enter for
    // either line. The next line gets the log line of other text.
    for now in [76_000, 80_000] {
        assert_eq!(d.step(ms(t0, now), shows("D1D2")), Step::Wait, "{now}");
    }
    let stop = d.step(ms(t0, 80_200), shows("D1D2"));
    assert_eq!(stop, Step::GiveUp(OTHER_TEXT.into()));
    assert_eq!(d.step(ms(t0, 90_000), shows("D1")), Step::Wait);
}

/// Issue #579: a lost level line waits again. Its late Enter gives it to the
/// tool, so the tool does not get it a second time.
#[test]
fn a_lost_level_line_with_a_late_enter_is_not_typed_again() {
    let level = Step::Type(REVIEW_ONLY_NOTICE.into());
    for entered in [true, false] {
        let (mut d, t0) = (deliverer(), Instant::now());
        d.notice(REVIEW_ONLY_NOTICE.into());
        d.push(direct("D2"));
        assert_eq!(d.step(t0, view(Field::Empty)), level);
        let stop = d.step(ms(t0, 5100), view(Field::Empty));
        assert_eq!(stop, Step::GiveUp(NOT_SHOWN.into()));
        let (at, seen) = out_at(t0, 70_000, 69_990);
        assert_eq!(d.step(at, seen), Step::Wait);
        let (at, seen) = out_at(t0, 75_000, 74_950);
        assert_eq!(d.step(at, seen), Step::Lost(lost_why()));
        assert!(d.has_notice(), "the lost level line waits again");
        let late = d.step(ms(t0, 76_000), shows(REVIEW_ONLY_NOTICE));
        assert_eq!(late, Step::LateEnter(Duration::from_secs(76)));
        // A key just before the Enter: the tool did not get the line.
        let next = if entered {
            Step::Type("D2".into())
        } else {
            d.not_entered();
            level.clone()
        };
        assert_eq!(d.step(ms(t0, 79_100), view(Field::Empty)), next);
    }
}
