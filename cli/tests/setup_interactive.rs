//! `--interactive` tests for the setup commands of NeoTech/agent-swarm#498:
//! `coor agent service`, `coor token issue`, `coor install`, `coor admin`
//! (cloudflare, login) and `coor runner` (add, labels).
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
    use std::path::{Path, PathBuf};

    use super::common::cloudflare::ACCOUNT_ID;
    use super::common::install::{find_leak, Fixture, WORKER};
    use super::common::run::write_credentials;
    use super::common::{unique, Broker};

    fn python() -> PathBuf {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .map(|dir| dir.join("python3"))
            .find(|file| file.is_file())
            .expect("python3 on PATH")
    }

    fn pty(
        home: &Path,
        extra_env: &[(&str, &Path)],
        args: &[&str],
        answers: &[(&str, &str)],
    ) -> (Option<i32>, String) {
        let pairs: Vec<[&str; 2]> = answers.iter().map(|(q, a)| [*q, *a]).collect();
        let mut cmd = std::process::Command::new(python());
        cmd.arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/common/answer_prompts.py"
        ))
        .arg(env!("CARGO_BIN_EXE_coor"))
        .arg(serde_json::to_string(&pairs).unwrap())
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("COOR_HOME", home)
        .env("HOSTNAME", "Test-Host");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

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
        let home = broker.home("m5-admin");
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
                ("Agent id", "m5-worker-1"),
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
                ("Agent id", "m5-worker-2"),
                ("Output credentials file", &out_arg),
                ("Owner GitHub login", "mkinney"),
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
    fn admin_cloudflare_and_login_interactive_confirm_on_pty() {
        let fx = Fixture::new();
        assert_eq!(fx.install(&[]).code, Some(0));
        let api = fx.cf.api_url();
        let lines_before = fx.cf.lines().len();

        let (code, text) = pty(
            &fx.home,
            &[("COOR_CF_API_URL", Path::new(&api))],
            &["admin", "--interactive"],
            &[
                ("Admin setup command", "cloudflare"),
                ("Cloudflare action", "teardown"),
                ("Worker name", WORKER),
                ("Type the Worker name", WORKER),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(
            text.contains("admin cloudflare: not confirmed; nothing changed"),
            "{text}"
        );
        assert_eq!(fx.cf.lines().len(), lines_before);
        assert!(!text.contains(&fx.token));

        let (code, text) = pty(
            &fx.home,
            &[("COOR_CF_API_URL", Path::new(&api))],
            &["admin", "cloudflare", "--dry-run", "--interactive"],
            &[
                ("Cloudflare action", "init"),
                ("Revoke bootstrap token", "no"),
            ],
        );
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains("/user/tokens/verify"), "{text}");
        assert!(!text.contains(&fx.token));

        let token = format!("FAKE-login-admin-{}", unique());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let reqs_bg = requests.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().map_while(Result::ok) {
                let Some(req) = super::common::cloudflare_wire::read_request(&mut stream) else {
                    break;
                };
                reqs_bg.lock().unwrap().push(req.line());
                let body = r#"{"login":"on"}"#;
                let _ = std::io::Write::write_all(
                    &mut stream,
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        let home = std::env::temp_dir().join(format!("coor-login-pty-{}", unique()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("config.toml"),
            format!("worker_url = \"{url}\"\nchannel = \"NeoTech/Camcraft\"\n"),
        )
        .unwrap();
        write_credentials(&home, &format!("admin_secret = \"{token}\"\n"), 0o600);

        let (code, text) = pty(
            &home,
            &[],
            &["admin", "login", "on", "--interactive"],
            &[
                ("Channel (owner/repo)", "NeoTech/Camcraft"),
                ("Write these settings?", "no"),
            ],
        );
        assert_eq!(code, Some(1), "{text}");
        assert!(requests.lock().unwrap().is_empty());
        assert!(!text.contains(&token));

        let (code, text) = pty(
            &home,
            &[],
            &["admin", "login", "on", "--interactive"],
            &[
                ("Channel (owner/repo)", "NeoTech/Camcraft"),
                ("Write these settings?", "yes"),
            ],
        );
        assert_eq!(code, Some(0), "{text}");
        assert!(text.lines().any(|l| l.trim() == "login: on"), "{text}");
        assert!(!text.contains(&token));
        let recorded = requests.lock().unwrap().clone();
        assert!(
            recorded
                .iter()
                .any(|r| r.contains("PUT ") && r.contains("login/config")),
            "{recorded:?}"
        );
        let _ = std::fs::remove_dir_all(&home);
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
