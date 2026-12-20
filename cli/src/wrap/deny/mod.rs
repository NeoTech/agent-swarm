//! The deny policy of `coor wrap` (NeoTech/agent-swarm#522): one list of refused commands, with a built-in baseline, that coor gives to the tool in the rule format of that tool; the Claude Code form is from its permission rule docs (`Bash(<prefix>:*)`, `--disallowedTools`), the Codex form is in `codex.rs`.

mod baseline;
mod codex;

use std::path::Path;

use crate::error::CoorError;

pub use codex::Change;

/// The `[wrap.deny]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DenyConfig {
    /// False: no entry of the built-in baseline.
    pub baseline: bool,
    /// The names of baseline entries that are removed.
    pub allow: Vec<String>,
    /// More refused commands, each a list of words (a command prefix).
    pub commands: Vec<Vec<String>>,
    /// The tools that can start with no deny rules.
    pub unguarded: Vec<String>,
}

impl Default for DenyConfig {
    fn default() -> DenyConfig {
        DenyConfig {
            baseline: true,
            allow: Vec::new(),
            commands: Vec::new(),
            unguarded: Vec::new(),
        }
    }
}

/// The rules that a tool gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// Command prefixes, for each tool.
    pub prefixes: Vec<Vec<String>>,
    /// Wildcard forms of the same commands. Only Claude Code can read them.
    pub wildcards: Vec<String>,
}

/// What `coor wrap` needs of the policy at the start.
#[derive(Debug)]
pub struct Guard {
    /// The policy version, or `None` when the tool gets no rules.
    pub version: Option<String>,
    /// The words that coor adds to the program.
    pub args: Vec<String>,
    /// The start line for stderr and the log.
    pub line: String,
    /// The change of the Codex rule folder. `coor wrap` commits it only after the
    /// monitor started, so a refused second start changes no rule of the first.
    pub change: Change,
}

/// A word of a command prefix. The characters are safe in each rule format:
/// none of them ends a string, a rule or a list.
fn is_word(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 100
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=+@%".contains(c))
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// Read the `[wrap.deny]` table. An unknown key or name is an error: a wrong
/// name must not turn a rule off, or leave it on, without a message.
pub fn parse(value: &toml::Value) -> Result<DenyConfig, String> {
    let table = value.as_table().ok_or("'deny' must be a table")?;
    let mut config = DenyConfig::default();
    for (key, value) in table {
        match key.as_str() {
            "baseline" => {
                config.baseline = value
                    .as_bool()
                    .ok_or("'deny.baseline' must be true or false")?;
            }
            "allow" => {
                config.allow = super::config::strings(value, "deny.allow")?;
                if let Some(bad) = config.allow.iter().find(|n| baseline::entry(n).is_none()) {
                    return Err(format!(
                        "'{bad}' in deny.allow is not a name of the baseline: use {}",
                        baseline::names().join(", ")
                    ));
                }
            }
            "commands" => {
                for text in super::config::strings(value, "deny.commands")? {
                    let command = words(&text);
                    if command.is_empty() || !command.iter().all(|word| is_word(word)) {
                        return Err(format!(
                            "{text:?} in deny.commands must be a command prefix: words of letters, digits and -_./:=+@%"
                        ));
                    }
                    config.commands.push(command);
                }
            }
            "unguarded" => {
                config.unguarded = super::config::strings(value, "deny.unguarded")?;
            }
            _ => return Err(format!("unknown key 'deny.{key}'")),
        }
    }
    Ok(config)
}

impl DenyConfig {
    /// The baseline entries that stay, then the commands of the file.
    pub fn policy(&self) -> Policy {
        let mut policy = Policy {
            prefixes: Vec::new(),
            wildcards: Vec::new(),
        };
        let entries = baseline::BASELINE
            .iter()
            .filter(|entry| self.baseline && !self.allow.iter().any(|name| name == entry.name));
        for entry in entries {
            policy
                .prefixes
                .extend(entry.prefixes.iter().map(|p| words(p)));
            policy
                .wildcards
                .extend(entry.wildcards.iter().map(|w| w.to_string()));
        }
        for command in &self.commands {
            if !policy.prefixes.contains(command) {
                policy.prefixes.push(command.clone());
            }
        }
        policy
    }
}

impl Policy {
    pub fn is_empty(&self) -> bool {
        self.prefixes.is_empty() && self.wildcards.is_empty()
    }

    /// The first 8 hexadecimal digits of the SHA-256 of the sorted rules. The
    /// same rules give the same version, in each order of the file.
    pub fn version(&self) -> String {
        let mut lines: Vec<String> = self.prefixes.iter().map(|p| p.join(" ")).collect();
        lines.extend(self.wildcards.iter().map(|w| format!("wildcard {w}")));
        lines.sort();
        lines.dedup();
        hex(&lines.join("\n"), 8)
    }

    /// The options for Claude Code: each rule is one word after the flag.
    pub fn claude_args(&self) -> Vec<String> {
        let prefixes = self
            .prefixes
            .iter()
            .map(|p| format!("Bash({}:*)", p.join(" ")));
        let wildcards = self.wildcards.iter().map(|w| format!("Bash({w})"));
        std::iter::once("--disallowedTools".to_string())
            .chain(prefixes)
            .chain(wildcards)
            .collect()
    }
}

/// The first `digits` hexadecimal digits of the SHA-256 of a text.
fn hex(text: &str, digits: usize) -> String {
    ring::digest::digest(&ring::digest::SHA256, text.as_bytes())
        .as_ref()
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 15])
        .take(digits)
        .filter_map(|digit| char::from_digit(u32::from(digit), 16))
        .collect()
}

