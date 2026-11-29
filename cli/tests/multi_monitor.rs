//! Multi-channel CLI tests with a local WebSocket broker, from issue #42 and docs/protocol.md section 5.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;

use common::run::{coor, coor_command, write_credentials};
use common::{wait_for, Broker, CHANNEL};
use serde_json::Value;

const OTHER: &str = "example/other";
const FIRST_CURSOR: &str = "cursor-neotech.camcraft";
const OTHER_CURSOR: &str = "cursor-example.other";

fn at(home: &Path, cursor: &str, seq: &str) -> bool {
    fs::read_to_string(home.join(cursor)).is_ok_and(|text| text.trim() == seq)
}

#[test]
fn one_process_replays_each_channel_from_its_own_cursor() {
    let first = Broker::start();
    let other = first.add_channel(OTHER);
    let home = first.home("agent");
    write_credentials(
        &home,
        &format!(
            "[tokens]\n\"{CHANNEL}\" = \"{}\"\n\"EXAMPLE/OTHER\" = \"{}\"\n",
            first.token(),
            other.token()
        ),
        0o600,
    );
    let mut child = coor_command(
        &home,
        &[
            "monitor",
            "--channel",
            CHANNEL,
            "--channel",
            OTHER,
            "--from",
            "0",
        ],
    )
    .spawn()
    .unwrap();

    let result = std::panic::catch_unwind(|| {
        wait_for("both subscriptions", || {
            first.subscribes() == [0] && other.subscribes() == [0]
        });
        first.push("sender", "all", "first");
        other.push("sender", "all", "other");
        other.push("sender", "all", "other again");
        wait_for("separate cursors", || {
            at(&home, FIRST_CURSOR, "1") && at(&home, OTHER_CURSOR, "2")
        });
        first.drop_streams();
        wait_for("first stream reset", || first.subscribes() == [0, 1]);
        first.push("sender", "all", "first again");
        other.push("sender", "all", "other still connected");
        wait_for("both cursors advance", || {
            at(&home, FIRST_CURSOR, "2") && at(&home, OTHER_CURSOR, "3")
        });
        assert_eq!(other.subscribes(), [0]);
    });
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let _ = fs::remove_dir_all(&home);
    if let Err(failure) = result {
        std::panic::resume_unwind(failure);
    }
    let mut lines: Vec<_> = stdout
        .lines()
        .map(|line| {
            let value: Value = serde_json::from_str(line).unwrap();
            (
                value["channel"].as_str().unwrap().to_owned(),
                value["seq"].as_u64().unwrap(),
            )
        })
        .collect();
    lines.sort();
    assert_eq!(
        lines,
        [
            (CHANNEL.into(), 1),
            (CHANNEL.into(), 2),
            (OTHER.into(), 1),
            (OTHER.into(), 2),
            (OTHER.into(), 3)
        ]
    );
}

#[test]
fn config_monitors_both_channels_and_once_prints_only_one_line() {
    let first = Broker::start();
    let other = first.add_channel(OTHER);
    let home = first.home("agent");
    fs::write(
        home.join("config.toml"),
        format!(
            "worker_url = \"{}\"\nchannels = [\"{CHANNEL}\", \"{OTHER}\"]\n",
            first.url()
        ),
    )
    .unwrap();
    write_credentials(
        &home,
        &format!(
            "token = \"{}\"\n[tokens]\n\"{OTHER}\" = \"{}\"\n",
            first.token(),
            other.token()
        ),
        0o600,
    );
    let refused = coor(&home, &["send", "needs a channel"]);
    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("no channel"));
    let refused = coor(
        &home,
        &["lease", "list", "--channel", CHANNEL, "--channel", OTHER],
    );
    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("takes one --channel"));
    first.push("sender", "all", "first");
    other.push("sender", "all", "other");
    let run = coor(&home, &["monitor", "--once", "--from", "0"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.seqs(), [1]);
    let first_saved = at(&home, FIRST_CURSOR, "1");
    let other_saved = at(&home, OTHER_CURSOR, "1");
    assert_ne!(
        first_saved, other_saved,
        "only the printed line can advance"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_refused_channel_does_not_stop_a_healthy_channel() {
    let first = Broker::start();
    let other = first.add_channel(OTHER);
    let home = first.home("agent");
    // The legacy token is not accepted by the other channel.
    let diag = home.join("diag");
    let child = coor_command(
        &home,
        &[
            "monitor",
            "--channel",
            CHANNEL,
            "--channel",
            OTHER,
            "--once",
            "--from",
            "0",
        ],
    )
    .stderr(fs::File::create(&diag).unwrap())
    .spawn()
    .unwrap();
    wait_for("healthy subscription", || first.subscribes() == [0]);
    wait_for("other channel refusal", || {
        fs::read_to_string(&diag)
            .is_ok_and(|text| text.contains("[example/other]") && text.contains("HTTP 401"))
    });
    assert!(other.subscribes().is_empty());
    first.push("sender", "all", "healthy");
    let run = common::run::finish(child);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.seqs(), [1]);
    let _ = fs::remove_dir_all(&home);
}
