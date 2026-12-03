//! Tests of `coor preflight` (NeoTech/agent-swarm#265): the result format, the exit codes, each built-in check and the config.

use std::path::PathBuf;

use serde_json::json;

use crate::error::CoorError;
use crate::preflight::*;
use crate::preflight_checks::*;

pub(crate) fn temp() -> PathBuf {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let path =
        std::env::temp_dir().join(format!("coor-preflight-{:x}", u64::from_ne_bytes(random)));
    std::fs::create_dir_all(&path).unwrap();
    path
}

pub(crate) fn wait_reason(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Wait { reason, .. } => reason,
        Outcome::Ready(_) => panic!("expected WAIT, got {outcome:?}"),
    }
}

#[test]
fn result_lines_parse_print_and_give_the_exit_codes() {
    let full = parse_line("READY full").unwrap();
    assert_eq!(full, Outcome::Ready(Level::Full));
    assert_eq!((full.line().as_str(), full.exit_code()), ("READY full", 0));
    assert_eq!(parse_line("READY").unwrap(), Outcome::Ready(Level::Full));
    let review = parse_line(" READY review-only \n").unwrap();
    assert_eq!(
        (review.line().as_str(), review.exit_code()),
        ("READY review-only", 10)
    );
    let wait = parse_line("WAIT no build slot retry=600").unwrap();
    assert_eq!(
        wait,
        Outcome::Wait {
            reason: "no build slot".into(),
            retry: Some(600)
        }
    );
    assert_eq!(
        (wait.line().as_str(), wait.exit_code()),
        ("WAIT no build slot retry=600", 20)
    );
    assert_eq!(parse_line("WAIT disk").unwrap().line(), "WAIT disk");
    assert_eq!(parse_line("WAIT").unwrap().line(), "WAIT no reason given");
    // A retry out of range is dropped; a retry that is not a number refuses the line.
    assert_eq!(parse_line("WAIT x retry=0").unwrap().line(), "WAIT x");
    assert_eq!(parse_line("WAIT x retry=999999").unwrap().line(), "WAIT x");
    for bad in [
        "",
        "ready full",
        "READY half",
        "OK",
        "WAIT x retry=soon",
        "READYfull",
    ] {
        assert_eq!(parse_line(bad), None, "{bad}");
    }
}

#[test]
fn the_first_wait_wins_then_review_only() {
    let full = Outcome::Ready(Level::Full);
    let review = Outcome::Ready(Level::ReviewOnly);
    let disk = Outcome::wait("low disk", Some(300));
    assert_eq!(combine(&[]), full);
    assert_eq!(combine(&[full.clone(), review.clone()]), review);
    assert_eq!(
        combine(&[full.clone(), disk.clone(), Outcome::wait("x", None)]),
        disk
    );
    assert_eq!(combine(&[review, disk.clone()]), disk);
}

#[test]
fn a_reason_is_one_short_line_without_a_token() {
    assert_eq!(clean_reason("  two\nlines\t "), "two lines");
    assert_eq!(clean_reason(&"x".repeat(300)).chars().count(), MAX_REASON);
    // Review of #269: the broker counts code points too, so 200 emoji (400 UTF-16 units) fit.
    let emoji = clean_reason(&"\u{1F6A7}".repeat(300));
    assert_eq!(emoji.chars().count(), MAX_REASON);
    assert_eq!(emoji.encode_utf16().count(), 2 * MAX_REASON);
    assert_eq!(clean_reason(" \n"), "no reason given");
    let token = format!("leak ghp_{}", "a".repeat(36));
    assert!(!clean_reason(&token).contains("ghp_"));
    assert_eq!(
        Outcome::wait("x", Some(600)).report(),
        json!({"result": "wait", "reason": "x", "retry": 600})
    );
    assert_eq!(
        Outcome::Ready(Level::ReviewOnly).report(),
        json!({"result": "ready", "level": "review-only"})
    );
}

