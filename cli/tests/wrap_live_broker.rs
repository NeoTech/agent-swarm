//! The mock broker of tests/common as a long-running process for scripts/wrap-live-test.sh (#482): settings folders and a folder of command files, as docs/wrap-test.md describes.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::{write_credentials, Broker, CHANNEL};
use serde_json::json;

/// One line of a command file in `<dir>/control`. The fields are separated
/// by a tab, so that a body can hold spaces.
#[derive(Debug, PartialEq)]
enum Command {
    /// `push<TAB>from<TAB>to<TAB>age in seconds<TAB>body`: store one text
    /// message with a broker time `age` seconds before now.
    Push {
        from: String,
        to: String,
        age: i64,
        body: String,
    },
    /// `revoke<TAB>agent`: refuse the token of the agent from now on and drop
    /// each open stream, so that the monitor of the agent connects again and
    /// gets 401.
    Revoke { agent: String },
    /// `stop`: end the broker.
    Stop,
}

fn parse(line: &str) -> Result<Command, String> {
    let line = line.trim_end_matches(['\n', '\r']);
    let mut fields = line.splitn(5, '\t');
    match fields.next().unwrap_or("") {
        "push" => {
            let (from, to, age, body) =
                (fields.next(), fields.next(), fields.next(), fields.next());
            let (Some(from), Some(to), Some(age), Some(body)) = (from, to, age, body) else {
                return Err("push needs from, to, age and body".into());
            };
            let age: i64 = age
                .parse()
                .ok()
                .filter(|a| *a >= 0)
                .ok_or_else(|| format!("push: age is not a whole number of seconds: {age}"))?;
            if from.is_empty() || to.is_empty() || body.is_empty() {
                return Err("push: from, to and body must not be empty".into());
            }
            Ok(Command::Push {
                from: from.into(),
                to: to.into(),
                age,
                body: body.into(),
            })
        }
        "revoke" => match (fields.next(), fields.next()) {
            (Some(agent), None) if !agent.is_empty() => Ok(Command::Revoke {
                agent: agent.into(),
            }),
            _ => Err("revoke needs one agent id".into()),
        },
        "stop" if fields.next().is_none() => Ok(Command::Stop),
        other => Err(format!("unknown command: {other}")),
    }
}

/// Write a file in one step: a reader never sees a part of it.
fn publish(path: &Path, text: &str) {
    let part = path.with_extension("part");
    std::fs::write(&part, text).unwrap();
    std::fs::rename(&part, path).unwrap();
}

/// A settings folder `<dir>/homes/<agent>` with its own token. The script
/// appends the `[wrap]` table to its `config.toml`.
fn agent_home(broker: &Broker, dir: &Path, agent: &str) {
    let token = format!("{}-{agent}", broker.token());
    broker
        .state
        .agents
        .lock()
        .unwrap()
        .insert(token.clone(), agent.to_string());
    let home = dir.join("homes").join(agent);
    std::fs::create_dir_all(&home).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(
        home.join("config.toml"),
        format!(
            "worker_url = \"{}\"\nchannel = \"{CHANNEL}\"\nagent_id = \"{agent}\"\ngroups = [\"worker\"]\n",
            broker.url()
        ),
    )
    .unwrap();
    write_credentials(&home, &format!("token = \"{token}\"\n"), 0o600);
}

/// Do one command. The answer goes into the `.done` file.
fn apply(broker: &Broker, command: &Command) -> String {
    match command {
        Command::Push {
            from,
            to,
            age,
            body,
        } => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64;
            let seq = broker.push_raw(json!({
                "v": 1, "channel": CHANNEL, "from": from, "to": to, "kind": "msg",
                "body": body, "ts": coor::merge_audit::format_time(now - age),
            }));
            format!("seq {seq}")
        }
        Command::Revoke { agent } => {
            broker
                .state
                .agents
                .lock()
                .unwrap()
                .retain(|_, id| id != agent);
            broker.drop_streams();
            "revoked".into()
        }
        Command::Stop => "stopped".into(),
    }
}

/// The command files of `<dir>/control` in the order of their names.
fn command_files(control: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(control) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cmd"))
        .collect();
    files.sort();
    files
}

