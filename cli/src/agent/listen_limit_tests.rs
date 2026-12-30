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

pub(super) const ME: &str = "bot";

fn no_env(_key: &str) -> Option<String> {
    None
}

pub(super) fn line(to: &str, body: &str) -> Event {
    line_seq(1, to, body)
}

pub(super) fn line_seq(seq: u64, to: &str, body: &str) -> Event {
    Event::Line(
        json!({
            "seq": seq,
            "from": "lead",
            "to": to,
            "kind": "msg",
            "body": body,
            "may_freeze": body.contains("FREEZE")
        })
        .to_string(),
    )
}

pub(super) struct Harness {
    pub(super) root: std::path::PathBuf,
    pub(super) agent: Loop<'static>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn harness(name: &str) -> (Harness, mpsc::SyncSender<Event>) {
    harness_at(name, "http://127.0.0.1:9")
}

fn harness_at(name: &str, broker: &str) -> (Harness, mpsc::SyncSender<Event>) {
    let root = std::env::temp_dir().join(format!("coor-576-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(ME).join("inbox.d")).unwrap();
    let (agent, tx) = open_at(&root, broker);
    (Harness { root, agent }, tx)
}

/// A new loop on the agent folder of `root`: a restart of the process.
pub(super) fn open(root: &std::path::Path) -> (Loop<'static>, mpsc::SyncSender<Event>) {
    open_at(root, "http://127.0.0.1:9")
}

fn open_at(root: &std::path::Path, broker: &str) -> (Loop<'static>, mpsc::SyncSender<Event>) {
    let layout = Layout::new(root, ME).unwrap();
    let token = Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap();
    let endpoint = Endpoint::parse(broker).unwrap();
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
        rest: Default::default(),
        holds: Holds::default(),
        env: &no_env,
        agent_env: AgentEnv::default(),
        tool: Tool::Grok,
        monitor_ended: None,
        kept: Default::default(),
        shown_pause: None,
        shown_cap: false,
        shown_env_error: false,
        status_failed: false,
        fast_failures: 0,
        short_stops: 0,
        released_unshown: 0,
        gh_login: None,
        session_beat: None,
        update: Default::default(),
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

/// Windows has no mode bits. A folder with no write bit is moved away, so a
/// write in it fails; a file with no read bit changes places with a folder.
#[cfg(windows)]
pub(super) fn set_mode(path: &std::path::Path, mode: u32) {
    let away = path.with_extension("away");
    if mode & 0o200 == 0 {
        std::fs::rename(path, &away).unwrap();
        if away.is_file() {
            std::fs::create_dir(path).unwrap();
        }
    } else {
        if away.is_file() {
            std::fs::remove_dir(path).unwrap();
        }
        std::fs::rename(&away, path).unwrap();
    }
}

#[cfg(unix)]
pub(super) fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Keep a broadcast HOLD on an issue at the limit, in the pending file.
pub(super) fn keep_a_hold(h: &mut Harness, tx: &mpsc::SyncSender<Event>) -> std::path::PathBuf {
    tx.send(line("all", "HOLD #123")).unwrap();
    h.agent
        .settle_bounded(Duration::from_millis(250), Duration::ZERO);
    let pending = h.agent.layout.root.join(PENDING_FILE);
    assert!(pending.exists());
    pending
}

/// Review 2 of PR #580, finding 1: the inbox write of a kept hold fails.
/// The line stays in the pending file, and the loop pauses until a pump
/// can write it.
#[test]
fn a_kept_hold_stays_on_the_disk_when_its_inbox_write_fails() {
    let (mut h, tx) = harness("inbox-fails");
    let pending = keep_a_hold(&mut h, &tx);
    let inbox_dir = h.agent.layout.inbox();
    set_mode(&inbox_dir, 0o500);
    h.agent.pump();
    set_mode(&inbox_dir, 0o700);
    let kept = std::fs::read_to_string(&pending).unwrap_or_default();
    assert!(kept.contains("HOLD #123"), "the line is lost: {kept:?}");
    assert!(h.agent.kept.stuck);
    assert!(h.agent.pause_reason().is_some(), "the loop must pause");

    h.agent.pump();
    assert!(!pending.exists());
    assert!(!h.agent.kept.stuck);
    assert!(h.agent.pause_reason().is_none());
    let text = std::fs::read_to_string(inbox_dir.join(NEW_INBOX)).unwrap();
    assert!(text.contains("HOLD #123"), "{text}");
}

/// Review 2 of PR #580, finding 2: a kept hold that cannot be read is not
/// passed by a newer GO of the same sender. The GO waits in the monitor
/// and ends the hold after it.
#[test]
fn a_kept_hold_that_cannot_be_read_does_not_come_after_a_newer_go() {
    let (mut h, tx) = harness("unreadable");
    let pending = keep_a_hold(&mut h, &tx);
    set_mode(&pending, 0o000);
    tx.send(line_seq(2, "all", "GO")).unwrap();
    h.agent.pump();
    set_mode(&pending, 0o600);
    assert!(h.agent.kept.stuck);
    assert!(h.agent.holds.list.is_empty());

    h.agent.pump();
    assert!(!pending.exists());
    assert!(
        h.agent.holds.list.is_empty(),
        "the old hold came after the GO: {:?}",
        h.agent.holds.list
    );
}

/// A mock broker that answers one request; the thread gives the request.
fn one_status_answer() -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut stream = crate::test_accept::accept_within_limit(&listener);
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            request.push(byte[0]);
        }
        let head = String::from_utf8(request).unwrap();
        let length = head
            .lines()
            .find_map(|l| {
                let (name, value) = l.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        let mut body = vec![0; length];
        stream.read_exact(&mut body).unwrap();
        let answer = "{}";
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        format!("{}\n{}", head, String::from_utf8(body).unwrap())
    });
    (base, thread)
}

/// Review 2 of PR #580, finding 3: the round set the `session` status,
/// then the monitor ended. The loop ends, so the status must leave
/// `session` before the round returns.
#[test]
fn an_ended_monitor_at_the_start_sets_the_status_to_stopped() {
    let (broker, server) = one_status_answer();
    let (mut h, _tx) = harness_at("ended-status", &broker);
    // Review 5 of PR #580, finding 2: the reason can name a local path. It
    // stays in the local log and does not go to the broker.
    h.agent.monitor_ended = Some("cannot write /private/agent-folder/cursor".into());
    assert!(h.agent.session_start_stopped());
    let request = server.join().unwrap();
    assert!(request.starts_with("POST "), "{request}");
    assert!(request.contains("\"state\":\"stopped\""), "{request}");
    assert!(request.contains("the monitor ended"), "{request}");
    assert!(!request.contains("agent-folder"), "{request}");
    let log = std::fs::read_to_string(h.agent.layout.root.join(super::super::record::LOG_FILE))
        .unwrap_or_default();
    assert!(log.contains("agent-folder/cursor"), "{log}");
}
