//! Tests of `coor agent service` (NeoTech/agent-swarm#331) with a fake systemctl, loginctl, launchctl and schtasks (#676).
// Unix paths and PATH syntax, also for the Task Scheduler.
#![cfg(unix)]

#[path = "service_edge_tests.rs"]
mod edge;
#[path = "service_fake.rs"]
mod fake;
#[path = "service_text_tests.rs"]
mod text;

use super::*;
use fake::*;

const KINDS: [Kind; 3] = [Kind::Systemd, Kind::Launchd, Kind::TaskScheduler];

#[test]
fn a_second_install_changes_nothing_on_each_manager() {
    for kind in KINDS {
        let f = fixture(&format!("twice-{kind:?}"), kind);
        let mut fake = Fake::default();
        let (result, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0, "{out}");
        assert!(
            out.contains("service") && out.contains("installed"),
            "{out}"
        );
        assert!(fake.running && fake.enabled);
        let first = std::fs::read_to_string(unit_file(&f)).unwrap();
        let expected_changes: Vec<String> = match kind {
            Kind::Systemd => vec![
                "systemctl --user daemon-reload".into(),
                "systemctl --user enable coor-agent-bot.service".into(),
                "systemctl --user start coor-agent-bot.service".into(),
            ],
            Kind::Launchd => vec![
                "launchctl enable gui/501/coor.agent.bot".into(),
                format!("launchctl bootstrap gui/501 {}", unit_file(&f).display()),
            ],
            Kind::TaskScheduler => vec![
                format!(
                    "schtasks /Create /TN coor-agent-bot /XML {} /F",
                    unit_file(&f).display()
                ),
                "schtasks /Run /TN coor-agent-bot".into(),
            ],
        };
        let changes: Vec<String> = fake.changes().into_iter().cloned().collect();
        assert_eq!(changes, expected_changes, "{kind:?}");

        fake.calls.clear();
        let (result, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0);
        assert!(out.contains("has nothing to change"), "{out}");
        assert!(fake.changes().is_empty(), "{kind:?}: {:?}", fake.calls);
        assert_eq!(std::fs::read_to_string(unit_file(&f)).unwrap(), first);
        std::fs::remove_dir_all(&f.dir).unwrap();
    }
}

#[test]
fn check_writes_nothing_and_reports_a_hand_edit_and_a_stopped_service() {
    for kind in KINDS {
        let f = fixture(&format!("check-{kind:?}"), kind);
        let mut fake = Fake::default();
        // Nothing installed: check reports it and writes nothing.
        let (result, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), EXIT_FAILURE, "{out}");
        assert!(out.contains("does not exist"), "{out}");
        assert!(!unit_file(&f).exists() && !f.host.unit_dir.exists());
        go(&f, &args(Action::Install, Some("bot")), &mut fake)
            .0
            .unwrap();
        fake.calls.clear();
        let (result, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0, "{out}");
        assert!(out.contains("no drift"), "{out}");

        let edited = std::fs::read_to_string(unit_file(&f)).unwrap() + "# an edit\n";
        std::fs::write(unit_file(&f), &edited).unwrap();
        fake.running = false;
        let (result, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), EXIT_FAILURE);
        assert!(out.contains("differs from the text of install"), "{out}");
        assert!(out.contains("does not run"), "{out}");
        assert!(fake.changes().is_empty(), "{:?}", fake.calls);
        assert_eq!(std::fs::read_to_string(unit_file(&f)).unwrap(), edited);

        // install repairs the edit and restarts the service with the new text.
        let (result, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0, "{out}");
        assert!(out.contains("install: write"), "{out}");
        assert!(fake.running);
        std::fs::remove_dir_all(&f.dir).unwrap();
    }
}

