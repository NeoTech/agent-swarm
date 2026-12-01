//! `coor admin audit`: the audit lines of one channel for an admin or a channel-admin; route and filters from docs/protocol.md (section 15), NeoTech/agent-swarm#155.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::credentials::Token;
use crate::error::{one_line, CoorError};
use crate::{credentials, http, message, settings};
use serde_json::Value;
use std::io::Write;

pub const USAGE: &str = "\
Usage: coor admin audit [--since <time>] [--agent <agent_id>] [--op <operation>] [--json] [settings]

Prints the audit lines of the channel from the last 30 days, the newest
first: time, operation, actor, target and reason, separated by tabs.
Needs a token of the channel with the role admin, channel-admin or
coordinator. The broker admin secret cannot read it. A line never shows a
token. An age or a time before the 30 days shows all kept lines.

  --since <time>    lines at or after this time: an age (30m, 12h, 7d) or a
                    UTC time (2026-12-01, 2026-12-01T10:00Z)
  --agent <id>      lines whose actor or target is this agent, and the
                    lines of its tokens
  --op <operation>  lines of one operation: profile_set, alias_set,
                    alias_remove, console_login, console_message, command,
                    forced_release, token_issue, token_revoke, kill_switch
                    or token_login
  --json            one JSON object for each line
";

/// The operations of the audit history (docs/permissions.md, section 5).
pub const OPERATIONS: [&str; 11] = [
    "profile_set",
    "alias_set",
    "alias_remove",
    "console_login",
    "console_message",
    "command",
    "forced_release",
    "token_issue",
    "token_revoke",
    "kill_switch",
    "token_login",
];

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    since: Option<String>,
    agent: Option<String>,
    op: Option<String>,
    json: bool,
}

/// True for an age: 1 to 5 digits (no leading zero), then m, h or d.
fn is_age(text: &str) -> bool {
    let Some((digits, unit)) = text.split_at_checked(text.len().saturating_sub(1)) else {
        return false;
    };
    matches!(unit, "m" | "h" | "d")
        && (1..=5).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
        && !digits.starts_with('0')
}

/// True if `text` has the form of `pattern`: `9` is a digit, each other character is itself.
fn has_form(text: &str, pattern: &str) -> bool {
    text.len() == pattern.len()
        && text.bytes().zip(pattern.bytes()).all(|(t, p)| match p {
            b'9' => t.is_ascii_digit(),
            _ => t == p,
        })
}

/// The number in `text[from..to]`; the form check of the caller made it digits.
fn field(text: &str, from: usize, to: usize) -> u32 {
    text.get(from..to)
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(u32::MAX)
}

/// True for a date that exists in the Gregorian calendar.
fn is_real_date(date: &str) -> bool {
    let (year, month, day) = (field(date, 0, 4), field(date, 5, 7), field(date, 8, 10));
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// True for a UTC time that the broker reads: a date, or a date and a time with `Z`. The date and the time must exist.
fn is_utc_time(text: &str) -> bool {
    let (date, rest) = text.split_at_checked(10).unwrap_or((text, ""));
    if !has_form(date, "9999-99-99") || !is_real_date(date) {
        return false;
    }
    if rest.is_empty() {
        return true;
    }
    let Some(time) = rest.strip_prefix('T').and_then(|t| t.strip_suffix('Z')) else {
        return false;
    };
    let form = has_form(time, "99:99")
        || has_form(time, "99:99:99")
        || ["9", "99", "999"]
            .iter()
            .any(|ms| has_form(time, &format!("99:99:99.{ms}")));
    form && field(time, 0, 2) < 24
        && field(time, 3, 5) < 60
        && (time.len() == 5 || field(time, 6, 8) < 60)
}

fn parse(args: &[String]) -> Result<Option<(settings::Overrides, Options)>, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut options = Options::default();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor admin audit takes no plain word; run 'coor admin audit --help'".into(),
            ));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            "json" => {
                no_value(&name, &inline)?;
                options.json = true;
            }
            "since" | "agent" | "op" => {
                let value = words.value(&name, inline)?;
                let (slot, valid, rule) = match name.as_str() {
                    "since" => (
                        &mut options.since,
                        is_age(&value) || is_utc_time(&value),
                        "an age (30m, 12h, 7d) or a UTC time (2026-12-01T10:00Z)",
                    ),
                    "agent" => (
                        &mut options.agent,
                        message::is_agent_id(&value),
                        "an agent id",
                    ),
                    _ => (
                        &mut options.op,
                        OPERATIONS.contains(&value.as_str()),
                        "an audit operation; run 'coor admin audit --help'",
                    ),
                };
                if !valid {
                    return Err(CoorError::Usage(format!("--{name} must be {rule}")));
                }
                if slot.replace(value).is_some() {
                    return Err(CoorError::Usage(format!("repeated option --{name}")));
                }
            }
            _ => {
                if !settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(unknown("admin audit", &name));
                }
            }
        }
    }
    Ok(Some((flags, options)))
}

