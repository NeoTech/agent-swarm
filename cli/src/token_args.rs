//! Options of `coor token issue|list|revoke`; command forms from NeoTech/agent-swarm#6 and docs/protocol.md (section 13).

use crate::args::{self, Word, Words};
use crate::error::{one_line, CoorError};
use crate::message;
use crate::settings::Overrides;

/// The usage text of `coor token`.
pub const TOKEN_USAGE: &str = "\
Usage: coor token issue <agent_id> --out <file> [--role <role>] [limits] [settings]
       coor token list [settings]
       coor token revoke <token_id> [settings]
       coor token revoke --agent <agent_id> [settings]
       coor token revoke --all --confirm <owner/repo> [settings]
       (issue and revoke also take --reason <text>)

Only an admin can use these commands. The credentials file of the admin has
the line admin_secret = \"...\" (the admin secret of the broker), or a token
with the role admin.

  issue             make one token for an agent. The token goes only into
                    <file> (a new credentials file, mode 0600), never to the
                    screen. Move the file to the settings folder of the agent.
  --role <role>     reader (monitor only; the default), sender (and send),
                    worker (and leases), coordinator (and release the lease
                    of a different agent) or admin (and the tokens of the
                    channel). Give the lowest role that the work needs.
  --reason <text>   why you issue or revoke; the audit line of the broker
                    log has it
  --ttl-days <n>    the token expires after n days (default 90, at most 365)
  --rate <n>        limit: stored messages in one minute
  --body-bytes <n>  limit: bytes of one message body
  --streams <n>     limit: open streams (monitors) at one time
  --leases <n>      limit: leases held at one time
  list              one line of JSON for each token: id, agent, role and state
  revoke            the broker refuses the token at once and closes its
                    streams. With --agent: each token of that agent. With
                    --all: each token of the channel (the kill switch).
";

/// The roles of docs/protocol.md (section 13), from the least permission.
pub const ROLES: [&str; 5] = ["reader", "sender", "worker", "coordinator", "admin"];

