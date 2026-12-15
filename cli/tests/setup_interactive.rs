//! `--interactive` tests for the setup commands of NeoTech/agent-swarm#498:
//! `coor agent service`, `coor token issue`, `coor install` and `coor runner`
//! (add, labels). The `coor admin` tests are in admin_interactive.rs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::{coor, write_credentials};
use common::Broker;

#[test]
fn interactive_without_terminal_is_refused_with_exit_2() {
    let broker = Broker::start();
    let home = broker.home("non-tty");
    write_credentials(
        &home,
        &format!("admin_secret = \"{}\"\n", broker.token()),
        0o600,
    );
    let cases: &[&[&str]] = &[
        &["agent", "service", "install", "--interactive"],
        &["token", "issue", "--interactive"],
        &["install", "--interactive"],
        &["admin", "--interactive"],
        &["admin", "cloudflare", "--interactive"],
        &["admin", "login", "--interactive"],
        &["runner", "add", "--interactive"],
        &["runner", "labels", "--interactive"],
    ];
    for args in cases {
        let run = coor(&home, args);
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert!(
            run.stderr.contains("needs a terminal"),
            "{args:?}: {}",
            run.stderr
        );
    }
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::common::cloudflare::ACCOUNT_ID;
    use super::common::install::{find_leak, Fixture};
    use super::common::pty::pty;
    use super::common::run::write_credentials;
    use super::common::{unique, Broker};

    #[test]
    fn agent_service_install_interactive_asks_name_on_pty() {
        let root = std::env::temp_dir().join(format!("coor-svc-pty-{}", unique()));
        std::fs::create_dir_all(root.join("agents/bot")).unwrap();
        std::fs::write(root.join("agents/bot/agent.env"), "AGENT=bot\nTOOL=codex\n").unwrap();
        let agents = root.join("agents").display().to_string();

        let (code, text) = pty(
            &root,
            &[],
            &[
                "agent",
                "service",
                "install",
                "--interactive",
                "--dry-run",
                "--agents-dir",
                &agents,
            ],
            &[("Agent name", "bot")],
        );
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains("agents in"), "{text}");
        assert!(text.contains("dry run"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn token_issue_interactive_confirms_and_never_prints_token() {
        let broker = Broker::start();
        let home = broker.home("admin");
        write_credentials(
            &home,
            &format!("admin_secret = \"{}\"\n", broker.token()),
            0o600,
        );
        let out_no = home.join("no-cred");
        let out_arg = out_no.to_string_lossy().into_owned();
        let (code, text) = pty(
            &home,
            &[],
            &["token", "issue", "--interactive", "--role", "worker"],
            &[
                ("Agent id", "worker-1"),
                ("Output credentials file", &out_arg),
                ("Owner GitHub login", ""),
                ("Reason for audit log", ""),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(!text.contains("Role ("), "flag gave role: {text}");
        assert!(text.contains("not confirmed; nothing changed"), "{text}");
        assert!(!out_no.exists());
        assert!(broker.state.tokens.issued.lock().unwrap().is_empty());
        assert!(!text.contains(broker.token()));

        let out_yes = home.join("yes-cred");
        let out_arg = out_yes.to_string_lossy().into_owned();
        let (code, text) = pty(
            &home,
            &[],
            &["token", "issue", "--interactive", "--role", "worker"],
            &[
                ("Agent id", "worker-2"),
                ("Output credentials file", &out_arg),
                ("Owner GitHub login", "octocat"),
                ("Reason for audit log", "onboarding"),
                ("Write these settings?", "yes"),
            ],
        );
        assert_eq!(code, Some(0), "{text}");
        let issued = broker.state.tokens.issued.lock().unwrap().clone();
        assert_eq!(issued.len(), 1);
        assert!(!text.contains(&issued[0].token), "token leaked: {text}");
        assert!(!text.contains(broker.token()), "admin leaked: {text}");
        assert!(out_yes.is_file());
        assert_eq!(
            std::fs::metadata(&out_yes).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn install_interactive_selects_account_and_confirms() {
        let fx = Fixture::new();
        fx.write_accounts(&[("other", ACCOUNT_ID), ("prod", ACCOUNT_ID)], 0o600);
        let api = fx.cf.api_url();
        let bundle = fx.bundle.to_string_lossy().into_owned();

        let (code, text) = pty(
            &fx.home,
            &[("COOR_CF_API_URL", Path::new(&api))],
            &["install", "--interactive", "--bundle", &bundle],
            &[
                ("Cloudflare account", "prod"),
                ("Worker name", "custom-broker"),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(fx.cf.lines().is_empty());
        assert!(fx.admin_secret().is_none());
        assert!(!text.contains(&fx.token));

        let (code, text) = pty(
            &fx.home,
            &[("COOR_CF_API_URL", Path::new(&api))],
            &["install", "--interactive", "--bundle", &bundle],
            &[
                ("Cloudflare account", "prod"),
                ("Worker name", "custom-broker"),
                ("Write these settings?", "yes"),
            ],
        );
        assert_eq!(code, Some(0), "{text}");
        assert!(!fx.cf.lines().is_empty());
        assert_eq!(fx.cf.with_script("custom-broker", |s| s.uploads.len()), 1);
        let admin = fx.admin_secret().unwrap();
        assert!(
            find_leak(
                &[("pty", &text)],
                &[("cf token", &fx.token), ("admin secret", &admin)]
            )
            .is_none(),
            "{text}"
        );
    }

    #[test]
    fn install_interactive_force_refuses_rollback_answer() {
        let fx = Fixture::new();
        let api = fx.cf.api_url();
        let (code, text) = pty(
            &fx.home,
            &[("COOR_CF_API_URL", Path::new(&api))],
            &["install", "--interactive", "--force"],
            &[("Worker name", ""), ("Install source", "rollback")],
        );
        assert_eq!(code, Some(2), "{text}");
        assert!(
            text.contains("rollback and --force do not go together"),
            "{text}"
        );
        assert!(!text.contains("API address"), "summary shown: {text}");
        assert!(fx.cf.lines().is_empty());
        assert!(!text.contains(&fx.token));
    }

    #[test]
    fn runner_add_and_labels_interactive_cancel_cleanly_on_no() {
        let root = std::env::temp_dir().join(format!("coor-runner-pty-{}", unique()));
        let tpl = root.join("tpl");
        std::fs::create_dir_all(&tpl).unwrap();
        std::fs::write(tpl.join("config.sh"), "#!/bin/sh\n").unwrap();
        std::fs::write(tpl.join("run.sh"), "#!/bin/sh\n").unwrap();
        let tpl_arg = tpl.to_string_lossy().into_owned();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("config.toml"),
            "worker_url = \"http://127.0.0.1:9\"\nchannel = \"NeoTech/Camcraft\"\nagent_id = \"host-1\"\n",
        )
        .unwrap();

        let (code, text) = pty(
            &home,
            &[],
            &["runner", "add", "--interactive", "--runner-dir", &tpl_arg],
            &[
                ("Runner labels", "pr-test"),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(!text.contains("Runner directory"), "{text}");
        assert!(
            text.contains("runner add: not confirmed; nothing changed"),
            "{text}"
        );

        let (code, text) = pty(
            &home,
            &[],
            &["runner", "labels", "--interactive"],
            &[
                ("Runner name", "runner-1"),
                ("Label change", "add"),
                ("Labels to add", "pr-test"),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(
            text.contains("runner labels: not confirmed; nothing changed"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
