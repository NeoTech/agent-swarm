//! The client kind of a stream (NeoTech/agent-swarm#463): the `X-Coor-Client-Kind` header of the stream request, the labels of `coor who` and of the consoles, and the note of `coor send --direct`; the header form and the presence fields are in docs/protocol.md (section 16).

use serde_json::Value;

/// The request header of the stream that names the kind of client.
pub const HEADER: &str = "X-Coor-Client-Kind";

/// What opens the stream. The value is display only: it grants no authority.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ClientKind {
    /// `coor monitor`: the lines go only to stdout or a log.
    #[default]
    Monitor,
    /// The monitor of `coor agent run`: the lines go only to the loop.
    AgentRun,
    /// `coor wrap`: a nudge, and a direct message from a sender in `direct_from`, go into the
    /// input field of the tool.
    Wrap {
        /// The tool profile. `None`: no profile, so nothing is typed.
        tool: Option<String>,
        /// True when the wrap types nudge lines.
        nudges: bool,
        /// The version of the deny policy of the tool (#522). `None`: the tool has no rules.
        deny: Option<String>,
    },
}

/// The request header of a `coor wrap` stream with its deny policy (#522). It is a header of
/// its own: an older broker refuses a longer client kind but ignores an unknown header.
pub const DENY_HEADER: &str = "X-Coor-Deny-Policy";

