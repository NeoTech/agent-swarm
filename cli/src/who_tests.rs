//! Tests of `coor who` (who.rs): the columns of NeoTech/agent-swarm#238, #275, #364, #387 and #463.
use super::*;

fn stream(state: Option<&str>, stale: Option<bool>) -> Stream {
    Stream {
        agent_id: "agent-one".into(),
        display_name: None,
        role: "worker".into(),
        connected_at: None,
        last_seen: None,
        streams: 1,
        stale,
        state: state.map(str::to_owned),
        client_version: None,
        pinned_version: None,
        model: None,
        host: None,
        stalled: None,
        process_read: None,
        process_behind: false,
        process_version: None,
        client_kind: None,
        wrap: None,
        deny_policy: None,
    }
}

fn client(kind: Option<&str>, wrap: Option<(Option<&str>, bool)>) -> Stream {
    let mut row = stream(Some("live"), Some(false));
    row.client_kind = kind.map(str::to_owned);
    row.wrap = wrap.map(|(tool, nudges)| WrapMark {
        tool: tool.map(str::to_owned),
        nudges: Some(nudges),
    });
    row
}

/// The CLIENT cell of the one row of a table.
fn client_cell(row: Stream) -> String {
    let text = table(&[row], None).unwrap();
    let header = text.lines().next().unwrap();
    let line = text.lines().nth(1).unwrap();
    let start = header.find("CLIENT").unwrap();
    let end = header.find("STATUS").unwrap();
    line.chars()
        .skip(start)
        .take(end - start)
        .collect::<String>()
        .trim()
        .to_owned()
}

// Issue #463: the CLIENT column has a value for each kind, and `unknown` for a client that sends none.
#[test]
fn client_column_shows_each_kind_and_unknown() {
    assert_eq!(client_cell(client(Some("monitor"), None)), "monitor");
    assert_eq!(client_cell(client(Some("agent-run"), None)), "agent-run");
    assert_eq!(
        client_cell(client(Some("wrap"), Some((Some("claude"), true)))),
        "wrap (claude, nudges on)"
    );
    assert_eq!(
        client_cell(client(Some("wrap"), Some((None, false)))),
        "wrap (no tool, nudges off)"
    );
    assert_eq!(client_cell(client(None, None)), "unknown");
    // A kind of a newer broker is not an error: it shows as unknown.
    let newer = client(Some("future-kind"), None);
    assert!(newer.valid());
    assert_eq!(client_cell(newer), "unknown");
    // The header has the column after STREAMS.
    let text = table(&[client(None, None)], None).unwrap();
    let header: Vec<&str> = text.lines().next().unwrap().split_whitespace().collect();
    assert!(
        header
            .windows(3)
            .any(|w| w == ["STREAMS", "CLIENT", "STATUS"]),
        "{text}"
    );
    // The fields come from the presence answer, and --json passes them through.
    let parsed: Presence = serde_json::from_str(
        r#"{"streams":[{"agent_id":"agent-one","role":"worker","connected_at":null,"last_seen":null,"streams":1,"stale":false,"client_kind":"wrap","wrap":{"tool":"claude","nudges":true}}]}"#,
    )
    .unwrap();
    assert_eq!(parsed.streams[0].client(), "wrap (claude, nudges on)");
    let json = serde_json::to_value(&parsed).unwrap();
    assert_eq!(json["streams"][0]["client_kind"], "wrap");
    assert_eq!(json["streams"][0]["wrap"]["nudges"], true);
    // A tool name that is not a profile name of today shows as `other`: it is never printed,
    // and it does not stop `coor who` (a newer broker can have a wider rule).
    for odd in ["Claude", "a b", "\u{1b}[2J", ""] {
        let row = client(Some("wrap"), Some((Some(odd), true)));
        assert!(row.valid(), "{odd:?}");
        assert_eq!(client_cell(row), "wrap (other, nudges on)", "{odd:?}");
    }
    // A wrap mark with no nudge value, or with no fields, still gives a label.
    let parsed: Presence = serde_json::from_str(
        r#"{"streams":[{"agent_id":"agent-one","role":"worker","connected_at":null,"last_seen":null,"streams":1,"stale":false,"client_kind":"wrap","wrap":{"nudges":null}}]}"#,
    )
    .unwrap();
    assert_eq!(parsed.streams[0].client(), "wrap (no tool, nudges off)");
}

