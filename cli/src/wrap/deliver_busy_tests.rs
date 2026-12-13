//! Tests of the nudge and the notice during a turn in `coor wrap` (deliver.rs, pace.rs, NeoTech/agent-swarm#477); rules from docs/decisions/477-wrap-nudge-when-busy.md.
use super::tests::{deliverer, direct, ms, shows, view, LONG};
use super::*;
use crate::wrap::config::{self, WrapConfig};
use crate::wrap::pace;

/// The tool wrote this time ago: a timer that the tool redraws.
fn wrote(ago_ms: u64, field: Field) -> View {
    View {
        quiet: Duration::from_millis(ago_ms),
        ..view(field)
    }
}

fn wrote_shows(ago_ms: u64, text: &str) -> View {
    View {
        quiet: Duration::from_millis(ago_ms),
        ..shows(text)
    }
}

/// The default rules of the `claude` profile: all lines typed during a turn.
fn typing_all() -> Deliverer {
    deliverer().type_when_busy(true).nudge_when_busy(true)
}

#[test]
fn a_nudge_is_typed_while_the_tool_redraws_a_timer() {
    // Claude Code redraws the time of a background agent each second, and a
    // spinner more often: the tool is never quiet for 1.5 s.
    for ago in [0, 100, 500, 1000, 1499] {
        let (mut d, t0) = (typing_all(), Instant::now());
        d.push(Action::Nudge);
        assert_eq!(
            d.step(t0, wrote(ago, Field::Empty)),
            Step::Type("NUDGE".into()),
            "{ago} ms"
        );
        assert_eq!(d.step(ms(t0, 400), wrote_shows(ago, "NUDGE")), Step::Enter);
        assert_eq!(d.waiting(), 0);
    }
}

