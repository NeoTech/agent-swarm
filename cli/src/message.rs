//! Message envelope checks, addresses and the retry key; rules from docs/protocol.md (sections 3, 4 and 6) and schema/message.schema.json.

use serde_json::Value;

use crate::channel::Channel;

/// The longest permitted message body in bytes of UTF-8.
pub const MAX_BODY_BYTES: usize = 8192;
/// The largest sequence number (the largest whole number that JSON readers keep exact).
pub const MAX_SEQ: u64 = 9_007_199_254_740_991;

/// One valid message of the channel log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub seq: u64,
    pub from: String,
    pub to: String,
    /// The message as one line of JSON, with each field that the broker sent.
    pub line: String,
}

/// True for an agent id: 1 to 64 characters of `a-z 0-9 . _ -`, the first
/// one a letter or a digit.
pub fn is_agent_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    let first_ok = bytes
        .first()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    first_ok
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

/// True for a group name: a letter, then at most 31 of `a-z 0-9 -`.
pub fn is_group_name(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.first().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.len() <= 32
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// True for an address: `all`, `group:<name>` or an agent id.
pub fn is_address(text: &str) -> bool {
    match text.strip_prefix("group:") {
        Some(name) => is_group_name(name),
        None => text == "all" || is_agent_id(text),
    }
}

/// Check a message body before a send. The text is the reason of a refusal.
pub fn check_body(body: &str) -> Result<(), &'static str> {
    if body.is_empty() {
        return Err("the message is empty");
    }
    if body.len() > MAX_BODY_BYTES {
        return Err("the message is longer than 8192 bytes");
    }
    if body.contains('\0') {
        return Err("the message has a NUL character");
    }
    Ok(())
}

/// Read the `seq` of a JSON value, if it is a whole number from 1 to `MAX_SEQ`.
pub fn seq_of(value: &Value) -> Option<u64> {
    value
        .get("seq")
        .and_then(Value::as_u64)
        .filter(|seq| (1..=MAX_SEQ).contains(seq))
}

fn text_field<'a>(value: &'a Value, key: &'static str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("the field '{key}' is not a string"))
}

/// Validate one message of the broker. The error says which rule failed. It
/// does not repeat the message content.
pub fn parse_envelope(value: &Value, channel: &Channel) -> Result<Envelope, String> {
    if !value.is_object() {
        return Err("the message is not a JSON object".into());
    }
    let seq = seq_of(value).ok_or("the field 'seq' is not a whole number from 1")?;
    match value.get("v").and_then(Value::as_u64) {
        Some(v) if v == u64::from(crate::PROTOCOL_VERSION) => {}
        Some(_) => return Err("the protocol version is not 1; update coor".into()),
        None => return Err("the field 'v' is not a whole number".into()),
    }
    let from = text_field(value, "from")?;
    let to = text_field(value, "to")?;
    let kind = text_field(value, "kind")?;
    let body = text_field(value, "body")?;
    text_field(value, "ts")?;
    let name = text_field(value, "channel")?;
    if !name.eq_ignore_ascii_case(channel.as_str()) {
        return Err("the message is from a different channel".into());
    }
    if !is_agent_id(from) {
        return Err("the field 'from' is not an agent id".into());
    }
    if !is_address(to) {
        return Err("the field 'to' is not an address".into());
    }
    if !matches!(kind, "msg" | "lease" | "event") {
        return Err("the field 'kind' is not msg, lease or event".into());
    }
    if body.len() > MAX_BODY_BYTES {
        return Err("the body is longer than 8192 bytes".into());
    }
    let line = serde_json::to_string(value).map_err(|_| "the message cannot be written as JSON")?;
    Ok(Envelope {
        seq,
        from: from.to_string(),
        to: to.to_string(),
        line,
    })
}

/// Who reads: the agent id and groups of this monitor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reader {
    pub agent_id: Option<String>,
    pub groups: Vec<String>,
    /// Print each message of the channel (`--all`).
    pub all: bool,
}

impl Reader {
    /// True when `coor monitor` prints the message: it is for `all`, for
    /// this agent or for one of its groups, and this agent did not send it.
    pub fn wants(&self, message: &Envelope) -> bool {
        if self.all {
            return true;
        }
        if self.agent_id.as_deref() == Some(message.from.as_str()) {
            return false;
        }
        if message.to == "all" || self.agent_id.as_deref() == Some(message.to.as_str()) {
            return true;
        }
        message
            .to
            .strip_prefix("group:")
            .is_some_and(|group| self.groups.iter().any(|g| g == group))
    }
}

/// Make a retry key: 32 hexadecimal characters from the system random source.
pub fn new_nonce() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| format!("no random source: {err}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
