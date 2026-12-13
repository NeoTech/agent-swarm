//! `coor token issue|list|revoke` for an admin; routes from docs/protocol.md (section 13), rules from NeoTech/agent-swarm#6 and NeoTech/agent-swarm#19 (item 2: a token is never on the screen or on a command line).

use std::io::Write;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::settings::Settings;
use crate::token_args::{is_token_id, with_reason, RevokeTarget, TokenAction, TokenArgs};

#[path = "token_interactive.rs"]
mod interactive;
pub use interactive::{run as run_interactive, run_with_io};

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

/// Write the token line and flush it to the disk.
fn write_line(file: &mut std::fs::File, line: &[u8]) -> std::io::Result<()> {
    file.write_all(line).and_then(|()| file.sync_all())
}

fn issue(
    client: &Client,
    settings: &Settings,
    payload: &Value,
    out_path: &Path,
    out: &mut dyn Write,
    write: impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> Result<(), CoorError> {
    let mut file = reserve(out_path)?;
    let drop_file = |err: CoorError| {
        // The file is empty, or its token is revoked: no live token is lost with it.
        let _ = std::fs::remove_file(out_path);
        err
    };
    let mut answer = client.post_json("tokens", payload).map_err(drop_file)?;
    let text = answer
        .as_object_mut()
        .and_then(|object| object.remove("token"))
        .and_then(|value| value.as_str().map(str::to_string))
        .filter(|text| is_token_text(text));
    let Some((text, token)) = text.and_then(|text| Token::new(&text).map(|token| (text, token)))
    else {
        return Err(drop_file(CoorError::Protocol(
            "the answer has no token; look at 'coor token list' and revoke a token that you do not know".into(),
        )));
    };
    // From here, each error revokes the new token: no file holds it (#254).
    crate::issued::track(&settings.endpoint, &settings.channel, &token);
    let Some(id) = answer
        .get("token_id")
        .and_then(Value::as_str)
        .filter(|id| is_token_id(id))
        .map(str::to_string)
    else {
        crate::issued::settle_to_stderr(&token);
        return Err(drop_file(CoorError::Protocol(
            "the answer has no token id; the line before tells if coor revoked the token".into(),
        )));
    };
    if let Err(err) = write(&mut file, format!("token = \"{text}\"\n").as_bytes()) {
        drop(file);
        crate::issued::settle_to_stderr(&token);
        return Err(drop_file(CoorError::Io(format!(
            "the broker made the token {id}, but coor could not write {}: {}; the line before tells if coor revoked the token",
            out_path.display(),
            err.kind()
        ))));
    }
    crate::issued::stored(&token);
    // The line has the token id and no token.
    print(out, &answer)
}

fn list(
    client: &Client,
    console_only: bool,
    jq: Option<&str>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let jq = crate::jq::compile_option(jq)?;
    let answer = client.get_json("tokens")?;
    let tokens = answer
        .get("tokens")
        .and_then(Value::as_array)
        .ok_or_else(|| CoorError::Protocol("the answer has no 'tokens' list".into()))?;
    let shown = tokens.iter().filter(|token| {
        !console_only || token.get("role").and_then(Value::as_str) == Some("console")
    });
    let Some(jq) = jq else {
        for token in shown {
            print(out, token)?;
        }
        return Ok(());
    };
    // #393: each token line is filtered before the first output.
    let mut text = String::new();
    for token in shown {
        text.push_str(&jq.render(token)?);
    }
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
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
            issue(
                &client,
                settings,
                &payload,
                Path::new(path),
                out,
                write_line,
            )
        }
        TokenAction::List => list(&client, false, args.jq.as_deref(), out),
        TokenAction::ListConsole => list(&client, true, args.jq.as_deref(), out),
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

    /// `coor token issue` (#254): a token that does not reach the --out file
    /// revokes itself; a token in the file is kept.
    #[test]
    fn an_issued_token_that_is_not_written_is_revoked() {
        use crate::issued::tests::{assert_self_revoke, broker, new_token, revoked, settings};
        for case in ["write fails", "no token id", "written"] {
            let token = new_token();
            let text = &token.authorization()[7..];
            let id = if case == "no token id" {
                Value::Null
            } else {
                json!(token.id().unwrap())
            };
            let mut answers = vec![(201, json!({"token": text, "token_id": id}).to_string())];
            if case != "written" {
                answers.push(revoked(&token));
            }
            let (base, server) = broker(answers);
            let settings = settings(&base);
            std::fs::create_dir_all(&settings.home).unwrap();
            let path = settings.home.join("credentials");
            let admin = Token::new("test-only-admin-credential").unwrap();
            let client = Client::new(&settings.endpoint, &settings.channel, &admin);
            let mut out = Vec::new();
            let result = issue(
                &client,
                &settings,
                &json!({"agent": "a"}),
                &path,
                &mut out,
                |file: &mut std::fs::File, line: &[u8]| match case {
                    "write fails" => Err(std::io::Error::other("disk full")),
                    _ => write_line(file, line),
                },
            );
            let requests = server.join().unwrap();
            assert!(requests[0].starts_with("POST /v1/channels/example/repo/tokens HTTP/1.1"));
            if case == "written" {
                result.unwrap();
                assert_eq!(requests.len(), 1);
                assert!(std::fs::read_to_string(&path).unwrap().contains(text));
                assert!(!String::from_utf8(out).unwrap().contains(text));
            } else {
                assert!(result.is_err(), "{case}");
                assert_self_revoke(&requests[1], &token);
                assert!(!path.exists(), "{case}");
            }
            assert_eq!(crate::issued::settle(&token), None);
            std::fs::remove_dir_all(&settings.home).unwrap();
        }
    }
}
