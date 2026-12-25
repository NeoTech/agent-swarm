//! Options of `coor token issue|list|revoke`; command forms from NeoTech/agent-swarm#6 and docs/protocol.md (section 13).

use crate::args::{self, Word, Words};
use crate::error::{one_line, CoorError};
use crate::message;
use crate::settings::Overrides;

/// The usage text of `coor token`.
pub const TOKEN_USAGE: &str = "\
Usage: coor token issue <agent_id> --out <file> [--role <role>] [--interactive] [limits] [settings]
       coor token list [--console] [--jq <expression>] [settings]
       coor token revoke <token_id> [settings]
       coor token revoke --agent <agent_id> [settings]
       coor token revoke --console-login <github_login> [settings]
       coor token revoke --all --confirm <owner/repo> [settings]
       (issue and revoke also take --reason <text>)

Use the broker admin secret or a token with the role admin or channel-admin.
A channel-admin manages agent tokens in its own channel.

  issue             make one token for an agent. The token goes only into
                    <file> (a new credentials file, mode 0600), never to the
                    screen. Move the file to the settings folder of the agent.
  --role <role>     reader (monitor only; the default), sender (and send),
                    worker (and leases), coordinator (and release the lease
                    of a different agent) or admin (and the tokens of the
                    channel), or channel-admin (token routes only), or
                    bridge (coor bridge github: github:<login> leases only),
                    or ci-reporter (the post-merge workflow: it reports the
                    result of a base with coor queue merge main-result, and
                    nothing else; only an admin issues it).
                    Give the lowest role that the work needs.
  --owner <login>   profile owner (GitHub login); issue only
  --reason <text>   why you issue or revoke; the audit line of the broker
                    log has it
  --ttl-days <n>    the token expires after n days (default 90, at most 365)
  --rate <n>        limit: stored messages in one minute
  --body-bytes <n>  limit: bytes of one message body
  --streams <n>     limit: open streams (monitors) at one time
  --leases <n>      limit: leases held at one time
  --interactive     issue only: ask on the terminal for each value that no flag
                    gives, show a summary and confirm before creating the
                    token. No token is ever asked or shown.
  list              one line of JSON for each token: id, agent, role and state
  --console         list only console sessions: GitHub login, created, last
                    used and last permission check
  --jq <expression> list only: run the expression on the JSON of each token
                    line, as 'gh --jq' does (issue and revoke refuse it)
  revoke            the broker refuses the token at once and closes its
                    streams. With --agent: each token of that agent. With
                    --console-login: each console session of that GitHub
                    login. With --all: each token of the channel (the kill
                    switch). It also turns GitHub sign-in off and ends the
                    approvals of outside accounts, if the answer has
                    \"login\": \"off\" (an older broker does not do this).
";

/// The roles of docs/protocol.md (section 13).
pub const ROLES: [&str; 8] = [
    "reader",
    "sender",
    "worker",
    "coordinator",
    "admin",
    "channel-admin",
    "bridge",
    "ci-reporter",
];

/// What `coor token revoke` ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevokeTarget {
    Token(String),
    Agent(String),
    /// Each console session of one GitHub login (#154).
    ConsoleLogin(String),
    /// Each token of the channel.
    All,
}

/// What `coor token` must do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenAction {
    Issue {
        agent: String,
        /// `None`: the broker gives the role with the least permission, `reader`.
        role: Option<String>,
        owner: Option<String>,
        out: String,
        ttl_days: Option<u64>,
        /// The limits that the admin set: the wire name and the value.
        limits: Vec<(&'static str, u64)>,
    },
    List,
    /// Only the console sessions (#154).
    ListConsole,
    Revoke(RevokeTarget),
    Help,
}

/// The part of the request body that `issue` and `revoke` share.
pub fn with_reason(mut payload: serde_json::Value, reason: Option<&str>) -> serde_json::Value {
    if let Some(why) = reason {
        payload["reason"] = serde_json::Value::String(why.to_string());
    }
    payload
}