// Issue #522: the CLIENT column has the deny policy of a wrap; a value with another form is not printed.
#[test]
fn client_column_shows_the_deny_policy_of_a_wrap() {
    let wrap = |deny: Option<&str>| {
        let mut row = client(Some("wrap"), Some((Some("claude"), true)));
        row.deny_policy = deny.map(str::to_owned);
        assert!(row.valid());
        client_cell(row)
    };
    assert_eq!(
        wrap(Some("0123abcd")),
        "wrap (claude, nudges on, deny 0123abcd)"
    );
    assert_eq!(wrap(Some("none")), "wrap (claude, nudges on, deny none)");
    assert_eq!(wrap(None), "wrap (claude, nudges on)");
    assert_eq!(wrap(Some("\u{1b}[2J")), "wrap (claude, nudges on)");
    let mut plain = client(Some("monitor"), None);
    plain.deny_policy = Some("none".into());
    assert_eq!(client_cell(plain), "monitor");
}

// Issue #387: a stalled session reads `stalled` in the STATE column; an older broker sends no field.
#[test]
fn stalled_session_shows_in_the_state_column() {
    let mut stuck = stream(Some("live"), Some(false));
    stuck.stalled = Some(true);
    assert_eq!(stuck.agent_state(), "stalled");
    let mut gone = stream(Some("gone"), Some(false));
    gone.stalled = Some(true);
    assert_eq!(gone.agent_state(), "gone");
    let mut fine = stream(Some("live"), Some(false));
    fine.stalled = Some(false);
    assert_eq!(fine.agent_state(), "live");
    assert_eq!(stream(Some("live"), Some(false)).agent_state(), "live");
    let text = table(&[stuck], None).unwrap();
    assert!(text.lines().nth(1).unwrap().contains("stalled"), "{text}");
    let parsed: Presence = serde_json::from_str(
        r#"{"streams":[{"agent_id":"agent-one","role":"worker","connected_at":null,"last_seen":null,"streams":1,"stale":false,"state":"live","stalled":true}]}"#,
    )
    .unwrap();
    assert_eq!(parsed.streams[0].agent_state(), "stalled");
}

// Issue #364: the HOST column marks an old snapshot as stale; without host marks there is no column.
#[test]
fn host_column_marks_a_stale_snapshot() {
    let mut fresh = stream(Some("live"), Some(false));
    fresh.host = Some(HostMark {
        host: "lab-1".into(),
        age_ms: 60_000,
        stale: false,
    });
    let mut old = stream(Some("idle"), Some(false));
    old.host = Some(HostMark {
        host: "lab-2".into(),
        age_ms: 42 * 60_000,
        stale: true,
    });
    let none = stream(Some("live"), Some(false));
    let text = table(&[fresh, old, none], None).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].ends_with("VERSION  HOST"), "{text}");
    assert!(lines[1].ends_with("unknown  lab-1"), "{text}");
    assert!(
        lines[2].ends_with("unknown  lab-2 (stale, 42 min)"),
        "{text}"
    );
    assert!(lines[3].ends_with("unknown  -"), "{text}");
    let plain = table(&[stream(Some("live"), Some(false))], None).unwrap();
    assert!(!plain.contains("HOST"), "{plain}");
    // A host mark that is not an opaque label is refused.
    let mut bad = stream(None, None);
    bad.host = Some(HostMark {
        host: "box.example.com".into(),
        age_ms: 0,
        stale: false,
    });
    assert!(!bad.valid());
}

