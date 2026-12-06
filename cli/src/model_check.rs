//! The `[model]` table of config.toml and the endpoint check of a local model agent (NeoTech/agent-swarm#355): TCP connect, then `GET /v1/models` of the OpenAI-compatible API (HTTP/1.1, RFC 9112), JSON from RFC 8259.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::CoorError;
use crate::preflight::Outcome;
use crate::preflight_checks::Check;
use crate::settings;

/// The default time limit of one endpoint check.
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 5;
/// The retry of the WAIT that a down endpoint gives (the broker uses the same).
pub const ENDPOINT_RETRY: u64 = 60;
/// The largest `/v1/models` answer that the check reads.
const MAX_ANSWER: usize = 1 << 20;

/// Why an endpoint check failed. The words are the reasons of docs/protocol.md, section 28.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Down {
    PortClosed,
    NotOpenAi,
    ModelNotServed,
    Timeout,
    HostNotFound,
}

impl Down {
    pub fn word(self) -> &'static str {
        match self {
            Down::PortClosed => "port closed",
            Down::NotOpenAi => "not an OpenAI endpoint",
            Down::ModelNotServed => "model not served",
            Down::Timeout => "timeout",
            Down::HostNotFound => "host not found",
        }
    }
}

/// The `[model]` table as written in config.toml.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelTable {
    class: String,
    id: String,
    endpoint: Option<String>,
    timeout: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ModelFile {
    model: Option<toml::Value>,
}

/// The model of this agent. A local model has an endpoint; a hosted model has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelConfig {
    pub local: bool,
    pub id: String,
    pub endpoint: Option<String>,
    pub timeout: Duration,
}

/// The result of one endpoint check.
pub type Health = Result<(), Down>;

fn model_id_ok(id: &str) -> bool {
    let mut chars = id.chars();
    (1..=128).contains(&id.len())
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "._:/+-".contains(c))
        && !crate::message::contains_token(id)
}

/// A host name or IPv4 address: labels of 1 to 63 letters, digits and `-`, not at a label end (the broker rule).
fn host_name_ok(host: &str) -> bool {
    (1..=253).contains(&host.len())
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// An IPv6 address in brackets, with no zone (`%en0`): the broker rule.
fn ipv6_ok(host: &str) -> bool {
    host.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .is_some_and(|inner| {
            (2..=45).contains(&inner.len())
                && inner
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        })
}

/// Check an endpoint: `host:port` only. The error never repeats the text, because it can hold a secret.
pub fn endpoint_ok(text: &str) -> Result<(), String> {
    if text.contains('@') || crate::message::contains_token(text) {
        return Err("the endpoint holds credentials: give host:port only, never a user, a password or a token".into());
    }
    if text.len() > 300 || text.contains(['/', '?', '#']) || text.chars().any(char::is_whitespace) {
        return Err("the endpoint must be host:port, with no scheme, path or query".into());
    }
    let Some((host, port)) = text.rsplit_once(':') else {
        return Err("the endpoint needs a port: host:port".into());
    };
    let port_ok = port.len() <= 5 && port.parse::<u16>().is_ok_and(|p| p >= 1);
    let host_ok = host_name_ok(host) || ipv6_ok(host);
    if !port_ok || !host_ok {
        return Err("the endpoint must be host:port with a port from 1 to 65535".into());
    }
    Ok(())
}

/// Read and check the `[model]` table of `<home>/config.toml`. No file or no table gives `None`.
pub fn load(home: &Path) -> Result<Option<ModelConfig>, CoorError> {
    let path = home.join(settings::CONFIG_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    let bad = |why: String| CoorError::Config(format!("{}: [model] {why}", path.display()));
    let file: ModelFile = toml::from_str(&text).map_err(|err| bad(err.message().to_owned()))?;
    let Some(value) = file.model else {
        return Ok(None);
    };
    let table: ModelTable = value
        .try_into()
        .map_err(|err: toml::de::Error| bad(err.message().to_owned()))?;
    parse(table).map(Some).map_err(bad)
}

fn parse(table: ModelTable) -> Result<ModelConfig, String> {
    let local = match table.class.as_str() {
        "local" => true,
        "hosted" => false,
        _ => return Err("class must be \"hosted\" or \"local\"".into()),
    };
    if !model_id_ok(&table.id) {
        return Err("id must be 1 to 128 characters: letters, digits and . _ : / + -".into());
    }
    let seconds = table.timeout.unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    if !(1..=60).contains(&seconds) {
        return Err("timeout must be 1 to 60 seconds".into());
    }
    match (local, &table.endpoint) {
        (true, None) => return Err("a local model needs endpoint = \"host:port\"".into()),
        (false, Some(_)) => return Err("a hosted model has no endpoint".into()),
        (true, Some(endpoint)) => endpoint_ok(endpoint)?,
        (false, None) => {}
    }
    Ok(ModelConfig {
        local,
        id: table.id,
        endpoint: table.endpoint,
        timeout: Duration::from_secs(seconds),
    })
}

fn left(deadline: Instant) -> Result<Duration, Down> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or(Down::Timeout)
}

fn io_down(err: &std::io::Error) -> Down {
    match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Down::Timeout,
        _ => Down::PortClosed,
    }
}

