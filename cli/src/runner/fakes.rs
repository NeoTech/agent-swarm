//! The fake broker and the fake GitHub of the runner tests (NeoTech/agent-swarm#304). No network; each secret is a fake.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use serde_json::{json, Value};

use super::broker::Broker;
use super::github::{Call, GitHub, Wire};
use super::seal::SecretKey;
use super::serve::{Maker, Memory};
use super::store::Store;
use crate::channel::Channel;
use crate::error::CoorError;
use crate::http::ReplayPage;

/// The base64 form of a config. It opens nothing.
pub(super) const FAKE_CONFIG: &str = "RkFLRS1jb25maWctZm9yLWEtdGVzdA==";
pub(super) const ID: &str = "00112233445566778899aabbccddeeff";

/// A broker that gives one `work` answer and keeps each order.
pub(super) struct FakeBroker {
    pub(super) work: Value,
    pub(super) orders: RefCell<Vec<Value>>,
    /// The refusal of one operation.
    pub(super) refuse: Option<(&'static str, u16, &'static str)>,
    pub(super) messages: RefCell<Vec<Value>>,
    pub(super) picked: RefCell<Value>,
}

impl FakeBroker {
    pub(super) fn new(work: Value) -> FakeBroker {
        FakeBroker {
            work,
            orders: RefCell::default(),
            refuse: None,
            messages: RefCell::default(),
            picked: RefCell::new(Value::Null),
        }
    }

    pub(super) fn of(&self, op: &str) -> Vec<Value> {
        let orders = self.orders.borrow();
        orders.iter().filter(|o| o["op"] == op).cloned().collect()
    }
}

impl Broker for FakeBroker {
    fn call(&self, order: Value) -> Result<Value, CoorError> {
        self.orders.borrow_mut().push(order.clone());
        let op = order["op"].as_str().unwrap();
        if let Some((name, status, code)) = self.refuse.filter(|refuse| refuse.0 == op) {
            return Err(CoorError::Refused {
                status,
                code: code.into(),
                message: name.into(),
            });
        }
        Ok(match op {
            "work" => self.work.clone(),
            "pickup" => self.picked.borrow().clone(),
            "status" => {
                json!({"name": "coor-a", "host": "h", "labels": [], "state": "requested", "outcome": null, "code": null, "clean": false})
            }
            _ => json!({}),
        })
    }

    fn replay(&self, _after: u64, _limit: u32) -> Result<ReplayPage, CoorError> {
        Ok(ReplayPage {
            messages: self.messages.borrow().clone(),
            last_seq: 1,
            inbox_after: None,
            gap: None,
        })
    }
}

/// A GitHub with the answers of one public repository of a person.
pub(super) struct FakeGitHub {
    pub(super) calls: RefCell<Vec<(Call, Option<Value>)>>,
    pub(super) runners: RefCell<Vec<Value>>,
    pub(super) policy: &'static str,
    pub(super) workflow: &'static str,
    pub(super) private: bool,
    pub(super) owner: &'static str,
    pub(super) group_count: u64,
    pub(super) new_runner: Cell<u16>,
    pub(super) delete: Cell<u16>,
}

impl Default for FakeGitHub {
    fn default() -> FakeGitHub {
        FakeGitHub {
            calls: RefCell::default(),
            runners: RefCell::default(),
            policy: "all_external_contributors",
            workflow: "on: workflow_dispatch\njobs:\n  a:\n    runs-on: pr-test\n",
            private: false,
            owner: "User",
            group_count: 1,
            new_runner: Cell::new(201),
            delete: Cell::new(204),
        }
    }
}

impl FakeGitHub {
    pub(super) fn did(&self, what: impl Fn(&Call) -> bool) -> Vec<Option<Value>> {
        let calls = self.calls.borrow();
        calls
            .iter()
            .filter(|(call, _)| what(call))
            .map(|(_, body)| body.clone())
            .collect()
    }

    pub(super) fn changes(&self) -> usize {
        let channel = channel();
        self.did(|call| call.route(&channel).0 != "GET").len()
    }

    pub(super) fn with_runner(self, name: &str, labels: &[&str]) -> FakeGitHub {
        self.runners.borrow_mut().push(runner(9, name, labels));
        self
    }
}

pub(super) fn runner(id: u64, name: &str, labels: &[&str]) -> Value {
    let mut all = vec![json!({"name": "self-hosted", "type": "read-only"})];
    all.extend(
        labels
            .iter()
            .map(|name| json!({"name": name, "type": "custom"})),
    );
    json!({"id": id, "name": name, "os": "linux", "status": "online", "busy": false, "labels": all})
}

