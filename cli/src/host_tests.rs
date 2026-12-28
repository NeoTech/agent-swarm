//! Tests of the host snapshot of NeoTech/agent-swarm#364: the fixed schema, the privacy rule, the label and the usage source.

use super::*;
use crate::preflight::Level;
use crate::preflight_usage::Reading;

/// The fields of a snapshot. The broker refuses any other field (worker/src/host_snapshot.ts, KEYS).
const FIELDS: [&str; 14] = [
    "host",
    "measured_at",
    "load_1m",
    "cores",
    "memory_free_mb",
    "disk_free_mb",
    "builds",
    "build_limit",
    "runner",
    "usage",
    "windows",
    "capacity",
    "endpoint",
    "reply_to",
];

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-host-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn channel() -> Channel {
    Channel::parse("acme/widgets").unwrap()
}

fn inputs() -> Inputs {
    Inputs {
        label: "h-0a1b2c3d".into(),
        host: Host {
            disk_bytes: Some(42_000_000_000),
            load: Some(1.234),
            cpus: 8,
            memory_mb: Some(2048),
            swap_percent: Some(3.0),
        },
        processes: Some(Processes {
            builds: 2,
            runner: "idle",
        }),
        config: HostConfig {
            build_limit: Some(BuildLimit::Slots(3)),
            ..HostConfig::default()
        },
        usage: Some(UsageRecord {
            capacity: "full".into(),
            tool: Some("claude".into()),
            percent: Some(61.0),
            resets_at: Some("2026-12-07T03:00:00Z".into()),
            measured_at: "2026-12-06T20:00:00Z".into(),
            endpoint: None,
            windows: None,
        }),
        now: "2026-12-06T20:05:00.123Z".parse().unwrap(),
        reply_to: None,
    }
}

#[test]
fn the_snapshot_has_exactly_the_fixed_fields() {
    let value = snapshot(&inputs());
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    let mut fixed = FIELDS.to_vec();
    fixed.sort_unstable();
    assert_eq!(keys, fixed);
    let usage: Vec<&String> = value["usage"].as_object().unwrap().keys().collect();
    assert_eq!(usage.len(), 4);
    assert_eq!(value["host"], "h-0a1b2c3d");
    assert_eq!(value["measured_at"], "2026-12-06T20:05:00Z");
    assert_eq!(value["load_1m"], 1.23);
    assert_eq!(value["cores"], 8);
    assert_eq!(value["disk_free_mb"], 42_000);
    assert_eq!(value["builds"], 2);
    assert_eq!(value["build_limit"], 3);
    assert_eq!(value["runner"], "idle");
    assert_eq!(value["usage"]["tool"], "claude");
    assert_eq!(value["usage"]["percent"], 61.0);
    // Without `[host] capacity`, the last preflight result gives the level.
    assert_eq!(value["capacity"], "full");
    assert!(value["endpoint"].is_null() && value["reply_to"].is_null());
}

