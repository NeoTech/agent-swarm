//! Tests of the settle limit (NeoTech/agent-swarm#576): a stopping hold or an ended monitor that waits when the limit is over stops the start. Each other line is on the disk when the limit ends: in the inbox file, or in the pending file when it needs a lease lookup.

use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;

use crate::channel::Channel;
use crate::credentials::Token;
use crate::endpoint::Endpoint;
use crate::http::Client;
use crate::preflight_tool::Tool;

use super::super::env_file::AgentEnv;
use super::super::holds::Holds;
use super::super::layout::Layout;
use super::super::record::Log;
use super::super::run::Loop;
use super::pending::{stops_at_the_limit, PENDING_FILE};
use super::{Event, NEW_INBOX};

const ME: &str = "bot";

fn no_env(_key: &str) -> Option<String> {
    None
}

fn line(to: &str, body: &str) -> Event {
    Event::Line(
        json!({
            "seq": 1,
            "from": "lead",
            "to": to,
            "kind": "msg",
            "body": body
        })
        .to_string(),
    )
}

struct Harness {
    root: std::path::PathBuf,
    agent: Loop<'static>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn harness(name: &str) -> (Harness, mpsc::SyncSender<Event>) {
    let root = std::env::temp_dir().join(format!("coor-576-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(ME).join("inbox.d")).unwrap();
    let (agent, tx) = open(&root);
    (Harness { root, agent }, tx)
}

/// A new loop on the agent folder of `root`: a restart of the process.
fn open(root: &std::path::Path) -> (Loop<'static>, mpsc::SyncSender<Event>) {
    let layout = Layout::new(root, ME).unwrap();
    let token = Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap();
    let endpoint = Endpoint::parse("http://127.0.0.1:9").unwrap();
    let channel = Channel::parse("NeoTech/agent-swarm").unwrap();
    let client = Client::new(&endpoint, &channel, &token);
    let log = Log::new(&layout.root, token);
    let (tx, rx) = mpsc::sync_channel(1);
    let agent = Loop {
        layout,
        me: ME.to_string(),
        client,
        log,
        events: rx,
        holds: Holds::default(),
        env: &no_env,
        agent_env: AgentEnv::default(),
        tool: Tool::Grok,
        monitor_ended: None,
        shown_pause: None,
        shown_cap: false,
        shown_env_error: false,
        status_failed: false,
        fast_failures: 0,
        released_unshown: 0,
        session_beat: None,
    };
    (agent, tx)
}

#[test]
fn hold_all_and_freeze_stop_at_the_limit_and_an_issue_hold_does_not() {
    assert!(stops_at_the_limit(&line("all", "HOLD all"), ME));
    assert!(stops_at_the_limit(&line("all", "FREEZE"), ME));
    assert!(stops_at_the_limit(&line(ME, "HOLD #123"), ME));
    assert!(!stops_at_the_limit(&line("all", "HOLD #123"), ME));
    assert!(!stops_at_the_limit(&line(ME, "ORDER review #5"), ME));
    assert!(!stops_at_the_limit(&Event::Note("diag".into()), ME));
    assert!(stops_at_the_limit(
        &Event::Ended("the monitor ended".into()),
        ME
    ));
}

#[test]
fn a_stopping_hold_that_waits_at_the_limit_stops_the_start() {
    let (mut h, tx) = harness("hold-all");
    tx.send(line("all", "HOLD all")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    assert!(
        h.agent.holds.stopping().is_some(),
        "HOLD all must stop the start"
    );
}

#[test]
fn a_freeze_that_waits_at_the_limit_stops_the_start() {
    let (mut h, tx) = harness("freeze");
    tx.send(line("all", "FREEZE")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    assert!(
        h.agent.holds.stopping().is_some(),
        "FREEZE must stop the start"
    );
}

/// Review of PR #580: the monitor can move its cursor past a line as soon
/// as the loop took it. A direct ORDER at the limit must be in the inbox
/// file then, not only in the memory of the loop.
#[test]
fn a_line_that_does_not_stop_is_on_the_disk_when_the_limit_ends() {
    let (mut h, tx) = harness("inbox");
    tx.send(line(ME, "ORDER review #5")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    let inbox = h.agent.layout.inbox().join(NEW_INBOX);
    let text = std::fs::read_to_string(&inbox).unwrap();
    assert!(text.contains("ORDER review #5"), "{text}");
    assert!(h.agent.holds.stopping().is_none());
    assert!(!h.agent.layout.root.join(PENDING_FILE).exists());
}

#[test]
fn a_hold_on_an_issue_that_needs_a_lease_lookup_is_not_applied_at_the_limit() {
    let (mut h, tx) = harness("issue");
    tx.send(line("all", "HOLD #123")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    assert!(h.agent.holds.list.is_empty());
    let kept = std::fs::read_to_string(h.agent.layout.root.join(PENDING_FILE)).unwrap();
    assert!(kept.contains("HOLD #123"), "{kept}");
}

/// Review of PR #580: a HOLD on an issue kept at the limit survives a
/// restart before the next pump. The new loop applies it, then deletes
/// the file, so a second pump does not apply it again.
#[test]
fn a_hold_kept_at_the_limit_is_applied_after_a_restart() {
    let (mut h, tx) = harness("restart");
    tx.send(line("all", "HOLD #123")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    assert!(h.agent.events.try_recv().is_err(), "the monitor sent it");
    drop(tx);

    let (mut again, _tx) = open(&h.root);
    again.pump();
    assert_eq!(again.holds.list.len(), 1, "{:?}", again.holds.list);
    assert_eq!(again.holds.list[0].scope, "#123");
    assert!(!again.layout.root.join(PENDING_FILE).exists());
    let inbox = again.layout.inbox().join(NEW_INBOX);
    let text = std::fs::read_to_string(&inbox).unwrap();
    again.pump();
    assert_eq!(std::fs::read_to_string(&inbox).unwrap(), text);
}

#[test]
fn an_ended_monitor_that_waits_at_the_limit_stops_the_start() {
    let (mut h, tx) = harness("ended");
    tx.send(Event::Ended("the monitor ended".into())).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    assert_eq!(h.agent.monitor_ended.as_deref(), Some("the monitor ended"));
    assert!(h.agent.session_start_stopped());
}

#[test]
fn an_ended_monitor_stops_the_start_before_the_inbox_moves() {
    let (mut h, _tx) = harness("ended-set");
    h.agent.monitor_ended = Some("the monitor ended".into());
    assert!(h.agent.session_start_stopped());
    let round = include_str!("round.rs");
    let settle = round.find("self.settle()").expect("settle");
    let stop = round
        .find("self.session_start_stopped()")
        .expect("ended check");
    let inbox = round.find("self.take_inbox(").expect("inbox");
    assert!(
        settle < stop && stop < inbox,
        "settle {settle} stop {stop} inbox {inbox}"
    );
}