#[test]
fn the_config_gives_the_limits_and_refuses_the_old_hook() {
    let home = temp();
    let limits = load_config(&home).unwrap();
    assert_eq!(limits, Limits::default());
    assert_eq!((limits.min_disk_gb, limits.min_memory_mb), (5.0, 512));
    std::fs::write(
        home.join("config.toml"),
        "worker_url = \"https://broker.example\"\nchannel = \"example/repo\"\n\n[preflight]\nmin_disk_gb = 20\nmax_load = 8.5\nbinaries = [\"cargo\", \"gh\"]\ngh_login = true\n\n[preflight.usage.claude]\ntimeout = 10\n",
    )
    .unwrap();
    let limits = load_config(&home).unwrap();
    assert_eq!(limits.min_disk_gb, 20.0);
    assert_eq!(limits.max_load, Some(8.5));
    assert_eq!(limits.binaries, ["cargo", "gh"]);
    assert!(limits.gh_login);
    assert_eq!(limits.usage.claude.timeout, Some(10));
    // The other commands still read the same file.
    let env = |key: &str| (key == "COOR_HOME").then(|| home.display().to_string());
    let settings = crate::settings::load(&Default::default(), &env).unwrap();
    assert_eq!(settings.channel.as_str(), "example/repo");
    std::fs::write(home.join("config.toml"), "[preflight]\nmin_disk = 1\n").unwrap();
    assert!(matches!(load_config(&home), Err(CoorError::Config(_))));
    // #286: the hook is gone. An old hook key refuses visibly; it is never ignored.
    for old in [
        "preflight_hook = \"/opt/hook\"\n",
        "[preflight]\nhook_timeout = 30\n",
    ] {
        std::fs::write(home.join("config.toml"), old).unwrap();
        assert!(
            matches!(load_config(&home), Err(CoorError::Config(_))),
            "{old}"
        );
    }
    std::fs::write(home.join("config.toml"), "preflight_hook = \"/opt/hook\"\n").unwrap();
    assert!(crate::settings::load(&Default::default(), &env).is_err());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn host_tool_output_parses() {
    let df = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s5 971350180 512000000 4882812 52% /\n";
    assert_eq!(parse_df(df), Some(4_882_812 * 1024));
    assert_eq!(parse_df("header only\n"), None);
    assert_eq!(parse_loadavg("0.52 0.58 0.59 1/389 12345\n"), Some(0.52));
    assert_eq!(parse_loadavg("{ 3.25 2.90 2.75 }\n"), Some(3.25));
    assert_eq!(parse_loadavg("{ x }"), None);
    let meminfo =
        "MemTotal: 16000000 kB\nMemAvailable: 2048000 kB\nSwapTotal: 1000 kB\nSwapFree: 250 kB\n";
    assert_eq!(parse_meminfo(meminfo), (Some(2000), Some(75.0)));
    assert_eq!(
        parse_meminfo("MemAvailable: 1024 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n"),
        (Some(1), None)
    );
    let vm_stat = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               10000.\nPages active:                             99999.\nPages inactive:                           50000.\nPages speculative:                         4000.\n";
    assert_eq!(
        parse_vm_stat(vm_stat),
        Some(64_000 * 16_384 / (1024 * 1024))
    );
    assert_eq!(parse_vm_stat("no header\n"), None);
    assert_eq!(
        parse_swapusage("total = 2048.00M  used = 1536.00M  free = 512.00M  (encrypted)"),
        Some(75.0)
    );
    assert_eq!(
        parse_swapusage("total = 0.00M  used = 0.00M  free = 0.00M  (encrypted)"),
        None
    );
}

#[test]
fn each_host_check_compares_its_limit() {
    let limits = Limits::default();
    let fine = Host {
        disk_bytes: Some(100_000_000_000),
        load: Some(1.0),
        cpus: 4,
        memory_mb: Some(4096),
        swap_percent: Some(10.0),
    };
    let checks = host_checks(&fine, &limits);
    assert_eq!(checks.len(), 4);
    assert!(
        checks
            .iter()
            .all(|c| c.outcome == Outcome::Ready(Level::Full)),
        "{checks:?}"
    );
    let reasons = |host: Host| -> Vec<String> {
        host_checks(&host, &limits)
            .iter()
            .filter(|c| c.outcome != Outcome::Ready(Level::Full))
            .map(|c| c.outcome.line())
            .collect()
    };
    assert_eq!(
        reasons(Host {
            disk_bytes: Some(1_000_000_000),
            ..fine.clone()
        }),
        ["WAIT low disk: 1.0 GB free < 5 GB retry=300"]
    );
    // The default load limit is 2 for each CPU.
    assert_eq!(
        reasons(Host {
            load: Some(8.0),
            ..fine.clone()
        }),
        Vec::<String>::new()
    );
    assert_eq!(
        reasons(Host {
            load: Some(8.5),
            ..fine.clone()
        }),
        ["WAIT high load: 8.50 > 8 retry=300"]
    );
    assert_eq!(
        reasons(Host {
            memory_mb: Some(100),
            ..fine.clone()
        }),
        ["WAIT low memory: 100 MB available < 512 MB retry=300"]
    );
    assert_eq!(
        reasons(Host {
            swap_percent: Some(95.0),
            ..fine.clone()
        }),
        ["WAIT swap pressure: 95% used > 90% retry=300"]
    );
    let custom = Limits {
        max_load: Some(2.0),
        ..Limits::default()
    };
    assert_eq!(
        host_checks(
            &Host {
                load: Some(3.0),
                ..fine.clone()
            },
            &custom
        )[1]
        .outcome
        .exit_code(),
        20
    );
    // A value that this system does not give is not a WAIT.
    let unknown = Host {
        cpus: 1,
        ..Host::default()
    };
    assert!(host_checks(&unknown, &limits)
        .iter()
        .all(|c| c.outcome.exit_code() == 0));
}

#[test]
fn each_binary_and_the_gh_login_must_run() {
    let limits = Limits {
        binaries: vec!["cargo".into(), "claude".into()],
        gh_login: true,
        ..Limits::default()
    };
    let calls = std::cell::RefCell::new(Vec::new());
    let runs = |program: &str, args: &[&str]| {
        calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        program == "cargo"
    };
    let checks = tool_checks(&limits, &runs);
    assert_eq!(
        *calls.borrow(),
        ["cargo --version", "claude --version", "gh auth status"]
    );
    let lines: Vec<String> = checks.iter().map(|c| c.outcome.line()).collect();
    assert_eq!(
        lines,
        [
            "READY full",
            "WAIT claude does not run",
            "WAIT gh login fails"
        ]
    );
    assert!(tool_checks(&Limits::default(), &runs).is_empty());
}

#[test]
fn the_broker_answer_sets_the_final_result() {
    let local = Outcome::Ready(Level::Full);
    let answer = |value| broker_outcome(Ok(value), &local).unwrap();
    assert_eq!(answer(json!({"result": "ready", "level": "full"})), local);
    assert_eq!(
        answer(json!({"result": "ready", "level": "review-only", "hold": "merge hold: x"}))
            .exit_code(),
        10
    );
    assert_eq!(
        answer(json!({"result": "wait", "reason": "paused by operator", "retry": 600})).line(),
        "WAIT paused by operator retry=600"
    );
    assert!(broker_outcome(Ok(json!({"result": "maybe"})), &local).is_err());
    let refused = |status| CoorError::Refused {
        status,
        code: "x".into(),
        message: "x".into(),
    };
    assert_eq!(
        broker_outcome(Err(refused(401)), &local).unwrap().line(),
        "WAIT coor token refused"
    );
    assert_eq!(
        broker_outcome(Err(refused(403)), &local).unwrap().line(),
        "WAIT coor token refused"
    );
    // An older broker without the route keeps the local result.
    assert_eq!(broker_outcome(Err(refused(404)), &local).unwrap(), local);
    assert!(broker_outcome(Err(refused(400)), &local).is_err());
    assert_eq!(
        broker_outcome(Err(CoorError::BrokerUnreachable("x".into())), &local)
            .unwrap()
            .line(),
        "WAIT broker unreachable retry=60"
    );
    assert_eq!(
        broker_outcome(Err(CoorError::Config("no credentials".into())), &local)
            .unwrap()
            .line(),
        "WAIT no coor token for the channel"
    );
}
