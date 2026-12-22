//! Tests of the options and the start of `coor wrap` (mod.rs, NeoTech/agent-swarm#446); command form from docs/wrap.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

#[test]
fn options_before_the_split_and_the_program_after_it() {
    let args = parse(&words(&[
        "--tool",
        "claude",
        "--home=/h",
        "--agent-id",
        "me-1",
        "--",
        "./run.sh",
        "--tool",
        "x",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(args.tool.as_deref(), Some("claude"));
    assert_eq!(args.overrides.home.as_deref(), Some("/h"));
    assert_eq!(args.overrides.agent_id.as_deref(), Some("me-1"));
    assert_eq!(args.program, ["./run.sh", "--tool", "x"]);
}

// Issue #463: the stream of the wrap names its tool profile and if it types nudges.
#[test]
fn the_client_kind_names_the_profile_and_the_nudges() {
    let on = config::WrapConfig::default();
    let claude = on.profile("claude");
    assert_eq!(
        client_kind(&on, claude.as_ref()).header(),
        "wrap; tool=claude; nudges=on"
    );
    // No profile: nothing is typed, so the nudges are off.
    assert_eq!(
        client_kind(&on, None).header(),
        "wrap; tool=none; nudges=off"
    );
    let off = config::WrapConfig {
        nudge: false,
        ..config::WrapConfig::default()
    };
    assert_eq!(
        client_kind(&off, claude.as_ref()).header(),
        "wrap; tool=claude; nudges=off"
    );
}

#[test]
fn help_and_bad_lines() {
    assert_eq!(parse(&words(&["--help"])).unwrap(), None);
    assert_eq!(parse(&words(&["-h", "--", "claude"])).unwrap(), None);
    for bad in [
        vec![],
        vec!["claude"],
        vec!["--"],
        vec!["--tool", "a", "--tool", "b", "--", "claude"],
        vec!["--tool=", "--", "claude"],
        vec!["--bogus", "--", "claude"],
        vec!["--help=yes", "--", "claude"],
        vec!["--tool"],
    ] {
        let err = parse(&words(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
}

#[test]
fn the_tool_name_is_the_file_name_of_the_program() {
    let args = |list: &[&str]| parse(&words(list)).unwrap().unwrap();
    assert_eq!(tool_name(&args(&["--", "claude"])), "claude");
    assert_eq!(tool_name(&args(&["--", "/usr/bin/claude", "-c"])), "claude");
    assert_eq!(tool_name(&args(&["--", "claude.exe"])), "claude");
    assert_eq!(
        tool_name(&args(&["--tool", "codex", "--", "run.sh"])),
        "codex"
    );
}

#[test]
fn the_child_gets_the_folder_the_log_and_only_the_given_flags() {
    let flags = Overrides {
        channel: Some("o/r".into()),
        ..Overrides::default()
    };
    let env = child_env(Path::new("/h"), Path::new("/h/wrap/monitor.log"), &flags);
    let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["COOR_HOME", "COOR_WRAP_LOG", "COOR_CHANNEL"]);
    assert_eq!(env[2].1, "o/r");
}

type Check = Box<dyn Fn(&dyn Fn(&str) -> Option<String>, &str) -> Result<(), CoorError>>;

/// The `--channel` case of repo_option_tests.rs (#251).
pub(crate) fn repo_option_case() -> (&'static str, Check) {
    let check = |_: &dyn Fn(&str) -> Option<String>, v: &str| {
        parse(&words(&["--channel", v, "--", "claude"])).map(|_| ())
    };
    ("wrap/options.rs", Box::new(check))
}

#[test]
fn the_start_line_tells_the_quiet_limit() {
    assert_eq!(
        quiet_rule(Some(Duration::from_secs(60))),
        "waits at most 60 s for a quiet tool"
    );
    assert_eq!(quiet_rule(None), "waits for a quiet tool with no limit");
    assert_eq!(
        quiet_rule(Some(Duration::ZERO)),
        "types a nudge like a direct message"
    );
}

// #480: in channel mode the start line names the channel delivery, the wait
// for the server and the fall-back, not typed delivery alone.
#[test]
fn the_start_line_tells_the_delivery() {
    let mut start = Start {
        log: "/h/wrap/monitor.log",
        typing: "tool profile claude",
        senders: 1,
        busy: "typed during a turn",
        quiet: "types a nudge like a direct message",
        channel: None,
    };
    assert_eq!(
        start_line(&start),
        "coor wrap: log /h/wrap/monitor.log · tool profile claude · 1 direct sender(s), \
         typed during a turn · types a nudge like a direct message"
    );
    start.channel = Some(Duration::from_secs(120));
    let line = start_line(&start);
    assert_eq!(
        line,
        "coor wrap: log /h/wrap/monitor.log · tool profile claude · 1 direct sender(s) · \
         channel delivery: the coor channel server sends each line as a channel event and \
         nothing is typed · coor waits 120 s for a ready server, then types the lines \
         (fall-back: typed during a turn · types a nudge like a direct message)"
    );
    assert!(!line.contains("sender(s), typed"), "{line}");
}

#[test]
fn the_end_lines_name_the_monitor_end_and_the_lines_left() {
    let outcome = pty::Outcome {
        code: 0,
        monitor_ended: Some("refused\nby the broker".into()),
        waiting: 2,
        no_enter: 1,
    };
    let lines = end_lines(&outcome, "/h/wrap/monitor.log");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(
        lines[0],
        "coor wrap: the monitor ended: refused by the broker"
    );
    assert!(lines[1].starts_with("coor wrap: 3 line(s)"), "{lines:?}");
    assert!(lines[1].contains("2 not typed, 1 typed with no Enter"));
    assert!(lines[1].ends_with("/h/wrap/monitor.log"));
    let clean = pty::Outcome {
        code: 0,
        monitor_ended: None,
        waiting: 0,
        no_enter: 0,
    };
    assert!(end_lines(&clean, "log").is_empty());
}

// #480: `--deliver` wins over `deliver` of `[wrap]`; `--channel` stays the
// settings option of the broker channel.
#[test]
fn the_deliver_flag() {
    let args = parse(&words(&["--deliver", "channel", "--", "claude"]))
        .unwrap()
        .unwrap();
    assert_eq!(args.deliver, Some(Deliver::Channel));
    let args = parse(&words(&["--deliver=type", "--", "claude"]))
        .unwrap()
        .unwrap();
    assert_eq!(args.deliver, Some(Deliver::Type));
    assert_eq!(
        parse(&words(&["--", "claude"])).unwrap().unwrap().deliver,
        None
    );
    for bad in [
        vec!["--deliver", "mcp", "--", "claude"],
        vec!["--deliver", "--", "claude"],
        vec!["--deliver=channel", "--deliver=type", "--", "claude"],
    ] {
        let err = parse(&words(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
    let channel = parse(&words(&["--channel", "o/r", "--", "claude"]))
        .unwrap()
        .unwrap();
    assert_eq!(channel.overrides.channel.as_deref(), Some("o/r"));
    assert_eq!(channel.deliver, None);
}
