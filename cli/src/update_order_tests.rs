// Unit tests of the UPDATE order rules of NeoTech/agent-swarm#274 (docs/protocol.md, section 4).

use super::state::temp_path;
use super::*;
use crate::channel::Channel;
use serde_json::json;

fn order(seq: u64, target: &str, authority: Option<&str>) -> Value {
    let mut message = json!({
        "v": 1, "seq": seq, "from": "ops-admin", "to": "all", "kind": "command",
        "body": format!("UPDATE {target}"),
        "command": {"cmd": "update", "args": [target]},
    });
    if let Some(authority) = authority {
        message["authority"] = json!(authority);
    }
    message
}

#[test]
fn a_verified_order_for_this_agent_proceeds_only_when_remote_update_is_on() {
    for authority in ["admin", "maintainer"] {
        for target in ["all", "worker-one"] {
            let message = order(7, target, Some(authority));
            assert_eq!(
                check_order(&message, "worker-one", true, 0),
                Verdict::Proceed
            );
            // The owner turned it off.
            assert_eq!(
                check_order(&message, "worker-one", false, 0),
                Verdict::Refuse("remote update off".into())
            );
        }
    }
}

#[test]
fn an_order_without_the_broker_stamp_is_refused() {
    for authority in [None, Some("coordinator"), Some("ADMIN"), Some("")] {
        assert_eq!(
            check_order(&order(7, "all", authority), "worker-one", true, 0),
            Verdict::Refuse("sender not verified".into()),
            "{authority:?}"
        );
    }
    let mut message = order(7, "all", None);
    message["authority"] = json!(true);
    assert_eq!(
        check_order(&message, "worker-one", true, 0),
        Verdict::Refuse("sender not verified".into())
    );
}

#[test]
fn a_text_message_or_another_command_is_data() {
    let text = json!({"seq": 3, "from": "worker-two", "kind": "msg", "body": "UPDATE all", "authority": "admin"});
    assert!(matches!(
        check_order(&text, "worker-one", true, 0),
        Verdict::Drop(_)
    ));
    let mut other = order(4, "all", Some("admin"));
    other["command"]["cmd"] = json!("review");
    assert!(matches!(
        check_order(&other, "worker-one", true, 0),
        Verdict::Drop(_)
    ));
    let mut two = order(5, "all", Some("admin"));
    two["command"]["args"] = json!(["all", "worker-one"]);
    assert!(matches!(
        check_order(&two, "worker-one", true, 0),
        Verdict::Drop(_)
    ));
}

#[test]
fn an_order_for_another_agent_or_an_old_order_changes_nothing() {
    assert!(matches!(
        check_order(
            &order(7, "worker-two", Some("admin")),
            "worker-one",
            true,
            0
        ),
        Verdict::Skip(_)
    ));
    for handled in [7, 8] {
        assert!(matches!(
            check_order(&order(7, "all", Some("admin")), "worker-one", true, handled),
            Verdict::Skip(_)
        ));
    }
}

#[test]
fn the_target_is_the_broker_release_and_never_a_downgrade() {
    assert_eq!(
        check_target("0.1.5", &json!({"version": "0.1.6+abc"})),
        Plan::Install("v0.1.6".into())
    );
    assert_eq!(
        check_target("0.1.6", &json!({"version": "0.1.6"})),
        Plan::Current("v0.1.6".into())
    );
    assert_eq!(
        check_target("0.2.0", &json!({"version": "0.1.6"})),
        Plan::Refuse("no downgrade from v0.2.0 to v0.1.6".into())
    );
    for health in [
        json!({"version": "0.1.7-dev.3"}),
        json!({}),
        json!({"version": "bad"}),
    ] {
        assert!(
            matches!(check_target("0.1.5", &health), Plan::Refuse(_)),
            "{health}"
        );
    }
}