#[test]
fn hold_gives_the_old_rule_for_the_nudge() {
    // `nudge_when_busy = "hold"`: the direct lines still go during a turn.
    let (mut d, t0) = (deliverer().type_when_busy(true), Instant::now());
    d.push(Action::Nudge);
    for ago in [0, 1000, 1499] {
        assert_eq!(d.step(t0, wrote(ago, Field::Empty)), Step::Wait);
    }
    assert_eq!(
        d.step(t0, wrote(1500, Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

#[test]
fn a_profile_that_refuses_input_during_a_turn_gives_the_old_rule() {
    let text = "[tool.codex]\nprompt = \"›\"\ninput_when_busy = false\n";
    let config: WrapConfig = config::parse(&toml::from_str(text).unwrap()).unwrap();
    let profile = config.profile("codex");
    let (mut d, t0) = (
        deliverer()
            .type_when_busy(config.type_when_busy(profile.as_ref()))
            .nudge_when_busy(config.nudge_when_busy(profile.as_ref())),
        Instant::now(),
    );
    d.push(Action::Nudge);
    d.notice("NOTICE".into());
    assert_eq!(d.step(t0, wrote(1000, Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(t0, wrote(1500, Field::Empty)),
        Step::Type("NOTICE".into())
    );
}

#[test]
fn the_notice_follows_the_rule_of_the_nudge() {
    // Typed during a turn, and the direct lines follow it in the same turn.
    let (mut d, t0) = (typing_all(), Instant::now());
    d.push(Action::Nudge);
    d.push(direct("D1"));
    d.notice("NOTICE".into());
    assert_eq!(
        d.step(t0, wrote(0, Field::Empty)),
        Step::Type("NOTICE".into())
    );
    assert_eq!(d.step(ms(t0, 400), wrote_shows(0, "NOTICE")), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 3400), wrote(0, Field::Empty)),
        Step::Type("D1".into())
    );
    assert_eq!(d.step(ms(t0, 3800), wrote_shows(0, "D1")), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 6800), wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
    // `nudge_when_busy = "hold"`: the notice waits, and the direct line too.
    let (mut d, t0) = (deliverer().type_when_busy(true), Instant::now());
    d.push(direct("D1"));
    d.notice("NOTICE".into());
    assert_eq!(d.step(t0, wrote(0, Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(t0, wrote(1500, Field::Empty)),
        Step::Type("NOTICE".into())
    );
}

#[test]
fn a_held_direct_line_also_holds_the_nudge() {
    // `when_busy = "hold"` and `nudge_when_busy = "type"`: the order stays.
    let (mut d, t0) = (deliverer().nudge_when_busy(true), Instant::now());
    d.push(Action::Nudge);
    d.push(direct("D1"));
    assert_eq!(d.step(t0, wrote(0, Field::Empty)), Step::Wait);
    assert_eq!(
        d.step(t0, wrote(1500, Field::Empty)),
        Step::Type("D1".into())
    );
    assert_eq!(d.step(ms(t0, 400), shows("D1")), Step::Enter);
    assert_eq!(
        d.step(ms(t0, 3400), wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

#[test]
fn a_busy_nudge_still_needs_an_empty_field_and_idle_keys() {
    let (mut d, t0) = (typing_all(), Instant::now());
    d.push(Action::Nudge);
    for field in [Field::Absent, Field::Text] {
        assert_eq!(d.step(t0, wrote(0, field)), Step::Wait);
    }
    let typing = View {
        keys_idle: Duration::from_secs(1),
        ..wrote(0, Field::Empty)
    };
    assert_eq!(d.step(t0, typing), Step::Wait);
    assert_eq!(d.waiting(), 1);
}

#[test]
fn no_second_nudge_in_a_busy_turn_inside_the_gap() {
    let (mut d, t0) = (typing_all(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(
        d.step(t0, wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
    assert_eq!(d.step(ms(t0, 400), wrote_shows(0, "NUDGE")), Step::Enter);
    // The same lines give no second nudge, also much later.
    assert_eq!(d.step(ms(t0, 120_000), wrote(0, Field::Empty)), Step::Wait);
    // New lines during the gap join into one owed nudge.
    let t1 = ms(t0, 120_000);
    d.push(Action::Nudge);
    assert_eq!(
        d.step(t1, wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
    assert_eq!(d.step(ms(t1, 400), wrote_shows(0, "NUDGE")), Step::Enter);
    // Two busy nudges: the gap is 240 s now (#477).
    for n in [1_000, 60_000, 120_000, 239_000] {
        d.push(Action::Nudge);
        assert_eq!(d.step(ms(t1, n), wrote(0, Field::Empty)), Step::Wait, "{n}");
    }
    assert_eq!(d.waiting(), 1);
    assert_eq!(
        d.step(ms(t1, 240_000), wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

/// Type the nudge now and send its Enter. `ago_ms`: the last output.
fn nudge_at(d: &mut Deliverer, at: Instant, ago_ms: u64, keys: Duration) {
    d.push(Action::Nudge);
    let field = View {
        keys_idle: keys,
        ..wrote(ago_ms, Field::Empty)
    };
    assert_eq!(d.step(at, field), Step::Type("NUDGE".into()));
    let text = View {
        keys_idle: keys,
        ..wrote_shows(ago_ms, "NUDGE")
    };
    assert_eq!(d.step(at + Duration::from_millis(400), text), Step::Enter);
}

#[test]
fn the_nudge_gap_doubles_during_turns_and_a_quiet_tool_ends_it() {
    let (mut d, t0) = (typing_all(), Instant::now());
    nudge_at(&mut d, t0, 0, LONG);
    // 120 s after a busy nudge, not 60 s.
    d.push(Action::Nudge);
    assert_eq!(d.step(ms(t0, 60_000), wrote(0, Field::Empty)), Step::Wait);
    assert_eq!(d.step(ms(t0, 119_000), wrote(0, Field::Empty)), Step::Wait);
    assert_eq!(d.waiting(), 1);
    let t1 = ms(t0, 120_000);
    assert_eq!(
        d.step(t1, wrote(2000, Field::Empty)),
        Step::Type("NUDGE".into())
    );
    assert_eq!(d.step(ms(t1, 400), wrote_shows(2000, "NUDGE")), Step::Enter);
    // That nudge went into a quiet tool: the gap is 60 s again.
    nudge_at(&mut d, ms(t1, 60_000), 0, LONG);
}

#[test]
fn a_key_of_the_user_sets_the_base_gap_again() {
    let (mut d, t0) = (typing_all(), Instant::now());
    nudge_at(&mut d, t0, 0, LONG);
    // The user pressed a key 30 s after the nudge, 30 s ago.
    nudge_at(&mut d, ms(t0, 60_000), 0, Duration::from_secs(30));
}

#[test]
fn no_nudge_while_a_line_waits_in_the_queue_of_the_tool() {
    let mut d = typing_all().queued_hint(Some(pace::QUEUED_HINT.into()));
    let t0 = Instant::now();
    // The field reads empty: the queued-line hint is a dim hint.
    let queued = |ago| View {
        text: screen::visible(pace::QUEUED_HINT),
        ..wrote(ago, Field::Empty)
    };
    d.push(Action::Nudge);
    assert_eq!(d.step(t0, queued(0)), Step::Wait);
    assert_eq!(d.step(t0, queued(5000)), Step::Wait);
    // A direct line is not held by it.
    d.push(direct("D1"));
    assert_eq!(d.step(t0, queued(0)), Step::Type("D1".into()));
    assert_eq!(d.step(ms(t0, 400), wrote_shows(0, "D1")), Step::Enter);
    assert_eq!(d.step(ms(t0, 3400), queued(0)), Step::Wait);
    // The tool took the queued lines: the hint is gone.
    assert_eq!(
        d.step(ms(t0, 3400), wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
}

#[test]
fn a_busy_nudge_with_no_enter_is_not_typed_again() {
    let (mut d, t0) = (typing_all(), Instant::now());
    d.push(Action::Nudge);
    assert_eq!(
        d.step(t0, wrote(0, Field::Empty)),
        Step::Type("NUDGE".into())
    );
    let key = View {
        keys_idle: Duration::from_millis(100),
        ..wrote_shows(0, "NUDGE")
    };
    assert_eq!(
        d.step(ms(t0, 400), key),
        Step::GiveUp(KEY_AFTER_TEXT.into())
    );
    assert_eq!(d.waiting(), 0);
    let later = View {
        keys_idle: LONG,
        ..wrote(0, Field::Empty)
    };
    assert_eq!(d.step(ms(t0, 90_000), later), Step::Wait);
}
