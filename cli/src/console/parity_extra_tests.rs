//! Console formatting and saved-filter failure tests from docs/console.md and Semantic Versioning 2.0.
use super::*;

#[test]
fn lease_colours_change_at_exact_boundaries_and_expired_rows_are_hidden() {
    for (age, colour) in [
        (5_399_999, Color::Reset),
        (5_400_000, Color::Yellow),
        (10_799_999, Color::Yellow),
        (10_800_000, Color::Red),
    ] {
        assert_eq!(
            super::super::extras::lease_color(&json!({"taken_ms": NOW-age}), NOW),
            colour
        );
    }
    let mut model = fixture();
    model.data["leases"][0]["expires_ms"] = json!(NOW);
    model.data["leases"][1]["expires_ms"] = json!(NOW - 1);
    // Below the wide class: the JSON of the detail column has its own colours.
    for width in [100, 159] {
        let (_, buffer) = screen(&model, width, false);
        assert!(!buffer
            .content
            .iter()
            .any(|cell| matches!(cell.fg, Color::Yellow | Color::Red)));
    }
}

#[test]
fn malformed_or_out_of_range_filters_return_clean_errors() {
    let home = home();
    for text in [
        "role = 999",
        "role = -1",
        "kind = 9",
        "role = [",
        "search = 2",
        "agent = \"not an agent\"",
    ] {
        std::fs::write(home.join("console.toml"), text).unwrap();
        assert!(fixture().restore_filters(&home).is_err());
    }
    let mut model = fixture();
    model.search = "quote \" and \\ slash\nUnicode: λ".into();
    model.save_filters(&home).unwrap();
    let mut restored = fixture();
    restored.restore_filters(&home).unwrap();
    assert_eq!(restored.search, model.search);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_search_text_with_a_token_is_not_saved_to_disk() {
    let home = home();
    let token = format!("coor1.{}.{}", "0123456789abcdef", "B".repeat(43));
    let mut model = fixture();
    model.search = format!("find {token}");
    model.fleet_filter = token.to_string();
    model.save_filters(&home).unwrap();
    let text = std::fs::read_to_string(home.join("console.toml")).unwrap();
    assert!(!text.contains(&token));
    let mut restored = fixture();
    restored.restore_filters(&home).unwrap();
    assert_eq!(restored.search, "");
    assert_eq!(restored.fleet_filter, "");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn role_help_uses_each_entry_from_the_shared_web_text() {
    let roles: Vec<String> =
        serde_json::from_str(include_str!("../../../worker/src/console_help.json")).unwrap();
    let text = super::super::help::text().join("\n");
    for role in roles {
        assert!(text.contains(&role));
    }
}

#[test]
fn older_and_unknown_broker_versions_do_not_offer_an_update() {
    let mut model = fixture();
    for version in ["0.0.0", "unknown"] {
        model.health = json!({"version":version,"commit":"abc123"});
        let (text, _) = screen(&model, 100, false);
        assert!(!text.contains("coor self-update"));
    }
}

#[test]
fn narrowing_search_keeps_a_valid_selection_for_the_agent_filter() {
    let mut model = fixture();
    model.key(KeyCode::Tab).unwrap();
    model.key(KeyCode::Down).unwrap();
    assert_eq!(model.agent(), "two");
    model.key(KeyCode::Char('/')).unwrap();
    for ch in "Pilot".chars() {
        model.key(KeyCode::Char(ch)).unwrap();
    }
    model.key(KeyCode::Enter).unwrap();
    assert_eq!(model.agent(), "one");
    model.key(KeyCode::Char(' ')).unwrap();
    assert_eq!(model.agent_filter, "one");
    assert_eq!(model.visible().len(), 2);
}

#[test]
fn multibyte_search_cannot_exceed_the_saved_filter_limit() {
    let mut model = fixture();
    model.search = "a".repeat(255);
    model.mode = Mode::Search;
    model.key(KeyCode::Char('λ')).unwrap();
    assert!(model.search.len() <= 256);
    let home = home();
    model.save_filters(&home).unwrap();
    fixture().restore_filters(&home).unwrap();
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn local_time_conversion_preserves_instants_and_broker_relative_age() {
    let utc = "2027-01-01T23:55:00Z";
    let offset = "2027-01-02T00:55:00+01:00";
    assert_eq!(
        super::super::extras::local_time(utc),
        super::super::extras::local_time(offset)
    );
    assert_eq!(
        super::super::extras::short_time(utc),
        super::super::extras::short_time(offset)
    );
    assert!(super::super::extras::seen(utc, NOW).ends_with("(5 min ago)"));
    assert!(super::super::extras::seen(utc, NOW - 600_000).ends_with("(0 min ago)"));
    assert_eq!(super::super::extras::local_time("invalid"), "unknown");
    assert_eq!(super::super::extras::short_time("invalid"), "unknown");
}

#[test]
fn shared_lease_thresholds_apply_to_each_kind() {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../worker/src/lease_age.json")).unwrap();
    for kind in ["work", "research", "review", "unknown"] {
        let limits = table.get(kind).unwrap_or(&table["short"]);
        let amber = (limits[0].as_f64().unwrap() * 3_600_000.0) as i64;
        let red = (limits[1].as_f64().unwrap() * 3_600_000.0) as i64;
        for (age, colour) in [
            (amber - 1, Color::Reset),
            (amber, Color::Yellow),
            (red - 1, Color::Yellow),
            (red, Color::Red),
        ] {
            assert_eq!(
                super::super::extras::lease_color(&json!({"kind":kind,"taken_ms":NOW-age}), NOW),
                colour,
                "{kind} {age}"
            );
        }
    }
}

#[test]
fn a_lease_of_a_holder_in_a_fresh_session_has_no_age_colour() {
    let lease = json!({"kind":"work","holder":"one","taken_ms":NOW - 6 * 3_600_000});
    let tone = |status: serde_json::Value| {
        let mut model = Model::new("example/repo");
        let agent = json!({"agent_id":"one","role":"worker","live_state":"live","status":status});
        model.data = json!({"agents": [agent], "broker_time": NOW});
        model.lease_tone(&lease, NOW)
    };
    assert_eq!(tone(json!({"state":"waiting","stale":false})), Color::Red);
    assert_eq!(tone(json!({"state":"session","stale":true})), Color::Red);
    assert_eq!(tone(json!({"state":"session","stale":false})), Color::Reset);
    assert_eq!(tone(serde_json::Value::Null), Color::Red);
    // Issue #387: a stalled session is not work in progress; an older broker sends no `stalled`.
    assert_eq!(
        tone(json!({"state":"session","stale":false,"stalled":true})),
        Color::Red
    );
    assert_eq!(
        tone(json!({"state":"session","stale":false,"stalled":false})),
        Color::Reset
    );
}
