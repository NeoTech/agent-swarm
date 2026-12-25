//! Access requests of outside GitHub accounts (NeoTech/agent-swarm#336): the login texts and `coor admin access`; route from docs/protocol.md, broker HTTP calls use RFC 9110.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::console_access::is_github_login;
use crate::error::CoorError;
use crate::{credentials, http, settings};
use serde_json::{json, Value};
use std::io::Write;

pub const USAGE: &str = "\
Usage: coor admin access list [settings]
       coor admin access approve <github-login> --role worker|sender|reader
                                 [--agents <n>] [--expires <days>d] [settings]
       coor admin access deny <github-login> [settings]
       coor admin access revoke <github-login> [settings]

The access requests of the channel (--channel). A GitHub account with read
access only to a public repository cannot sign in by itself: coor login and
coor join record an access request and issue no token. approve lets the
account sign in with the normal device flow: --role is the highest role
(required; the threat model advises reader for an outside contributor),
--agents the most agent names (1 to 16, default 1),
--expires the life of the approval (1d to 365d, default 90d). A token of
the account ends at the latest with the approval. deny refuses a pending
request; the account cannot ask again until an admin approves it. revoke
ends an approval and revokes each live token of the account. Only the
admin secret or an admin token can decide; a channel-admin token can list.
In place of the login, id--<GitHub id> names the account by its id. If two
accounts used one login, approve needs the id.
list prints: login, GitHub id, state, role, agents, expires at, agent of
the request, decided by.
";

/// The fixed CLI text of each access refusal of the broker. Broker error text stays private.
const REFUSALS: [(&str, &str); 5] = [
    (
        "access_pending",
        "the access request of this GitHub account waits for an admin of the channel",
    ),
    (
        "access_denied",
        "an admin of the channel denied the access request of this GitHub account",
    ),
    (
        "access_revoked",
        "an admin of the channel revoked the access of this GitHub account",
    ),
    (
        "access_limit",
        "the approval allows no more agents, or the channel has too many pending requests",
    ),
    (
        "access_conflict",
        "a different GitHub account holds an approval for this login",
    ),
];

/// The code and fixed text of an access refusal in an error body of the broker.
pub(crate) fn refusal_text(body: &str) -> Option<(&'static str, &'static str)> {
    let value: Value = serde_json::from_str(body).ok()?;
    let code = value["error"]["code"].as_str()?;
    REFUSALS.into_iter().find(|(known, _)| *known == code)
}

/// The code and fixed text of an access refusal of the login exchange, or `None`.
pub(crate) fn refusal(
    answer: &mut ureq::http::Response<ureq::Body>,
) -> Option<(&'static str, &'static str)> {
    let body = answer
        .body_mut()
        .with_config()
        .limit(16_384)
        .read_to_string()
        .ok()?;
    refusal_text(&body)
}

/// The text of an access request that waits for an admin: the error of a
/// sign-in that got the 202 answer of [`pending_request`]. `coor agent new`
/// and `coor join` show it as a state, not as a crash (#497, #496).
pub(crate) fn waiting(err: &crate::error::CoorError) -> Option<&str> {
    match err {
        crate::error::CoorError::Refused {
            status: 202,
            code,
            message,
        } if code == "access_pending" => Some(message),
        _ => None,
    }
}

/// The text of a 202 answer of the login exchange: the broker recorded an access request and issued no token.
pub(crate) fn pending_request(answer: &Value) -> Option<String> {
    if answer["access"].as_str() != Some("pending") {
        return None;
    }
    let login = answer["login"].as_str().filter(|l| is_github_login(l))?;
    let role = answer["role"]
        .as_str()
        .filter(|role| matches!(*role, "reader" | "sender" | "worker"))?;
    Some(format!(
        "access request recorded for {login} ({role}), no token; an admin runs 'coor admin access approve {login} --role reader' (or sender, worker), then run this command again"
    ))
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    List,
    Approve {
        login: String,
        role: String,
        agents: u32,
        days: u32,
    },
    Deny(String),
    Revoke(String),
}

/// `<n>d` with n from 1 to 365.
fn days(text: &str) -> Option<u32> {
    let digits = text.strip_suffix('d')?;
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| (1..=365).contains(n))
}

