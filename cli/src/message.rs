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

/// Why the monitor does not print a message of the broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The message breaks a rule of protocol version 1. No build of coor
    /// can read it. The monitor writes a diagnostic and passes it.
    Malformed(String),
    /// The message has a different protocol version or a `kind` that this
    /// build does not know. A newer coor can read it, so the monitor must
    /// stop and must not pass it.
    Unsupported(String),
}

impl Refusal {
    /// The rule that failed. The text does not repeat the message content.
    pub fn reason(&self) -> &str {
        match self {
            Refusal::Malformed(reason) | Refusal::Unsupported(reason) => reason,
        }
    }
}

impl From<&str> for Refusal {
    fn from(reason: &str) -> Refusal {
        Refusal::Malformed(reason.to_string())
    }
}

impl From<String> for Refusal {
    fn from(reason: String) -> Refusal {
        Refusal::Malformed(reason)
    }
}

/// True for an agent id: 1 to 64 characters of `a-z 0-9 . _ -`, the first
/// one a letter or a digit. `all` is not an agent id: it is the address of
/// each agent.
pub fn is_agent_id(text: &str) -> bool {
    if text == "all" {
        return false;
    }
    let bytes = text.as_bytes();
    let first_ok = bytes
        .first()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    first_ok
        && bytes.len() <= 64
        && bytes.iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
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

/// True for a retry key: 8 to 64 characters of `A-Z a-z 0-9 _ -`
/// (docs/protocol.md, section 6).
pub fn is_nonce(text: &str) -> bool {
    (8..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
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
    if contains_token(body) {
        return Err("a message must not contain a token");
    }
    if body.contains('\0') {
        return Err("the message has a NUL character");
    }
    Ok(())
}

/// Refuse recognized credential forms before a message enters the private outbox.
pub fn contains_token(text: &str) -> bool {
    for tail in text.split("coor1.").skip(1) {
        let bytes = tail.as_bytes();
        if bytes.len() >= 60
            && bytes[..16].iter().all(u8::is_ascii_hexdigit)
            && bytes[16] == b'.'
            && bytes[17..60]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return true;
        }
    }
    ["gho_", "ghu_", "ghp_", "ghs_", "ghr_", "github_pat_"]
        .iter()
        .any(|prefix| {
            text.split(prefix).skip(1).any(|tail| {
                tail.bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count()
                    >= 20
            })
        })
        // A PEM private key, a registration token or a JIT config (#304, condition C7).
        || crate::secret_forms::contains_github_secret(text)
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
/// does not repeat the message content. A different protocol version or an
/// unknown `kind` is `Refusal::Unsupported`. Each other failure is
/// `Refusal::Malformed`.
pub fn parse_envelope(value: &Value, channel: &Channel) -> Result<Envelope, Refusal> {
    if !value.is_object() {
        return Err("the message is not a JSON object".into());
    }
    let seq = seq_of(value).ok_or("the field 'seq' is not a whole number from 1")?;
    match value.get("v").and_then(Value::as_u64) {
        Some(v) if v == u64::from(crate::PROTOCOL_VERSION) => {}
        // The version is checked before each other field: a different
        // version can have different fields.
        Some(v) => {
            return Err(Refusal::Unsupported(format!(
                "it has the protocol version {v}, and this coor reads only version {}",
                crate::PROTOCOL_VERSION
            )))
        }
        None => return Err("the field 'v' is not a whole number".into()),
    }
    let kind = text_field(value, "kind")?;
    let Some(known) = crate::kinds::kind_version(kind) else {
        return Err(Refusal::Unsupported(
            "it has a 'kind' that this coor does not know".into(),
        ));
    };
    // `kind_v` (#516): the version of the shape of the kind. An older broker
    // sends none. An event has the version of its body; the reader of that
    // body checks it, so a newer event version passes here.
    match value.get("kind_v") {
        None => {}
        Some(field) => match field.as_u64() {
            Some(version) if version >= 1 => {
                if kind != "event" && version > known {
                    return Err(Refusal::Unsupported(format!(
                        "it has the version {version} of the kind '{kind}', and this coor reads up to version {known}; run 'coor kinds' and 'coor self-update'"
                    )));
                }
            }
            _ => return Err("the field 'kind_v' is not a whole number from 1".into()),
        },
    }
    if kind == "ack"
        && value
            .get("reply_to")
            .and_then(Value::as_u64)
            .is_none_or(|seq| seq == 0 || seq > MAX_SEQ)
    {
        return Err("ack requires a positive reply_to".into());
    }
    let from = text_field(value, "from")?;
    let to = text_field(value, "to")?;
    let body = text_field(value, "body")?;
    text_field(value, "ts")?;
    let name = text_field(value, "channel")?;
    if !name.eq_ignore_ascii_case(channel.as_str()) {
        return Err("the message is from a different channel".into());
    }
    let web_sender = from
        .strip_prefix("web-console:")
        .is_some_and(|user| user.len() <= 32 && (is_agent_id(user) || user == "all"));
    if !is_agent_id(from) && !web_sender {
        return Err("the field 'from' is not an agent id".into());
    }
    let web_recipient = to
        .strip_prefix("web-console:")
        .is_some_and(|user| user.len() <= 32 && (is_agent_id(user) || user == "all"));
    if !is_address(to) && !web_recipient {
        return Err("the field 'to' is not an address".into());
    }
    if body.len() > MAX_BODY_BYTES {
        return Err("the body is longer than 8192 bytes".into());
    }
    let line = serde_json::to_string(value)
        .map_err(|_| Refusal::from("the message cannot be written as JSON"))?;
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