/// Apply the policy to the tool before its start. An error stops the start:
/// a tool whose rules cannot be applied never runs unguarded, unless
/// `unguarded` of `[wrap.deny]` names it. `program` has the words of the
/// wrapped program and `home` is the absolute settings folder.
pub fn prepare(
    config: &DenyConfig,
    tool: &str,
    program: &[String],
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Guard, CoorError> {
    let policy = config.policy();
    let off = if policy.is_empty() {
        Some("[wrap.deny] has no rule".to_string())
    } else if config.unguarded.iter().any(|name| name == tool) {
        Some(format!("'{tool}' is in 'unguarded' of [wrap.deny]"))
    } else {
        None
    };
    if let Some(why) = off {
        let change = if tool == codex::TOOL {
            codex::remove(home, env)?
        } else {
            Change::default()
        };
        return Ok(Guard {
            version: None,
            args: Vec::new(),
            line: format!("coor wrap: deny policy none: {why}"),
            change,
        });
    }
    let version = policy.version();
    let count = policy.prefixes.len();
    let (args, how, change) = match tool {
        // After a bare `--`, the tool reads the added options as text.
        "claude" if program.iter().any(|word| word == "--") => {
            return Err(CoorError::Config(
                "the program words have a '--', so claude would read the deny rules as text and not as options: remove that '--'".into(),
            ))
        }
        "claude" => (
            policy.claude_args(),
            "given with --disallowedTools (a start script must pass its arguments to claude)"
                .to_string(),
            Change::default(),
        ),
        codex::TOOL => {
            let first = program.first().map(String::as_str).unwrap_or_default();
            let (file, change) = codex::apply(&policy, &version, first, home, env)?;
            (Vec::new(), format!("written to {}", file.display()), change)
        }
        _ => {
            return Err(CoorError::Config(format!(
                "coor has no deny rule format for the tool '{tool}', so the deny policy cannot be applied and the tool does not start. For a start script of claude or codex, give --tool. To start this tool with no deny rules, set unguarded = [{tool:?}] in [wrap.deny] of {}",
                home.join(crate::settings::CONFIG_FILE).display()
            )))
        }
    };
    Ok(Guard {
        line: format!("coor wrap: deny policy {version}: {count} command(s), {how}"),
        version: Some(version),
        args,
        change,
    })
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
