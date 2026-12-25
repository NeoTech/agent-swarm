//! The broker step of `coor preflight` (NeoTech/agent-swarm#265, #268, #355): send the result, read the final result and set the agent status; wire format in docs/protocol.md, section 25.

use serde_json::Value;

use crate::error::CoorError;
use crate::preflight::{wait_reason, Level, Outcome};
use crate::{credentials, http, settings};

/// The stderr line for a broker with no preflight route. `coor wrap` shows it.
pub const OLD_BROKER: &str =
    "preflight: the broker does not store preflight results; update the broker";

/// The broker answer as a result. A missing route (an older broker) keeps the local result.
pub fn broker_outcome(
    answer: Result<Value, CoorError>,
    local: &Outcome,
) -> Result<Outcome, CoorError> {
    let value = match answer {
        Ok(value) => value,
        Err(CoorError::Refused {
            status: 401 | 403, ..
        }) => return Ok(Outcome::wait("coor token refused", None)),
        Err(CoorError::Refused { status: 404, .. }) => {
            eprintln!("{OLD_BROKER}");
            return Ok(local.clone());
        }
        Err(CoorError::Refused {
            status: 400,
            message,
            ..
        }) => {
            // The broker text names the bad field (for example the model endpoint, #355). It never repeats a value.
            let why: String = message
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            return Err(CoorError::Protocol(format!(
                "the broker refused the preflight report: {why}"
            )));
        }
        Err(CoorError::Config(_)) => {
            return Ok(Outcome::wait("no coor token for the channel", None))
        }
        Err(_) => return Ok(Outcome::wait("broker unreachable", Some(60))),
    };
    let bad = || CoorError::Protocol("the preflight answer has invalid data".into());
    match (
        value.get("result").and_then(Value::as_str),
        value.get("level").and_then(Value::as_str),
    ) {
        (Some("ready"), Some("full")) => Ok(Outcome::Ready(Level::Full)),
        (Some("ready"), Some("review-only")) => Ok(Outcome::Ready(Level::ReviewOnly)),
        (Some("wait"), _) => {
            let reason = value
                .get("reason")
                .and_then(Value::as_str)
                .ok_or_else(bad)?;
            Ok(Outcome::wait(
                reason,
                value.get("retry").and_then(Value::as_u64),
            ))
        }
        _ => Err(bad()),
    }
}

/// Send the result to the broker and read the final result. Issue #268: when the broker accepted the report,
/// the final result also sets the agent status (`waiting` on a WAIT; a READY clears only `waiting`). A failed
/// status change is one diagnostic line: the result and the exit code stay.
pub(crate) fn report_to_broker(
    settings: &settings::Settings,
    local: &Outcome,
    model: Option<Value>,
) -> Result<Outcome, CoorError> {
    let token =
        match credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint) {
            Ok(token) => token,
            Err(err) => return broker_outcome(Err(err), local),
        };
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let mut body = local.report();
    let with_model = model.is_some();
    if let Some(model) = model {
        body["model"] = model;
    }
    let mut answer = client.post_json("preflight", &body);
    // Issue #355: a broker before the `models` feature refuses the model field. Send the result without it.
    // A broker that lists `models` refused the model itself: that error stays visible.
    if with_model
        && matches!(answer, Err(CoorError::Refused { status: 400, .. }))
        && !models_listed(settings)
    {
        eprintln!("preflight: the broker does not take the model record; update the broker");
        answer = client.post_json("preflight", &local.report());
    }
    let accepted = answer.is_ok();
    let outcome = broker_outcome(answer, local)?;
    if accepted {
        if let Some(line) = crate::status::report_preflight(&client, wait_reason(&outcome)) {
            eprintln!("preflight: {}", crate::shown::shown(&line));
        }
    }
    Ok(outcome)
}

/// True when the public health of the broker lists the `models` feature. A failed read counts as not listed.
fn models_listed(settings: &settings::Settings) -> bool {
    http::compatible_health(&settings.endpoint)
        .and_then(|health| crate::features::support(&health, "models"))
        .is_ok_and(|support| support == crate::features::Support::Listed)
}
