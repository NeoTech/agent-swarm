// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use super::*;
use crate::agent::soak_args::parse_soak;

const NOW: i64 = 1_800_000_000;
const H: i64 = 3600;
const FROM: i64 = NOW - 24 * H;

/// loop.log text from (time, text) pairs.
fn log(lines: &[(i64, &str)]) -> String {
    lines
        .iter()
        .map(|(at, text)| format!("{} {text}\n", time(*at)))
        .collect()
}

fn session(at: i64, tool: &str, result: &str) -> String {
    let stamp = jiff::Timestamp::from_second(at)
        .unwrap()
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string();
    format!("{stamp}\t{tool}\t-\t0\t60\t{result}\n")
}

fn check(lines: &[(i64, &str)], sessions: &str, stop_file: bool) -> Soak {
    judge(
        &parse_log(&log(lines)),
        &parse_sessions(sessions),
        stop_file,
        FROM,
        NOW,
    )
}

/// A start before the window, then the `alive` lines of a loop that runs.
fn started_before() -> Vec<(i64, &'static str)> {
    let mut lines = vec![(FROM - H, "start: agent bot (bot) tool codex pid 7")];
    lines.extend(
        (FROM..=NOW)
            .step_by(BEAT_S as usize)
            .map(|at| (at, "alive")),
    );
    lines
}

#[test]
fn a_loop_that_stopped_with_no_end_line_fails() {
    // Review of #402: SIGKILL in hour 1, and no restart (systemd start
    // limit). No end line; only the silence shows it.
    let mut lines = vec![(FROM - H, "start: agent bot (bot) tool codex pid 7")];
    lines.push((FROM + H, "session start x: codex"));
    let soak = check(&lines, &session(FROM + H, "codex", "RESULT: DONE"), false);
    assert_eq!(soak.problems.len(), 1, "{:?}", soak.problems);
    assert!(
        soak.problems[0].contains("no loop.log record for 23h 00m")
            && soak.problems[0].contains("the loop was not running"),
        "{:?}",
        soak.problems
    );
    assert_eq!(soak.silence_from, FROM + H);
    let text = report("bot", 24, &soak);
    assert!(!text.contains("PASS"), "{text}");
    // A gap of three beats passes; one second more fails.
    let gap = |len: i64| {
        let mut lines = started_before();
        lines.retain(|(at, _)| !(FROM + H < *at && *at < FROM + H + len));
        check(&lines, &session(FROM + H, "codex", ""), false).problems
    };
    assert_eq!(gap(MAX_SILENCE_S), Vec::<String>::new());
    assert!(gap(MAX_SILENCE_S + BEAT_S).len() == 1);
}

#[test]
fn each_loop_line_gets_its_kind_and_other_lines_are_skipped() {
    let text = log(&[
        (30, "end: SIGTERM"),
        (10, "start: agent bot (gh-1.bot) tool claude pid 1"),
        (20, "pause: the STOP file /a/STOP"),
        (21, "pause ended: rounds start again"),
        (40, "end: the monitor ended"),
        (41, "end: exit 6: cannot reach the broker: x"),
        (42, "end: exit two: y"),
        (50, "end"),
        (60, "self-stop: 5 fast failures"),
        (70, "ended after 4 h: HOLD all (x)"),
        (80, "session end 1: exit 0, 5 s, 0 resumes, RESULT: DONE"),
    ]) + "not a record\n\n";
    let kinds: Vec<(i64, Kind)> = parse_log(&text)
        .into_iter()
        .map(|l| (l.at, l.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (10, Kind::Start),
            (20, Kind::Pause("the STOP file /a/STOP".into())),
            (21, Kind::PauseEnded),
            (30, Kind::Stop("SIGTERM".into())),
            (40, Kind::Failed(None, "the monitor ended".into())),
            (
                41,
                Kind::Failed(Some(6), "cannot reach the broker: x".into())
            ),
            (42, Kind::Failed(None, "exit two: y".into())),
            (50, Kind::Stop("end (--rounds or no service)".into())),
            (60, Kind::SelfStop("5 fast failures".into())),
            (70, Kind::Other),
            (80, Kind::Other),
        ]
    );
}

#[test]
fn session_lines_give_the_time_tool_and_done() {
    let text = session(NOW, "codex", "RESULT: DONE pr 4")
        + &session(NOW + 1, "claude", "RESULT: IDLE")
        + "bad stamp\tcodex\n"
        + &session(NOW + 2, "claude", "");
    let sessions = parse_sessions(&text);
    assert_eq!(sessions.len(), 3);
    assert_eq!(
        sessions[0],
        Session {
            at: NOW,
            tool: "codex".into(),
            done: true
        }
    );
    assert!(!sessions[1].done);
    assert_eq!(sessions[2].at, NOW + 2);
}

