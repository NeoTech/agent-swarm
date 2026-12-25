//! Audit view model tests: route filters, request cadence, refusals and token scrub (docs/protocol.md, section 15).
use super::*;
use crossterm::event::KeyCode;
use serde_json::json;

fn model() -> Model {
    let mut model = Model::new("example/repo");
    model.panel = PANEL;
    model
}

fn row(what: &str) -> Row {
    Row {
        when: "2026-12-01T10:00:00.000Z".into(),
        what: what.into(),
        who: "one".into(),
        target: "token 0123456789abcdef".into(),
        why: "expired".into(),
    }
}

#[test]
fn filters_go_into_the_route() {
    assert_eq!(route("all", "all", None), "audit");
    assert_eq!(
        route("token_revoke", "7d", Some("m5-worker-1")),
        "audit?since=7d&agent=m5-worker-1&op=token_revoke"
    );
    // A text that is not an agent id never reaches the query.
    assert_eq!(route("all", "all", Some("a&b=c")), "audit");
    let mut model = model();
    let start = Instant::now();
    assert_eq!(model.audit_due(start).as_deref(), Some("audit"));
    model.audit.loaded(Ok(vec![].into()));
    model.key(KeyCode::Char('f')).unwrap();
    model.key(KeyCode::Char('t')).unwrap();
    model.filter_agent = true;
    model.agent_filter = "one".into();
    assert_eq!(
        model.audit_due(start + GAP).as_deref(),
        Some("audit?since=1h&agent=one&op=profile_set")
    );
    // Clear resets the audit filters and lets the console clear its own filters.
    model.key(KeyCode::Char('c')).unwrap();
    assert_eq!((model.audit.op, model.audit.since), (0, 0));
}

#[test]
fn each_filter_cycles_back_to_all() {
    let mut model = model();
    for _ in 0..crate::audit::OPERATIONS.len() {
        model.key(KeyCode::Char('f')).unwrap();
        assert_ne!(model.audit.op_name(), "all");
    }
    model.key(KeyCode::Char('f')).unwrap();
    assert_eq!(model.audit.op_name(), "all");
    for name in SINCE.iter().skip(1).chain(SINCE.iter().take(1)) {
        model.key(KeyCode::Char('t')).unwrap();
        assert_eq!(model.audit.since_name(), *name);
    }
    // Outside the Audit view the keys keep their console meaning.
    model.panel = 0;
    model.key(KeyCode::Char('f')).unwrap();
    assert_eq!((model.kind, model.audit.op_name()), (1, "all"));
}

#[test]
fn requests_follow_the_poll_cadence_and_never_overlap() {
    let mut model = model();
    model.panel = 0;
    let start = Instant::now();
    assert_eq!(model.audit_due(start), None, "no request outside the view");
    model.key(KeyCode::Char('v')).unwrap();
    model.panel = PANEL;
    assert!(model.audit_due(start).is_some());
    assert_eq!(model.audit_due(start + POLL), None, "one request at a time");
    model.audit.loaded(Ok(vec![row("token_issue")].into()));
    assert_eq!(model.audit_due(start + Duration::from_secs(5)), None);
    // Fast filter keys give one request after the gap, with the last filter.
    for _ in 0..5 {
        model.key(KeyCode::Char('f')).unwrap();
    }
    assert_eq!(model.audit_due(start + GAP / 2), None);
    let route = model.audit_due(start + GAP).unwrap();
    let last = format!("op={}", crate::audit::OPERATIONS[4]);
    assert!(route.ends_with(&last), "{route}");
    model.audit.loaded(Ok(vec![].into()));
    assert_eq!(model.audit_due(start + GAP * 2), None);
    assert!(model.audit_due(start + GAP + POLL).is_some());
    model.audit.loaded(Ok(vec![].into()));
    // `u` reloads on demand, still after the gap.
    model.key(KeyCode::Char('u')).unwrap();
    assert!(model.audit_due(start + GAP * 2 + POLL).is_some());
    model.audit.loaded(Ok(vec![].into()));
    // A new entry into the view loads again.
    model.panel = 0;
    assert_eq!(model.audit_due(start + GAP * 4 + POLL), None);
    model.panel = PANEL;
    assert!(model.audit_due(start + GAP * 4 + POLL).is_some());
}

