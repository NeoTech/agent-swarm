//! The runners route of the broker, as the CLI reads it (NeoTech/agent-swarm#304; docs/protocol.md, section 31).

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::CoorError;
use crate::http::{Client, ReplayPage};

/// The broker of one channel with one credential. A test gives its own.
pub(super) trait Broker {
    fn call(&self, operation: Value) -> Result<Value, CoorError>;
    fn replay(&self, after: u64, limit: u32) -> Result<ReplayPage, CoorError>;
}

impl Broker for Client {
    fn call(&self, operation: Value) -> Result<Value, CoorError> {
        self.post_json("runners", &operation)
    }

    fn replay(&self, after: u64, limit: u32) -> Result<ReplayPage, CoorError> {
        Client::replay(self, after, limit)
    }
}

/// Read one answer at the edge.
pub(super) fn read<T: DeserializeOwned>(value: Value) -> Result<T, CoorError> {
    serde_json::from_value(value)
        .map_err(|_| CoorError::Protocol("a runner answer has a wrong form".into()))
}

/// The code of a refusal of the broker, or "".
pub(super) fn code_of(err: &CoorError) -> &str {
    match err {
        CoorError::Refused { code, .. } => code,
        _ => "",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Settings {
    pub creator: Option<String>,
    pub labels: Vec<String>,
    pub protected_labels: Vec<String>,
    pub label_events: Vec<String>,
    pub max_per_host: u32,
    pub max_per_channel: u32,
    pub creates_per_hour: u32,
    pub wide_permission: bool,
    pub runner_group_id: u64,
}

/// A runner that a host asked for.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Request {
    pub id: String,
    pub name: String,
    pub host: String,
    pub labels: Vec<String>,
    pub expires_ms: u64,
    pub public_key: String,
}

/// A runner that started, or that ended and can still be on GitHub.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Entry {
    pub id: String,
    pub name: String,
    pub changed_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct LabelOrder {
    pub id: String,
    pub runner: String,
    pub change: String,
    pub labels: Vec<String>,
}

/// What the creating agent must do.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Work {
    pub now_ms: u64,
    pub settings: Settings,
    pub requests: Vec<Request>,
    pub started: Vec<Entry>,
    pub ended: Vec<Entry>,
    pub label_changes: Vec<LabelOrder>,
}

/// The answer to a request of a host.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Asked {
    pub id: String,
    pub name: String,
    pub labels: Vec<String>,
    pub expires_ms: u64,
    pub creator: String,
}

/// The cipher text of a pick-up.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Picked {
    pub name: String,
    pub labels: Vec<String>,
    pub expires_ms: u64,
    pub sender_key: String,
    pub nonce: String,
    pub ciphertext: String,
}

/// The state of one runner in the broker.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Row {
    pub name: String,
    pub host: String,
    pub labels: Vec<String>,
    pub state: String,
    pub outcome: Option<String>,
    pub code: Option<String>,
    pub clean: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Host {
    pub host: String,
    pub fingerprint: String,
    pub state: String,
    pub labels: Vec<String>,
    pub protected_labels: Vec<String>,
    pub max: Option<u32>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Listed {
    pub name: String,
    pub status: String,
    pub busy: bool,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Inventory {
    pub at: Option<String>,
    pub runners: Vec<Listed>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct List {
    pub settings: Settings,
    pub hosts: Vec<Host>,
    pub runners: Vec<Row>,
    pub github: Inventory,
}

/// The state of one label change.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Changed {
    pub state: String,
    pub old: Option<Vec<String>>,
    pub new: Option<Vec<String>>,
    pub code: Option<String>,
}

pub(super) fn list(broker: &dyn Broker) -> Result<List, CoorError> {
    read(broker.call(json!({"op": "list"}))?)
}

pub(super) fn work(broker: &dyn Broker) -> Result<Work, CoorError> {
    read(broker.call(json!({"op": "work"}))?)
}
