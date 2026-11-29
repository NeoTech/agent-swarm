//! A local mock of the Cloudflare REST API for the `coor install` tests: it records each request and keeps scripts, versions and deployments in memory. Routes from https://developers.cloudflare.com/api/resources/workers/. No network and no real account.

use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::cloudflare_wire::{parse_multipart, read_request};
pub use super::cloudflare_wire::{Part, Recorded};

pub const ACCOUNT_ID: &str = "0123456789abcdef0123456789abcdef";
pub const SUBDOMAIN: &str = "mock-team";

#[derive(Clone, Default)]
pub struct Version {
    pub id: String,
    /// Each binding. A secret keeps its text here; an answer never has it.
    pub bindings: Vec<Value>,
}

#[derive(Default)]
pub struct Script {
    pub migration_tag: Option<String>,
    pub versions: Vec<Version>,
    /// The version id of each deployment. The last one is active.
    pub deployments: Vec<String>,
    pub subdomain_enabled: bool,
    /// The parts of each upload.
    pub uploads: Vec<Vec<Part>>,
}

impl Script {
    pub fn active(&self) -> &Version {
        let id = self.deployments.last().expect("a deployment");
        self.versions
            .iter()
            .find(|v| &v.id == id)
            .expect("the active version")
    }

    fn add_version(&mut self, bindings: Vec<Value>) {
        let id = format!("00000000-0000-4000-8000-{:012}", self.versions.len() + 1);
        self.versions.push(Version {
            id: id.clone(),
            bindings,
        });
        self.deployments.push(id);
    }

    pub fn var(&self, name: &str) -> Option<String> {
        self.active()
            .bindings
            .iter()
            .find(|b| b["name"] == name)
            .and_then(|b| b["text"].as_str())
            .map(str::to_string)
    }

    /// Change a plain-text binding of the active version (a test seed).
    pub fn set_var(&mut self, name: &str, text: &str) {
        let id = self.active().id.clone();
        let version = self.versions.iter_mut().find(|v| v.id == id).unwrap();
        version.bindings.retain(|b| b["name"] != name);
        version
            .bindings
            .push(json!({"type": "plain_text", "name": name, "text": text}));
    }
}

#[derive(Default)]
pub struct State {
    token: String,
    pub requests: Mutex<Vec<Recorded>>,
    pub scripts: Mutex<HashMap<String, Script>>,
    /// The next request whose path ends with this text gets this error.
    pub fail: Mutex<Option<(String, u16, Value)>>,
    stop: AtomicBool,
}

pub struct Cloudflare {
    pub addr: SocketAddr,
    pub state: Arc<State>,
}

impl Drop for Cloudflare {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

impl Cloudflare {
    /// Start the mock. It accepts only `token`.
    pub fn start(token: &str) -> Cloudflare {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(State {
            token: token.to_string(),
            ..State::default()
        });
        let shared = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(mut stream) = conn {
                    let state = shared.clone();
                    std::thread::spawn(move || {
                        if let Some(request) = read_request(&mut stream) {
                            let (status, body) = route(&state, &request);
                            state.requests.lock().unwrap().push(request);
                            let text = body.to_string();
                            let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                        }
                    });
                }
            }
        });
        Cloudflare { addr, state }
    }

    /// The value for COOR_CF_API_URL.
    pub fn api_url(&self) -> String {
        format!("http://{}/client/v4", self.addr)
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.state.requests.lock().unwrap().clone()
    }

    /// `METHOD path` of each request, without the `/client/v4` prefix.
    pub fn lines(&self) -> Vec<String> {
        self.requests().iter().map(Recorded::line).collect()
    }

    pub fn with_script<T>(&self, name: &str, read: impl FnOnce(&mut Script) -> T) -> T {
        read(
            self.state
                .scripts
                .lock()
                .unwrap()
                .get_mut(name)
                .expect("the script"),
        )
    }

    pub fn fail_next(&self, path_end: &str, status: u16, error: Value) {
        *self.state.fail.lock().unwrap() = Some((path_end.to_string(), status, error));
    }
}

fn ok(result: Value) -> (u16, Value) {
    (
        200,
        json!({"success": true, "errors": [], "messages": [], "result": result}),
    )
}

fn error(status: u16, code: u64, message: &str) -> (u16, Value) {
    (
        status,
        json!({"success": false, "errors": [{"code": code, "message": message}], "messages": [], "result": null}),
    )
}

