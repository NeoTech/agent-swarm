//! `coor token issue|list|revoke` for an admin; routes from docs/protocol.md (section 13), rules from NeoTech/agent-swarm#6 and NeoTech/agent-swarm#19 (item 2: a token is never on the screen or on a command line).

use std::io::Write;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::settings::Settings;
use crate::token_args::{is_token_id, with_reason, RevokeTarget, TokenAction, TokenArgs};

/// Make the file for the new token before the broker makes the token: a
/// path that cannot be written must not cost a token. The file is new (an
/// existing file is never replaced) and only the owner can read it.
fn reserve(path: &Path) -> Result<std::fs::File, CoorError> {
    crate::secret_permissions::open_new_private(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            CoorError::Usage(format!(
                "{} exists; --out needs a new file, so that no credentials file is replaced",
                path.display()
            ))
        } else {
            CoorError::Io(format!("cannot make {}: {err}", path.display()))
        }
    })
}

/// True for a text with the characters of a token (docs/protocol.md,
/// section 13). Such a text needs no escape in the credentials file.
fn is_token_text(text: &str) -> bool {
    (16..=256).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn print(out: &mut dyn Write, value: &Value) -> Result<(), CoorError> {
    writeln!(out, "{value}")
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

/// The body of the issue request.
fn issue_payload(
    agent: &str,
    role: Option<&str>,
    reason: Option<&str>,
    ttl_days: Option<u64>,
    limits: &[(&'static str, u64)],
) -> Value {
    let mut payload = with_reason(json!({"agent": agent}), reason);
    // With no role, the broker gives the role with the least permission.
    if let Some(role) = role {
        payload["role"] = json!(role);
    }
    if let Some(days) = ttl_days {
        payload["ttl_days"] = json!(days);
    }
    if !limits.is_empty() {
        let map: Map<String, Value> = limits
            .iter()
            .map(|(key, value)| (key.to_string(), json!(value)))
            .collect();
        payload["limits"] = Value::Object(map);
    }
    payload
}

fn issue(
    client: &Client,
    payload: &Value,
    out_path: &Path,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let mut file = reserve(out_path)?;
    let drop_file = |err: CoorError| {
        // The file is empty: no token is lost with it.
        let _ = std::fs::remove_file(out_path);
        err
    };
    let mut answer = client.post_json("tokens", payload).map_err(drop_file)?;
    let token = answer
        .as_object_mut()
        .and_then(|object| object.remove("token"))
        .and_then(|value| value.as_str().map(str::to_string))
        .filter(|text| is_token_text(text));
    let id = answer
        .get("token_id")
        .and_then(Value::as_str)
        .filter(|id| is_token_id(id))
        .map(str::to_string);
    let (Some(token), Some(id)) = (token, id) else {
        return Err(drop_file(CoorError::Protocol(
            "the answer has no token; look at 'coor token list' and revoke a token that you do not know".into(),
        )));
    };
    file.write_all(format!("token = \"{token}\"\n").as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|err| {
            CoorError::Io(format!(
                "the broker made the token {id}, but coor could not write {}: {}; run 'coor token revoke {id}' and issue again",
                out_path.display(),
                err.kind()
            ))
        })?;
    // The line has the token id and no token.
    print(out, &answer)
}

fn list(client: &Client, console_only: bool, out: &mut dyn Write) -> Result<(), CoorError> {
    let answer = client.get_json("tokens")?;
    let tokens = answer
        .get("tokens")
        .and_then(Value::as_array)
        .ok_or_else(|| CoorError::Protocol("the answer has no 'tokens' list".into()))?;
    for token in tokens {
        if !console_only || token.get("role").and_then(Value::as_str) == Some("console") {
            print(out, token)?;
        }
    }
    Ok(())
}

/// Run `coor token`. `credential` is the admin secret or an admin token.
/// It goes only into the `Authorization` header.
pub fn run(
    settings: &Settings,
    credential: &Token,
    args: &TokenArgs,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let client = Client::new(&settings.endpoint, &settings.channel, credential);
    match &args.action {
        TokenAction::Help => Ok(()),
        TokenAction::Issue {
            agent,
            role,
            owner,
            out: path,
            ttl_days,
            limits,
        } => {
            let mut payload = issue_payload(
                agent,
                role.as_deref(),
                args.reason.as_deref(),
                *ttl_days,
                limits,
            );
            if let Some(owner) = owner {
                payload["owner"] = json!(owner);
            }
            issue(&client, &payload, Path::new(path), out)
        }
        TokenAction::List => list(&client, false, out),
        TokenAction::ListConsole => list(&client, true, out),
        TokenAction::Revoke(target) => {
            let payload = match target {
                RevokeTarget::Token(id) => json!({"token_id": id}),
                RevokeTarget::Agent(agent) => json!({"agent": agent}),
                RevokeTarget::ConsoleLogin(login) => json!({"console_login": login}),
                RevokeTarget::All => {
                    // The kill switch ends each agent of the channel. The
                    // admin must write the channel name a second time.
                    let confirmed = args
                        .confirm
                        .as_deref()
                        .is_some_and(|name| name.to_ascii_lowercase() == settings.channel.key());
                    if !confirmed {
                        return Err(CoorError::Usage(format!(
                            "--confirm must be the channel of this command: {}",
                            settings.channel.as_str()
                        )));
                    }
                    json!({"all": true})
                }
            };
            print(
                out,
                &client.post_json(
                    "tokens/revoke",
                    &with_reason(payload, args.reason.as_deref()),
                )?,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_text_needs_no_escape() {
        assert!(is_token_text("coor1.0123456789abcdef.AbC_-xyz"));
        for bad in [
            "",
            "short",
            "has space in the text",
            "quote\"in-the-text-here",
            "back\\slash-in-the-text",
            "new\nline-in-the-text-here",
        ] {
            assert!(!is_token_text(bad), "{bad:?}");
        }
        assert!(!is_token_text(&"a".repeat(257)));
    }

    #[test]
    fn the_out_file_is_new_and_private() {
        let dir = std::env::temp_dir().join(format!("coor-token-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("credentials");
        let _ = std::fs::remove_file(&path);
        let file = reserve(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        drop(file);
        let again = reserve(&path).unwrap_err();
        assert_eq!(again.exit_code(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
