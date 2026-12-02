//! CLI tests for NeoTech/agent-swarm#40 using the documented Cloudflare API paths on a loopback mock.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::cloudflare_wire::{read_request, Recorded};
#[cfg(unix)]
use common::install::set_mode;
use common::install::{fake_token, find_leak, temp_dir};
use common::run::{coor_command, finish, hold_lock, Run};
use serde_json::{json, Value};

const ACCOUNT: &str = "00000000000000000000000000000001";
const GROUP: &str = "00000000000000000000000000000002";
const BOOT: &str = "00000000000000000000000000000003";
const DEPLOY: &str = "00000000000000000000000000000004";
const ROTATED: &str = "00000000000000000000000000000005";
const ACCOUNTS: &str = "/accounts?page=1&per_page=50";
const GROUPS: &str = "/user/tokens/permission_groups";
const VERIFY: &str = "/user/tokens/verify";
const TOKENS: &str = "/user/tokens";

#[derive(Default)]
struct State {
    lines: Vec<String>,
    has_boot: bool,
    created: usize,
    deleted_tokens: Vec<String>,
    worker_deleted: bool,
    multiple_accounts: bool,
    lose_delete_reply: bool,
    fail_verify: bool,
}

struct Mock {
    url: String,
    home: PathBuf,
    secrets: Arc<[String; 3]>,
    state: Arc<Mutex<State>>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        let addr = self.url.trim_start_matches("http://");
        let _ = TcpStream::connect(addr);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn answer(status: u16, payload: Value) -> (u16, Value) {
    (
        status,
        if status == 200 {
            json!({"success": true, "result": payload})
        } else {
            json!({"success": false, "errors": [{"code": 1000, "message": payload}]})
        },
    )
}

fn route(state: &mut State, req: &Recorded, secrets: &[String; 3]) -> (u16, Value) {
    let auth = req.header("authorization");
    let presented = secrets
        .iter()
        .position(|secret| auth == Some(&format!("Bearer {secret}")));
    let id = match presented {
        Some(0) if state.has_boot => BOOT,
        Some(1) if state.created >= 1 => DEPLOY,
        Some(2) if state.created >= 2 => ROTATED,
        _ => return answer(403, json!(secrets[0])),
    };
    if state.deleted_tokens.iter().any(|deleted| deleted == id) {
        return answer(403, json!(secrets[0]));
    }
    let scripts = format!("/accounts/{ACCOUNT}/workers/scripts");
    let worker = format!("{scripts}/coor-broker");
    let (status, result) = match (req.method.as_str(), req.path.as_str()) {
        ("GET", ACCOUNTS) if id == BOOT => {
            let mut list = vec![json!({"id": ACCOUNT, "name": "test"})];
            if state.multiple_accounts {
                list.push(json!({"id": GROUP, "name": "other"}));
            }
            (200, json!(list))
        }
        ("GET", GROUPS) if id == BOOT => (
            200,
            json!([
                {"id": GROUP, "name": "Workers Scripts Write", "scopes": ["com.cloudflare.api.account"]},
                {"id": BOOT, "name": "API Tokens Write", "scopes": ["com.cloudflare.api.user"]}
            ]),
        ),
        ("POST", TOKENS) if id == BOOT => {
            let body = req.json();
            assert_eq!(body["name"], "coor-test-deploy");
            assert!(body["expires_on"]
                .as_str()
                .is_some_and(coor::install::clock::is_utc_text));
            assert_eq!(
                body["policies"],
                json!([{
                    "effect": "allow",
                    "permission_groups": [{"id": GROUP}],
                    "resources": {format!("com.cloudflare.api.account.{ACCOUNT}"): "*"}
                }])
            );
            state.created += 1;
            let new_id = if state.created == 1 { DEPLOY } else { ROTATED };
            (200, json!({"id": new_id, "value": secrets[state.created]}))
        }
        ("GET", VERIFY) if state.fail_verify && id != BOOT => {
            state.fail_verify = false;
            (503, json!(secrets[0]))
        }
        ("GET", VERIFY) => (
            200,
            json!({"id": id, "status": "active", "expires_on": "2030-01-01T00:00:00Z"}),
        ),
        ("DELETE", path) if path.starts_with("/user/tokens/") && id == BOOT => {
            let deleted = path.trim_start_matches("/user/tokens/");
            if state.lose_delete_reply {
                state.lose_delete_reply = false;
                state.deleted_tokens.push(deleted.into());
                (503, json!(secrets[1]))
            } else if state.deleted_tokens.iter().any(|id| id == deleted) {
                (404, json!("not found"))
            } else {
                state.deleted_tokens.push(deleted.into());
                (200, json!({"id": deleted}))
            }
        }
        ("GET", path) if path == scripts && id != BOOT => (
            200,
            if state.worker_deleted {
                json!([])
            } else {
                json!([{"id": "coor-broker"}])
            },
        ),
        ("GET", path) if path == format!("{worker}/deployments") && id != BOOT => (
            200,
            json!({"deployments": [{"versions": [{"version_id": "v-1", "percentage": 100}]}]}),
        ),
        ("GET", path) if path == format!("{worker}/versions/v-1") && id != BOOT => (
            200,
            json!({"resources": {"bindings": [{"type": "plain_text", "name": "COOR_VERSION", "text": "0.1.0-dev.77"}]}}),
        ),
        ("DELETE", path) if path == worker && id != BOOT => {
            state.worker_deleted = true;
            return (200, Value::Null);
        }
        _ => (403, json!(secrets[2])),
    };
    answer(status, result)
}

impl Mock {
    fn new(with_id: bool) -> Self {
        let home = temp_dir("cloudflare-admin");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let secrets = Arc::new([fake_token(), fake_token(), fake_token()]);
        let state = Arc::new(Mutex::new(State {
            has_boot: true,
            ..State::default()
        }));
        let mut entry = json!({"name": "test", "api_token": secrets[0]});
        if with_id {
            entry["account_id"] = json!(ACCOUNT);
        }
        let mock = Self {
            url,
            home,
            secrets,
            state,
        };
        mock.write(&json!([entry]));
        let state = mock.state.clone();
        let secrets = mock.secrets.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().map_while(Result::ok) {
                let Some(req) = read_request(&mut stream) else {
                    break;
                };
                let mut state = state.lock().unwrap();
                state.lines.push(req.line());
                let (status, result) = route(&mut state, &req, &secrets);
                let body = if result.is_null() {
                    String::new()
                } else {
                    result.to_string()
                };
                let _ = write!(stream, "HTTP/1.1 {status} Mock\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        mock
    }

    fn write(&self, entries: &Value) {
        let path = self.home.join("cloudflare.json");
        common::run::write_secret_fixture(&path, &entries.to_string(), 0o600);
    }

    fn entries(&self) -> Value {
        let data = std::fs::read(self.home.join("cloudflare.json")).unwrap();
        serde_json::from_slice(&data).unwrap_or_else(|_| panic!("invalid credential file"))
    }

    fn run(&self, args: &[&str], expected: i32) -> Run {
        let mut words = vec!["admin", "cloudflare"];
        words.extend_from_slice(args);
        let result = finish(
            coor_command(&self.home, &words)
                .env("COOR_CF_API_URL", &self.url)
                .env("HOME", &self.home)
                .env("USERPROFILE", &self.home)
                .spawn()
                .unwrap(),
        );
        let secrets = self
            .secrets
            .each_ref()
            .map(|secret| ("generated mock token", secret.as_str()));
        assert!(find_leak(
            &[("stdout", &result.stdout), ("stderr", &result.stderr)],
            &secrets
        )
        .is_none());
        assert_eq!(result.code, Some(expected), "{}", result.stderr);
        result
    }
}

#[test]
fn init_discovers_the_account_and_revokes_bootstrap_after_verification() {
    let mock = Mock::new(false);
    mock.run(&["init", "--revoke-bootstrap"], 0);
    let state = mock.state.lock().unwrap();
    assert_eq!(
        state.lines,
        [
            format!("GET {ACCOUNTS}"),
            format!("GET {GROUPS}"),
            format!("POST {TOKENS}"),
            format!("GET {VERIFY}"),
            format!("GET {VERIFY}"),
            format!("GET {VERIFY}"),
            format!("DELETE {TOKENS}/{BOOT}")
        ]
    );
    let entries = mock.entries();
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["token_id"], DEPLOY);
    assert_eq!(entries[0]["account_id"], ACCOUNT);
    #[cfg(unix)]
    assert_eq!(
        common::install::mode_of(&mock.home.join("cloudflare.json")),
        0o600
    );
}

#[test]
fn ambiguous_accounts_refuse_before_creation_and_named_account_works() {
    let mock = Mock::new(false);
    mock.state.lock().unwrap().multiple_accounts = true;
    mock.run(&["init"], 2);
    assert_eq!(mock.state.lock().unwrap().created, 0);
    mock.run(&["init", "--account", "test"], 0);
}

#[test]
fn rotation_retries_verification_and_revocation_without_creating_another_token() {
    let mock = Mock::new(true);
    mock.run(&["init"], 0);
    let account = coor::install::cf_credentials::load(&mock.home, None, &mut Vec::new()).unwrap();
    assert!(account.token.authorization() == format!("Bearer {}", mock.secrets[1]));
    mock.state.lock().unwrap().fail_verify = true;
    mock.run(&["rotate"], 1);
    assert_eq!(mock.entries()[1]["token_id"], DEPLOY);
    assert!(mock.state.lock().unwrap().deleted_tokens.is_empty());
    mock.state.lock().unwrap().lose_delete_reply = true;
    mock.run(&["rotate"], 1);
    assert_eq!(mock.entries()[1]["token_id"], ROTATED);
    assert_eq!(mock.entries()[1]["previous_token_id"], DEPLOY);
    mock.run(&["rotate"], 0);
    assert!(mock.entries()[1].get("previous_token_id").is_none());
    let state = mock.state.lock().unwrap();
    assert_eq!(state.created, 2);
    assert_eq!(state.deleted_tokens, [DEPLOY]);
}

#[test]
fn dry_runs_make_no_calls_and_teardown_requires_the_exact_name() {
    let mock = Mock::new(true);
    let init = mock.run(&["init", "--dry-run", "--revoke-bootstrap"], 0);
    assert!(init.stdout.contains("POST /user/tokens\n"));
    assert!(!mock.home.join("cloudflare.lock").exists());
    assert!(mock.state.lock().unwrap().lines.is_empty());
    mock.run(&["init"], 0);
    let count = mock.state.lock().unwrap().lines.len();
    for (args, prefix) in [
        (vec!["rotate", "--dry-run"], "GET /user/tokens/verify"),
        (vec!["status", "--dry-run"], "GET /user/tokens/verify"),
        (
            vec!["teardown", "--dry-run", "--confirm", "coor-broker"],
            "DELETE /accounts/",
        ),
    ] {
        let output = mock.run(&args, 0);
        assert!(output.stdout.starts_with(prefix));
        assert!(output
            .stdout
            .lines()
            .all(|line| line.split_whitespace().count() == 2));
    }
    mock.run(&["teardown"], 2);
    mock.run(&["teardown", "--confirm", "coor-other"], 2);
    assert_eq!(mock.state.lock().unwrap().lines.len(), count);
    let status = mock.run(&["status"], 0);
    for text in [
        "Workers Scripts Write",
        "API Tokens Write",
        "2030-01-01T00:00:00Z",
        "0.1.0-dev.77",
    ] {
        assert!(status.stdout.contains(text));
    }
    mock.run(&["teardown", "--confirm", "coor-broker"], 0);
    assert!(mock.state.lock().unwrap().worker_deleted);
}

#[cfg(unix)]
#[test]
fn admin_refuses_credentials_with_loose_permissions() {
    let mock = Mock::new(true);
    set_mode(&mock.home, 0o755);
    mock.run(&["init"], 2);
    set_mode(&mock.home, 0o700);
    set_mode(&mock.home.join("cloudflare.json"), 0o644);
    mock.run(&["init"], 2);
    assert!(mock.state.lock().unwrap().lines.is_empty());
}

#[test]
fn admin_refuses_a_concurrent_credential_change() {
    let mock = Mock::new(true);
    // An explicit hold and release: a plain drop can leave the lock with a
    // process that a different test starts at the same time (#223).
    let lock = hold_lock(&mock.home.join("cloudflare.lock"));
    let refused = mock.run(&["init"], 1);
    assert!(
        refused
            .stderr
            .contains("cannot lock the Cloudflare credentials"),
        "{}",
        refused.stderr
    );
    assert!(mock.state.lock().unwrap().lines.is_empty());
    // The copy stands for a process of a different test that has not
    // reached its exec yet. A plain drop failed here on the runner.
    let copy = lock.copy();
    lock.release();
    mock.run(&["init"], 0);
    drop(copy);
}