#[test]
#[ignore = "a long-running broker for scripts/wrap-live-test.sh: needs COOR_WRAP_LIVE_DIR and COOR_WRAP_LIVE_AGENTS"]
fn wrap_live_broker() {
    let dir = PathBuf::from(std::env::var("COOR_WRAP_LIVE_DIR").expect("COOR_WRAP_LIVE_DIR"));
    let agents = std::env::var("COOR_WRAP_LIVE_AGENTS").expect("COOR_WRAP_LIVE_AGENTS");
    let limit = std::env::var("COOR_WRAP_LIVE_MAX_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3 * 3600);
    let broker = Broker::start();
    broker.state.live_ts.store(true, Ordering::SeqCst);
    for agent in agents.split(',').filter(|a| !a.is_empty()) {
        agent_home(&broker, &dir, agent);
    }
    let control = dir.join("control");
    std::fs::create_dir_all(&control).unwrap();
    publish(&dir.join("ready"), &format!("{}\n", broker.url()));
    let start = Instant::now();
    // The script removes its folder at the end: then the broker ends too,
    // also when the script could not send `stop`.
    while control.is_dir() && start.elapsed() < Duration::from_secs(limit) {
        for file in command_files(&control) {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let (answer, stop) = match parse(&text) {
                Ok(command) => (apply(&broker, &command), command == Command::Stop),
                Err(error) => (format!("error: {error}"), false),
            };
            publish(&file.with_extension("done"), &format!("{answer}\n"));
            let _ = std::fs::remove_file(&file);
            if stop {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn parse_reads_each_command() {
    assert_eq!(
        parse("push\tgh-1.boss\tgh-1.wrap-type\t0\tDIRECT say a b\tc\n"),
        Ok(Command::Push {
            from: "gh-1.boss".into(),
            to: "gh-1.wrap-type".into(),
            age: 0,
            body: "DIRECT say a b\tc".into(),
        })
    );
    assert_eq!(
        parse("revoke\tgh-1.wrap-type\n"),
        Ok(Command::Revoke {
            agent: "gh-1.wrap-type".into()
        })
    );
    assert_eq!(parse("stop\n"), Ok(Command::Stop));
}

/// The text of a shell function `name() ...` of the script: one line, or the
/// lines up to the first line `}`.
#[cfg(unix)]
fn shell_function(script: &str, name: &str) -> String {
    let start = script
        .find(&format!("\n{name}() "))
        .unwrap_or_else(|| panic!("no {name}() in the script"))
        + 1;
    let rest = &script[start..];
    let first = rest.lines().next().unwrap();
    if first.trim_end().ends_with('}') {
        return format!("{first}\n");
    }
    let end = rest.find("\n}\n").expect("end of the function") + 3;
    rest[..end].to_string()
}

/// The `push` helper of scripts/wrap-live-test.sh writes a command file that
/// `parse` reads as the push that it asked for (#489 review: the helper wrote
/// `pushgh-1.boss`, an unknown command).
#[cfg(unix)]
#[test]
fn the_push_helper_of_the_script_writes_a_valid_command() {
    let script_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/wrap-live-test.sh");
    let script = std::fs::read_to_string(&script_path).unwrap();
    let dir = std::env::temp_dir().join(format!("coor-test-{}", common::unique()));
    std::fs::create_dir_all(dir.join("control")).unwrap();
    // The broker answers before the helper waits: the helper reads the answer.
    std::fs::write(dir.join("control/00001.done"), "seq 1\n").unwrap();
    let program = format!(
        "set -u\nBROKER_DIR=\"$1\"\nSEQ=0\nWHY=\"\"\nwait_for() {{ shift; \"$@\"; }}\n{}{}push gh-1.boss gh-1.wrap-type 'DIRECT say a b' 1200\n",
        shell_function(&script, "broker_cmd"),
        shell_function(&script, "push"),
    );
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(&program)
        .arg("push-test")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line = std::fs::read_to_string(dir.join("control/00001.cmd")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        parse(&line),
        Ok(Command::Push {
            from: "gh-1.boss".into(),
            to: "gh-1.wrap-type".into(),
            age: 1200,
            body: "DIRECT say a b".into(),
        })
    );
}

#[test]
fn parse_refuses_bad_lines() {
    for line in [
        "",
        "send\ta\tb\t0\tx",
        "push\ta\tb\t0",
        "push\ta\tb\t-5\tx",
        "push\ta\tb\tsoon\tx",
        "push\t\tb\t0\tx",
        "push\ta\tb\t0\t",
        "revoke",
        "revoke\t",
        "revoke\ta\tb",
        "stop\tnow",
    ] {
        assert!(parse(line).is_err(), "{line:?} must be refused");
    }
}

#[test]
fn a_push_has_the_broker_time_of_its_age() {
    let broker = Broker::start();
    let old = Command::Push {
        from: "gh-1.boss".into(),
        to: "gh-1.wrap-type".into(),
        age: 20 * 60,
        body: "DIRECT old".into(),
    };
    assert_eq!(apply(&broker, &old), "seq 1");
    let stored = broker.state.log.lock().unwrap()[0].clone();
    let ts: jiff::Timestamp = stored["ts"].as_str().unwrap().parse().unwrap();
    let age = jiff::Timestamp::now().as_second() - ts.as_second();
    assert!((20 * 60..20 * 60 + 5).contains(&age), "age {age}");
    assert_eq!(stored["from"], "gh-1.boss");
    assert_eq!(stored["kind"], "msg");
}

#[test]
fn revoke_refuses_the_token_of_one_agent() {
    let broker = Broker::start();
    let dir = std::env::temp_dir().join(format!("coor-test-{}", common::unique()));
    std::fs::create_dir(&dir).unwrap();
    agent_home(&broker, &dir, "gh-1.wrap-type");
    agent_home(&broker, &dir, "gh-1.wrap-hold");
    let revoke = Command::Revoke {
        agent: "gh-1.wrap-type".into(),
    };
    assert_eq!(apply(&broker, &revoke), "revoked");
    let agents = broker.state.agents.lock().unwrap().clone();
    assert_eq!(agents.values().collect::<Vec<_>>(), ["gh-1.wrap-hold"]);
    assert_eq!(broker.state.generation.load(Ordering::SeqCst), 1);
    let config = std::fs::read_to_string(dir.join("homes/gh-1.wrap-type/config.toml")).unwrap();
    assert!(config.contains("agent_id = \"gh-1.wrap-type\""), "{config}");
    std::fs::remove_dir_all(&dir).unwrap();
}
