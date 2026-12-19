//! Tests of the loop of `coor channel` (server.rs, NeoTech/agent-swarm#480): bounded input lines, no event before `notifications/initialized`, no duplicate and no loss across a new start of the server, the closed mark; MCP stdio transport from the MCP specification.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;

use serde_json::json;

use super::*;
use crate::wrap::channel::handoff::tests::temp;
use crate::wrap::channel::handoff::{Kind, Writer};

const NOW: i64 = 1_800_000_000;
const INIT: &str =
    r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#;
const READY: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;

fn record(kind: Kind, content: &str, seq: u64) -> Record {
    Record {
        kind,
        content: content.into(),
        from_agent: Some("boss".into()),
        seq: Some(seq),
        ts: Some("2026-12-17T20:00:00Z".into()),
        sent: (kind == Kind::Direct).then_some(NOW),
        late: Some("NUDGE".into()),
    }
}

fn line(text: &str) -> Input {
    Input::Line(text.as_bytes().to_vec())
}

/// The messages that a server wrote.
fn written(out: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(out)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn events(out: &[u8]) -> Vec<(String, String)> {
    written(out)
        .into_iter()
        .filter(|m| m["method"] == mcp::EVENT_METHOD)
        .map(|m| {
            let p = &m["params"];
            (
                p["meta"]["kind"].as_str().unwrap().to_string(),
                p["content"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// A server that completed the handshake.
fn started(dir: &std::path::Path) -> Server<Vec<u8>> {
    let mut server = Server::new(Vec::new(), dir.to_path_buf());
    server.input(line(INIT), NOW).unwrap();
    server.input(line(READY), NOW).unwrap();
    server
}

#[test]
fn input_lines_are_bounded_and_a_too_long_line_is_dropped() {
    let long = "x".repeat(MAX_LINE + 1);
    let text = format!("one\n{long}\ntwo\n\nlast-without-end");
    let (tx, rx) = mpsc::channel();
    // A small buffer: a line comes in many parts.
    lines(std::io::BufReader::with_capacity(7, text.as_bytes()), &tx);
    drop(tx);
    let got: Vec<Input> = rx.iter().collect();
    assert_eq!(
        got,
        [line("one"), Input::TooLong, line("two"), line("")],
        "a part of a line at the end of the input is dropped"
    );
    let exact = format!("{}\n", "y".repeat(MAX_LINE));
    let (tx, rx) = mpsc::channel();
    lines(exact.as_bytes(), &tx);
    assert!(matches!(rx.try_recv(), Ok(Input::Line(l)) if l.len() == MAX_LINE));
}

#[test]
fn no_event_goes_before_the_handshake_and_the_ready_mark_follows_it() {
    let dir = temp("server-handshake");
    let mut writer = Writer::create(&dir).unwrap();
    writer.append(&record(Kind::Nudge, "NUDGE", 1)).unwrap();
    let mut server = Server::new(Vec::new(), dir.clone());
    server.input(line(INIT), NOW).unwrap();
    assert_eq!(server.poll(NOW).unwrap(), 0);
    assert!(!handoff::ready(&dir, NOW));
    server.input(line(READY), NOW).unwrap();
    assert!(handoff::ready(&dir, NOW));
    assert_eq!(server.poll(NOW).unwrap(), 1);
    let out = written(&server.out);
    assert_eq!(out[0]["id"], 0);
    assert_eq!(
        out[0]["result"]["capabilities"]["experimental"]["claude/channel"],
        json!({})
    );
    assert_eq!(out[1]["params"]["meta"]["kind"], "nudge");
    server.end();
    assert!(!handoff::ready(&dir, NOW), "the end removes the ready mark");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_start_of_the_server_sends_no_event_again_and_loses_none() {
    let dir = temp("server-restart");
    let mut writer = Writer::create(&dir).unwrap();
    writer.append(&record(Kind::Direct, "one", 1)).unwrap();
    writer.append(&record(Kind::Direct, "two", 2)).unwrap();
    let mut first = started(&dir);
    assert_eq!(first.poll(NOW).unwrap(), 2);
    first.end();
    let first_out = first.out.clone();
    drop(first);
    // An event that arrives while no server runs.
    writer.append(&record(Kind::Direct, "three", 3)).unwrap();
    let mut second = started(&dir);
    assert_eq!(second.poll(NOW).unwrap(), 1);
    writer.append(&record(Kind::Notice, "ended", 0)).unwrap();
    assert_eq!(second.poll(NOW).unwrap(), 1);
    assert_eq!(second.poll(NOW).unwrap(), 0);
    let _ = std::fs::remove_dir_all(&dir);
    let all: Vec<String> = events(&first_out)
        .into_iter()
        .chain(events(&second.out))
        .map(|(_, content)| content)
        .collect();
    assert_eq!(all, ["one", "two", "three", "ended"]);
}

#[test]
fn a_bad_line_of_the_hand_off_is_skipped() {
    let dir = temp("server-bad");
    let _writer = Writer::create(&dir).unwrap();
    let mut server = started(&dir);
    let mut good = serde_json::to_vec(&record(Kind::Nudge, "NUDGE", 4)).unwrap();
    good.push(b'\n');
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join(handoff::EVENTS))
        .and_then(|mut f| {
            f.write_all(b"{\"kind\":\"order\",\"content\":\"x\"}\nnot json\n")?;
            f.write_all(&good)
        })
        .unwrap();
    assert_eq!(server.poll(NOW).unwrap(), 1);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(server.notes.len(), 2);
}

#[test]
fn the_closed_mark_stops_the_events() {
    let dir = temp("server-closed");
    let mut writer = Writer::create(&dir).unwrap();
    let mut server = started(&dir);
    handoff::close(&dir).unwrap();
    writer.append(&record(Kind::Direct, "late", 5)).unwrap();
    assert_eq!(server.poll(NOW).unwrap(), 0);
    let position = handoff::cursor(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(position, 0);
    assert!(events(&server.out).is_empty());
}

#[test]
fn nudges_in_a_row_are_one_event_and_an_old_direct_message_is_a_nudge() {
    let dir = temp("server-nudges");
    let mut writer = Writer::create(&dir).unwrap();
    for seq in 1..=3 {
        writer.append(&record(Kind::Nudge, "NUDGE", seq)).unwrap();
    }
    writer.append(&record(Kind::Direct, "fresh", 4)).unwrap();
    writer.append(&record(Kind::Nudge, "NUDGE", 5)).unwrap();
    let mut server = started(&dir);
    assert_eq!(server.poll(NOW).unwrap(), 3);
    // Older than 15 minutes when the server reads it.
    writer
        .append(&record(Kind::Direct, "old order", 6))
        .unwrap();
    assert_eq!(server.poll(NOW + 901).unwrap(), 1);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        events(&server.out),
        [
            ("nudge".to_string(), "NUDGE".to_string()),
            ("direct".to_string(), "fresh".to_string()),
            ("nudge".to_string(), "NUDGE".to_string()),
            ("nudge".to_string(), "NUDGE".to_string()),
        ]
    );
}

#[test]
fn a_too_long_line_gets_an_error_and_the_server_goes_on() {
    let dir = temp("server-long");
    let _writer = Writer::create(&dir).unwrap();
    let mut server = Server::new(Vec::new(), dir.clone());
    server.input(Input::TooLong, NOW).unwrap();
    server.input(line("{bad"), NOW).unwrap();
    server
        .input(line(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#), NOW)
        .unwrap();
    let out = written(&server.out);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out[0]["error"]["code"], mcp::INVALID_REQUEST);
    assert_eq!(out[1]["error"]["code"], mcp::PARSE_ERROR);
    assert_eq!(out[2], json!({"jsonrpc": "2.0", "id": 2, "result": {}}));
}

#[test]
fn a_failed_write_does_not_move_the_cursor() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let dir = temp("server-broken");
    let mut writer = Writer::create(&dir).unwrap();
    writer.append(&record(Kind::Nudge, "NUDGE", 1)).unwrap();
    let mut server = Server::new(Broken, dir.clone());
    server.input(line(READY), NOW).unwrap();
    assert!(server.poll(NOW).is_err());
    let position = handoff::cursor(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(position, 0, "the event goes again from a new server");
}

#[test]
fn two_servers_on_one_folder_send_each_event_once_and_the_second_takes_over() {
    let dir = temp("server-two");
    let mut writer = Writer::create(&dir).unwrap();
    writer.append(&record(Kind::Direct, "one", 1)).unwrap();
    let mut first = started(&dir);
    let mut second = started(&dir);
    assert!(first.reader() && !second.reader());
    assert_eq!(second.notes.len(), 1, "one line says why it sends nothing");
    writer.append(&record(Kind::Direct, "two", 2)).unwrap();
    assert_eq!(second.poll(NOW).unwrap(), 0);
    assert_eq!(first.poll(NOW).unwrap(), 2);
    assert_eq!(second.poll(NOW + 5).unwrap(), 0);
    second.end();
    assert!(handoff::ready(&dir, NOW), "a waiting server keeps the mark");
    assert_eq!(second.notes.len(), 1);
    // The holder stops with no end(): as after a crash, only the drop of
    // the lock file releases the lock, and the ready mark stays.
    let first_out = first.out.clone();
    drop(first);
    writer.append(&record(Kind::Direct, "three", 3)).unwrap();
    let mut second = started(&dir);
    let mut third = started(&dir);
    assert_eq!(second.poll(NOW).unwrap(), 1);
    assert_eq!(third.poll(NOW).unwrap(), 0);
    drop(second);
    assert_eq!(third.poll(NOW).unwrap(), 0, "no event again, no gap");
    assert!(third.reader());
    writer.append(&record(Kind::Direct, "four", 4)).unwrap();
    assert_eq!(third.poll(NOW).unwrap(), 1);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        third.notes[1].contains("sends the events now"),
        "{:?}",
        third.notes
    );
    let all: Vec<String> = events(&first_out)
        .into_iter()
        .chain(events(&third.out))
        .map(|(_, content)| content)
        .collect();
    assert_eq!(all, ["one", "two", "four"]);
}

#[test]
fn a_gone_folder_ends_the_server_and_is_not_made_again() {
    let dir = temp("server-gone");
    let mut writer = Writer::create(&dir).unwrap();
    writer.append(&record(Kind::Direct, "one", 1)).unwrap();
    let mut server = started(&dir);
    assert_eq!(server.poll(NOW).unwrap(), 1);
    drop(writer);
    std::fs::remove_dir_all(&dir).unwrap();
    // A poll after the beat time would write the ready mark.
    assert_eq!(server.poll(NOW + handoff::BEAT_S + 1).unwrap(), 0);
    assert_eq!(server.poll(NOW + 2 * handoff::BEAT_S + 2).unwrap(), 0);
    assert!(server.gone());
    server.end();
    assert!(!dir.exists(), "only coor wrap makes the folder");
    assert_eq!(server.notes.len(), 1, "{:?}", server.notes);
    assert!(server.notes[0].contains("is gone"));
    // A server that starts after the end makes no folder too.
    let mut late = Server::new(Vec::new(), dir.clone());
    late.input(line(READY), NOW).unwrap();
    assert!(late.gone() && !late.reader() && !dir.exists());
}

#[test]
fn a_server_of_an_old_session_with_the_same_process_id_never_touches_the_new_one() {
    // #513: the system gives the process id of an ended coor wrap to a new
    // one. The server of the old session still runs and holds its lock.
    let home = temp("server-reused-pid");
    let old_dir = handoff::folder(&home, &handoff::new_session().unwrap());
    let mut old_writer = Writer::create(&old_dir).unwrap();
    old_writer.append(&record(Kind::Direct, "old", 1)).unwrap();
    let mut old = started(&old_dir);
    assert_eq!(old.poll(NOW).unwrap(), 1);
    drop(old_writer);
    std::fs::remove_dir_all(&old_dir).unwrap();
    let new_dir = handoff::folder(&home, &handoff::new_session().unwrap());
    assert_ne!(new_dir, old_dir, "one process id, two folders");
    let mut new_writer = Writer::create(&new_dir).unwrap();
    new_writer.append(&record(Kind::Direct, "new", 1)).unwrap();
    // A poll after the beat time would write the ready mark.
    assert_eq!(old.poll(NOW + handoff::BEAT_S + 1).unwrap(), 0);
    assert!(old.gone(), "the old server sees that its session ended");
    let cursor = new_dir.join(handoff::CURSOR).exists();
    let ready = new_dir.join(handoff::READY).exists();
    let lock = new_dir.join(handoff::READER).exists();
    let mut new = started(&new_dir);
    let sent = new.poll(NOW).unwrap();
    old.end();
    let _ = std::fs::remove_dir_all(&home);
    assert!(
        !cursor && !ready && !lock,
        "the old server wrote no file there"
    );
    assert_eq!(sent, 1, "the new server sends the event of its session");
    assert_eq!(events(&old.out), [("direct".into(), "old".into())]);
    assert_eq!(events(&new.out), [("direct".into(), "new".into())]);
}