// Issue #238: the state of the broker wins; an older broker gives it from the stale mark.
#[test]
fn agent_state_uses_the_broker_state_and_falls_back_to_stale() {
    assert_eq!(stream(Some("idle"), Some(false)).agent_state(), "idle");
    assert_eq!(stream(Some("gone"), Some(false)).agent_state(), "gone");
    assert_eq!(stream(None, Some(true)).agent_state(), "gone");
    assert_eq!(stream(None, Some(false)).agent_state(), "live");
    assert_eq!(stream(None, None).agent_state(), "unknown");
    assert!(stream(Some("live"), None).valid());
    assert!(!stream(Some("asleep"), None).valid());
    let text = table(&[stream(Some("idle"), Some(false))], None).unwrap();
    assert!(
        text.lines()
            .next()
            .unwrap()
            .ends_with("STATUS   STATE    VERSION"),
        "{text}"
    );
    assert!(
        text.lines()
            .nth(1)
            .unwrap()
            .ends_with("open     idle     unknown"),
        "{text}"
    );
}

// Issue #275: the VERSION column has the marks of the web console against the broker version.
#[test]
fn version_column_marks_an_outdated_client() {
    let mut old = stream(Some("live"), Some(false));
    old.client_version = Some("0.1.0".into());
    let mut dev = stream(Some("live"), Some(false));
    dev.client_version = Some("0.2.1-dev.3+abc1234".into());
    let text = table(&[old, dev], Some("0.2.0")).unwrap();
    assert!(
        text.lines()
            .nth(1)
            .unwrap()
            .ends_with("live     update: v0.1.0 → v0.2.0"),
        "{text}"
    );
    assert!(
        text.lines().nth(2).unwrap().ends_with("live     dev"),
        "{text}"
    );
    // Issue #532: an agent that its pin holds back says so.
    let mut pinned = stream(Some("live"), Some(false));
    pinned.client_version = Some("0.1.0".into());
    pinned.pinned_version = Some("0.1.0".into());
    let text = table(&[pinned], Some("0.2.0")).unwrap();
    assert!(
        text.trim_end()
            .ends_with("update: v0.1.0 → v0.2.0 (pinned at v0.1.0)"),
        "{text}"
    );
    let mut bad = stream(None, None);
    bad.client_version = Some("1.2.3\u{1b}[2J".into());
    assert!(!bad.valid());
}

#[test]
fn stalled_jobs_show_below_the_streams() {
    // Issue #420: the presence answer has the running jobs; an older broker sends none.
    let job = |stalled: bool, reason: Option<&str>| {
        serde_json::json!({
            "owner": "worker-one", "name": "build-1", "started_at": "2026-12-17T10:00:00.000Z",
            "progress_at": null, "stall_min": 20, "limit_min": 60, "stalled": stalled, "reason": reason
        })
    };
    let stream = serde_json::json!({
        "agent_id": "worker-one", "role": "worker", "connected_at": null, "last_seen": null,
        "streams": 1, "stale": false
    });
    let old = checked(serde_json::json!({"streams": [stream.clone()]})).unwrap();
    assert!(old.jobs.is_empty());
    assert!(crate::job_stall::table(&old.jobs).is_empty());
    let answer =
        serde_json::json!({"streams": [stream.clone()], "jobs": [job(true, Some("no_growth"))]});
    let presence = checked(answer).unwrap();
    let text = crate::job_stall::table(&presence.jobs);
    assert!(text.contains("stalled (no growth)"), "{text}");
    assert!(
        serde_json::to_string(&presence)
            .unwrap()
            .contains("\"jobs\""),
        "--json keeps the jobs"
    );
    // A job row that is out of line refuses the whole answer, as a bad stream row does.
    let bad = serde_json::json!({"streams": [stream], "jobs": [job(true, None)]});
    assert!(checked(bad).is_err());
}
