//! Pins the example settings files of examples/config (NeoTech/agent-swarm#458): each file loads with the real readers of config.toml and agent.env; TOML v1.0 syntax.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use coor::agent::env_file::{self, AgentEnv};
use coor::settings::{self, Overrides, CONFIG_FILE, ENV_HOME};

/// The placeholder broker of each example.
const WORKER_HOST: &str = "coor.example.workers.dev";
/// Each channel of an example is in this placeholder owner.
const CHANNEL_OWNER: &str = "example-org/";
/// The top-level keys and tables that this test checks with a real reader.
/// A new key of `ConfigFile` needs a check here before an example uses it.
const KNOWN_KEYS: [&str; 11] = [
    "worker_url",
    "channel",
    "channels",
    "agent_id",
    "groups",
    "wrap",
    "preflight",
    "host",
    "model",
    "watch",
    "remote_update",
];
/// The optional keys of agent.env that `coor agent run` reads (docs/agent.md).
const OPTIONAL_ENV_KEYS: [&str; 9] = [
    env_file::DAILY_MAX,
    env_file::MODEL,
    env_file::PREFLIGHT,
    env_file::AGY_ALLOW_CLAUDE_GPT,
    env_file::SESSION_BEAT_S,
    env_file::TOOL_ENV_FILE,
    env_file::FOCUS_FILE,
    env_file::WORK_CHECK,
    env_file::WORK_CHECK_MAX_H,
];

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("examples")
        .join("config")
}

/// A new, empty settings folder.
fn temp_home() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("coor-examples-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A line that sets a secret, outside a comment: a key with `token`,
/// `secret`, `password` or a `key` end, or a table of tokens.
fn secret_line(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = if line.starts_with('[') {
            line.trim_matches(|c| c == '[' || c == ']')
        } else {
            line.split('=').next().unwrap_or("")
        };
        let name = name.trim().trim_matches('"').to_ascii_lowercase();
        let secret = ["token", "secret", "password"]
            .iter()
            .any(|word| name.contains(word))
            || name.ends_with("key");
        if secret {
            return Some(line.to_string());
        }
    }
    None
}

/// Check one example settings file. The error names the reason.
fn check_config(text: &str) -> Result<(), String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| format!("not TOML: {e}"))?;
    if let Some(key) = table.keys().find(|k| !KNOWN_KEYS.contains(&k.as_str())) {
        return Err(format!("the test does not know the key '{key}'"));
    }
    let home = temp_home();
    std::fs::write(home.join(CONFIG_FILE), text).unwrap();
    let result = load_all(&home, &table);
    let _ = std::fs::remove_dir_all(&home);
    result
}

fn load_all(home: &Path, table: &toml::Table) -> Result<(), String> {
    let text = home.to_str().unwrap().to_string();
    let env = move |key: &str| (key == ENV_HOME).then(|| text.clone());
    let flags = Overrides::default();
    let loaded = settings::load(&flags, &env).map_err(|e| format!("settings: {e}"))?;
    if loaded.endpoint.host() != WORKER_HOST {
        return Err(format!("worker_url is not the placeholder {WORKER_HOST}"));
    }
    let monitors =
        settings::load_monitors(&flags, &[], &env).map_err(|e| format!("monitor channels: {e}"))?;
    let channels = std::iter::once(&loaded).chain(&monitors);
    if let Some(bad) = channels
        .map(|s| s.channel.as_str())
        .find(|c| !c.starts_with(CHANNEL_OWNER))
    {
        return Err(format!("channel {bad} is not a placeholder"));
    }
    if let Some(list) = table.get("channels").and_then(toml::Value::as_array) {
        if monitors.len() != list.len() {
            return Err("coor monitor does not use the channels list".into());
        }
    }
    #[cfg(feature = "wrap")]
    {
        let wrap = coor::wrap::config::load(home).map_err(|e| format!("wrap: {e}"))?;
        if table.contains_key("wrap") && loaded.agent_id.is_none() {
            return Err("coor wrap needs an agent_id".into());
        }
        // A profile is for a start: the deny policy must let that tool start (#521).
        // claude and codex have a rule format; codex would read its rule folder.
        for profile in &wrap.tools {
            if ["claude", "codex"].contains(&profile.name.as_str()) {
                continue;
            }
            let program = [profile.name.clone()];
            coor::wrap::deny::prepare(&wrap.deny, &profile.name, &program, home, &|_| None)
                .map_err(|e| format!("wrap: {} does not start: {e}", profile.name))?;
        }
    }
    coor::preflight::load_config(home).map_err(|e| format!("preflight: {e}"))?;
    coor::host::load_config(home).map_err(|e| format!("host: {e}"))?;
    let model = coor::model_check::load(home).map_err(|e| format!("model: {e}"))?;
    if table.contains_key("model") != model.is_some() {
        return Err("the [model] table was not read".into());
    }
    coor::watch::stall_minutes(home).map_err(|e| format!("watch: {e}"))?;
    coor::update_order::remote_update(home).map_err(|e| format!("remote_update: {e}"))?;
    Ok(())
}

