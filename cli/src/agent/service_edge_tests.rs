//! Edge cases of `coor agent service` (NeoTech/agent-swarm#331) from the review: --all past a broken agent, a missing tool, an old systemd, systemd state words, a unit file that is gone, a slow launchd unload and the coor path.

use super::super::*;
use super::fake::*;

#[test]
fn all_goes_on_past_a_broken_agent_and_fails_at_the_end() {
    let f = fixture("all-broken", Kind::Systemd);
    std::fs::create_dir_all(f.agents.join("aaa")).unwrap();
    std::fs::write(f.agents.join("aaa/agent.env"), "TOOL=nosuchtool\n").unwrap();
    let mut fake = Fake::default();
    let (result, out) = go(&f, &args(Action::Install, None), &mut fake);
    assert_eq!(result.unwrap(), EXIT_FAILURE, "{out}");
    assert!(out.contains("error: agent aaa:"), "{out}");
    assert!(out.contains("1 of 2 agents failed"), "{out}");
    // bot comes after aaa and is installed all the same.
    assert!(unit_file(&f).is_file());
    assert!(fake.running);
    // One agent by name: the error itself.
    let (result, _) = go(&f, &args(Action::Install, Some("aaa")), &mut fake);
    assert!(result.is_err());
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn all_with_one_broken_agent_says_one_of_one_agent() {
    let f = fixture("all-one-broken", Kind::Systemd);
    std::fs::write(f.agents.join("bot/agent.env"), "TOOL=nosuchtool\n").unwrap();
    let mut fake = Fake::default();
    let (result, out) = go(&f, &args(Action::Install, None), &mut fake);
    assert_eq!(result.unwrap(), EXIT_FAILURE, "{out}");
    assert!(out.contains("error: agent bot:"), "{out}");
    assert!(out.contains("1 of 1 agent failed"), "{out}");
    assert!(!out.contains("agents failed"), "{out}");
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn install_refuses_a_tool_that_is_not_on_path_and_writes_nothing() {
    let mut f = fixture("no-tool", Kind::Systemd);
    f.host.path = Some("/nowhere".into());
    let mut fake = Fake::default();
    let (result, _) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
    let err = result.unwrap_err();
    assert!(matches!(err, CoorError::Config(_)), "{err:?}");
    assert!(
        err.to_string().contains("codex is not on the PATH"),
        "{err}"
    );
    assert!(!f.host.unit_dir.exists());
    assert!(fake.changes().is_empty(), "{:?}", fake.calls);
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn a_systemd_without_append_output_is_refused() {
    let f = fixture("old-systemd", Kind::Systemd);
    for version in ["237", "239.5-rc1", ""] {
        let mut fake = Fake {
            version: Some(version),
            ..Fake::default()
        };
        let (result, _) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        let err = result.unwrap_err();
        assert!(
            matches!(err, CoorError::Unsupported(_)),
            "{version}: {err:?}"
        );
        assert!(!f.host.unit_dir.exists());
    }
    let mut fake = Fake {
        version: Some("240"),
        ..Fake::default()
    };
    assert_eq!(
        go(&f, &args(Action::Install, Some("bot")), &mut fake)
            .0
            .unwrap(),
        0
    );
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn install_does_not_start_a_unit_that_waits_for_its_restart() {
    let f = fixture("activating", Kind::Systemd);
    let mut fake = Fake::default();
    go(&f, &args(Action::Install, Some("bot")), &mut fake)
        .0
        .unwrap();
    fake.running = false;
    fake.activating = true;
    fake.calls.clear();
    let (result, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
    assert_eq!(result.unwrap(), 0);
    assert!(out.contains("nothing to change"), "{out}");
    assert!(fake.changes().is_empty(), "{:?}", fake.calls);
    // check still reports it: the loop does not run now.
    let (result, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
    assert_eq!(result.unwrap(), EXIT_FAILURE);
    assert!(out.contains("state: activating"), "{out}");
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn remove_stops_a_running_unit_whose_file_is_gone() {
    let f = fixture("gone", Kind::Systemd);
    let mut fake = Fake {
        running: true,
        not_found: true,
        ..Fake::default()
    };
    let (result, out) = go(&f, &args(Action::Remove, Some("bot")), &mut fake);
    assert_eq!(result.unwrap(), 0, "{out}");
    let changes: Vec<String> = fake.changes().into_iter().cloned().collect();
    assert_eq!(
        changes,
        vec![
            "systemctl --user stop coor-agent-bot.service".to_string(),
            "systemctl --user reset-failed coor-agent-bot.service".to_string(),
        ]
    );
    assert!(!fake.running);
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn check_all_reports_a_unit_whose_agent_folder_is_gone() {
    let f = fixture("orphan", Kind::Systemd);
    let mut fake = Fake::default();
    go(&f, &args(Action::Install, Some("bot")), &mut fake)
        .0
        .unwrap();
    std::fs::write(f.host.unit_dir.join("coor-agent-gone.service"), "x").unwrap();
    let (result, out) = go(&f, &args(Action::Check, None), &mut fake);
    assert_eq!(result.unwrap(), EXIT_FAILURE, "{out}");
    assert!(
        out.contains("has no agent") && out.contains("coor agent service remove gone"),
        "{out}"
    );
    assert!(
        out.contains("agent bot: service coor-agent-bot.service runs"),
        "{out}"
    );
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn a_slow_launchd_unload_is_waited_for_and_a_stuck_one_is_an_error() {
    let f = fixture("slow", Kind::Launchd);
    let mut fake = Fake::default();
    go(&f, &args(Action::Install, Some("bot")), &mut fake)
        .0
        .unwrap();
    // A changed text: bootout answers 36 and the job needs a while to go.
    std::fs::write(unit_file(&f), "old\n").unwrap();
    fake.slow_unload = 20;
    let (result, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(out.contains("load coor.agent.bot"), "{out}");
    assert!(fake.enabled && fake.running);
    // A job that never goes: a clean error with the reason, not a hang.
    fake.slow_unload = u32::MAX;
    let (result, _) = go(&f, &args(Action::Remove, Some("bot")), &mut fake);
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("did not unload") && err.contains("36"),
        "{err}"
    );
    std::fs::remove_dir_all(&f.dir).unwrap();
}

/// #676: the loop ends itself and releases its leases. Only a loop that does
/// not answer is ended by the Task Scheduler.
#[test]
fn a_task_ends_its_loop_with_a_request_before_a_hard_end() {
    let f = fixture("task-stop", Kind::TaskScheduler);
    let request = f.agents.join("bot/loop.end");
    let mut fake = Fake::default();
    let install = args(Action::Install, Some("bot"));
    let remove = args(Action::Remove, Some("bot"));
    go(&f, &install, &mut fake).0.unwrap();
    // A changed text: no new start of the old text, the end, the new text.
    std::fs::write(unit_file(&f), "old\n").unwrap();
    fake.calls.clear();
    let (result, out) = go(&f, &install, &mut fake);
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(out.contains("the running session ends"), "{out}");
    let changes = fake.changes();
    assert!(changes[0].contains("/DISABLE"), "{changes:?}");
    assert!(changes[1].contains("/Create"), "{changes:?}");
    assert!(changes[2].contains("/Run"), "{changes:?}");
    assert!(!request.exists() && fake.running);

    fake.stuck = true;
    fake.calls.clear();
    let (result, out) = go(&f, &remove, &mut fake);
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(fake.changes()[1].contains("/End"), "{:?}", fake.calls);
    assert!(!fake.registered && !fake.running && !request.exists());

    // A loop that never ends: a clean error, and the task stays disabled.
    go(&f, &install, &mut fake).0.unwrap();
    fake.fail_on = Some("/End");
    let (result, _) = go(&f, &remove, &mut fake);
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("did not end") && err.contains("loop.lock"),
        "{err}"
    );
    assert!(fake.registered && !fake.enabled && !request.exists());
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn a_partly_failed_install_is_drift_until_an_install_ends() {
    let cases = [
        (Kind::Systemd, "daemon-reload", "restart coor-agent-bot"),
        (Kind::Systemd, " restart ", "restart coor-agent-bot"),
        (Kind::Launchd, "bootout", "bootout gui/501/coor.agent.bot"),
        (Kind::TaskScheduler, "/Create", "/Create /TN coor-agent-bot"),
    ];
    for (i, (kind, broken, repair)) in cases.into_iter().enumerate() {
        let f = fixture(&format!("partial-{i}"), kind);
        let mut fake = Fake::default();
        go(&f, &args(Action::Install, Some("bot")), &mut fake)
            .0
            .unwrap();
        // A new text is written, then the manager fails: the old text runs.
        std::fs::write(unit_file(&f), "old\n").unwrap();
        fake.fail_on = Some(broken);
        let (result, _) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        assert!(result.is_err(), "{broken}");
        fake.fail_on = None;
        fake.calls.clear();
        let (result, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), EXIT_FAILURE, "{broken}: {out}");
        assert!(out.contains("did not end"), "{broken}: {out}");
        assert!(fake.changes().is_empty(), "{:?}", fake.calls);
        // The next install loads the text again.
        let (result, out) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0, "{broken}: {out}");
        assert!(
            fake.calls.iter().any(|c| c.contains(repair)),
            "{broken}: {:?}",
            fake.calls
        );
        let (result, out) = go(&f, &args(Action::Check, Some("bot")), &mut fake);
        assert_eq!(result.unwrap(), 0, "{broken}: {out}");
        // remove leaves no file of a failed install.
        std::fs::write(unit_file(&f), "old\n").unwrap();
        fake.fail_on = Some(broken);
        let (result, _) = go(&f, &args(Action::Install, Some("bot")), &mut fake);
        assert!(result.is_err(), "{broken}");
        fake.fail_on = None;
        go(&f, &args(Action::Remove, Some("bot")), &mut fake)
            .0
            .unwrap();
        assert_eq!(std::fs::read_dir(&f.host.unit_dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&f.dir).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn the_unit_keeps_the_coor_link_on_path_and_else_the_real_program() {
    let f = fixture("coor-link", Kind::Systemd);
    let cellar = f.dir.join("cellar/1.0/bin");
    let links = f.dir.join("links");
    std::fs::create_dir_all(&cellar).unwrap();
    std::fs::create_dir_all(&links).unwrap();
    std::fs::write(cellar.join("coor"), "#!/bin/sh\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(cellar.join("coor"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    std::os::unix::fs::symlink(cellar.join("coor"), links.join("coor")).unwrap();
    let path = format!("/nowhere:{}", links.display());
    let exe = cellar.join("coor");
    assert_eq!(coor_program(&exe, Some(&path)).unwrap(), links.join("coor"));
    // A different coor on PATH, or none: the running program.
    assert_eq!(coor_program(&exe, Some("/nowhere")).unwrap(), exe);
    std::fs::write(links.join("other"), "").unwrap();
    std::fs::remove_file(links.join("coor")).unwrap();
    std::os::unix::fs::symlink(links.join("other"), links.join("coor")).unwrap();
    assert_eq!(coor_program(&exe, Some(&path)).unwrap(), exe);
    std::fs::remove_dir_all(&f.dir).unwrap();
}
