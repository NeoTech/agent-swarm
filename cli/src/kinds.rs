//! `coor kinds`: the registry of the message kinds, the broker events and the text verbs with their versions; schema/kinds.json and docs/kinds.md of NeoTech/agent-swarm#516.

use serde_json::Value;

use crate::args::{no_value, unknown, Word, Words};
use crate::error::CoorError;

/// The registry file, compiled into the binary.
pub const REGISTRY: &str = include_str!("../../schema/kinds.json");

/// The envelope kinds that this coor reads, with the newest version of the
/// shape of each. A tested copy of the table "kinds" of the registry.
pub const KIND_VERSIONS: [(&str, u64); 5] = [
    ("msg", 1),
    ("lease", 1),
    ("event", 1),
    ("command", 1),
    ("ack", 1),
];

/// The usage text of `coor kinds`.
pub const USAGE: &str = "\
Usage: coor kinds [--json]

List the message kinds, the broker events and the text verbs of the channel,
with the version of each (NeoTech/agent-swarm#516). The broker writes the
version of each message in its field 'kind_v'. Read docs/kinds.md.

  --json    print the registry file schema/kinds.json
";

/// The newest version of an envelope kind that this coor reads, or `None`
/// for a kind that this coor does not know.
pub fn kind_version(kind: &str) -> Option<u64> {
    KIND_VERSIONS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, version)| *version)
}

/// Run `coor kinds`.
pub fn run(args: &[String]) -> Result<String, CoorError> {
    let mut json = false;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor kinds takes no positional arguments; run 'coor kinds --help'".into(),
            ));
        };
        match name.as_str() {
            "help" => return Ok(USAGE.to_string()),
            "json" => {
                no_value(&name, &inline)?;
                json = true;
            }
            _ => return Err(unknown("kinds", &name)),
        }
    }
    if json {
        return Ok(REGISTRY.to_string());
    }
    render(REGISTRY)
}

/// The text table of a registry file.
fn render(text: &str) -> Result<String, CoorError> {
    let registry: Value = serde_json::from_str(text)
        .map_err(|_| CoorError::Protocol("the kind registry is not valid JSON".into()))?;
    let protocol = registry
        .get("protocol")
        .and_then(Value::as_u64)
        .ok_or_else(|| CoorError::Protocol("the kind registry has no protocol version".into()))?;
    let mut out = format!("protocol {protocol}\n");
    let groups = [
        (
            "kinds",
            "kinds (envelope field 'kind'; version in 'kind_v')",
            "body",
        ),
        (
            "events",
            "events (kind event, field 'event'; version in 'kind_v')",
            "body",
        ),
        (
            "verbs",
            "verbs (first word of a msg body; text form, no 'kind_v' of its own)",
            "form",
        ),
    ];
    for (key, title, detail) in groups {
        let entries = registry
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| CoorError::Protocol(format!("the kind registry has no list '{key}'")))?;
        let width = entries
            .iter()
            .filter_map(|e| e.get("name").and_then(Value::as_str))
            .map(str::len)
            .max()
            .unwrap_or(0);
        out.push_str(&format!("\n{title}:\n"));
        for entry in entries {
            let field = |name: &str| entry.get(name).and_then(Value::as_str).unwrap_or("");
            let version = entry
                .get("version")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    CoorError::Protocol(format!(
                        "the kind registry entry '{}' has no version",
                        field("name")
                    ))
                })?;
            out.push_str(&format!(
                "  {:width$}  v{version}  {}  ({})\n",
                field("name"),
                field("summary"),
                field(detail),
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Value {
        serde_json::from_str(REGISTRY).expect("the registry is JSON")
    }

    fn table(key: &str) -> Vec<(String, u64)> {
        registry()[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|e| {
                (
                    e["name"].as_str().expect("a name").to_string(),
                    e["version"].as_u64().expect("a version"),
                )
            })
            .collect()
    }

    #[test]
    fn the_kind_table_is_the_registry_table() {
        let mine: Vec<(String, u64)> = KIND_VERSIONS
            .iter()
            .map(|(name, version)| (name.to_string(), *version))
            .collect();
        assert_eq!(mine, table("kinds"));
        assert_eq!(
            registry()["protocol"].as_u64(),
            Some(u64::from(crate::PROTOCOL_VERSION))
        );
    }

    #[test]
    fn a_changed_entry_has_a_changelog_line() {
        let changelog = include_str!("../../CHANGELOG.md");
        for key in ["kinds", "events", "verbs"] {
            for (name, version) in table(key) {
                if version > 1 {
                    let line = format!("`{name}` version {version}");
                    assert!(changelog.contains(&line), "CHANGELOG.md has no line {line}");
                }
            }
        }
    }

    #[test]
    fn kind_version_knows_the_kinds() {
        assert_eq!(kind_version("msg"), Some(1));
        assert_eq!(kind_version("event"), Some(1));
        assert_eq!(kind_version("hello"), None);
    }

    #[test]
    fn the_text_lists_each_entry_with_its_version() {
        let text = run(&[]).expect("the table");
        assert!(text.starts_with("protocol 1\n"));
        for key in ["kinds", "events", "verbs"] {
            for (name, version) in table(key) {
                assert!(
                    text.lines()
                        .any(|l| l.trim_start().starts_with(&name)
                            && l.contains(&format!("v{version}"))),
                    "no line for {name}"
                );
            }
        }
    }

    #[test]
    fn json_prints_the_registry_and_help_prints_the_usage() {
        assert_eq!(run(&["--json".into()]).expect("json"), REGISTRY);
        assert_eq!(run(&["--help".into()]).expect("help"), USAGE);
        assert!(run(&["--bad".into()]).is_err());
        assert!(run(&["word".into()]).is_err());
    }

    #[test]
    fn a_broken_registry_is_a_clean_error() {
        assert!(render("not json").is_err());
        assert!(render("{\"protocol\": 1}").is_err());
        assert!(render(
            "{\"protocol\": 1, \"kinds\": [{\"name\": \"msg\"}], \"events\": [], \"verbs\": []}"
        )
        .is_err());
    }
}