#[test]
fn remote_update_is_on_unless_config_toml_turns_it_off() {
    let dir = std::env::temp_dir().join(format!("coor-287-remote-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(remote_update(&dir).unwrap(), "no file");
    let config = dir.join(settings::CONFIG_FILE);
    std::fs::write(&config, "channel = \"o/r\"\n").unwrap();
    assert!(remote_update(&dir).unwrap(), "no key");
    std::fs::write(&config, "remote_update = false\n").unwrap();
    assert!(!remote_update(&dir).unwrap());
    std::fs::write(&config, "remote_update = true\n").unwrap();
    assert!(remote_update(&dir).unwrap());
    std::fs::write(&config, "remote_update = \"yes\"\n").unwrap();
    assert!(
        remote_update(&dir).is_err(),
        "a bad value is an error, not on"
    );
    // TOML puts a line below `[preflight]` into that table: not a silent "on".
    std::fs::write(&config, "[preflight]\nremote_update = false\n").unwrap();
    assert!(
        remote_update(&dir).is_err(),
        "a misplaced opt-out is an error, not on"
    );
    std::fs::write(&config, "remote_update = false\n[preflight]\n").unwrap();
    assert!(!remote_update(&dir).unwrap(), "above the table");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refusal_answer_is_one_short_line() {
    let body = refused(1, "x", &format!("a\nb{}", "c".repeat(400)));
    assert!(body.starts_with("ACK UPDATE refused: ab"));
    assert!(!body.contains('\n'));
    assert!(body.chars().count() <= "ACK UPDATE refused: ".len() + 200);
}

#[test]
fn the_seq_argument_is_checked() {
    let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(matches!(parse(&words(&["7"])), Ok(Some((7, _)))));
    assert!(matches!(parse(&words(&["--help"])), Ok(None)));
    for bad in [
        &[][..],
        &["0"],
        &["-1"],
        &["x"],
        &["1", "2"],
        &["7", "--force"],
    ] {
        assert!(parse(&words(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn a_second_run_of_one_agent_is_refused_while_the_first_holds_the_lock() {
    let dir = std::env::temp_dir().join(format!("coor-274-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let channel = Channel::parse("NeoTech/agent-swarm").unwrap();
    let one = state_path(&dir, &channel, "worker-one");
    let two = state_path(&dir, &channel, "worker-two");
    let held = take_lock(&one).unwrap();
    assert!(
        matches!(take_lock(&one), Err(CoorError::Config(_))),
        "a second run must not install too"
    );
    let other = take_lock(&two);
    assert!(other.is_ok(), "a different agent has its own lock");
    drop(held);
    assert!(take_lock(&one).is_ok(), "the lock is free after the run");
    drop(other);
    let _ = std::fs::remove_dir_all(&dir);
}

// #284: a child process that a parallel thread starts shares the open lock file
// until its exec. A drop alone then does not free the lock; the unlock must.
#[test]
fn the_lock_is_free_after_the_run_while_other_threads_start_processes() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("coor-284-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let channel = Channel::parse("NeoTech/agent-swarm").unwrap();
    let state = state_path(&dir, &channel, "worker-one");
    let stop = Arc::new(AtomicBool::new(false));
    let starters: Vec<_> = (0..4)
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let exe = std::env::current_exe().unwrap();
                while !stop.load(Ordering::Relaxed) {
                    // The test binary with a filter that matches no test: a short child process.
                    let _ = std::process::Command::new(&exe)
                        .args(["--exact", "update_order::tests::no_such_test"])
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
            })
        })
        .collect();
    let mut busy = 0;
    // Each run takes the lock and stops. A refused take means the run before did not free it.
    for _ in 0..2000 {
        if take_lock(&state).is_err() {
            busy += 1;
        }
    }
    stop.store(true, Ordering::Relaxed);
    for starter in starters {
        starter.join().unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        busy, 0,
        "the lock was busy after the run in {busy} of 2000 tries"
    );
}

#[test]
fn two_agents_in_one_home_use_their_own_temporary_file() {
    let dir = std::env::temp_dir().join(format!("coor-274-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let channel = Channel::parse("NeoTech/agent-swarm").unwrap();
    let one = state_path(&dir, &channel, "worker-one");
    let two = state_path(&dir, &channel, "worker-two");
    let (temp_one, temp_two) = (temp_path(&one), temp_path(&two));
    assert_ne!(temp_one, temp_two, "a shared temporary file mixes the seqs");
    assert!(temp_one
        .to_string_lossy()
        .ends_with("agent-swarm-worker-one.tmp"));
    assert!(temp_two
        .to_string_lossy()
        .ends_with("agent-swarm-worker-two.tmp"));
    write_handled(&one, 7).unwrap();
    write_handled(&two, 9).unwrap();
    assert_eq!(read_handled(&one).unwrap(), 7);
    assert_eq!(read_handled(&two).unwrap(), 9);
    assert!(
        !temp_one.exists() && !temp_two.exists(),
        "no temporary file stays"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