#[test]
fn a_changed_unit_restarts_a_running_service() {
    let f = fixture("restart", Kind::Systemd);
    let mut fake = Fake::default();
    go(&f, &args(Action::Install, Some("bot")), &mut fake)
        .0
        .unwrap();
    std::fs::write(unit_file(&f), "old text\n").unwrap();
    fake.calls.clear();
    let (_, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
    assert!(out.contains("restart coor-agent-bot.service"), "{out}");
    assert!(fake
        .calls
        .contains(&"systemctl --user restart coor-agent-bot.service".into()));
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn remove_stops_the_service_deletes_the_unit_and_keeps_the_agent_folder() {
    for kind in KINDS {
        let f = fixture(&format!("remove-{kind:?}"), kind);
        let mut fake = Fake::default();
        go(&f, &args(Action::Install, Some("bot")), &mut fake)
            .0
            .unwrap();
        let (result, out) = go(&f, &args(Action::Remove, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0, "{out}");
        assert!(out.contains("the agent folder stays"), "{out}");
        assert!(!fake.enabled && !fake.running);
        assert!(!unit_file(&f).exists());
        assert!(f.agents.join("bot/agent.env").is_file());
        assert!(f.agents.join("bot/coor/credentials").is_file());
        let (_, out) = go(&f, &args(Action::Remove, Some("bot")), &mut fake);
        assert!(out.contains("no service"), "{out}");
        std::fs::remove_dir_all(&f.dir).unwrap();
    }
}

#[test]
fn all_takes_each_agent_folder_and_remove_also_an_orphan_unit() {
    let f = fixture("all", Kind::Systemd);
    std::fs::create_dir_all(f.agents.join("no-env")).unwrap();
    std::fs::create_dir_all(&f.host.unit_dir).unwrap();
    std::fs::write(f.host.unit_dir.join("coor-agent-gone.service"), "x").unwrap();
    std::fs::write(f.host.unit_dir.join("other.service"), "x").unwrap();
    assert_eq!(all_names(&f.host, &f.agents, false).unwrap(), vec!["bot"]);
    assert_eq!(
        all_names(&f.host, &f.agents, true).unwrap(),
        vec!["bot", "gone"]
    );
    let mut fake = Fake::default();
    let (result, out) = go(&f, &args(Action::Remove, None), &mut fake);
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(!f.host.unit_dir.join("coor-agent-gone.service").exists());
    assert!(f.host.unit_dir.join("other.service").exists());
    assert_eq!(
        Kind::Launchd
            .name_of_file("coor.agent.a-1.plist")
            .as_deref(),
        Some("a-1")
    );
    assert_eq!(Kind::Systemd.name_of_file("coor-agent-Bad.service"), None);
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn refusals_are_clean_and_write_nothing() {
    for kind in KINDS {
        let f = fixture(&format!("refuse-{kind:?}"), kind);
        let mut fake = Fake {
            unavailable: true,
            ..Fake::default()
        };
        let (result, _) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        let err = result.unwrap_err();
        assert!(matches!(err, CoorError::Unsupported(_)), "{err:?}");
        assert!(!f.host.unit_dir.exists(), "{kind:?}");
        // An agent without agent.env: run coor agent init first.
        let mut fake = Fake::default();
        let (result, _) = go(&f, &args(Action::Install, Some("none")), &mut fake);
        let err = result.unwrap_err().to_string();
        assert!(err.contains("coor agent init none"), "{err}");
        assert!(!f.host.unit_dir.exists());
        std::fs::remove_dir_all(&f.dir).unwrap();
    }
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        assert!(Kind::host().is_ok());
    } else {
        assert!(matches!(Kind::host(), Err(CoorError::Unsupported(_))));
    }
}

#[test]
fn dry_run_prints_the_unit_and_calls_nothing() {
    let f = fixture("dry", Kind::Systemd);
    let mut fake = Fake::default();
    let mut a = args(Action::Install, Some("bot"));
    a.dry_run = true;
    let (result, out) = go(&f, &a, &mut fake);
    assert_eq!(result.unwrap(), 0);
    assert!(
        out.contains("dry run") && out.contains("ExecStart="),
        "{out}"
    );
    assert!(fake.calls.is_empty() && !f.host.unit_dir.exists());
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn no_generated_file_holds_the_token_of_the_agent() {
    for kind in KINDS {
        let f = fixture(&format!("token-{kind:?}"), kind);
        let mut fake = Fake::default();
        go(&f, &args(Action::Install, Some("bot")), &mut fake)
            .0
            .unwrap();
        for entry in std::fs::read_dir(&f.host.unit_dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains(TOKEN), "{kind:?}");
            assert!(!text.contains("credentials"), "{kind:?}");
        }
        assert!(fake.calls.iter().all(|c| !c.contains(TOKEN)));
        std::fs::remove_dir_all(&f.dir).unwrap();
    }
}

#[test]
fn linger_off_gives_a_note_on_systemd_only() {
    let f = fixture("linger", Kind::Systemd);
    let mut fake = Fake::default();
    let (_, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
    assert!(out.contains("loginctl enable-linger"), "{out}");
    fake.linger = true;
    let (_, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
    assert!(!out.contains("linger"), "{out}");
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn interactive_install_asks_only_missing_target_and_confirms() {
    let f = fixture("interactive", Kind::Systemd);
    let mut fake = Fake::default();
    let mut args = ServiceArgs {
        action: Action::Install,
        action_given: true,
        interactive: true,
        ..ServiceArgs::default()
    };
    let mut no_in = b"bot\nno\n".as_slice();
    let mut out = Vec::new();
    let mut ask = crate::prompt_ui::Prompter::new(&mut no_in);
    let code =
        run_on_interactive(&args, &f.host, &f.agents, &mut fake, &mut ask, &mut out).unwrap();
    let text = String::from_utf8_lossy(&out);
    assert_eq!(code, EXIT_FAILURE, "{text}");
    assert!(!text.contains("Service action"), "{text}");
    assert!(text.contains("Agent name"), "{text}");
    assert!(text.contains("not confirmed; nothing changed"), "{text}");
    assert!(fake.calls.is_empty());
    assert!(!unit_file(&f).exists());

    args.name = None;
    let mut yes_in = b"bot\nyes\n".as_slice();
    let mut out = Vec::new();
    let mut ask = crate::prompt_ui::Prompter::new(&mut yes_in);
    let code =
        run_on_interactive(&args, &f.host, &f.agents, &mut fake, &mut ask, &mut out).unwrap();
    let text = String::from_utf8_lossy(&out);
    assert_eq!(code, 0, "{text}");
    assert!(unit_file(&f).is_file());
    assert!(fake.running && fake.enabled);
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn interactive_dry_run_shows_a_missing_tool_and_a_real_install_refuses_it() {
    let mut f = fixture("interactive-no-tool", Kind::Systemd);
    f.host.path = Some("/nowhere".into());
    let mut fake = Fake::default();
    let mut args = ServiceArgs {
        action: Action::Install,
        action_given: true,
        dry_run: true,
        interactive: true,
        name: Some("bot".into()),
        ..ServiceArgs::default()
    };
    // As without --interactive: the dry run shows the unit and the warning.
    let mut input = b"".as_slice();
    let mut out = Vec::new();
    let mut ask = crate::prompt_ui::Prompter::new(&mut input);
    let code =
        run_on_interactive(&args, &f.host, &f.agents, &mut fake, &mut ask, &mut out).unwrap();
    let text = String::from_utf8_lossy(&out);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("dry run"), "{text}");
    assert!(
        text.contains("# warning:") && text.contains("codex"),
        "{text}"
    );
    assert!(!f.host.unit_dir.exists());
    assert!(fake.changes().is_empty(), "{:?}", fake.calls);

    // A real install is refused before the confirmation and writes nothing.
    args.dry_run = false;
    let mut input = b"yes\n".as_slice();
    let mut out = Vec::new();
    let mut ask = crate::prompt_ui::Prompter::new(&mut input);
    let err =
        run_on_interactive(&args, &f.host, &f.agents, &mut fake, &mut ask, &mut out).unwrap_err();
    assert!(matches!(err, CoorError::Config(_)), "{err:?}");
    assert!(
        err.to_string().contains("codex is not on the PATH"),
        "{err}"
    );
    let text = String::from_utf8_lossy(&out);
    assert!(!text.contains("coor agent service install:"), "{text}");
    assert!(!f.host.unit_dir.exists());
    assert!(fake.changes().is_empty(), "{:?}", fake.calls);
    std::fs::remove_dir_all(&f.dir).unwrap();
}