#[test]
fn a_loop_that_ran_the_whole_window_passes() {
    let mut lines = started_before();
    lines.push((FROM + H, "session start x: codex"));
    lines.push((NOW - H, "preflight WAIT usage: next try in 600 s"));
    let sessions = session(FROM - 10, "codex", "RESULT: DONE")
        + &session(FROM + H, "codex", "RESULT: DONE")
        + &session(NOW - 2 * H, "codex", "RESULT: IDLE");
    let soak = check(&lines, &sessions, false);
    assert_eq!(soak.problems, Vec::<String>::new());
    assert_eq!(
        (soak.sessions, soak.done),
        (2, 1),
        "the session before the window does not count"
    );
    assert_eq!(soak.tools.iter().collect::<Vec<_>>(), vec!["codex"]);
    assert_eq!(soak.silence, BEAT_S);
    let text = report("bot", 24, &soak);
    assert!(
        text.ends_with("PASS: agent bot ran 24 h with no manual step\n"),
        "{text}"
    );
    assert!(
        text.contains("sessions in the window: 2 (tool codex), 1 with RESULT: DONE"),
        "{text}"
    );
    assert!(
        text.contains("longest silence in the window 0h 10m"),
        "{text}"
    );
}

#[test]
fn a_restart_by_the_service_after_an_error_or_a_crash_passes() {
    let mut lines = started_before();
    lines.push((FROM + H, "end: exit 6: cannot reach the broker"));
    lines.push((FROM + H + 30, "start: agent bot (bot) tool codex pid 8"));
    // A crash (SIGKILL, OOM): no end line, then a new start.
    lines.push((FROM + 2 * H, "start: agent bot (bot) tool codex pid 9"));
    let soak = check(&lines, &session(FROM + 3 * H, "codex", ""), false);
    assert_eq!(soak.problems, Vec::<String>::new());
    assert_eq!((soak.starts, soak.restarts), (2, 2));
}

/// The end line that `coor agent run` writes on an error, then a start.
fn error_then_start(err: &CoorError) -> Soak {
    let end = error_end(err);
    let mut lines = started_before();
    lines.push((FROM + H, end.as_str()));
    lines.push((FROM + H + 30, "start: agent bot (bot) tool codex pid 8"));
    check(&lines, &session(FROM + 3 * H, "codex", ""), false)
}

#[test]
fn an_exit_2_end_fails_because_systemd_does_not_restart_it() {
    // review of this PR: the Config error "the monitor of the agent ended"
    // exits 2, systemd keeps it down (RestartPreventExitStatus=2), and a
    // start after it can be a person.
    let soak = error_then_start(&CoorError::Config(
        "the monitor of the agent ended: closed".into(),
    ));
    assert_eq!(soak.problems.len(), 1, "{:?}", soak.problems);
    assert!(
        soak.problems[0].contains(
            "the loop ended with exit 2 (the monitor of the agent ended: closed): systemd does not restart it"
        ),
        "{:?}",
        soak.problems
    );
    // A restartable error passes through the same writer and parser.
    let soak = error_then_start(&CoorError::BrokerUnreachable("down".into()));
    assert_eq!(soak.problems, Vec::<String>::new());
    assert_eq!(soak.restarts, 1);
    // A line of an older coor has no code: fail closed.
    let mut lines = started_before();
    lines.push((FROM + H, "end: the monitor ended"));
    lines.push((FROM + H + 30, "start: agent bot"));
    let soak = check(&lines, &session(FROM + 3 * H, "codex", ""), false);
    assert!(
        soak.problems[0].contains("no exit code (an older coor)"),
        "{:?}",
        soak.problems
    );
}