fn route(state: &State, request: &Recorded) -> (u16, Value) {
    if request.header("Authorization") != Some(format!("Bearer {}", state.token).as_str()) {
        return error(403, 10000, "Authentication error");
    }
    let mut fail = state.fail.lock().unwrap();
    if fail
        .as_ref()
        .is_some_and(|(end, _, _)| request.path.ends_with(end.as_str()))
    {
        let (_, status, body) = fail.take().unwrap();
        return (status, body);
    }
    drop(fail);
    let base = format!("/accounts/{ACCOUNT_ID}/workers/");
    let Some(rest) = request.path.strip_prefix(&base) else {
        return error(404, 7003, "Could not route to the path");
    };
    let words: Vec<&str> = rest.split('/').collect();
    let mut scripts = state.scripts.lock().unwrap();
    let missing = || error(404, 10007, "This Worker does not exist on your account.");
    match (request.method.as_str(), words.as_slice()) {
        ("GET", ["subdomain"]) => ok(json!({"subdomain": SUBDOMAIN})),
        ("GET", ["scripts"]) => ok(scripts
            .iter()
            .map(|(name, s)| json!({"id": name, "migration_tag": s.migration_tag}))
            .collect()),
        ("PUT", ["scripts", name]) => {
            let parts =
                parse_multipart(request.header("Content-Type").unwrap_or(""), &request.body);
            let Some(metadata) = parts
                .iter()
                .find(|p| p.name == "metadata")
                .and_then(|p| serde_json::from_slice::<Value>(&p.body).ok())
            else {
                return error(400, 10021, "no metadata part");
            };
            let script = scripts.entry(name.to_string()).or_default();
            if let Some(tag) = metadata["migrations"]["new_tag"].as_str() {
                if script.migration_tag.as_deref() == Some(tag) {
                    return error(412, 10079, "the migration tag precondition failed");
                }
                script.migration_tag = Some(tag.to_string());
            }
            let mut bindings = metadata["bindings"].as_array().cloned().unwrap_or_default();
            // keep_bindings: the secrets of the active version stay.
            if metadata["keep_bindings"]
                .as_array()
                .is_some_and(|kinds| kinds.contains(&json!("secret_text")))
                && !script.deployments.is_empty()
            {
                bindings.extend(
                    script
                        .active()
                        .bindings
                        .iter()
                        .filter(|b| b["type"] == "secret_text")
                        .cloned(),
                );
            }
            script.add_version(bindings);
            script.uploads.push(parts);
            ok(json!({"id": name}))
        }
        (method, ["scripts", name, tail @ ..]) => {
            let Some(script) = scripts.get_mut(*name) else {
                return missing();
            };
            match (method, tail) {
                ("GET", ["deployments"]) => ok(
                    json!({"deployments": script.deployments.iter().rev().map(|id| json!({"id": format!("deployment-of-{id}"), "strategy": "percentage", "versions": [{"version_id": id, "percentage": 100}]})).collect::<Vec<_>>()}),
                ),
                ("POST", ["deployments"]) => {
                    let id = request.json()["versions"][0]["version_id"]
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    if !script.versions.iter().any(|v| v.id == id) {
                        return error(404, 10211, "the version does not exist");
                    }
                    script.deployments.push(id);
                    ok(json!({}))
                }
                ("GET", ["versions", id]) => match script.versions.iter().find(|v| v.id == *id) {
                    Some(version) => {
                        let shown: Vec<Value> = version
                            .bindings
                            .iter()
                            .map(|b| {
                                if b["type"] == "secret_text" {
                                    json!({"type": "secret_text", "name": b["name"]})
                                } else {
                                    b.clone()
                                }
                            })
                            .collect();
                        ok(json!({"id": version.id, "resources": {"bindings": shown}}))
                    }
                    None => error(404, 10211, "the version does not exist"),
                },
                ("PUT", ["secrets"]) => {
                    let secret = request.json();
                    let mut bindings = script.active().bindings.clone();
                    bindings.retain(|b| b["name"] != secret["name"]);
                    bindings.push(secret.clone());
                    script.add_version(bindings);
                    ok(json!({"name": secret["name"], "type": "secret_text"}))
                }
                ("POST", ["subdomain"]) => {
                    script.subdomain_enabled = request.json()["enabled"] == true;
                    ok(json!({"enabled": script.subdomain_enabled}))
                }
                _ => error(404, 7003, "Could not route to the path"),
            }
        }
        _ => error(404, 7003, "Could not route to the path"),
    }
}
