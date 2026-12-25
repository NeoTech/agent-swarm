//! `coor admin audit`: the audit lines of one channel for an admin or a channel-admin; route and filters from docs/protocol.md (section 15), NeoTech/agent-swarm#155, NeoTech/agent-swarm#164 (limit, admin secret error).
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::credentials::Token;
use crate::error::{one_line, CoorError};
use crate::{credentials, http, message, settings};
use serde_json::Value;
use std::io::Write;

pub const USAGE: &str = "\
Usage: coor admin audit [--since <time>] [--agent <agent_id>] [--op <operation>] [--limit <n>] [--json] [--jq <expression>] [settings]

Prints the audit lines of the channel from the last 30 days, the newest
first: time, operation, actor, target and reason, separated by tabs.
Needs a token of the channel with the role admin, channel-admin or
coordinator. The broker admin secret cannot read it. A line never shows a
token. An age or a time before the 30 days shows all kept lines. One
answer has at most 1,000 lines (or --limit) and 4 MiB; when more lines
match, a note on stderr says so. Activity lines can push the security lines
(token_revoke, kill_switch) out of an answer: for a security check, use --op.

  --since <time>    lines at or after this time: an age (30m, 12h, 7d) or a
                    UTC time (2026-12-01, 2026-12-01T10:00Z)
  --agent <id>      lines whose actor or target is this agent, and the
                    lines of its tokens
  --op <operation>  lines of one operation: profile_set, profile_remove,
                    alias_set, alias_remove, console_login, console_message, command,
                    forced_release, merge_hold, token_issue, token_revoke,
                    kill_switch, token_login, console_allow,
                    console_deny, console_suspend, console_resume, console_renew,
                    access_request, access_approve, access_deny,
                    access_revoke, churn_clear, notes_set, process_set, queue_rules,
                    queue_cancel, train_stop, train_result or queue_solo
  --limit <n>       at most n lines, the newest; 1 to 5000 (default 1000)
  --json            one JSON object for each line
  --jq <expression> run the expression on the JSON object of each line (it
                    implies --json)
";

/// The most lines that one answer of the broker has (`MAX_AUDIT_LIMIT` of worker/src/audit.ts).
pub const MAX_LIMIT: u32 = 5000;

/// The operations of the audit history (docs/permissions.md, section 5).
pub const OPERATIONS: [&str; 30] = [
    "profile_set",
    "profile_remove",
    "alias_set",
    "alias_remove",
    "console_login",
    "console_message",
    "command",
    "forced_release",
    "merge_hold",
    "token_issue",
    "token_revoke",
    "kill_switch",
    "token_login",
    "console_allow",
    "console_deny",
    "console_suspend",
    "console_resume",
    "console_renew",
    "access_request",
    "access_approve",
    "access_deny",
    "access_revoke",
    "churn_clear",
    "notes_set",
    "process_set",
    "queue_rules",
    "queue_cancel",
    "train_stop",
    "train_result",
    "queue_solo",
];

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    since: Option<String>,
    agent: Option<String>,
    op: Option<String>,
    limit: Option<String>,
    json: bool,
    /// `--jq` (#393): the filter of each JSON line.
    jq: Option<String>,
}

/// True for a whole number from 1 to `MAX_LIMIT`, without a leading zero.
fn is_limit(text: &str) -> bool {
    !text.starts_with('0')
        && text.len() <= 4
        && text.bytes().all(|b| b.is_ascii_digit())
        && text
            .parse::<u32>()
            .is_ok_and(|n| (1..=MAX_LIMIT).contains(&n))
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
            "jq" => crate::jq::option(&mut options.jq, &mut words, inline)?,
            "since" | "agent" | "op" | "limit" => {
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
                    "limit" => (
                        &mut options.limit,
                        is_limit(&value),
                        "a number from 1 to 5000",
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
        ("limit", &options.limit),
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
            // Scrub before `one_line` cuts the text: a token across the cut leaves no part.
            .map(|key| one_line(&token.scrub(entry[*key].as_str().unwrap_or(""))))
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
    let Some((flags, mut options)) = parse(args)? else {
        return write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let jq = crate::jq::compile_option(options.jq.as_deref())?;
    options.json |= jq.is_some();
    let settings = settings::load(&flags, env)?;
    // The audit route takes a token of the channel, never the broker admin secret.
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)
        .map_err(|err| {
            if credentials::has_only_admin_secret(&settings.home) {
                admin_secret_error(settings.channel.as_str())
            } else {
                err
            }
        })?;
    let answer = http::Client::new(&settings.endpoint, &settings.channel, &token)
        .get_json(&route(&options))?;
    let entries = answer["entries"]
        .as_array()
        .ok_or_else(|| CoorError::Protocol("the answer has no 'entries' list".into()))?;
    if says_no_match(&answer, entries.len(), options.json) {
        write(out, "No audit line matches.\n")?;
    }
    let mut text = String::new();
    for entry in entries {
        text.push_str(&line(entry, options.json, &token)?);
    }
    // #393: the filter runs on all lines before the first one prints.
    if let Some(jq) = &jq {
        text = token.scrub(&jq.render_lines(&text)?);
    }
    write(out, &text)?;
    if let Some(note) = more_note(&answer, entries.len()) {
        eprintln!("{note}");
    }
    Ok(())
}

/// The error when the settings folder has only the broker admin secret: name the roles that can read the history.
fn admin_secret_error(channel: &str) -> CoorError {
    CoorError::Config(format!(
        "the broker admin secret cannot read the audit history; use a token of channel {channel} \
         with the role admin, channel-admin or coordinator (issue one with 'coor token issue')"
    ))
}

/// True when the broker left out matching lines.
fn more(answer: &Value) -> bool {
    answer["more"].as_bool() == Some(true)
}

/// True when stdout says that no line matches. With `more`, lines match but the
/// broker left them out, and only the note of `more_note` speaks.
fn says_no_match(answer: &Value, shown: usize, json: bool) -> bool {
    shown == 0 && !more(answer) && !json
}

/// The note when the broker left out matching lines, or None.
fn more_note(answer: &Value, shown: usize) -> Option<String> {
    const SECURITY: &str = "activity lines can push the security lines out of an answer; \
                            for a security check, use --op token_revoke or --op kill_switch";
    if !more(answer) {
        return None;
    }
    // No line shown: the newest matching line alone is larger than the 4 MiB of one answer.
    Some(if shown == 0 {
        format!(
            "coor admin audit: lines match, but the newest one is larger than the 4 MiB of one answer; \
             use --since, --agent or --op to read other lines; {SECURITY}"
        )
    } else {
        format!(
            "coor admin audit: more lines match than the {shown} shown; \
             use --since, --agent or --op, or a larger --limit (at most {MAX_LIMIT}); {SECURITY}"
        )
    })
}

fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
