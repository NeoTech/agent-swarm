//! Admin login commands against local HTTP mocks, from issue #77 and docs/protocol.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::cloudflare_wire::{read_request, Recorded};
use common::install::{fake_token, temp_dir};
use common::run::coor;
use serde_json::json;

struct Mock {
    home: PathBuf,
    url: String,
    calls: Arc<Mutex<Vec<Recorded>>>,
    token: String,
}

impl Mock {
    fn new(cloudflare: bool, fail: bool) -> Self {
        let home = temp_dir("admin-login");
        let token = fake_token();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let calls = Arc::new(Mutex::new(Vec::new()));
        if cloudflare {
            common::run::write_secret_fixture(
                &home.join("cloudflare.json"),
                &json!([{"name":"test","kind":"deploy","account_id":"0123456789abcdef0123456789abcdef","api_token":token}]).to_string(),
                0o600,
            );
        } else {
            common::run::write_credentials(&home, &format!("admin_secret = \"{token}\"\n"), 0o600);
            std::fs::write(
                home.join("config.toml"),
                format!("worker_url = \"{url}\"\nchannel = \"example/ignored\"\n"),
            )
            .unwrap();
        }
        let shared = calls.clone();
        let expected = token.clone();
        std::thread::spawn(move || {
            let mut login = "off".to_string();
            for mut stream in listener.incoming().map_while(Result::ok) {
                let Some(request) = read_request(&mut stream) else {
                    break;
                };
                assert!(
                    request.header("authorization") == Some(format!("Bearer {expected}").as_str())
                );
                assert_eq!(
                    request.header("user-agent"),
                    Some(coor::http::user_agent().as_str())
                );
                let (status, value) = if cloudflare {
                    assert_eq!(request.method, "PUT");
                    assert_eq!(request.path, "/accounts/0123456789abcdef0123456789abcdef/workers/scripts/custom-broker/secrets");
                    let body = request.json();
                    assert_eq!(body["type"], "secret_text");
                    if fail {
                        (
                            400,
                            json!({"success":false,"errors":[{"code":1000,"message":body["text"]}]}),
                        )
                    } else {
                        // A malicious success response must not reach the terminal.
                        (200, json!({"success":true,"result":body}))
                    }
                } else {
                    assert_eq!(request.path, "/v1/channels/example/project/login/config");
                    assert_eq!(request.header("coor-protocol"), Some("1"));
                    if request.method == "PUT" {
                        login = request.json()["login"].as_str().unwrap().to_string();
                    } else {
                        assert_eq!(request.method, "GET");
                        assert!(request.body.is_empty());
                    }
                    if fail {
                        (
                            403,
                            json!({"error":{"code":"forbidden","message":expected}}),
                        )
                    } else {
                        (200, json!({"login":login}))
                    }
                };
                shared.lock().unwrap().push(request);
                let body = value.to_string();
                let _ = write!(stream, "HTTP/1.1 {status} Mock\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Self {
            home,
            url,
            calls,
            token,
        }
    }

    fn env(&self, key: &str) -> Option<String> {
        match key {
            "COOR_HOME" => Some(self.home.to_string_lossy().into_owned()),
            "COOR_CF_API_URL" => Some(self.url.clone()),
            _ => None,
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = TcpStream::connect(self.url.trim_start_matches("http://"));
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_string()).collect()
}

#[test]
fn login_help_is_available() {
    let home = temp_dir("admin-login-help");
    let result = coor(&home, &["admin", "login", "--help"]);
    assert_eq!(result.code, Some(0));
    assert!(result.stdout.contains("--rotate-secret"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn setup_stores_both_secrets_without_output_or_local_file_changes() {
    let mock = Mock::new(true, false);
    let client = fake_token().replace('-', "_");
    let secret = fake_token();
    let before = std::fs::read(mock.home.join("cloudflare.json")).unwrap();
    let mut answers = [client.clone(), secret.clone()].into_iter();
    let mut prompts = Vec::new();
    let mut out = Vec::new();
    let mut diag = Vec::new();
    coor::install::admin_login::run_with_prompt(
        &words(&[
            "login",
            "setup",
            "--name",
            "custom-broker",
            "--account",
            "test",
        ]),
        &|key| mock.env(key),
        &mut out,
        &mut diag,
        &mut |prompt| {
            prompts.push(prompt.to_string());
            Ok(answers.next().unwrap())
        },
    )
    .unwrap();
    assert_eq!(prompts.len(), 2);
    let calls = mock.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    for (call, name, value) in [
        (&calls[0], "COOR_GITHUB_CLIENT_ID", &client),
        (&calls[1], "COOR_GITHUB_CLIENT_SECRET", &secret),
    ] {
        let body = call.json();
        assert_eq!(body["name"], name);
        assert!(body["text"].as_str() == Some(value));
    }
    let shown = format!(
        "{}{}",
        String::from_utf8(out).unwrap(),
        String::from_utf8(diag).unwrap()
    );
    for value in [&client, &secret, &mock.token] {
        assert!(!shown.contains(value));
    }
    assert!(std::fs::read(mock.home.join("cloudflare.json")).unwrap() == before);
    assert_eq!(std::fs::read_dir(&mock.home).unwrap().count(), 1);
}

#[test]
fn rotation_prompts_for_only_the_secret_and_scrubs_cloudflare_errors() {
    for fail in [false, true] {
        let mock = Mock::new(true, fail);
        let secret = fake_token();
        let mut count = 0;
        let mut out = Vec::new();
        let mut diag = Vec::new();
        let result = coor::install::admin_login::run_with_prompt(
            &words(&[
                "login",
                "setup",
                "--rotate-secret",
                "--name",
                "custom-broker",
            ]),
            &|key| mock.env(key),
            &mut out,
            &mut diag,
            &mut |_| {
                count += 1;
                Ok(secret.clone())
            },
        );
        assert_eq!(result.is_err(), fail);
        assert_eq!(count, 1);
        let calls = mock.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].json()["name"], "COOR_GITHUB_CLIENT_SECRET");
        let shown = format!(
            "{result:?}{}{}",
            String::from_utf8(out).unwrap(),
            String::from_utf8(diag).unwrap()
        );
        assert!(!shown.contains(&secret));
        assert!(!shown.contains(&mock.token));
    }
}

#[test]
fn invalid_options_and_prompt_values_make_no_cloudflare_calls() {
    let mock = Mock::new(true, false);
    for args in [
        vec!["login", "setup", "--name", "../bad"],
        vec!["login", "status", "example/project", "--rotate-secret"],
        vec!["login", "setup", "--client-secret", "forbidden"],
        vec!["login", "on", "invalid"],
    ] {
        let result = coor::install::admin_login::run_with_prompt(
            &words(&args),
            &|key| mock.env(key),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut |_| panic!("invalid arguments must not prompt"),
        );
        assert!(result.is_err());
    }
    for invalid in ["", "has space", "bad\nline"] {
        let result = coor::install::admin_login::run_with_prompt(
            &words(&["login", "setup"]),
            &|key| mock.env(key),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut |_| Ok(invalid.to_string()),
        );
        assert!(result.is_err());
    }
    assert!(mock.calls.lock().unwrap().is_empty());
}

#[test]
fn on_off_and_status_use_admin_settings_and_print_saved_values() {
    let mock = Mock::new(false, false);
    for (action, expected) in [
        ("status", "off"),
        ("on", "on"),
        ("status", "on"),
        ("off", "off"),
        ("status", "off"),
    ] {
        let result = coor(&mock.home, &["admin", "login", action, "example/project"]);
        assert_eq!(result.code, Some(0), "admin login command failed");
        assert_eq!(result.stdout.trim(), format!("login: {expected}"));
        assert!(!result.stdout.contains(&mock.token));
        assert!(!result.stderr.contains(&mock.token));
    }
    assert_eq!(mock.calls.lock().unwrap().len(), 5);
}

#[test]
fn broker_refusal_does_not_print_the_admin_secret() {
    let mock = Mock::new(false, true);
    let result = coor(&mock.home, &["admin", "login", "on", "example/project"]);
    assert_eq!(result.code, Some(1));
    assert!(!result.stdout.contains(&mock.token));
    assert!(!result.stderr.contains(&mock.token));
}

#[cfg(unix)]
#[test]
fn console_prompt_disables_echo_and_restores_terminal_state() {
    let mock = Mock::new(true, false);
    let output = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/common/hidden_prompt.py"
        ))
        .arg(env!("CARGO_BIN_EXE_coor"))
        .arg(&mock.home)
        .arg(&mock.url)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "hidden prompt verification failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(mock.calls.lock().unwrap().len(), 2);
}
