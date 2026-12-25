//! End-to-end tests of the single reader of `coor channel` (NeoTech/agent-swarm#480): two real server processes on one hand-off folder, a kill of the reader, and the end of the folder; MCP stdio transport from the MCP specification, lock from `std::fs::File::try_lock`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use coor::wrap::channel::handoff::{self, Kind, Record, Writer};
use serde_json::{json, Value};

use super::common::run::coor_command;
use super::common::tied::Started;
use super::wait;

/// One `coor channel` process and the messages that it wrote.
struct Server {
    child: Started,
    _stdin: ChildStdin,
    out: Arc<Mutex<Vec<Value>>>,
    err: PathBuf,
}

impl Server {
    fn start(home: &Path, session: &str, name: &str) -> Server {
        let err = home.join(format!("{name}.err"));
        let mut child = coor_command(
            home,
            &[
                "channel",
                "--home",
                home.to_str().unwrap(),
                "--session",
                session,
            ],
        )
        .stdin(Stdio::piped())
        .stderr(std::fs::File::create(&err).unwrap())
        .spawn()
        .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let out = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&out);
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                into.lock()
                    .unwrap()
                    .push(serde_json::from_str(&line).unwrap());
            }
        });
        for message in [
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}),
        ] {
            writeln!(stdin, "{message}").unwrap();
        }
        let server = Server {
            child: child.into(),
            _stdin: stdin,
            out,
            err,
        };
        wait("the ping reply", || {
            server.out.lock().unwrap().iter().any(|m| m["id"] == 1)
        });
        server
    }

    fn events(&self) -> Vec<String> {
        let out = self.out.lock().unwrap();
        out.iter()
            .filter(|m| m["method"] == "notifications/claude/channel")
            .map(|m| m["params"]["content"].as_str().unwrap().to_string())
            .collect()
    }

    fn stderr(&self) -> String {
        std::fs::read_to_string(&self.err).unwrap_or_default()
    }
}

fn notice(text: &str) -> Record {
    Record {
        kind: Kind::Notice,
        content: text.into(),
        from_agent: None,
        seq: None,
        ts: None,
        sent: None,
        late: None,
    }
}

#[test]
fn two_servers_send_each_event_once_and_the_second_takes_over_after_a_kill() {
    let home = std::env::temp_dir().join(format!("coor-480-reader-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let session = "48001";
    let dir = handoff::folder(&home, session);
    let mut writer = Writer::create(&dir).unwrap();
    writer.append(&notice("one")).unwrap();
    let mut first = Server::start(&home, session, "first");
    wait("the first event", || first.events().len() == 1);
    let second = Server::start(&home, session, "second");
    wait("the wait line", || {
        second.stderr().contains("a different coor channel server")
    });
    writer.append(&notice("two")).unwrap();
    writer.append(&notice("three")).unwrap();
    wait("three events", || first.events().len() == 3);
    std::thread::sleep(Duration::from_millis(600));
    assert!(second.events().is_empty(), "{:?}", second.events());
    assert_eq!(second.stderr().lines().count(), 1, "{}", second.stderr());

    // A dead holder never blocks: the system releases its lock.
    first.child.kill().unwrap();
    first.child.wait().unwrap();
    writer.append(&notice("four")).unwrap();
    wait("the take-over", || second.events().len() == 1);
    writer.append(&notice("five")).unwrap();
    wait("five events", || second.events().len() == 2);
    std::thread::sleep(Duration::from_millis(300));
    let all: Vec<String> = first.events().into_iter().chain(second.events()).collect();
    assert_eq!(all, ["one", "two", "three", "four", "five"]);
    assert!(second.stderr().contains("sends the events now"));

    // coor wrap ends: the server ends with 0 and makes no folder again.
    drop(writer);
    std::fs::remove_dir_all(&dir).unwrap();
    let mut second = second;
    let start = std::time::Instant::now();
    let code = loop {
        if let Some(status) = second.child.try_wait().unwrap() {
            break status.code();
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the server did not end"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(!dir.exists(), "the server made the folder again");
    let stderr = second.stderr();
    assert_eq!(
        stderr
            .matches("hand-off folder of coor wrap is gone")
            .count(),
        1,
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(code, Some(0), "{stderr}");
}
