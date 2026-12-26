//! The checks and the text of `coor queue build` (NeoTech/agent-swarm#389): a slot of a broker answer, and the lines of take, release and list. Text from the broker is data: control characters are dropped.
use crate::error::CoorError;
use serde_json::Value;
use std::fmt::Write as _;

pub(crate) fn is_host_label(text: &str) -> bool {
    let mut chars = text.chars();
    text.len() <= 32
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A slot as the broker answers it. The key is checked: `file:build/<host>/<n>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub key: String,
    pub host: String,
    pub n: u64,
    pub lease_id: String,
    pub expires_at: String,
}

/// Read the slot of a take answer. A key of another shape is bad broker data.
pub fn slot_of(answer: &Value) -> Result<Slot, CoorError> {
    let bad = || CoorError::Protocol("the build answer has no valid slot".into());
    let key = answer["key"].as_str().ok_or_else(bad)?;
    let rest = key.strip_prefix("file:build/").ok_or_else(bad)?;
    let (host, n) = rest.split_once('/').ok_or_else(bad)?;
    let n: u64 = n.parse().map_err(|_| bad())?;
    if !is_host_label(host) || !(1..=999).contains(&n) || n.to_string() != rest[host.len() + 1..] {
        return Err(bad());
    }
    let text = |name: &str| {
        answer[name]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 64)
    };
    Ok(Slot {
        key: key.into(),
        host: host.into(),
        n,
        lease_id: text("lease_id").ok_or_else(bad)?.into(),
        expires_at: text("expires_at").ok_or_else(bad)?.into(),
    })
}

fn safe(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

/// The one line of a held slot.
pub fn format_slot(slot: &Slot) -> String {
    format!(
        "{} · host {} · slot {} · lease {} · expires {}\n",
        slot.key,
        slot.host,
        slot.n,
        safe(&slot.lease_id),
        safe(&slot.expires_at)
    )
}

/// The text of a release answer.
pub fn format_release(answer: &Value) -> Result<String, CoorError> {
    let bad = || CoorError::Protocol("the build release answer has invalid data".into());
    let left = answer["left_queue"].as_bool().ok_or_else(bad)?;
    let mut text = match answer["released"].as_str() {
        Some(key) => format!("Released {}.\n", safe(key)),
        None if answer["released"].is_null() => "You hold no build slot.\n".to_owned(),
        None => return Err(bad()),
    };
    if left {
        text.push_str("You left the waiting line.\n");
    }
    Ok(text)
}

/// ` · age 2h05m · limit <hard limit>` of a slot (issue #409), or nothing for a broker that sends no age.
fn age_note(slot: &Value) -> String {
    let Some(age) = slot["age_s"].as_u64() else {
        return String::new();
    };
    let limit = slot["hard_limit"]
        .as_str()
        .map_or(String::new(), |t| format!(" · limit {}", safe(t)));
    format!(" · age {}h{:02}m{limit}", age / 3600, age % 3600 / 60)
}

/// The text of a list answer: each host with its slots, then the waiting line.
pub fn format_list(answer: &Value) -> Result<String, CoorError> {
    let bad = || CoorError::Protocol("the build list answer has invalid data".into());
    let hosts = answer["hosts"].as_array().ok_or_else(bad)?;
    if hosts.is_empty() {
        return Ok("No host reports a snapshot: no build slot is possible.\n".into());
    }
    let mut text = String::new();
    for host in hosts {
        let name = host["host"].as_str().ok_or_else(bad)?;
        let (limit, max, used) = (
            host["limit"].as_u64().ok_or_else(bad)?,
            host["max"].as_u64().ok_or_else(bad)?,
            host["used"].as_u64().ok_or_else(bad)?,
        );
        let stale = if host["stale"] == true {
            " · stale"
        } else {
            ""
        };
        // Issue #677: a host with the setting `off` has no limit. A broker from before it sends no `mode`.
        let count = if host["mode"] == "off" {
            format!("{used} used (no limit)")
        } else {
            format!("{used}/{limit} used (max {max})")
        };
        writeln!(text, "{} · {count}{stale}", safe(name)).map_err(|_| bad())?;
        for slot in host["slots"].as_array().ok_or_else(bad)? {
            let (n, holder) = (
                slot["n"].as_u64().ok_or_else(bad)?,
                slot["holder"].as_str().ok_or_else(bad)?,
            );
            writeln!(
                text,
                "  slot {n} · {} · until {}{}",
                safe(holder),
                safe(slot["expires_at"].as_str().unwrap_or("?")),
                age_note(slot)
            )
            .map_err(|_| bad())?;
        }
    }
    // A broker without the waiting line (before this slice) sends no `waiting`.
    for entry in answer["waiting"].as_array().map_or(&[][..], Vec::as_slice) {
        let position = entry["position"].as_u64().ok_or_else(bad)?;
        let agent = entry["agent"].as_str().ok_or_else(bad)?;
        let wish = entry["host"].as_str().map_or("any host".to_owned(), safe);
        writeln!(text, "waiting {position} · {} · {wish}", safe(agent)).map_err(|_| bad())?;
    }
    Ok(text)
}