/// The parsed words after `coor token`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenArgs {
    pub overrides: Overrides,
    pub action: TokenAction,
    /// The value of `--confirm`. `coor token` compares it with the channel.
    pub confirm: Option<String>,
    /// The value of `--reason`: why the admin issues or revokes.
    pub reason: Option<String>,
    /// `--jq` of `list` (#393): the filter of each token line.
    pub jq: Option<String>,
    /// `--interactive` of `issue` (#498).
    pub interactive: bool,
}

fn usage(text: impl Into<String>) -> CoorError {
    CoorError::Usage(text.into())
}

/// True for a token id: 16 characters of `0-9 a-f`.
pub fn is_token_id(text: &str) -> bool {
    text.len() == 16
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn limit_name(option: &str) -> Option<&'static str> {
    match option {
        "rate" => Some("messages_per_minute"),
        "body-bytes" => Some("body_bytes"),
        "streams" => Some("streams"),
        "leases" => Some("leases"),
        _ => None,
    }
}

/// Parse the words after `coor token`.
pub fn parse_token(words: &[String]) -> Result<TokenArgs, CoorError> {
    let mut overrides = Overrides::default();
    let mut plain: Vec<String> = Vec::new();
    let (mut role, mut out, mut agent, mut confirm, mut reason) = (None, None, None, None, None);
    let mut ttl_days: Option<u64> = None;
    let mut owner = None;
    let mut limits: Vec<(&'static str, u64)> = Vec::new();
    let (mut all, mut help, mut console, mut interactive) = (false, false, false, false);
    let mut console_login = None;
    let mut jq = None;
    let mut reader = Words::new(words);
    while let Some(word) = reader.next() {
        let (name, inline) = match word {
            Word::Option(name, inline) => (name, inline),
            Word::Plain(text) => {
                plain.push(text);
                continue;
            }
        };
        let number = |reader: &mut Words<'_>, inline| -> Result<u64, CoorError> {
            let text = reader.value(&name, inline)?;
            text.parse::<u64>()
                .ok()
                .filter(|n| *n <= 1_000_000)
                .ok_or_else(|| usage(format!("the option --{name} needs a whole number from 0")))
        };
        match name.as_str() {
            "help" => help = true,
            "interactive" => {
                args::no_value(&name, &inline)?;
                interactive = true;
            }
            "jq" => crate::jq::option(&mut jq, &mut reader, inline)?,
            "owner" => {
                let value = reader.value(&name, inline)?;
                if !crate::profile::valid_owner(&value) {
                    return Err(usage("invalid owner login"));
                }
                owner = Some(value);
            }
            "role" => role = Some(reader.value(&name, inline)?),
            "out" => out = Some(reader.value(&name, inline)?),
            "agent" => agent = Some(reader.value(&name, inline)?),
            "confirm" => {
                let value = reader.value(&name, inline)?;
                crate::channel::Channel::option(&name, &value)?;
                confirm = Some(value);
            }
            "reason" => reason = Some(args::reason(reader.value(&name, inline)?)?),
            "ttl-days" => ttl_days = Some(number(&mut reader, inline)?),
            "all" => {
                args::no_value(&name, &inline)?;
                all = true;
            }
            "console" => {
                args::no_value(&name, &inline)?;
                console = true;
            }
            "console-login" => {
                let value = reader.value(&name, inline)?;
                if !crate::profile::valid_owner(&value) {
                    return Err(usage("bad --console-login: use a GitHub login"));
                }
                console_login = Some(value);
            }
            other => {
                if let Some(limit) = limit_name(other) {
                    let value = number(&mut reader, inline)?;
                    limits.retain(|(key, _)| *key != limit);
                    limits.push((limit, value));
                } else if !args::settings_option(&mut overrides, &mut reader, &name, inline)? {
                    return Err(args::unknown("token", &name));
                }
            }
        }
    }
    let done = |action| {
        Ok(TokenArgs {
            overrides: overrides.clone(),
            action,
            confirm: confirm.clone(),
            reason: reason.clone(),
            jq: jq.clone(),
            interactive,
        })
    };
    if help {
        return done(TokenAction::Help);
    }
    let mut plain = plain.into_iter();
    let verb = plain
        .next()
        .ok_or_else(|| usage("coor token needs issue, list or revoke; run 'coor token --help'"))?;
    let subject = plain.next();
    if plain.next().is_some() {
        return Err(usage(format!(
            "coor token {} takes at most one argument; run 'coor token --help'",
            one_line(&verb).chars().take(40).collect::<String>()
        )));
    }
    let issue_only = owner.is_some()
        || role.is_some()
        || out.is_some()
        || ttl_days.is_some()
        || !limits.is_empty();
    // #393: issue and revoke change the tokens first; only list takes --jq.
    if jq.is_some() && verb != "list" {
        return Err(crate::jq::only_for("coor token list"));
    }
    let revoke_only = agent.is_some() || all || confirm.is_some() || console_login.is_some();
    let no_reason = verb != "issue" && verb != "revoke" && reason.is_some();
    if verb != "issue" && interactive {
        return Err(usage(
            "--interactive goes only with 'coor token issue'; run 'coor token --help'",
        ));
    }
    if (verb != "issue" && issue_only)
        || (verb != "revoke" && revoke_only)
        || (verb != "list" && console)
        || no_reason
    {
        return Err(usage(format!(
            "an option does not go with 'coor token {}'; run 'coor token --help'",
            one_line(&verb).chars().take(40).collect::<String>()
        )));
    }
    let bad_agent = || {
        usage(
            "bad agent id: use 1-64 characters of a-z 0-9 . _ - and start with a letter or a digit",
        )
    };
    match verb.as_str() {
        "issue" => {
            let agent = match subject {
                Some(agent) => {
                    if !message::is_agent_id(&agent) {
                        return Err(bad_agent());
                    }
                    agent
                }
                None if interactive => String::new(),
                None => return Err(usage(
                    "coor token issue needs an agent id; --interactive asks for it on a terminal",
                )),
            };
            // Least privilege: with no --role, the token is a reader.
            if role.as_deref().is_some_and(|role| !ROLES.contains(&role)) {
                return Err(usage(format!(
                    "bad --role: use one of {}",
                    ROLES.join(", ")
                )));
            }
            let out = match out.filter(|path| !path.is_empty()) {
                Some(path) => path,
                None if interactive => String::new(),
                None => {
                    return Err(usage(
                        "coor token issue needs --out <file>: the token goes only into that file; --interactive asks for it on a terminal",
                    ))
                }
            };
            done(TokenAction::Issue {
                agent,
                role,
                owner,
                out,
                ttl_days,
                limits,
            })
        }
        "list" if subject.is_none() && console => done(TokenAction::ListConsole),
        "list" if subject.is_none() => done(TokenAction::List),
        "list" => Err(usage("coor token list takes no argument")),
        "revoke" => {
            let target = match (subject, agent, all, console_login) {
                (None, None, false, Some(login)) => RevokeTarget::ConsoleLogin(login),
                (Some(id), None, false, None) if is_token_id(&id) => RevokeTarget::Token(id),
                (Some(_), None, false, None) => {
                    return Err(usage(
                        "bad token id: use the 16 characters that 'coor token list' shows; for an agent id use --agent",
                    ))
                }
                (None, Some(agent), false, None) if message::is_agent_id(&agent) => RevokeTarget::Agent(agent),
                (None, Some(_), false, None) => return Err(bad_agent()),
                (None, None, true, None) => RevokeTarget::All,
                _ => return Err(usage("coor token revoke needs exactly one of: <token_id>, --agent <agent_id>, --console-login <github_login>, --all")),
            };
            if (target == RevokeTarget::All) != confirm.is_some() {
                return Err(usage(
                    "--all ends each token of the channel and needs --confirm <owner/repo>; --confirm goes only with --all",
                ));
            }
            done(TokenAction::Revoke(target))
        }
        _ => Err(usage(
            "coor token needs issue, list or revoke; run 'coor token --help'",
        )),
    }
}

#[cfg(test)]
#[path = "token_args_tests.rs"]
mod tests;
