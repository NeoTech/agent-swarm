//! The error frame of the stream of `coor monitor`: its code selects the HTTP status of docs/protocol.md ("Errors"); moved out of monitor.rs for the 400-line rule (NeoTech/agent-swarm#528).

use serde_json::Value;

use crate::credentials::Token;
use crate::error::CoorError;

/// Turn an error frame of the stream into an error. The code of the frame
/// selects the HTTP status of docs/protocol.md ("Errors").
pub(super) fn stream_error(error: &Value, token: &Token) -> CoorError {
    let field = |key: &str| {
        error
            .get(key)
            .and_then(Value::as_str)
            .map(|text| token.scrub(text))
    };
    let code = field("code").unwrap_or_else(|| "unknown".into());
    let status = match code.as_str() {
        "bad_request" | "bad_channel" => 400,
        "unauthorized" => 401,
        "forbidden" => 403,
        "not_found" => 404,
        "too_large" => 413,
        "rate_limited" => 429,
        "not_implemented" => 501,
        _ => 500,
    };
    CoorError::Refused {
        status,
        code,
        message: field("message").unwrap_or_else(|| "no error text".into()),
    }
}