/// Check one example agent.env with the reader of `coor agent run`.
fn check_agent_env(text: &str) -> Result<(), String> {
    let home = temp_home();
    let path = home.join("agent.env");
    std::fs::write(&path, text).unwrap();
    let read = AgentEnv::read(&path);
    let _ = std::fs::remove_dir_all(&home);
    let env = read.map_err(|e| e.to_string())?.ok_or("no file")?;
    for key in env.values.keys() {
        if !env_file::KEYS.contains(&key.as_str()) && !OPTIONAL_ENV_KEYS.contains(&key.as_str()) {
            return Err(format!("unknown key {key}"));
        }
    }
    if let Some(key) = env_file::KEYS.iter().find(|k| env.get(k).is_none()) {
        return Err(format!("no {key}: coor agent init writes each key"));
    }
    for (key, _) in env_file::LIMITS {
        if !env.get(key).is_some_and(env_file::valid_limit) {
            return Err(format!("{key} is not a whole number above 0"));
        }
    }
    let tool = env.get(env_file::TOOL).unwrap_or("");
    if !["claude", "codex", "grok", "agy"].contains(&tool) {
        return Err(format!("TOOL={tool} is not a known tool"));
    }
    if env
        .get(env_file::REPO)
        .is_none_or(|r| !r.starts_with(CHANNEL_OWNER))
    {
        return Err("REPO is not a placeholder".into());
    }
    Ok(())
}

/// An example of the credentials format has comments only: no value at all.
fn check_credentials_example(text: &str) -> Result<(), String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| format!("not TOML: {e}"))?;
    if !table.is_empty() {
        return Err("the credentials example must have comments only".into());
    }
    Ok(())
}

/// Check one file of the folder by its name. An unknown kind of file fails.
fn check_file(name: &str, text: &str) -> Result<(), String> {
    if coor::message::contains_token(text) {
        return Err("the file holds a token form".into());
    }
    if name == "README.md" {
        return Ok(());
    }
    if let Some(line) = secret_line(text) {
        return Err(format!("a line sets a secret: {line}"));
    }
    if name.ends_with(".toml") {
        check_config(text)
    } else if name.ends_with(".env") {
        check_agent_env(text)
    } else if name == "credentials.example" {
        check_credentials_example(text)
    } else {
        Err("the test does not know this kind of file: add a check".into())
    }
}

#[test]
fn each_example_file_loads_with_the_real_readers() {
    let readme = std::fs::read_to_string(folder().join("README.md")).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(folder())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert!(names.iter().filter(|n| n.ends_with(".toml")).count() >= 6);
    for name in &names {
        let text = std::fs::read_to_string(folder().join(name)).unwrap();
        if let Err(why) = check_file(name, &text) {
            panic!("examples/config/{name}: {why}");
        }
        if name != "README.md" {
            assert!(
                readme.contains(&format!("[`{name}`]({name})")),
                "examples/config/README.md does not list {name}"
            );
        }
    }
}

#[test]
fn a_broken_example_fails_the_check() {
    let good = "worker_url = \"https://coor.example.workers.dev\"\nchannel = \"example-org/example-repo\"\nagent_id = \"alice\"\n";
    assert_eq!(check_file("a.toml", good), Ok(()));
    let env = std::fs::read_to_string(folder().join("headless-agent.env")).unwrap();
    assert_eq!(check_file("a.env", &env), Ok(()));
    let cases = [
        (
            "a.toml",
            format!("{good}wrker_url = \"x\"\n"),
            "does not know the key",
        ),
        (
            "a.toml",
            format!("{good}[watch]\nstall_minutes = 2\n"),
            "watch:",
        ),
        (
            "a.toml",
            format!("{good}[host]\nlabel = \"Host.Name\"\n"),
            "host:",
        ),
        ("a.toml", format!("{good}[host]\nlabels = \"a\"\n"), "host:"),
        (
            "a.toml",
            format!("{good}[model]\nclass = \"hosted\"\nid = \"m\"\nendpoint = \"a:1\"\n"),
            "model:",
        ),
        (
            "a.toml",
            format!("{good}[preflight]\nmin_disk = 1\n"),
            "preflight:",
        ),
        (
            "a.toml",
            format!("{good}[preflight]\nremote_update = false\n"),
            "preflight:",
        ),
        (
            "a.toml",
            format!("{good}groups = [\"Bad Group\"]\n"),
            "settings:",
        ),
        ("a.toml", good.replace("alice", "all"), "settings:"),
        (
            "a.toml",
            good.replace("example-org", "real-org"),
            "not a placeholder",
        ),
        (
            "a.toml",
            good.replace("coor.example", "real.example"),
            "not the placeholder",
        ),
        (
            "a.toml",
            format!("{good}token = \"<token>\"\n"),
            "sets a secret",
        ),
        (
            "a.toml",
            format!("{good}[tokens]\n\"a/b\" = \"<token>\"\n"),
            "sets a secret",
        ),
        (
            "credentials.example",
            "token = \"<token>\"\n".into(),
            "sets a secret",
        ),
        (
            "credentials.example",
            "# only a comment\nx = 1\n".into(),
            "comments only",
        ),
        (
            "a.yaml",
            "# a new kind of file\n".into(),
            "does not know this kind",
        ),
        ("a.env", env.replace("SLEEP_S=60", "SLEEP_S=0"), "SLEEP_S"),
        ("a.env", format!("{env}EXTRA=1\n"), "unknown key"),
        ("a.env", format!("{env}API_TOKEN=x\n"), "sets a secret"),
    ];
    for (name, text, why) in cases {
        let err = check_file(name, &text).expect_err(&text);
        assert!(err.contains(why), "{name}: {err}");
    }
    #[cfg(feature = "wrap")]
    for wrap in [
        "[wrap]\nnuge = false\n",
        "[wrap]\ndirect_from = [\"all\"]\n",
        "[wrap.tool.x]\nprompt = \"a\"\nkeys = 1\n",
        "[wrap.tool.x]\nprompt = \"a\"\n",
    ] {
        let err = check_file("a.toml", &format!("{good}{wrap}")).unwrap_err();
        assert!(err.starts_with("wrap:"), "{wrap}: {err}");
    }
}