impl Wire for FakeGitHub {
    fn send(&self, call: &Call, body: Option<&Value>) -> Result<(u16, String), ()> {
        self.calls.borrow_mut().push((call.clone(), body.cloned()));
        let full_name = "Example/Repo";
        let names = |body: Option<&Value>| -> Vec<String> {
            serde_json::from_value(body.unwrap()["labels"].clone()).unwrap()
        };
        let answer = match call {
            Call::Repository => {
                json!({"full_name": full_name, "private": self.private, "owner": {"type": self.owner}})
            }
            Call::ForkPolicy => json!({"approval_policy": self.policy}),
            Call::Workflows => {
                json!([{"name": "a.yml", "type": "file"}, {"name": "README.md", "type": "file"}])
            }
            Call::Workflow(_) => return Ok((200, self.workflow.into())),
            Call::Group(_) => json!({"visibility": "selected"}),
            Call::GroupRepositories(_) => {
                json!({"total_count": self.group_count, "repositories": [{"full_name": full_name}]})
            }
            Call::Runners(..) => json!({"total_count": 0, "runners": *self.runners.borrow()}),
            Call::NewRunner(_) => match self.new_runner.get() {
                0 => return Err(()),
                201 => json!({"runner": {"id": 5}, "encoded_jit_config": FAKE_CONFIG}),
                status => return Ok((status, format!("{{\"message\":\"{FAKE_CONFIG}\"}}"))),
            },
            Call::DeleteRunner(_, id) => {
                let status = self.delete.get();
                if status == 204 {
                    self.runners.borrow_mut().retain(|r| r["id"] != *id);
                }
                return Ok((status, String::new()));
            }
            Call::Labels(_, id) => {
                let runners = self.runners.borrow();
                json!({"labels": runners.iter().find(|r| r["id"] == *id).unwrap()["labels"]})
            }
            Call::AddLabels(_, id) | Call::SetLabels(_, id) => {
                let mut runners = self.runners.borrow_mut();
                let found = runners.iter_mut().find(|r| r["id"] == *id).unwrap();
                let mut all: Vec<String> = match call {
                    Call::AddLabels(..) => custom(found),
                    _ => Vec::new(),
                };
                all.extend(names(body));
                let all: Vec<&str> = all.iter().map(String::as_str).collect();
                *found = runner(*id, found["name"].as_str().unwrap(), &all);
                json!({"labels": found["labels"]})
            }
        };
        Ok((200, answer.to_string()))
    }
}

pub(super) fn custom(runner: &Value) -> Vec<String> {
    let labels = runner["labels"].as_array().unwrap();
    labels
        .iter()
        .filter(|label| label["type"] == "custom")
        .map(|label| label["name"].as_str().unwrap().into())
        .collect()
}

pub(super) fn channel() -> Channel {
    Channel::parse("example/repo").unwrap()
}

pub(super) fn work(change: impl FnOnce(&mut Value)) -> Value {
    let mut work = json!({
        "now_ms": 10_000_000_u64,
        "settings": {
            "creator": "maker", "labels": ["pr-test", "cut"], "protected_labels": ["cut"],
            "label_events": ["workflow_dispatch"], "max_per_host": 2, "max_per_channel": 8,
            "creates_per_hour": 30, "wide_permission": true, "runner_group_id": 7,
        },
        "requests": [], "started": [], "ended": [], "label_changes": [],
    });
    change(&mut work);
    work
}

pub(super) fn asks(work: &mut Value, host: &SecretKey) {
    work["requests"] = json!([{
        "id": ID, "name": "coor-host-one-01", "host": "host-one", "labels": ["pr-test"],
        "runner_id": null, "changed_ms": 1, "expires_ms": 99_u64, "public_key": host.public(),
    }]);
}

pub(super) fn orders(work: &mut Value, change: &str, labels: &[&str]) {
    work["label_changes"] =
        json!([{"id": ID, "runner": "nm-01", "change": change, "labels": labels}]);
}

pub(super) struct Home(PathBuf);

impl Home {
    pub(super) fn new(name: &str) -> Home {
        let path =
            std::env::temp_dir().join(format!("coor-runner-pass-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Home(path)
    }

    pub(super) fn store(&self) -> Store {
        Store::new(&self.0, &channel())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One pass of the creating agent. Returns the text for the operator.
pub(super) fn pass(
    home: &Home,
    broker: &FakeBroker,
    github: &FakeGitHub,
) -> (Result<(), CoorError>, String) {
    pass_again(home, broker, github, &mut Memory::default())
}

/// One more pass of a creating agent that remembers the last one.
pub(super) fn pass_again(
    home: &Home,
    broker: &FakeBroker,
    github: &FakeGitHub,
    memory: &mut Memory,
) -> (Result<(), CoorError>, String) {
    let (channel, store) = (channel(), home.store());
    let maker = Maker {
        broker,
        github: GitHub { wire: github },
        channel: &channel,
        store: &store,
        key: store.key_or_new().unwrap(),
    };
    let mut diag = Vec::new();
    let result = maker.pass(memory, &mut diag);
    let text = String::from_utf8(diag).unwrap();
    assert!(!text.contains(FAKE_CONFIG), "{text}");
    (result, text)
}

pub(super) fn pin(home: &Home, key: &SecretKey) {
    home.store()
        .change_pins(|pins| drop(pins.hosts.insert("host-one".into(), key.fingerprint())))
        .unwrap();
}

/// The unlock message that the broker makes from a `put`.
pub(super) fn unlock(put: &Value, from: &str) -> Value {
    let secret = &put["secret"];
    let text = |key: &str| secret[key].as_str().unwrap().to_string();
    json!({
        "seq": 1, "kind": "event", "event": "runner_secret", "from": from, "to": "host-one",
        "body": format!("v1 {ID} {} {} {}", text("ephemeral_key"), text("wrap_nonce"), text("wrapped_key")),
    })
}