/// The form of a deny policy version: 8 hexadecimal digits (`worker/src/client_kind.ts`).
pub fn is_deny_version(text: &str) -> bool {
    text.len() == 8
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The form of a tool profile name that the broker keeps (`worker/src/client_kind.ts`).
pub fn is_tool_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && name != "none"
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

impl ClientKind {
    /// The kind of `coor wrap` with the profile of `tool`. A profile name that the broker does
    /// not keep shows as `other`.
    pub fn wrap(tool: Option<&str>, nudges: bool) -> ClientKind {
        let tool = tool.map(|name| {
            if is_tool_name(name) {
                name.to_owned()
            } else {
                "other".to_owned()
            }
        });
        ClientKind::Wrap {
            tool,
            nudges,
            deny: None,
        }
    }

    /// The same kind with the deny policy of the tool (#522). Only a wrap has one.
    pub fn with_deny(mut self, version: Option<String>) -> ClientKind {
        if let ClientKind::Wrap { deny, .. } = &mut self {
            *deny = version;
        }
        self
    }

    /// The value of [`DENY_HEADER`]: the version, or `none` for a wrap with no rules. A client
    /// that is not a wrap sends no header.
    pub fn deny_header(&self) -> Option<&str> {
        match self {
            ClientKind::Wrap { deny, .. } => Some(deny.as_deref().unwrap_or("none")),
            ClientKind::Monitor | ClientKind::AgentRun => None,
        }
    }

    /// The value of the header.
    pub fn header(&self) -> String {
        match self {
            ClientKind::Monitor => "monitor".into(),
            ClientKind::AgentRun => "agent-run".into(),
            ClientKind::Wrap { tool, nudges, .. } => format!(
                "wrap; tool={}; nudges={}",
                tool.as_deref().unwrap_or("none"),
                if *nudges { "on" } else { "off" }
            ),
        }
    }
}

/// The label of one stream: `monitor`, `agent-run`, `wrap (claude, nudges on)`, or `unknown`
/// for a client or a broker that does not send the kind. The web console has the same rule
/// (`worker/src/web_console_clients.ts`, `schema/console-view-cases.json`).
pub fn label(kind: Option<&str>, tool: Option<&str>, nudges: Option<bool>) -> String {
    match kind {
        Some(kind @ ("monitor" | "agent-run")) => kind.to_owned(),
        Some("wrap") => format!(
            "wrap ({}, nudges {})",
            tool.unwrap_or("no tool"),
            if nudges == Some(true) { "on" } else { "off" }
        ),
        _ => "unknown".to_owned(),
    }
}

/// The label of one entry of the `clients` list of the console snapshot.
fn entry_label(client: &Value) -> String {
    label(
        client["kind"].as_str(),
        client["tool"].as_str(),
        client["nudges"].as_bool(),
    )
}

/// The labels of the live streams of a console agent, each one time, in the order of the
/// broker. `None` when the agent has no live stream or the broker does not send the list.
pub fn agent_label(agent: &Value) -> Option<String> {
    let mut labels: Vec<String> = Vec::new();
    for client in agent["clients"].as_array().into_iter().flatten() {
        let text = entry_label(client);
        if !labels.contains(&text) {
            labels.push(text);
        }
    }
    (!labels.is_empty()).then(|| labels.join(", "))
}

/// The stderr note of `coor send --direct` (#463), from the answer of the presence route:
/// `None` when the receiver has a live `coor wrap` stream with a tool profile: only such a
/// wrap types the line. A stale stream can be dead, so it does not count. The send does not
/// stop.
pub fn direct_note(presence: &Value, to: &str) -> Option<String> {
    let streams: Vec<&Value> = presence["streams"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|stream| stream["agent_id"] == to && stream["stale"] != true)
        .collect();
    let wraps: Vec<&&Value> = streams
        .iter()
        .filter(|stream| stream["client_kind"] == "wrap")
        .collect();
    if wraps
        .iter()
        .any(|stream| stream["wrap"]["tool"].is_string())
    {
        return None;
    }
    let unknown = streams
        .iter()
        .filter(|stream| stream["client_kind"].as_str().is_none())
        .count();
    let open = if streams.is_empty() {
        "has no live stream".to_owned()
    } else if wraps.is_empty() {
        "has no coor wrap stream".to_owned()
    } else {
        "runs coor wrap with no tool profile, which types nothing".to_owned()
    };
    let older = match unknown {
        0 => String::new(),
        n => format!(" ({n} stream(s) do not report a client kind: an older coor or broker)"),
    };
    Some(format!(
        "{to} {open}{older}: it gets the direct message only in its monitor log, not in the input field of its tool"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_header_has_one_form_for_each_kind() {
        assert_eq!(ClientKind::default().header(), "monitor");
        assert_eq!(ClientKind::AgentRun.header(), "agent-run");
        assert_eq!(
            ClientKind::wrap(Some("claude"), true).header(),
            "wrap; tool=claude; nudges=on"
        );
        assert_eq!(
            ClientKind::wrap(None, false).header(),
            "wrap; tool=none; nudges=off"
        );
        // A profile name that the broker does not keep, or the word `none`, is `other`.
        for name in ["Codex", "my tool", "none", &"x".repeat(33), "-x", ""] {
            assert_eq!(
                ClientKind::wrap(Some(name), true).header(),
                "wrap; tool=other; nudges=on",
                "{name}"
            );
        }
        assert_eq!(
            ClientKind::wrap(Some("codex-2.1_b"), false).header(),
            "wrap; tool=codex-2.1_b; nudges=off"
        );
    }

    // Issue #522: the deny policy has its own header, and the kind header does not change.
    #[test]
    fn only_a_wrap_names_its_deny_policy() {
        assert_eq!(ClientKind::Monitor.deny_header(), None);
        let loop_kind = ClientKind::AgentRun.with_deny(Some("0123abcd".into()));
        assert_eq!(loop_kind.deny_header(), None);
        let wrap = ClientKind::wrap(Some("claude"), true);
        assert_eq!(wrap.deny_header(), Some("none"));
        let wrap = wrap.with_deny(Some("0123abcd".into()));
        assert_eq!(wrap.deny_header(), Some("0123abcd"));
        assert_eq!(wrap.header(), "wrap; tool=claude; nudges=on");
        for bad in ["", "none", "0123ABCD", "0123abc", "0123abcde", "0123abcg"] {
            assert!(!is_deny_version(bad), "{bad}");
        }
    }

    #[test]
    fn labels_follow_the_shared_cases_of_the_consoles() {
        let cases: Value =
            serde_json::from_str(include_str!("../../schema/console-view-cases.json")).unwrap();
        for case in cases["clients"].as_array().unwrap() {
            let agent = json!({"clients": case["clients"]});
            let want = case["label"].as_str().unwrap();
            assert_eq!(agent_label(&agent).unwrap_or_default(), want, "{case}");
        }
        // An older broker sends no list.
        assert_eq!(agent_label(&json!({"agent_id": "a"})), None);
    }

    #[test]
    fn the_direct_note_names_a_receiver_without_a_wrap_stream() {
        let presence = json!({"streams": [
            {"agent_id": "wrapped", "client_kind": "monitor"},
            {"agent_id": "wrapped", "client_kind": "wrap", "wrap": {"tool": "claude", "nudges": true}},
            {"agent_id": "plain", "client_kind": "monitor"},
            {"agent_id": "looped", "client_kind": "agent-run"},
            {"agent_id": "old", "client_kind": null},
            {"agent_id": "older"}
        ]});
        assert_eq!(direct_note(&presence, "wrapped"), None);
        let plain = direct_note(&presence, "plain").unwrap();
        assert!(
            plain.starts_with("plain has no coor wrap stream: "),
            "{plain}"
        );
        assert!(plain.contains("only in its monitor log"), "{plain}");
        assert!(direct_note(&presence, "looped").is_some());
        let old = direct_note(&presence, "old").unwrap();
        assert!(
            old.contains("1 stream(s) do not report a client kind"),
            "{old}"
        );
        assert!(direct_note(&presence, "older")
            .unwrap()
            .contains("1 stream(s)"));
        let away = direct_note(&presence, "away").unwrap();
        assert!(away.starts_with("away has no live stream: "), "{away}");
        // A wrap with no tool profile types nothing; a stale wrap stream can be dead.
        let wraps = json!({"streams": [
            {"agent_id": "bare", "client_kind": "wrap", "wrap": {"tool": null, "nudges": false}},
            {"agent_id": "dead", "client_kind": "wrap", "stale": true,
             "wrap": {"tool": "claude", "nudges": true}},
            {"agent_id": "fresh", "client_kind": "wrap", "stale": false,
             "wrap": {"tool": "claude", "nudges": true}}
        ]});
        let bare = direct_note(&wraps, "bare").unwrap();
        assert!(
            bare.starts_with("bare runs coor wrap with no tool profile"),
            "{bare}"
        );
        let dead = direct_note(&wraps, "dead").unwrap();
        assert!(dead.starts_with("dead has no live stream: "), "{dead}");
        assert_eq!(direct_note(&wraps, "fresh"), None);
        // A presence answer with no list is no wrap stream.
        assert!(direct_note(&json!({}), "plain").is_some());
    }
}