/// loop.log lines, the STOP file, and a text of the expected problem.
type Case = (Vec<(i64, &'static str)>, bool, &'static str);

#[test]
fn each_manual_step_or_gap_fails_with_its_reason() {
    let one = session(FROM + 5 * H, "codex", "RESULT: DONE");
    let cases: Vec<Case> = vec![
        (vec![], false, "loop.log has no record"),
        (
            vec![(FROM + 1, "start: agent bot")],
            false,
            "after the start of the window",
        ),
        (
            vec![(FROM - H, "start: agent bot"), (FROM - 1, "end: SIGTERM")],
            false,
            "not running at the start of the window",
        ),
        (
            vec![
                (FROM - H, "start: agent bot"),
                (FROM - 1, "pause: HOLD all (x)"),
            ],
            false,
            "paused at the start of the window",
        ),
        (
            vec![(FROM - H, "start: agent bot"), (FROM + H, "end: SIGTERM")],
            false,
            "the loop ended (SIGTERM): a person, a reboot or a new service install",
        ),
        (
            vec![(FROM - H, "start: agent bot"), (FROM + H, "end")],
            false,
            "the loop ended (end (--rounds or no service))",
        ),
        (
            vec![
                (FROM - H, "start: agent bot"),
                (NOW - H, "end: exit 1: no login"),
            ],
            false,
            "ended with an error and did not start again: no login",
        ),
        (
            vec![
                (FROM - H, "start: agent bot"),
                (FROM + H, "self-stop: 5 fast failures"),
            ],
            false,
            "self-stop: 5 fast failures",
        ),
        (
            vec![
                (FROM - H, "start: agent bot"),
                (FROM + H, "pause: FREEZE (lead)"),
            ],
            false,
            "pause: FREEZE (lead)",
        ),
        (
            started_before(),
            true,
            "the STOP file of the agent folder exists now",
        ),
    ];
    for (lines, stop_file, want) in cases {
        let soak = check(&lines, &one, stop_file);
        assert!(
            soak.problems.iter().any(|p| p.contains(want)),
            "{want:?} not in {:?}",
            soak.problems
        );
        let text = report("bot", 24, &soak);
        assert!(text.contains("problem: "), "{text}");
        assert!(
            text.lines()
                .last()
                .unwrap()
                .starts_with("FAIL: agent bot: "),
            "{text}"
        );
    }
    let soak = check(&started_before(), &session(FROM - 1, "codex", ""), false);
    assert_eq!(
        soak.problems,
        vec!["no session started in the window".to_string()]
    );
}

#[test]
fn a_restart_ends_a_pause_of_the_old_loop() {
    // The STOP file was removed during a stop; the new loop does not pause.
    let mut lines = started_before();
    lines.push((FROM - 30, "pause: the STOP file /a/STOP"));
    lines.push((FROM - 20, "start: agent bot pid 10"));
    let soak = check(&lines, &session(FROM + H, "claude", ""), false);
    assert_eq!(soak.problems, Vec::<String>::new());
}

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(tag: &str) -> Folder {
    let dir = std::env::temp_dir().join(format!("coor-soak-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bot").join("runs")).unwrap();
    Folder(dir)
}

fn soak_words(dir: &Path) -> Vec<String> {
    vec![
        "bot".into(),
        "--agents-dir".into(),
        dir.display().to_string(),
    ]
}

#[test]
fn the_command_reads_both_logs_and_the_session_table() {
    let dir = folder("run");
    let root = dir.0.join("bot");
    let args = parse_soak(&soak_words(&dir.0)).unwrap();
    let env = |_: &str| None;
    let mut out = Vec::new();
    assert!(run_at(&args, &env, &mut out, NOW).is_err(), "no agent.env");

    std::fs::write(root.join("agent.env"), "AGENT=bot\n").unwrap();
    // The start is only in the moved log.
    std::fs::write(root.join(OLD_LOG_FILE), log(&started_before())).unwrap();
    std::fs::write(root.join(LOG_FILE), log(&[(FROM + H, "session start x")])).unwrap();
    std::fs::write(
        root.join("runs").join(SESSIONS_FILE),
        session(FROM + H, "claude", "RESULT: DONE"),
    )
    .unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &env, &mut out, NOW).unwrap(), 0);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.starts_with("agent bot: soak check of 24 h, "),
        "{text}"
    );
    assert!(
        text.ends_with("PASS: agent bot ran 24 h with no manual step\n"),
        "{text}"
    );

    std::fs::write(root.join("STOP"), "x").unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &env, &mut out, NOW).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("problem: the STOP file"), "{text}");

    // A 1-hour window that starts before the first record fails.
    let mut short = args.clone();
    short.hours = 1;
    std::fs::remove_file(root.join("STOP")).unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&short, &env, &mut out, FROM - 1).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("after the start of the window"), "{text}");
}

#[test]
fn bad_utf8_in_a_log_is_not_an_error() {
    let dir = folder("utf8");
    let root = dir.0.join("bot");
    std::fs::write(root.join("agent.env"), "AGENT=bot\n").unwrap();
    let mut bytes = log(&started_before()).into_bytes();
    bytes.extend_from_slice(b"\xff\xfe broken\n");
    std::fs::write(root.join(LOG_FILE), bytes).unwrap();
    let args = parse_soak(&soak_words(&dir.0)).unwrap();
    let mut out = Vec::new();
    // No session: FAIL, but a clean one.
    assert_eq!(run_at(&args, &|_| None, &mut out, NOW).unwrap(), 1);
}

#[test]
fn coor_agent_lists_and_dispatches_soak() {
    let words = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out = Vec::new();
    let code = crate::agent::run(
        &words(&["soak", "--help"]),
        &|_| None,
        &mut std::io::empty(),
        &mut out,
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(code, 0);
    assert!(String::from_utf8(out)
        .unwrap()
        .starts_with("Usage: coor agent soak <name>"));
    assert!(crate::agent::USAGE.contains("  soak <name>"));
    assert!(crate::agent::run_quiet(&words(&["soak", "bot", "--hours", "0"]), &|_| None).is_err());
}

#[cfg(unix)]
#[test]
fn the_file_names_are_those_of_the_loop() {
    assert_eq!(LOG_FILE, crate::agent::record::LOG_FILE);
    assert_eq!(SESSIONS_FILE, crate::agent::record::SESSIONS_FILE);
    assert_eq!(OLD_LOG_FILE, format!("{LOG_FILE}.1"));
}