#[test]
fn every_string_value_is_a_label_a_fixed_word_or_a_time() {
    let value = snapshot(&inputs());
    let fixed = [
        "idle",
        "busy",
        "none",
        "full",
        "review-only",
        "one-build",
        "claude",
        "agy",
        "codex",
        "grok",
    ];
    let mut strings = Vec::new();
    for (key, item) in value.as_object().unwrap() {
        match item {
            Value::String(text) => strings.push((key.clone(), text.clone())),
            Value::Object(map) => {
                for (inner, item) in map {
                    if let Value::String(text) = item {
                        strings.push((format!("{key}.{inner}"), text.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    for (key, text) in strings {
        let time = text.parse::<Timestamp>().is_ok();
        assert!(
            time || fixed.contains(&text.as_str()) || (key == "host" && is_label(&text)),
            "{key} = {text}"
        );
    }
}

#[test]
fn no_host_name_path_user_or_token_leaves_the_host() {
    // A process table with user names, paths and a token in the arguments: only two counts leave.
    let table = "/Users/alice/.cargo/bin/cargo\n/home/alice/secret-build-box.example.com/rustc\n\
                 /opt/actions-runner/bin/Runner.Listener\nenv GH_TOKEN=ghp_XXXXXXXXXXXXXXXXXXXX\n\
                 \"tasklist.exe\",\"4\",\"Console\",\"1\",\"1 K\"\n";
    let mut planted = inputs();
    planted.processes = Some(parse_processes(table));
    let text = snapshot(&planted).to_string();
    for secret in [
        "alice",
        "/Users",
        "/home",
        "example.com",
        "secret-build-box",
        "ghp_",
        "GH_TOKEN",
        "Runner",
        "tasklist",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert_eq!(
        planted.processes,
        Some(Processes {
            builds: 2,
            runner: "idle"
        })
    );

    // A real measure on a home whose path names a host and holds a token file: none of it leaves.
    let home = scratch("privacy-build-box.example.com");
    std::fs::write(
        home.join("credentials"),
        "token = \"coor_secret_XXXXXXXX\"\n",
    )
    .unwrap();
    std::fs::write(home.join("config.toml"), "[host]\nlabel = \"lab-7\"\n").unwrap();
    let value = measure(&home, &channel(), "worker-one", Some(9)).unwrap();
    let measured = value.to_string();
    // The field names are fixed (the test above); a secret can only hide in a string value.
    // A CI user named `runner` matches the field name `runner`, not a value (review of CI).
    let mut texts = Vec::new();
    let mut stack = vec![&value];
    while let Some(item) = stack.pop() {
        match item {
            Value::String(text) => texts.push(text.as_str()),
            Value::Object(map) => stack.extend(map.values()),
            Value::Array(list) => stack.extend(list.iter()),
            _ => {}
        }
    }
    let values = texts.join("\n");
    let mut secrets = vec![
        home.display().to_string(),
        "example.com".into(),
        "coor_secret".into(),
        "worker-one".into(),
        "acme".into(),
    ];
    for name in ["USER", "USERNAME", "HOSTNAME", "COMPUTERNAME", "LOGNAME"] {
        if let Ok(value) = std::env::var(name) {
            if value.len() >= 3 {
                secrets.push(value);
            }
        }
    }
    if let Ok(out) = Command::new("hostname").output() {
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if name.len() >= 3 {
            secrets.push(name.split('.').next().unwrap_or(&name).to_string());
        }
    }
    for secret in &secrets {
        let fixed = ["idle", "busy", "none", "lab-7"].contains(&secret.as_str());
        assert!(
            fixed || !values.contains(secret.as_str()),
            "{secret} in {measured}"
        );
    }
    assert!(measured.contains("\"host\":\"lab-7\""));
    assert!(measured.contains("\"reply_to\":9"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_host_label_is_opaque() {
    for good in ["a", "h-0a1b2c3d", "lab-7", &"x".repeat(32)] {
        assert!(is_label(good), "{good}");
    }
    for bad in [
        "",
        "-a",
        "Build-Box",
        "box.example.com",
        "10.0.0.1",
        "a/b",
        "a b",
        "a_b",
        &"x".repeat(33),
    ] {
        assert!(!is_label(bad), "{bad}");
    }
}

#[test]
fn the_host_table_is_checked() {
    let home = scratch("config");
    assert_eq!(load_config(&home).unwrap(), HostConfig::default());
    assert!(reports(&home).unwrap());
    let write = |text: &str| std::fs::write(home.join("config.toml"), text).unwrap();
    write("[host]\nlabel = \"lab-7\"\nbuild_limit = 2\ncapacity = \"one-build\"\nreport = false\n");
    let config = load_config(&home).unwrap();
    assert_eq!(config.capacity.as_deref(), Some("one-build"));
    assert!(!reports(&home).unwrap());
    for bad in [
        "[host]\nlabel = \"Box.example.com\"\n",
        "[host]\nbuild_limit = 0\n",
        "[host]\nbuild_limit = -1\n",
        "[host]\nbuild_limit = \"none\"\n",
        "[host]\nbuild_limit = \"2\"\n",
        "[host]\nbuild_limit = true\n",
        "[host]\ncapacity = \"lots\"\n",
        "[host]\nnote = \"free text\"\n",
    ] {
        write(bad);
        assert!(
            matches!(load_config(&home), Err(CoorError::Config(_))),
            "{bad}"
        );
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// Issue #677: the setting goes to the broker as it is in config.toml, and a word shows without quotes.
#[test]
fn the_build_limit_is_a_number_off_or_load() {
    let home = scratch("build-limit");
    for (text, sent, shown) in [
        ("build_limit = 2\n", json!(2), "builds 2/2 "),
        ("build_limit = \"off\"\n", json!("off"), "builds 2/off "),
        ("build_limit = \"load\"\n", json!("load"), "builds 2/load "),
        ("", Value::Null, "builds 2/- "),
    ] {
        std::fs::write(home.join("config.toml"), format!("[host]\n{text}")).unwrap();
        let mut planted = inputs();
        planted.config = load_config(&home).unwrap();
        let value = snapshot(&planted);
        assert_eq!(value["build_limit"], sent, "{text}");
        assert!(summary(&value).contains(shown), "{}", summary(&value));
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn processes_count_builds_and_the_runner_state() {
    let ps = "launchd\n/usr/bin/cargo\nrustc\nrustc\n/opt/runner/Runner.Listener\nRunner.Worker\n";
    let of = |builds, runner| Processes { builds, runner };
    assert_eq!(parse_processes(ps), of(3, "busy"));
    let windows = "\"cargo.exe\",\"10\",\"Console\",\"1\",\"9 K\"\n\"Runner.Listener.exe\",\"11\",\"Services\",\"0\",\"9 K\"\n";
    assert_eq!(parse_processes(windows), of(1, "idle"));
    assert_eq!(parse_processes(""), of(0, "none"));
    // A name that only contains cargo is not a build.
    assert_eq!(parse_processes("cargo-watch\nmy-rustc-wrapper\n").builds, 0);
}

#[test]
fn the_usage_comes_from_the_own_tool_record_only() {
    let readings = vec![
        Reading {
            label: "session".into(),
            used: 40.0,
            reset: None,
        },
        Reading {
            label: "week".into(),
            used: 88.04,
            reset: Some("2026-12-08T00:00:00Z".parse().unwrap()),
        },
    ];
    let worst = worst_reading(&readings).unwrap();
    assert_eq!(worst.label, "week");
    let note = UsageNote {
        tool: Tool::Agy,
        used: Some(worst.used),
        reset: worst.reset,
        windows: Vec::new(),
    };
    let now: Timestamp = "2026-12-06T20:00:00Z".parse().unwrap();
    let record = usage_record(&Outcome::Ready(Level::ReviewOnly), Some(&note), now);
    assert_eq!(record.tool.as_deref(), Some("agy"));
    assert_eq!(record.percent, Some(88.0));
    assert_eq!(record.capacity, "review-only");
    assert_eq!(record.resets_at.as_deref(), Some("2026-12-08T00:00:00Z"));
    // A WAIT is capacity none; no usage note gives no usage.
    let wait = usage_record(&Outcome::wait("no build slot", Some(60)), None, now);
    assert_eq!(
        (wait.capacity.as_str(), wait.tool, wait.percent),
        ("none", None, None)
    );

    // Each agent has its own record: the snapshot of one agent never shows the usage of another.
    let home = scratch("usage");
    std::fs::write(home.join("config.toml"), "[host]\nlabel = \"lab-7\"\n").unwrap();
    write_usage(&usage_path(&home, &channel(), "worker-one"), &record).unwrap();
    let one = measure(&home, &channel(), "worker-one", None).unwrap();
    let two = measure(&home, &channel(), "worker-two", None).unwrap();
    assert_eq!(one["usage"]["tool"], "agy");
    assert_eq!(one["usage"]["percent"], 88.0);
    assert!(two["usage"].is_null(), "{two}");
    assert!(two["capacity"].is_null());
    // A damaged record (an unknown tool, a bad time, an unknown capacity) gives no usage and
    // no capacity, so the broker does not refuse the whole snapshot (review of #369).
    for bad in [
        UsageRecord {
            tool: Some("vim".into()),
            ..record.clone()
        },
        UsageRecord {
            resets_at: Some("soon".into()),
            ..record.clone()
        },
        UsageRecord {
            measured_at: "yesterday".into(),
            ..record.clone()
        },
    ] {
        let mut planted = inputs();
        planted.usage = Some(bad);
        assert!(snapshot(&planted)["usage"].is_null());
    }
    let mut planted = inputs();
    planted.usage = Some(UsageRecord {
        capacity: "lots".into(),
        ..record.clone()
    });
    assert!(snapshot(&planted)["capacity"].is_null());
    // A bad record is no usage, not an error.
    std::fs::write(
        usage_path(&home, &channel(), "worker-two"),
        "{\"capacity\":\"full\",\"extra\":1}",
    )
    .unwrap();
    assert!(measure(&home, &channel(), "worker-two", None).unwrap()["usage"].is_null());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_summary_has_only_numbers_and_fixed_words() {
    let mut view = snapshot(&inputs());
    view["flags"] = json!(["stale", "usage-near-limit"]);
    assert_eq!(
        summary(&view),
        "host h-0a1b2c3d load 1.23/8 mem 2048 MB disk 42000 MB builds 2/3 runner idle usage claude 61% capacity full [stale, usage-near-limit]"
    );
    // Issue #679: the free builds show when the host gave the number.
    view["flags"] = json!([]);
    view["free_builds"] = json!(0);
    assert!(summary(&view).ends_with(" capacity full free builds 0"));
    assert_eq!(
        summary(&json!({"host": "lab-7", "cores": 4})),
        "host lab-7 load -/4 mem - MB disk - MB builds -/- runner - usage - capacity -"
    );
}
