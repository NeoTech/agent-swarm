//! `coor login --console --refresh`: renew the GitHub sign-in of the saved console session with the stored refresh token (NeoTech/agent-swarm#381; docs/protocol.md, section 13; HTTP per RFC 9110).

use std::io::Write;

use serde_json::json;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::login::bad_answer;
use crate::settings::Settings;

const RENEWED: &str =
    "Renewed the GitHub sign-in of this console session. No new sign-in is necessary.\n";

/// Ask the broker to renew. `Some` is the result line: the coor token and the
/// credentials file stay as they are. `None` means that only a new sign-in
/// helps, and one line on `output` says why. Each other failure is an error,
/// so no device flow starts and no session is replaced.
pub(crate) fn renew_console(
    settings: &Settings,
    session: &Token,
    output: &mut dyn Write,
) -> Result<Option<String>, CoorError> {
    let client = Client::new(&settings.endpoint, &settings.channel, session);
    let why = match client.post_json("console/renew", &json!({})) {
        Ok(answer) if answer["state"] == "renewed" => return Ok(Some(RENEWED.into())),
        Ok(_) => return Err(bad_answer("broker")),
        Err(CoorError::Refused {
            status: 409,
            code,
            message,
        }) if code == "sign_in_needed" => message
            .chars()
            .filter(|ch| !ch.is_control())
            .take(200)
            .collect(),
        Err(CoorError::Refused { status: 404, .. }) => {
            "this broker cannot renew sessions".to_string()
        }
        // A new sign-in cannot replace a session that has ended.
        Err(CoorError::Refused {
            status: 401,
            code,
            message,
        }) => {
            return Err(CoorError::Refused {
                status: 401,
                code,
                message: format!("sign in with 'coor login --console' ({message})"),
            })
        }
        Err(err) => return Err(err),
    };
    writeln!(
        output,
        "{why}: sign in again. The new session replaces this one."
    )
    .map_err(|_| CoorError::Io("cannot show why a new sign-in is necessary".into()))?;
    Ok(None)
}

#[cfg(test)]
#[path = "login_renew_tests.rs"]
mod tests;