#[test]
fn a_refused_login_shows_one_note_and_stops_the_requests() {
    for status in [401, 403, 404] {
        let mut model = model();
        let start = Instant::now();
        assert!(model.audit_due(start).is_some());
        model.audit.loaded(Err(CoorError::Refused {
            status,
            code: "forbidden".into(),
            message: "no".into(),
        }));
        model.key(KeyCode::Char('u')).unwrap();
        assert_eq!(model.audit_due(start + POLL * 10), None);
        let (_, lines) = model.audit_lines();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].to_string(), "Audit not available for this login.");
    }
    // A network failure keeps the rows and retries at the poll cadence.
    let mut model = model();
    let start = Instant::now();
    model.audit_due(start);
    model.audit.loaded(Ok(vec![row("command")].into()));
    model.audit_due(start + POLL);
    model
        .audit
        .loaded(Err(CoorError::Transport("timed out".into())));
    let (_, lines) = model.audit_lines();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].to_string().contains("The view is stale"));
    assert!(model.audit_due(start + POLL * 2).is_some());
}

#[test]
fn rows_are_one_line_without_the_console_token() {
    let token = Token::new("coor1.0123456789abcdef.secret-part").unwrap();
    let answer = json!({"entries": [
        {"when": "2026-12-01T10:00:00.000Z", "what": "token_revoke", "who": "one",
         "target": "token 0123456789abcdef", "why": "seen coor1.0123456789abcdef.secret-part\tin\na log"},
        {"what": "command"}
    ]});
    let page = rows(&answer, &token).unwrap();
    assert_eq!(page.rows[0].why, "seen <token> in a log");
    assert_eq!(page.rows[1].who, "");
    assert!(!page.more);
    assert!(super::rows(&json!({"entries": ["text"]}), &token).is_err());
    assert!(super::rows(&json!({}), &token).is_err());
    let mut model = model();
    model.audit.loaded(Ok(page));
    let (title, lines) = model.audit_lines();
    assert!(title.starts_with("Audit (2)"), "{title}");
    let text: String = lines.iter().map(|line| line.to_string()).collect();
    assert!(!text.contains("secret-part"));
    model.search = "REVOKE".into();
    assert_eq!(model.audit_lines().1.len(), 1);
}

#[test]
fn a_token_across_the_300_character_cut_leaves_no_part() {
    let token = Token::new("coor1.0123456789abcdef.secret-part").unwrap();
    // The token starts at character 290; `one_line` keeps 300 characters.
    let long = format!("{}coor1.0123456789abcdef.secret-part", "x".repeat(290));
    let answer = json!({"entries": [{"who": long, "target": long, "why": long}]});
    let page = rows(&answer, &token).unwrap();
    let row = &page.rows[0];
    for text in [&row.who, &row.target, &row.why] {
        assert!(!text.contains("coor1."), "{text}");
        assert!(text.contains("<token>"), "{text}");
    }
}

#[test]
fn more_lines_on_the_broker_show_a_note() {
    let token = Token::new("coor1.0123456789abcdef.secret-part").unwrap();
    let answer = json!({"entries": [{"what": "command"}], "more": true});
    let mut model = model();
    model.audit.loaded(rows(&answer, &token));
    let (_, lines) = model.audit_lines();
    assert_eq!(lines.len(), 2);
    assert!(lines[0]
        .to_string()
        .starts_with("More lines match than the 1 loaded"));
    model.audit.loaded(Ok(vec![row("command")].into()));
    assert_eq!(model.audit_lines().1.len(), 1);
}