/// The route tail with the filters. The values passed the checks of `parse`, so they need no escape.
fn route(options: &Options) -> String {
    let query: Vec<String> = [
        ("since", &options.since),
        ("agent", &options.agent),
        ("op", &options.op),
    ]
    .iter()
    .filter_map(|(key, value)| value.as_ref().map(|value| format!("{key}={value}")))
    .collect();
    if query.is_empty() {
        "audit".into()
    } else {
        format!("audit?{}", query.join("&"))
    }
}

/// One output line for one entry. The text is one line and has no token of the caller.
fn line(entry: &Value, json: bool, token: &Token) -> Result<String, CoorError> {
    if !entry.is_object() {
        return Err(CoorError::Protocol("invalid audit entry".into()));
    }
    let text = if json {
        entry.to_string()
    } else {
        ["when", "what", "who", "target", "why"]
            .iter()
            .map(|key| one_line(entry[*key].as_str().unwrap_or("")).replace('\t', " "))
            .collect::<Vec<_>>()
            .join("\t")
    };
    Ok(format!("{}\n", token.scrub(&text)))
}

pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let Some((flags, options)) = parse(args)? else {
        return write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&flags, env)?;
    // The audit route takes a token of the channel, never the broker admin secret.
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let answer = http::Client::new(&settings.endpoint, &settings.channel, &token)
        .get_json(&route(&options))?;
    let entries = answer["entries"]
        .as_array()
        .ok_or_else(|| CoorError::Protocol("the answer has no 'entries' list".into()))?;
    if entries.is_empty() && !options.json {
        return write(out, "No audit line matches.\n");
    }
    for entry in entries {
        write(out, &line(entry, options.json, &token)?)?;
    }
    Ok(())
}

fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    fn options(words: &[&str]) -> Options {
        parse(&args(words)).unwrap().unwrap().1
    }

    #[test]
    fn filters_go_into_the_route() {
        assert_eq!(route(&options(&[])), "audit");
        assert_eq!(
            route(&options(&[
                "--since",
                "7d",
                "--agent=m5-worker-1",
                "--op",
                "token_revoke"
            ])),
            "audit?since=7d&agent=m5-worker-1&op=token_revoke"
        );
        assert_eq!(
            route(&options(&["--since", "2026-12-01T10:00Z"])),
            "audit?since=2026-12-01T10:00Z"
        );
        assert!(options(&["--json"]).json);
        assert!(parse(&args(&["--help"])).unwrap().is_none());
        let (flags, _) = parse(&args(&["--channel", "example/repo"]))
            .unwrap()
            .unwrap();
        assert_eq!(flags.channel.as_deref(), Some("example/repo"));
    }

    #[test]
    fn bad_filters_are_refused_before_any_request() {
        for words in [
            vec!["--since", "0d"],
            vec!["--since", "7w"],
            vec!["--since", "123456d"],
            vec!["--since", "yesterday"],
            vec!["--since", "2026-12-01T10:00"],
            vec!["--since", "2026-12-01 10:00Z"],
            vec!["--since", "2026-02-31"],
            vec!["--since", "2025-02-29"],
            vec!["--since", "2026-00-10"],
            vec!["--since", "2026-12-01T24:00Z"],
            vec!["--since", "2026-12-01T10:60Z"],
            vec!["--since", "2026-12-01T10:00:60Z"],
            vec!["--agent", "Bad/Agent"],
            vec!["--agent", "all"],
            vec!["--op", "delete"],
            vec!["--op", "token_issue", "--op", "token_revoke"],
            vec!["--json=yes"],
            vec!["--limit", "5"],
            vec!["extra"],
            vec!["--since"],
        ] {
            assert!(parse(&args(&words)).is_err(), "{words:?}");
        }
        for since in [
            "30m",
            "12h",
            "99999d",
            "70d",
            "1667h",
            "2028-02-29",
            "2026-12-01T23:59:59Z",
            "2026-12-01",
            "2026-12-01T10:00Z",
            "2026-12-01T10:00:05Z",
            "2026-12-01T10:00:05.1Z",
            "2026-12-01T10:00:05.123Z",
        ] {
            assert!(parse(&args(&["--since", since])).is_ok(), "{since}");
        }
    }

    #[test]
    fn each_entry_is_one_line_without_the_token_of_the_caller() {
        let token = Token::new("coor1.0123456789abcdef.secret-part").unwrap();
        let entry = json!({
            "when": "2026-12-01T10:00:00.000Z",
            "what": "token_revoke",
            "who": "admin secret",
            "target": "token 0123456789abcdef: 1 revoked",
            "why": "seen coor1.0123456789abcdef.secret-part\tin\na log",
        });
        let text = line(&entry, false, &token).unwrap();
        assert_eq!(
            text,
            "2026-12-01T10:00:00.000Z\ttoken_revoke\tadmin secret\ttoken 0123456789abcdef: 1 revoked\tseen <token> in a log\n"
        );
        let json_text = line(&entry, true, &token).unwrap();
        assert!(!json_text.contains("secret-part"));
        assert_eq!(json_text.matches('\n').count(), 1);
        assert!(line(&json!("text"), false, &token).is_err());
        let missing = line(&json!({"what": "command"}), false, &token).unwrap();
        assert_eq!(missing, "\tcommand\t\t\t\n");
    }
}