/// Check one endpoint: the TCP port answers, and `GET /v1/models` lists `model_id`, all within `limit`.
///
/// The host name lookup uses the system resolver and is not under `limit`; give an IP address to avoid it.
pub fn check(endpoint: &str, model_id: &str, limit: Duration) -> Health {
    let deadline = Instant::now() + limit;
    let addrs: Vec<_> = endpoint
        .to_socket_addrs()
        .map_err(|_| Down::HostNotFound)?
        .collect();
    let mut last = Down::HostNotFound;
    let mut stream = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, left(deadline)?) {
            Ok(open) => {
                stream = Some(open);
                break;
            }
            Err(err) => last = io_down(&err),
        }
    }
    let mut stream = stream.ok_or(last)?;
    stream
        .set_write_timeout(Some(left(deadline)?))
        .map_err(|e| io_down(&e))?;
    let request = format!(
        "GET /v1/models HTTP/1.1\r\nHost: {endpoint}\r\nAccept: application/json\r\nUser-Agent: coor\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| io_down(&e))?;
    let mut answer = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        stream
            .set_read_timeout(Some(left(deadline)?))
            .map_err(|e| io_down(&e))?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&buffer[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            // A reset after a complete answer is the end of the answer.
            Err(err) if err.kind() == ErrorKind::ConnectionReset && !answer.is_empty() => break,
            Err(err) => return Err(io_down(&err)),
        }
        if answer.len() > MAX_ANSWER {
            return Err(Down::NotOpenAi);
        }
        // A server can keep the connection open after the answer: stop at its end, not at EOF only.
        if complete(&answer) {
            break;
        }
    }
    let ids = model_ids(&answer).ok_or(Down::NotOpenAi)?;
    if ids.iter().any(|id| id == model_id) {
        Ok(())
    } else {
        Err(Down::ModelNotServed)
    }
}

/// The parts of an answer head: the status line, the body start, chunked or not, and `Content-Length`.
struct Head<'a> {
    status: &'a str,
    body: usize,
    chunked: bool,
    length: Option<usize>,
}

fn head(answer: &[u8]) -> Option<Head<'_>> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let text = std::str::from_utf8(&answer[..split]).ok()?;
    let mut lines = text.split("\r\n");
    let status = lines.next()?;
    let (mut chunked, mut length) = (false, None);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked |= value.to_ascii_lowercase().contains("chunked");
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok();
        }
    }
    Some(Head {
        status,
        body: split + 4,
        chunked,
        length,
    })
}

/// True when the whole answer is in: all `Content-Length` bytes, or the last chunk.
fn complete(answer: &[u8]) -> bool {
    let Some(head) = head(answer) else {
        return false;
    };
    let raw = &answer[head.body..];
    if head.chunked {
        dechunk(raw).is_some()
    } else {
        head.length.is_some_and(|length| raw.len() >= length)
    }
}

/// The model ids of a `200` answer whose body is `{"data": [{"id": ...}, ...]}`; `None` for anything else.
fn model_ids(answer: &[u8]) -> Option<Vec<String>> {
    let head = head(answer)?;
    let mut words = head.status.split(' ');
    if !words.next()?.starts_with("HTTP/1.") || words.next()? != "200" {
        return None;
    }
    let chunked = head.chunked;
    let raw = match head.length {
        Some(length) if !chunked => answer.get(head.body..head.body.checked_add(length)?)?,
        _ => &answer[head.body..],
    };
    let body = if chunked { dechunk(raw)? } else { raw.to_vec() };
    let value: Value = serde_json::from_slice(&body).ok()?;
    let data = value.get("data")?.as_array()?;
    Some(
        data.iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect(),
    )
}

/// Decode a chunked body (RFC 9112, section 7.1). Trailers are not read.
fn dechunk(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let end = raw.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&raw[..end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        raw = &raw[end + 2..];
        if size == 0 {
            return Some(body);
        }
        body.extend_from_slice(raw.get(..size)?);
        raw = raw.get(size + 2..)?;
    }
}

/// The `model` field of the preflight report: the endpoint state of a local model comes from `health`.
pub fn report_value(model: &ModelConfig, health: &Health) -> Value {
    if !model.local {
        return json!({"class": "hosted", "id": model.id});
    }
    match health {
        Ok(()) => {
            json!({"class": "local", "id": model.id, "endpoint": model.endpoint, "endpoint_state": "up"})
        }
        Err(down) => json!({
            "class": "local", "id": model.id, "endpoint": model.endpoint,
            "endpoint_state": "down", "endpoint_reason": down.word(),
        }),
    }
}

/// Run the check of a model config. A hosted model has no endpoint and is always up.
pub fn health(model: &ModelConfig) -> Health {
    match (&model.endpoint, model.local) {
        (Some(endpoint), true) => check(endpoint, &model.id, model.timeout),
        _ => Ok(()),
    }
}

/// The text of one endpoint state: `up`, or `endpoint down: <host:port> <reason>` as `coor who` shows it.
pub fn state_text(endpoint: &str, health: &Health) -> String {
    match health {
        Ok(()) => format!("endpoint up: {endpoint}"),
        Err(down) => format!("endpoint down: {endpoint} {}", down.word()),
    }
}

/// The preflight step of #355: the check, its result for the combine step and the report field.
pub fn preflight_step(home: &Path) -> Result<Option<(Check, Value)>, CoorError> {
    let Some(model) = load(home)? else {
        return Ok(None);
    };
    let health = health(&model);
    let value = report_value(&model, &health);
    let check = match (&model.endpoint, &health) {
        (None, _) => Check {
            name: "model".into(),
            outcome: Outcome::Ready(crate::preflight::Level::Full),
            detail: format!("hosted {}", model.id),
        },
        (Some(endpoint), Ok(())) => Check {
            name: "model".into(),
            outcome: Outcome::Ready(crate::preflight::Level::Full),
            detail: format!("local {}, {}", model.id, state_text(endpoint, &health)),
        },
        (Some(endpoint), Err(_)) => Check {
            name: "model".into(),
            outcome: Outcome::wait(&state_text(endpoint, &health), Some(ENDPOINT_RETRY)),
            detail: format!("local {}", model.id),
        },
    };
    Ok(Some((check, value)))
}