fn parse(args: &[String]) -> Result<Option<(settings::Overrides, Action)>, CoorError> {
    let mut overrides = settings::Overrides::default();
    let mut plain = Vec::new();
    let (mut role, mut agents, mut expires) = (None, None, None);
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) => plain.push(value),
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline)
                if matches!(name.as_str(), "role" | "agents" | "expires") =>
            {
                let slot = match name.as_str() {
                    "role" => &mut role,
                    "agents" => &mut agents,
                    _ => &mut expires,
                };
                if slot.is_some() {
                    return Err(CoorError::Usage(format!("give --{name} once")));
                }
                *slot = Some(words.value(&name, inline)?);
            }
            Word::Option(name, inline) => {
                if !settings_option(&mut overrides, &mut words, &name, inline)? {
                    return Err(unknown("admin access", &name));
                }
            }
        }
    }
    let approve = plain.first().is_some_and(|word| word == "approve");
    if !approve && (role.is_some() || agents.is_some() || expires.is_some()) {
        return Err(CoorError::Usage(
            "--role, --agents and --expires go with approve only".into(),
        ));
    }
    let action = match plain.as_slice() {
        [] => return Ok(None),
        [word] if word == "list" => Action::List,
        [word, login] if matches!(word.as_str(), "approve" | "deny" | "revoke") => {
            if !is_github_login(login) {
                return Err(CoorError::Usage("invalid GitHub login".into()));
            }
            let login = login.clone();
            match word.as_str() {
                "deny" => Action::Deny(login),
                "revoke" => Action::Revoke(login),
                _ => {
                    let role = role.unwrap_or_default();
                    if !matches!(role.as_str(), "worker" | "sender" | "reader") {
                        return Err(CoorError::Usage(
                            "approve needs --role worker, sender or reader".into(),
                        ));
                    }
                    let agents = match agents {
                        None => 1,
                        Some(text) => text
                            .parse()
                            .ok()
                            .filter(|n| (1..=16).contains(n) && !text.starts_with('+'))
                            .ok_or_else(|| {
                                CoorError::Usage("--agents is a number from 1 to 16".into())
                            })?,
                    };
                    let days = match expires {
                        None => 90,
                        Some(text) => days(&text)
                            .ok_or_else(|| CoorError::Usage("--expires is 1d to 365d".into()))?,
                    };
                    Action::Approve {
                        login,
                        role,
                        agents,
                        days,
                    }
                }
            }
        }
        _ => return Err(CoorError::Usage(USAGE.into())),
    };
    Ok(Some((overrides, action)))
}

/// One line of `list`, or `None` for a row that the protocol does not permit.
fn row_line(row: &Value) -> Option<String> {
    // Each text comes from the broker: keep it on one line.
    let clean = |text: &str| -> String { text.chars().filter(|c| !c.is_control()).collect() };
    let opt = |value: &Value| match value {
        Value::Null => Some("-".to_owned()),
        Value::String(text) => Some(clean(text)),
        Value::Number(n) => n.as_u64().map(|n| n.to_string()),
        _ => None,
    };
    let login = row["login"].as_str().filter(|l| is_github_login(l))?;
    let id = row["github_id"].as_u64().filter(|n| *n > 0)?;
    let state = row["state"]
        .as_str()
        .filter(|s| matches!(*s, "pending" | "approved" | "denied" | "revoked"))?;
    let role = row["role"]
        .as_str()
        .filter(|r| matches!(*r, "worker" | "sender" | "reader"))?;
    let agents = opt(&row["agents"])?;
    let expires = opt(&row["expires_at"])?;
    let agent = opt(&row["agent"])?;
    let by = opt(&row["decided_by"])?;
    Some(format!(
        "{login}\t{id}\t{state}\t{role}\t{agents}\t{expires}\t{agent}\t{by}\n"
    ))
}

pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let Some((overrides, action)) = parse(args)? else {
        return write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&overrides, env)?;
    let token = credentials::load_admin(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let body = match &action {
        Action::List => {
            let answer = client.get_json("login/access")?;
            let rows = answer["requests"]
                .as_array()
                .ok_or_else(|| CoorError::Protocol("invalid access request list".into()))?;
            if rows.is_empty() {
                return write(out, "The channel has no access requests.\n");
            }
            for row in rows {
                let line = row_line(row)
                    .ok_or_else(|| CoorError::Protocol("invalid access request entry".into()))?;
                write(out, &line)?;
            }
            return Ok(());
        }
        Action::Approve {
            login,
            role,
            agents,
            days,
        } => {
            json!({"action": "approve", "login": login, "role": role, "agents": agents, "days": days})
        }
        Action::Deny(login) => json!({"action": "deny", "login": login}),
        Action::Revoke(login) => json!({"action": "revoke", "login": login}),
    };
    let answer = client.post_json("login/access", &body)?;
    let state = answer["state"].as_str();
    let text = match (&action, state) {
        (
            Action::Approve {
                login,
                role,
                agents,
                ..
            },
            Some("approved"),
        ) => {
            let until = answer["expires_at"].as_str().unwrap_or("-");
            let until: String = until.chars().filter(|c| !c.is_control()).collect();
            format!("{login} is approved: {role}, at most {agents} agents, until {until}.\n")
        }
        (Action::Deny(login), Some("denied")) => {
            format!("The access request of {login} is denied.\n")
        }
        (Action::Revoke(login), Some("revoked")) => format!(
            "The access of {login} is revoked; {} tokens revoked.\n",
            answer["revoked_tokens"].as_u64().unwrap_or(0)
        ),
        _ => {
            return Err(CoorError::Protocol(
                "the access request answer has no valid state".into(),
            ))
        }
    };
    write(out, &text)
}

fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .map_err(|_| CoorError::Io("cannot write access request output".into()))
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
