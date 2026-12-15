//! `--interactive` tests for `coor admin` (cloudflare, login) of
//! NeoTech/agent-swarm#498, on a Unix pseudo-terminal.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(unix)]

mod common;

use std::path::Path;

use common::install::{Fixture, WORKER};
use common::pty::pty;
use common::run::write_credentials;
use common::unique;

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
            ("Delete this Worker?", "no"),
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
            let Some(req) = common::cloudflare_wire::read_request(&mut stream) else {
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

/// #505 review: `--confirm` matched the default name when the flags were
/// read. A different Worker name typed at the prompt must be checked again,
/// so the "type the Worker name" question must come before the delete.
#[test]
fn teardown_confirm_flag_is_checked_again_after_the_name_prompt() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    let api = fx.cf.api_url();
    let lines_before = fx.cf.lines().len();
    let other = "other-broker";

    let (code, text) = pty(
        &fx.home,
        &[("COOR_CF_API_URL", Path::new(&api))],
        &[
            "admin",
            "cloudflare",
            "teardown",
            "--confirm",
            WORKER,
            "--interactive",
        ],
        &[
            ("Worker name", other),
            ("Type the Worker name", other),
            ("Delete this Worker?", "no"),
        ],
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains(&format!(
            "Type the Worker name '{other}' to confirm teardown"
        )),
        "{text}"
    );
    assert_eq!(fx.cf.lines().len(), lines_before);

    // The same name as --confirm needs no second check. With no action,
    // --confirm fits only teardown, so the action is not asked. It also fits
    // only `cloudflare` (#505 re-review), so the command is not asked.
    let (code, text) = pty(
        &fx.home,
        &[("COOR_CF_API_URL", Path::new(&api))],
        &["admin", "--confirm", WORKER, "--interactive"],
        &[("Worker name", WORKER), ("Delete this Worker?", "no")],
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(!text.contains("Admin setup command"), "{text}");
    assert!(!text.contains("Cloudflare action"), "{text}");
    assert!(!text.contains("Type the Worker name"), "{text}");
    assert!(text.contains("worker"), "{text}");
    assert_eq!(fx.cf.lines().len(), lines_before);
    assert!(!text.contains(&fx.token));
}