/// What `coor token revoke` ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevokeTarget {
    Token(String),
    Agent(String),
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
        out: String,
        ttl_days: Option<u64>,
        /// The limits that the admin set: the wire name and the value.
        limits: Vec<(&'static str, u64)>,
    },
    List,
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
    let mut limits: Vec<(&'static str, u64)> = Vec::new();
    let (mut all, mut help) = (false, false);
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
            "role" => role = Some(reader.value(&name, inline)?),
            "out" => out = Some(reader.value(&name, inline)?),
            "agent" => agent = Some(reader.value(&name, inline)?),
            "confirm" => confirm = Some(reader.value(&name, inline)?),
            "reason" => reason = Some(args::reason(reader.value(&name, inline)?)?),
            "ttl-days" => ttl_days = Some(number(&mut reader, inline)?),
            "all" => {
                args::no_value(&name, &inline)?;
                all = true;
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
    let issue_only = role.is_some() || out.is_some() || ttl_days.is_some() || !limits.is_empty();
    let revoke_only = agent.is_some() || all || confirm.is_some();
    let no_reason = verb != "issue" && verb != "revoke" && reason.is_some();
    if (verb != "issue" && issue_only) || (verb != "revoke" && revoke_only) || no_reason {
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
            let agent = subject.ok_or_else(|| usage("coor token issue needs an agent id"))?;
            if !message::is_agent_id(&agent) {
                return Err(bad_agent());
            }
            // Least privilege: with no --role, the token is a reader.
            if role.as_deref().is_some_and(|role| !ROLES.contains(&role)) {
                return Err(usage(format!(
                    "bad --role: use one of {}",
                    ROLES.join(", ")
                )));
            }
            let out = out.filter(|path| !path.is_empty()).ok_or_else(|| {
                usage("coor token issue needs --out <file>: the token goes only into that file")
            })?;
            done(TokenAction::Issue {
                agent,
                role,
                out,
                ttl_days,
                limits,
            })
        }
        "list" if subject.is_none() => done(TokenAction::List),
        "list" => Err(usage("coor token list takes no argument")),
        "revoke" => {
            let target = match (subject, agent, all) {
                (Some(id), None, false) if is_token_id(&id) => RevokeTarget::Token(id),
                (Some(_), None, false) => {
                    return Err(usage(
                        "bad token id: use the 16 characters that 'coor token list' shows; for an agent id use --agent",
                    ))
                }
                (None, Some(agent), false) if message::is_agent_id(&agent) => RevokeTarget::Agent(agent),
                (None, Some(_), false) => return Err(bad_agent()),
                (None, None, true) => RevokeTarget::All,
                _ => return Err(usage("coor token revoke needs exactly one of: <token_id>, --agent <agent_id>, --all")),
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
mod tests {
    use super::*;

    fn parse(list: &[&str]) -> Result<TokenArgs, CoorError> {
        parse_token(&list.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn issue_options() {
        let args = parse(&[
            "issue",
            "m5-worker-2",
            "--role",
            "worker",
            "--out=/x/cred",
            "--channel",
            "a/b",
        ])
        .unwrap();
        assert_eq!(
            args.action,
            TokenAction::Issue {
                agent: "m5-worker-2".into(),
                role: Some("worker".into()),
                out: "/x/cred".into(),
                ttl_days: None,
                limits: vec![]
            }
        );
        // Least privilege: no --role means that the broker gives the role reader.
        let plain = parse(&[
            "issue",
            "fork-agent",
            "--out",
            "f",
            "--reason",
            "an outside agent",
        ])
        .unwrap();
        assert_eq!(
            plain.action,
            TokenAction::Issue {
                agent: "fork-agent".into(),
                role: None,
                out: "f".into(),
                ttl_days: None,
                limits: vec![]
            }
        );
        assert_eq!(plain.reason.as_deref(), Some("an outside agent"));
        assert_eq!(
            with_reason(serde_json::json!({"all": true}), Some("x")),
            serde_json::json!({"all": true, "reason": "x"})
        );
        assert_eq!(
            with_reason(serde_json::json!({"all": true}), None),
            serde_json::json!({"all": true})
        );
        assert_eq!(args.overrides.channel.as_deref(), Some("a/b"));
        let args = parse(&[
            "issue",
            "a",
            "--role",
            "sender",
            "--out",
            "f",
            "--ttl-days",
            "7",
            "--rate",
            "3",
            "--streams=1",
            "--rate",
            "5",
            "--body-bytes",
            "100",
            "--leases",
            "0",
        ])
        .unwrap();
        let TokenAction::Issue {
            ttl_days, limits, ..
        } = args.action
        else {
            panic!("not issue")
        };
        assert_eq!(ttl_days, Some(7));
        assert_eq!(
            limits,
            vec![
                ("streams", 1),
                ("messages_per_minute", 5),
                ("body_bytes", 100),
                ("leases", 0)
            ]
        );
    }

    #[test]
    fn list_and_revoke() {
        assert_eq!(parse(&["list"]).unwrap().action, TokenAction::List);
        assert_eq!(parse(&["--help"]).unwrap().action, TokenAction::Help);
        assert_eq!(
            parse(&["revoke", "0123456789abcdef"]).unwrap().action,
            TokenAction::Revoke(RevokeTarget::Token("0123456789abcdef".into()))
        );
        assert_eq!(
            parse(&["revoke", "--agent", "m5-worker-2"]).unwrap().action,
            TokenAction::Revoke(RevokeTarget::Agent("m5-worker-2".into()))
        );
        let all = parse(&["revoke", "--all", "--confirm", "NeoTech/Camcraft"]).unwrap();
        assert_eq!(all.action, TokenAction::Revoke(RevokeTarget::All));
        assert_eq!(all.confirm.as_deref(), Some("NeoTech/Camcraft"));
    }

    #[test]
    fn bad_words_are_usage_errors() {
        for bad in [
            vec![],
            vec!["make"],
            vec!["issue"],
            vec!["issue", "a"],
            vec!["issue", "a", "--role", "worker"],
            vec!["issue", "a", "--out", "f", "--reason", ""],
            vec!["issue", "a", "--out", "f", "--reason", "two\nlines"],
            vec!["list", "--reason", "x"],
            vec!["issue", "a", "--role", "root", "--out", "f"],
            vec!["issue", "a", "--role", "lease", "--out", "f"],
            vec!["issue", "Bad Agent", "--role", "worker", "--out", "f"],
            vec!["issue", "a", "b", "--role", "worker", "--out", "f"],
            vec![
                "issue", "a", "--role", "worker", "--out", "f", "--rate", "x",
            ],
            vec![
                "issue",
                "a",
                "--role",
                "worker",
                "--out",
                "f",
                "--ttl-days",
                "-1",
            ],
            vec![
                "issue", "a", "--role", "worker", "--out", "f", "--token", "x",
            ],
            vec![
                "issue", "a", "--role", "worker", "--out", "f", "--agent", "b",
            ],
            vec!["list", "x"],
            vec!["list", "--role", "worker"],
            vec!["revoke"],
            vec!["revoke", "m5-worker-2"],
            vec!["revoke", "0123456789ABCDEF"],
            vec!["revoke", "0123456789abcdef", "--agent", "a"],
            vec!["revoke", "--agent", "A B"],
            vec!["revoke", "--all"],
            vec!["revoke", "--all=yes", "--confirm", "a/b"],
            vec!["revoke", "--agent", "a", "--confirm", "a/b"],
            vec!["revoke", "--all", "--agent", "a", "--confirm", "a/b"],
            vec!["revoke", "0123456789abcdef", "--out", "f"],
        ] {
            let err = parse(&bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }
}
