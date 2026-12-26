//! The unit and plist text of `coor agent service` (NeoTech/agent-swarm#331): snapshot-like line checks for both managers.

use std::path::PathBuf;

use super::super::*;
use super::fake::*;

#[test]
fn the_systemd_unit_runs_the_loop_with_real_paths_and_kills_the_whole_group() {
    let f = fixture("unit", Kind::Systemd);
    let (text, warning) = expected(&f.host, &f.agents, "bot").unwrap();
    assert_eq!(warning, None);
    let d = f.dir.display();
    for line in [
        format!("ExecStart={d}/bin/coor agent run bot --agents-dir {d}/agents\n"),
        format!("WorkingDirectory={d}/agents/bot\n"),
        format!(
            "Environment=PATH={d}/bin:{d}/tools:{d}/home/.local/bin:{d}/home/.cargo/bin:{d}/home/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin\n"
        ),
        format!("StandardOutput=append:{d}/agents/bot/service.log\n"),
        format!("StandardError=append:{d}/agents/bot/service.log\n"),
        "Restart=on-failure\nRestartSec=30\nRestartPreventExitStatus=2\n".into(),
        "KillMode=control-group\nKillSignal=SIGTERM\nTimeoutStopSec=30\n".into(),
        "StartLimitIntervalSec=0\n".into(),
        "[Install]\nWantedBy=default.target\n".into(),
    ] {
        assert!(text.contains(&line), "missing {line:?} in\n{text}");
    }
    assert_eq!(text.matches("KillMode=").count(), 1, "{text}");
    assert!(
        !text.contains("Environment=COOR") && !text.contains("token"),
        "{text}"
    );
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn the_launchd_plist_keeps_the_process_group_and_escapes_xml() {
    let f = fixture("plist", Kind::Launchd);
    let (text, _) = expected(&f.host, &f.agents, "bot").unwrap();
    let d = f.dir.display();
    for line in [
        "<key>Label</key><string>coor.agent.bot</string>\n".to_string(),
        format!(
            "  <array>\n    <string>{d}/bin/coor</string>\n    <string>agent</string>\n    <string>run</string>\n    <string>bot</string>\n    <string>--agents-dir</string>\n    <string>{d}/agents</string>\n  </array>\n"
        ),
        format!("<key>WorkingDirectory</key><string>{d}/agents/bot</string>\n"),
        format!("<key>PATH</key><string>{d}/bin:{d}/tools:{d}/home/.local/bin:{d}/home/.cargo/bin:{d}/home/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>\n"),
        "<key>RunAtLoad</key><true/>\n".into(),
        "<key>KeepAlive</key>\n  <dict>\n    <key>SuccessfulExit</key><false/>\n  </dict>\n".into(),
        "<key>AbandonProcessGroup</key><false/>\n".into(),
        "<key>ExitTimeOut</key><integer>30</integer>\n".into(),
        format!("<key>StandardOutPath</key><string>{d}/agents/bot/service.log</string>\n"),
        format!("<key>StandardErrorPath</key><string>{d}/agents/bot/service.log</string>\n"),
    ] {
        assert!(text.contains(&line), "missing {line:?} in\n{text}");
    }
    // On macOS the plist parser of the system accepts the text.
    if std::path::Path::new("/usr/bin/plutil").exists() {
        let file = f.dir.join("lint.plist");
        std::fs::write(&file, &text).unwrap();
        let lint = std::process::Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&file)
            .output()
            .unwrap();
        assert!(lint.status.success(), "{lint:?}");
    }
    let spec = Spec {
        name: "bot".into(),
        coor: PathBuf::from("/a & b/<coor>"),
        agents: PathBuf::from("/x"),
        root: PathBuf::from("/x/bot"),
        path: "/usr/bin".into(),
    };
    let escaped = service_unit::render(Kind::Launchd, &spec).unwrap();
    assert!(
        escaped.contains("<string>/a &amp; b/&lt;coor&gt;</string>"),
        "{escaped}"
    );
    // systemd refuses what it would expand or split; launchd refuses a control character.
    for bad in [
        "/a b/coor",
        "/a%h/coor",
        "/a$X/coor",
        "/a\"/coor",
        "/a;b/coor",
    ] {
        let spec = Spec {
            coor: PathBuf::from(bad),
            ..spec.clone()
        };
        assert!(service_unit::render(Kind::Systemd, &spec).is_err(), "{bad}");
    }
    let spec = Spec {
        coor: PathBuf::from("/a\nb"),
        ..spec
    };
    assert!(service_unit::render(Kind::Launchd, &spec).is_err());
    std::fs::remove_dir_all(&f.dir).unwrap();
}

/// #676: the PATH of a task has no system folder, because the loop adds the
/// PATH that Windows gives the user.
#[test]
fn the_task_runs_the_loop_with_its_log_and_its_own_folders_first() {
    let f = fixture("task", Kind::TaskScheduler);
    let (text, warning) = expected(&f.host, &f.agents, "bot").unwrap();
    assert_eq!(warning, None);
    let d = f.dir.display();
    for line in [
        format!("<Command>{d}/bin/coor</Command>\n"),
        format!("<Arguments>agent run bot --agents-dir {d}/agents --service-log {d}/agents/bot/service.log --service-path {d}/bin;{d}/tools;{d}/home/.local/bin;{d}/home/.cargo/bin;{d}/home/bin</Arguments>\n"),
        format!("<WorkingDirectory>{d}/agents/bot</WorkingDirectory>\n"),
    ] {
        assert!(text.contains(&line), "missing {line:?} in\n{text}");
    }
    assert_eq!(
        Kind::TaskScheduler
            .name_of_file("coor-agent-a-1.xml")
            .as_deref(),
        Some("a-1")
    );
    std::fs::remove_dir_all(&f.dir).unwrap();
}

/// Issue #652: `--` is not valid in an XML comment (XML 1.0, section 2.5), and it is valid in an agent name and in a path.
#[test]
fn a_name_with_two_hyphens_keeps_the_plist_comment_valid() {
    let spec = |name: &str| Spec {
        name: name.into(),
        coor: PathBuf::from("/x/coor"),
        agents: PathBuf::from("/x--y"),
        root: PathBuf::from("/x--y").join(name),
        path: "/usr/bin".into(),
    };
    for name in ["a--b", "a---b", "a-"] {
        assert!(super::super::super::layout::check_name(name).is_ok());
        let text = service_unit::render(Kind::Launchd, &spec(name)).unwrap();
        let (_, rest) = text.split_once("<!--").unwrap();
        let (comment, body) = rest.split_once("-->").unwrap();
        assert!(!comment.contains("--"), "{comment}");
        assert!(body.trim_start().starts_with("<plist"), "{text}");
        // The values that launchd reads keep the real name.
        assert!(body.contains(&format!("<string>{name}</string>")));
        assert!(body.contains(&format!("/x--y/{name}</string>")));
    }
}
